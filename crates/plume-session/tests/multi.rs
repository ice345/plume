//! 多個客戶端（M2-02）：各自的佇列、共用的序號；尺寸跟著最近有輸入的客戶端；daemon 模式的生命週期。
#![cfg(unix)]

use std::time::{Duration, Instant};

use plume_proto::{ClientMessage, FramePayload, GridSize, Receiver, SessionId, Verdict, codec};
use plume_pty::Spawn;
use plume_session::{Dormant, Options, Session, SessionEvent, SessionHandle};
use plume_vt::{GhosttyEngine, VtEngine};

/// 照 GUI 的方式收幀的客戶端。
struct Mirror {
    h: SessionHandle,
    rx: Receiver,
    dec: codec::Decoder,
    engine: Option<GhosttyEngine>,
    checks_ok: u32,
    checks_failed: u32,
    resizes: Vec<GridSize>,
    exit: Option<i32>,
}

impl Mirror {
    fn new(h: SessionHandle) -> Self {
        Self {
            h,
            rx: Receiver::new(),
            dec: codec::Decoder::new(),
            engine: None,
            checks_ok: 0,
            checks_failed: 0,
            resizes: Vec::new(),
            exit: None,
        }
    }

    /// 收到 `until` 成立或逾時為止。
    fn pump_until(&mut self, timeout: Duration, mut until: impl FnMut(&mut Self) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            while let Ok(batch) = self.h.wire.try_recv() {
                self.apply(&batch);
            }
            if until(self) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn apply(&mut self, batch: &[u8]) {
        self.dec.push(batch);
        while let Some(f) = self.dec.next_frame().unwrap() {
            match self.rx.accept(&f) {
                Verdict::Reset => {
                    if let FramePayload::Snapshot { vt, .. } = &f.payload {
                        self.engine = Some(GhosttyEngine::restore(vt, 1000).unwrap());
                    }
                }
                Verdict::Apply => {
                    let e = self.engine.as_mut().unwrap();
                    match &f.payload {
                        FramePayload::Output(b) => {
                            e.feed(b);
                            e.take_responses();
                        }
                        FramePayload::Resize(s) => {
                            e.resize(*s).unwrap();
                            self.resizes.push(*s);
                        }
                        FramePayload::Exit(c) => self.exit = Some(*c),
                        _ => {}
                    }
                }
                Verdict::Check => {
                    let FramePayload::Checkpoint { grid_hash } = f.payload else {
                        unreachable!()
                    };
                    if self.engine.as_mut().unwrap().grid_hash().unwrap() == grid_hash {
                        self.checks_ok += 1;
                    } else {
                        self.checks_failed += 1;
                    }
                }
                Verdict::Resync => {
                    let _ = self.h.control.send(ClientMessage::Resync);
                }
                Verdict::Stale | Verdict::Waiting => {}
            }
        }
    }

    fn text(&mut self) -> String {
        self.engine
            .as_mut()
            .map(|e| e.plain_text().unwrap())
            .unwrap_or_default()
    }

    fn size(&self) -> Option<GridSize> {
        self.engine.as_ref().map(|e| e.size())
    }
}

fn sh(script: &str) -> Spawn {
    Spawn::new("/bin/sh").arg("-c").arg(script)
}

#[test]
fn two_clients_mirror_the_same_session() {
    let s = Session::start(
        SessionId(1),
        sh("for i in 1 2 3; do echo first-$i; done; sleep 0.4; for i in 1 2 3; do echo second-$i; done; sleep 0.4"),
        GridSize::new(50, 10),
        Options::default(),
        None,
    )
    .unwrap();
    let mut a = Mirror::new(s.attach(Some(GridSize::new(50, 10))));
    assert!(a.pump_until(Duration::from_secs(5), |m| m.text().contains("first-3")));
    // 第二個客戶端晚到：先收快照（含 first-*），之後跟著收增量。
    let mut b = Mirror::new(s.attach(None));
    assert!(b.pump_until(Duration::from_secs(5), |m| m.text().contains("first-3")));
    for m in [&mut a, &mut b] {
        assert!(
            m.pump_until(Duration::from_secs(10), |m| m.exit.is_some()),
            "exit"
        );
        let text = m.text();
        assert!(
            text.contains("first-1") && text.contains("second-3"),
            "{text}"
        );
        assert!(m.checks_ok >= 1);
        assert_eq!(m.checks_failed, 0);
    }
    assert_eq!(a.text(), b.text());
    let report = s.join();
    assert_eq!(report.exit_code, Some(0));
}

#[test]
fn size_follows_the_client_that_typed_last() {
    let s = Session::start(
        SessionId(2),
        sh("while read -r line; do echo \"got $line $(tput cols)x$(tput lines)\"; done"),
        GridSize::new(60, 10),
        Options::daemon(),
        None,
    )
    .unwrap();
    let mut a = Mirror::new(s.attach(Some(GridSize::new(60, 10))));
    let mut b = Mirror::new(s.attach(Some(GridSize::new(100, 20))));
    let wait = Duration::from_secs(5);
    assert!(a.pump_until(wait, |m| m.size().is_some()));
    assert!(b.pump_until(wait, |m| m.size().is_some()));
    // 第一個接上的客戶端先決定尺寸。
    assert_eq!(s.status().size, GridSize::new(60, 10));

    // b 打字：換成 b 的尺寸。
    b.h.control
        .send(ClientMessage::Input(b"hello\n".to_vec()))
        .unwrap();
    assert!(
        a.pump_until(wait, |m| m.text().contains("got hello 100x20")),
        "{}",
        a.text()
    );
    assert_eq!(a.resizes.last(), Some(&GridSize::new(100, 20)));
    // a 換尺寸：記下來，但 b 才是最近打字的，不套用。
    a.h.control
        .send(ClientMessage::Resize(GridSize::new(70, 12)))
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(s.status().size, GridSize::new(100, 20));
    // a 打字：換回 a 想要的尺寸。
    a.h.control
        .send(ClientMessage::Input(b"again\n".to_vec()))
        .unwrap();
    assert!(
        b.pump_until(wait, |m| m.text().contains("got again 70x12")),
        "{}",
        b.text()
    );
    // a 離開：尺寸交給還在的 b。
    a.h.control.detach();
    assert!(b.pump_until(wait, |m| m.size() == Some(GridSize::new(100, 20))));
    for m in [&mut a, &mut b] {
        assert_eq!(m.checks_failed, 0);
    }
    s.kill();
    let report = s.join();
    assert!(report.killed);
}

#[test]
fn daemon_sessions_outlive_their_clients() {
    let (ev_tx, ev_rx) = async_channel::unbounded();
    let s = Session::start(
        SessionId(3),
        sh("echo before; read -r x; echo \"after $x\"; exit 7"),
        GridSize::new(40, 6),
        Options::daemon(),
        Some(ev_tx),
    )
    .unwrap();
    let wait = Duration::from_secs(5);
    {
        let mut a = Mirror::new(s.attach(Some(GridSize::new(40, 6))));
        assert!(a.pump_until(wait, |m| m.text().contains("before")));
    } // a 離開（wire 丟掉），子程式照樣在跑。
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(s.status().clients, 0);
    assert_eq!(s.status().exit_code, None);
    assert!(!s.is_finished());

    // 重新接上：快照裡有離開前的輸出；打字後子程式結束。
    let mut b = Mirror::new(s.attach(Some(GridSize::new(40, 6))));
    assert!(b.pump_until(wait, |m| m.text().contains("before")));
    b.h.control
        .send(ClientMessage::Input(b"x\n".to_vec()))
        .unwrap();
    assert!(b.pump_until(wait, |m| m.exit == Some(7)));
    assert!(b.text().contains("after x"));
    // 中間可能有「輸出停下來了」（Quiet），略過。
    let next = || {
        std::iter::from_fn(|| ev_rx.recv_blocking().ok())
            .find(|e| !matches!(e, SessionEvent::Quiet { .. }))
            .unwrap()
    };
    assert_eq!(
        next(),
        SessionEvent::Exited {
            session: SessionId(3),
            code: 7
        }
    );

    // 子程式結束後畫面還在：晚到的客戶端也看得到。
    drop(b);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!s.is_finished(), "lingers after exit");
    let mut c = Mirror::new(s.attach(None));
    assert!(c.pump_until(wait, |m| m.text().contains("after x")));
    assert_eq!(s.status().exit_code, Some(7));

    // 關閉。
    s.kill();
    assert_eq!(
        next(),
        SessionEvent::Ended {
            session: SessionId(3)
        }
    );
    let report = s.join();
    assert_eq!(report.exit_code, Some(7));
    assert!(!report.killed, "exited on its own");
}

/// wire 滿了以後，客戶端讀走就要很快補上，不能等到下一個訊息或檢查點（最多 250 ms 一批）。
#[test]
fn a_slow_reader_drains_promptly_once_it_reads() {
    let opts = Options {
        wire_batches: 1,
        batch_bytes: 512,
        ..Options::default()
    };
    let s = Session::start(
        SessionId(1),
        sh("i=0; while [ $i -lt 2000 ]; do echo line-$i; i=$((i+1)); done; sleep 3"),
        GridSize::new(50, 10),
        opts,
        None,
    )
    .unwrap();
    let mut m = Mirror::new(s.attach(Some(GridSize::new(50, 10))));
    // 先不讀：輸出結束、檢查點也過了，佇列裡還有約 40 批。
    std::thread::sleep(Duration::from_millis(600));
    let started = Instant::now();
    assert!(
        m.pump_until(Duration::from_secs(10), |m| m.text().contains("line-1999")),
        "never caught up"
    );
    let took = started.elapsed();
    assert!(took < Duration::from_millis(1500), "draining took {took:?}");
    assert_eq!(m.checks_failed, 0);
    s.kill();
}

/// daemon 重啟（M2-06）：從快照還原的會話先是待續，重新開始後新的輸出接在原來的回滾後面。
#[test]
fn restored_sessions_resume_after_the_old_screen() {
    let first = Session::start(
        SessionId(1),
        sh("echo before-restart; sleep 30"),
        GridSize::new(60, 12),
        Options::daemon(),
        None,
    )
    .unwrap();
    let mut m = Mirror::new(first.attach(None));
    assert!(m.pump_until(Duration::from_secs(5), |m| {
        m.text().contains("before-restart")
    }));
    let snap = first.snapshot(Duration::from_secs(2)).expect("snapshot");
    assert_eq!(snap.size, GridSize::new(60, 12));
    assert!(snap.seq > 0);
    first.kill();
    first.join();

    let (tx, events) = async_channel::unbounded();
    let s = Session::restore(
        SessionId(2),
        Some(snap.vt),
        snap.size,
        Dormant::Pending,
        Options::daemon(),
        Some(tx),
    )
    .unwrap();
    let st = s.status();
    assert!(st.pending && st.exit_code.is_none(), "{st:?}");
    let mut m = Mirror::new(s.attach(Some(GridSize::new(60, 12))));
    assert!(m.pump_until(Duration::from_secs(5), |m| {
        m.text().contains("before-restart")
    }));
    // 待續時沒有程式：輸入被丟掉，不會出錯。
    s.input(b"ignored\r".to_vec());

    s.resume(&sh("echo after-restart; exit 4"), "again")
        .unwrap();
    assert!(
        m.pump_until(Duration::from_secs(5), |m| m.exit == Some(4)),
        "{}",
        m.text()
    );
    let text = m.text();
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing:\n{text}"))
    };
    assert!(at("before-restart") < at("── again ──") && at("── again ──") < at("after-restart"));
    assert!(!text.contains("ignored"), "{text}");
    assert!(m.pump_until(Duration::from_secs(2), |_| {
        let st = s.status();
        !st.pending && st.exit_code == Some(4)
    }));
    assert_eq!(
        events.try_recv().ok(),
        Some(SessionEvent::Exited {
            session: SessionId(2),
            code: 4
        })
    );

    // 還在跑的會話不能再重新開始。
    s.resume(&sh("sleep 30"), "again").unwrap();
    assert!(m.pump_until(Duration::from_secs(5), |_| s.status().exit_code.is_none()));
    assert!(s.resume(&sh("true"), "again").is_err());
    assert_eq!(m.checks_failed, 0);
    s.kill();
    s.join();
}

/// 被結束的全螢幕程式留下的模式（替代畫面、滑鼠、焦點、bracketed paste、kitty 鍵盤、隱藏游標）
/// 不帶給重新開始的程式；分隔線畫在原有內容的下面，不是游標停的地方。
#[test]
fn resuming_resets_modes_left_by_the_old_program() {
    use plume_vt::libghostty_vt::{key::KittyKeyFlags, mode::Mode, screen::Screen};
    let first = Session::start(
        SessionId(1),
        sh("printf 'main-line\\n'; \
            printf '\\033[?1049h\\033[?1003h\\033[?1006h\\033[?1004h\\033[?2004h\\033[>1u\\033[?25l'; \
            printf '\\033[3;5Halt-ui'; sleep 30"),
        GridSize::new(60, 12),
        Options::daemon(),
        None,
    )
    .unwrap();
    let mut m = Mirror::new(first.attach(None));
    assert!(m.pump_until(Duration::from_secs(5), |m| m.text().contains("alt-ui")));
    let snap = first.snapshot(Duration::from_secs(2)).expect("snapshot");
    first.kill();
    first.join();

    let s = Session::restore(
        SessionId(2),
        Some(snap.vt),
        snap.size,
        Dormant::Pending,
        Options::daemon(),
        None,
    )
    .unwrap();
    let mut m = Mirror::new(s.attach(Some(GridSize::new(60, 12))));
    assert!(m.pump_until(Duration::from_secs(5), |m| m.text().contains("alt-ui")));
    {
        let t = m.engine.as_ref().unwrap().terminal();
        assert_eq!(t.active_screen().unwrap(), Screen::Alternate);
        assert!(t.is_mouse_tracking().unwrap());
    }
    s.resume(&sh("echo after-restart; sleep 30"), "again")
        .unwrap();
    assert!(
        m.pump_until(Duration::from_secs(5), |m| m
            .text()
            .contains("after-restart")),
        "{}",
        m.text()
    );
    let text = m.text();
    let t = m.engine.as_ref().unwrap().terminal();
    assert_eq!(t.active_screen().unwrap(), Screen::Primary);
    assert!(!t.is_mouse_tracking().unwrap());
    assert!(!t.mode(Mode::FOCUS_EVENT).unwrap());
    assert!(!t.mode(Mode::BRACKETED_PASTE).unwrap());
    assert_eq!(t.kitty_keyboard_flags().unwrap(), KittyKeyFlags::DISABLED);
    assert!(t.is_cursor_visible().unwrap());
    // 主畫面：main-line、分隔線、新的輸出依序各佔一行。
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let at = |needle: &str| {
        lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle} missing:\n{text}"))
    };
    assert_eq!(
        (at("── again ──"), at("after-restart")),
        (at("main-line") + 1, at("main-line") + 2),
        "{text}"
    );
    assert!(!text.contains("alt-ui"), "{text}");
    s.kill();
    s.join();
}

#[test]
fn restoring_without_a_snapshot_gives_a_blank_screen() {
    let s = Session::restore(
        SessionId(1),
        None,
        GridSize::new(40, 8),
        Dormant::Exited(3),
        Options::daemon(),
        None,
    )
    .unwrap();
    let st = s.status();
    assert_eq!(
        (st.exit_code, st.pending, st.size),
        (Some(3), false, GridSize::new(40, 8))
    );
    let mut m = Mirror::new(s.attach(None));
    assert!(m.pump_until(Duration::from_secs(5), |m| m.engine.is_some()));
    assert_eq!(m.size(), Some(GridSize::new(40, 8)));
    assert!(m.text().trim().is_empty());
    // 壞掉的快照也一樣。
    let bad = Session::restore(
        SessionId(2),
        Some(b"\x00garbage".to_vec()),
        GridSize::new(30, 5),
        Dormant::Pending,
        Options::daemon(),
        None,
    )
    .unwrap();
    let mut b = Mirror::new(bad.attach(None));
    assert!(b.pump_until(Duration::from_secs(5), |m| m.engine.is_some()));
    for s in [s, bad] {
        s.kill();
        s.join();
    }
}

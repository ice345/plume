//! plumed 的骨架（M2-01）：握手、權限、單實例、結束。每個測試用自己的暫存 socket。
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use plume_daemon::{BindError, Daemon};
use plume_ipc::{Call, Envelope, Request, Response, ServerMessage};

/// 暫存目錄裡的 socket。macOS 的 socket 路徑上限 104 位元組：目錄名保持短。
fn temp_socket() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pd{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("plumed.sock")
}

fn start(path: &Path) -> JoinHandle<anyhow::Result<()>> {
    let daemon = Daemon::bind(path).unwrap();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    })
}

#[test]
fn handshake_ping_list_and_shutdown() {
    let path = temp_socket();
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    assert_eq!(c.daemon_pid, std::process::id());
    assert_eq!(c.call(Request::Ping).unwrap(), Response::Pong);
    assert_eq!(
        c.call(Request::List).unwrap(),
        Response::Sessions {
            sessions: Vec::new()
        }
    );
    assert!(
        c.call(Request::Hello {
            proto: plume_ipc::PROTOCOL,
            client: "again".into()
        })
        .is_err()
    );

    // 權限：目錄 0700、socket 0600。
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert_eq!(mode(&path), 0o600);

    // 單實例：同一個 socket 綁不上第二個。
    assert!(matches!(
        Daemon::bind(&path),
        Err(BindError::AlreadyRunning(_))
    ));

    assert_eq!(c.call(Request::Shutdown).unwrap(), Response::Done);
    server.join().unwrap().unwrap();
    assert!(!path.exists(), "socket removed on exit");
    // 鎖跟著釋放：可以再綁一次。同一個測試程序裡別的測試正在啟動 plumed 時，
    // fork 出來、還沒 exec 的子程序會短暫持有鎖的副本（鎖是 close-on-exec，exec 後就放掉），所以稍等一下。
    let rebound = (0..100).find_map(|_| match Daemon::bind(&path) {
        Ok(d) => Some(d),
        Err(BindError::AlreadyRunning(_)) => {
            std::thread::sleep(Duration::from_millis(20));
            None
        }
        Err(e) => panic!("{e}"),
    });
    assert!(rebound.is_some(), "lock released after shutdown");
    drop(rebound);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn rejects_calls_before_hello_and_other_protocols() {
    let path = temp_socket();
    let server = start(&path);

    // 沒握手就呼叫：收到錯誤，連線被關掉。
    {
        use std::io::{Read, Write};
        let mut s = std::os::unix::net::UnixStream::connect(&path).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let call = Envelope::control(&Call {
            id: 9,
            request: Request::Ping,
        });
        s.write_all(&call.to_vec()).unwrap();
        let mut got = Vec::new();
        s.read_to_end(&mut got).unwrap();
        let mut d = plume_ipc::Decoder::new();
        d.push(&got);
        let Some(Envelope::Control(b)) = d.next_envelope().unwrap() else {
            panic!("expected a reply")
        };
        let msg: ServerMessage = serde_json::from_slice(&b).unwrap();
        assert!(
            matches!(
                msg,
                ServerMessage::Reply {
                    id: 9,
                    result: plume_ipc::Reply::Error(_)
                }
            ),
            "{msg:?}"
        );
    }

    // 協議版本不同：握手失敗。
    {
        use std::io::Write;
        let mut s = std::os::unix::net::UnixStream::connect(&path).unwrap();
        let call = Envelope::control(&Call {
            id: 1,
            request: Request::Hello {
                proto: plume_ipc::PROTOCOL + 1,
                client: "future".into(),
            },
        });
        s.write_all(&call.to_vec()).unwrap();
    }

    let mut c = plume_ipc::connect(&path, "test").unwrap();
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn replaces_a_stale_socket() {
    let path = temp_socket();
    plume_ipc::private_dir(path.parent().unwrap()).unwrap();
    // 上次當掉留下的 socket：有檔案、沒人聽。
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    assert!(path.exists());
    assert!(plume_ipc::connect(&path, "test").is_err());
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 終端的 PATH 補上 plumed 所在的資料夾（從 Finder 開的 App，PATH 裡沒有 plume）。
#[test]
fn terminals_can_find_plume() {
    let path = temp_socket();
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let s = spawn_sh(&mut c, "echo \"[$PATH]\"; sleep 30");
    let mut v = Viewer::new(&path);
    v.c.call(Request::Attach { session: s }).unwrap();
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .display()
        .to_string();
    // 畫面 50 欄：路徑會折行，比較時拿掉換行。
    assert!(
        v.pump_until(|v| v.text().replace('\n', "").contains(&format!("{dir}]"))),
        "{}",
        v.text()
    );
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 舊版的 plumed 佔著 socket（更新 Plume 之後）：connect 回 `ProtocolMismatch`，帶著它的 pid；
/// ensure_daemon 直接回報，不再啟動一個新的、等 5 秒。
#[test]
fn an_old_daemon_is_reported_with_its_pid() {
    use std::io::{Read, Write};
    let path = temp_socket();
    plume_ipc::private_dir(path.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let old = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            let mut d = plume_ipc::Decoder::new();
            let mut buf = [0u8; 4096];
            let call: Call = loop {
                let n = s.read(&mut buf).unwrap();
                d.push(&buf[..n]);
                if let Some(Envelope::Control(b)) = d.next_envelope().unwrap() {
                    break serde_json::from_slice(&b).unwrap();
                }
            };
            let reply = Envelope::control(&ServerMessage::Reply {
                id: call.id,
                result: plume_ipc::Reply::Error("協議版本不符：plumed 是 9，客戶端是 10".into()),
            });
            s.write_all(&reply.to_vec()).unwrap();
        }
    });
    let me = std::process::id();
    let err = plume_ipc::connect(&path, "test").err().expect("不該連上");
    let m = err
        .downcast_ref::<plume_ipc::ProtocolMismatch>()
        .expect("應該是 ProtocolMismatch");
    assert_eq!(m.daemon_pid, Some(me));
    assert!(err.to_string().contains(&format!("kill {me}")), "{err}");
    let started = std::time::Instant::now();
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_plumed"));
    let err = plume_ipc::ensure_daemon(&path, &exe, "test")
        .err()
        .expect("不該連上");
    assert!(
        err.downcast_ref::<plume_ipc::ProtocolMismatch>().is_some(),
        "{err:#}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    old.join().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn ensure_daemon_starts_plumed_detached() {
    let path = temp_socket();
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_plumed"));
    let mut c = plume_ipc::ensure_daemon(&path, &exe, "test").unwrap();
    assert_ne!(c.daemon_pid, std::process::id(), "a separate process");
    // 已經在跑：第二次直接連上同一個。
    let c2 = plume_ipc::ensure_daemon(&path, &exe, "test").unwrap();
    assert_eq!(c2.daemon_pid, c.daemon_pid);
    drop(c2);
    c.call(Request::Shutdown).unwrap();
    for _ in 0..100 {
        if !path.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!path.exists(), "plumed removed its socket");
    let log = std::fs::read_to_string(path.with_file_name("plumed.log")).unwrap();
    assert!(log.contains("plumed 結束"), "{log}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 從擋住所有訊號的執行緒啟動 plumed（GUI 重連時就是這樣：GCD 的工作執行緒擋住所有訊號，
/// 子程序會繼承）：plumed 仍然停得掉。
#[test]
fn plumed_started_from_a_thread_that_blocks_signals_still_stops_on_sigterm() {
    let path = temp_socket();
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_plumed"));
    let p = path.clone();
    let pid = std::thread::spawn(move || {
        // SAFETY：只改這個執行緒的遮罩。
        unsafe {
            let mut all: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&mut all);
            libc::pthread_sigmask(libc::SIG_SETMASK, &all, std::ptr::null_mut());
        }
        plume_ipc::ensure_daemon(&p, &exe, "test")
            .unwrap()
            .daemon_pid
    })
    .join()
    .unwrap();
    // SAFETY：送訊號給這個測試開的 plumed。
    assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGTERM) }, 0);
    for _ in 0..150 {
        if !path.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let log = std::fs::read_to_string(path.with_file_name("plumed.log")).unwrap();
    if path.exists() {
        // 沒停：收拾掉再報錯，不要留下停不掉的 plumed。
        // SAFETY：同上。
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        panic!("SIGTERM 沒有讓 plumed 結束：{log}");
    }
    assert!(log.contains("收到 SIGTERM"), "{log}");
    assert!(log.contains("個訊號被擋住"), "{log}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 經 socket 收幀、照 GUI 的方式還原畫面的客戶端。
struct Viewer {
    c: plume_ipc::Client,
    dec: plume_proto::codec::Decoder,
    rx: plume_proto::Receiver,
    engine: Option<plume_vt::GhosttyEngine>,
    events: Vec<plume_ipc::Event>,
    exit: Option<i32>,
    checks_failed: u32,
}

impl Viewer {
    fn new(path: &Path) -> Self {
        let c = plume_ipc::connect(path, "test").unwrap();
        c.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        Self {
            c,
            dec: plume_proto::codec::Decoder::new(),
            rx: plume_proto::Receiver::new(),
            engine: None,
            events: Vec::new(),
            exit: None,
            checks_failed: 0,
        }
    }

    fn text(&mut self) -> String {
        use plume_vt::VtEngine;
        self.engine
            .as_mut()
            .map(|e| e.plain_text().unwrap())
            .unwrap_or_default()
    }

    fn pump_until(&mut self, mut until: impl FnMut(&mut Self) -> bool) -> bool {
        use plume_proto::{FramePayload, Verdict};
        use plume_vt::VtEngine;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if until(self) {
                return true;
            }
            let Ok(env) = self.c.recv() else { continue };
            match env {
                Envelope::Frames { bytes, .. } => {
                    self.dec.push(&bytes);
                    while let Some(f) = self.dec.next_frame().unwrap() {
                        match self.rx.accept(&f) {
                            Verdict::Reset => {
                                if let FramePayload::Snapshot { vt, .. } = &f.payload {
                                    self.engine =
                                        Some(plume_vt::GhosttyEngine::restore(vt, 1000).unwrap());
                                }
                            }
                            Verdict::Apply => {
                                let e = self.engine.as_mut().unwrap();
                                match &f.payload {
                                    FramePayload::Output(b) => {
                                        e.feed(b);
                                        e.take_responses();
                                    }
                                    FramePayload::Resize(s) => e.resize(*s).unwrap(),
                                    FramePayload::Exit(c) => self.exit = Some(*c),
                                    _ => {}
                                }
                            }
                            Verdict::Check => {
                                let FramePayload::Checkpoint { grid_hash } = f.payload else {
                                    unreachable!()
                                };
                                if self.engine.as_mut().unwrap().grid_hash().unwrap() != grid_hash {
                                    self.checks_failed += 1;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Envelope::Control(b) => {
                    if let Ok(ServerMessage::Event { event }) = serde_json::from_slice(&b) {
                        self.events.push(event);
                    }
                }
                Envelope::Input { .. } => panic!("daemon sent input"),
            }
        }
        until(self)
    }
}

#[test]
fn hosts_sessions_for_several_clients() {
    use plume_ipc::{Event, SpawnRequest};
    let path = temp_socket();
    let server = start(&path);

    let mut a = Viewer::new(&path);
    let Response::Spawned { session } =
        a.c.call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec![
                "-c".into(),
                "echo hi; read -r x; echo got-$x; exit 3".into(),
            ],
            cols: 40,
            rows: 6,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected spawned")
    };
    let Response::Sessions { sessions } = a.c.call(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        (sessions[0].id, sessions[0].program.as_str()),
        (session, "/bin/sh")
    );
    assert_eq!((sessions[0].cols, sessions[0].rows), (40, 6));

    assert_eq!(
        a.c.call(Request::Attach { session }).unwrap(),
        Response::Done
    );
    assert!(
        a.c.call(Request::Attach { session }).is_err(),
        "attach twice"
    );
    assert!(a.pump_until(|v| v.text().contains("hi")), "{}", a.text());

    // 第二個客戶端：接上後也看得到；兩個都接著。
    let mut b = Viewer::new(&path);
    b.c.call(Request::Attach { session }).unwrap();
    assert!(b.pump_until(|v| v.text().contains("hi")));
    let Response::Sessions { sessions } = b.c.call(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(sessions[0].clients, 2);

    // b 打字：兩邊都看到結果與結束碼；a 收到結束事件。
    b.c.send(&Envelope::Input {
        session: plume_proto::SessionId(session),
        bytes: b"yo\n".to_vec(),
    })
    .unwrap();
    for v in [&mut a, &mut b] {
        assert!(v.pump_until(|v| v.exit == Some(3)), "{}", v.text());
        assert!(v.text().contains("got-yo"));
        assert_eq!(v.checks_failed, 0);
    }
    assert!(a.pump_until(|v| {
        v.events
            .contains(&Event::SessionExited { session, code: 3 })
    }));

    // 結束後還留著（畫面保留），直到關閉。
    let Response::Sessions { sessions } = a.c.call(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(sessions[0].exit_code, Some(3));
    a.c.call(Request::Kill { session }).unwrap();
    assert!(a.pump_until(|v| v.events.contains(&Event::SessionClosed { session })));
    assert_eq!(
        a.c.call(Request::List).unwrap(),
        Response::Sessions {
            sessions: Vec::new()
        }
    );

    // 沒接上也能送輸入（CLI 的 send）。
    let Response::Spawned { session: s2 } =
        a.c.call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), "read -r x; exit $x".into()],
            cols: 20,
            rows: 4,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!()
    };
    a.c.send(&Envelope::Input {
        session: plume_proto::SessionId(s2),
        bytes: b"5\n".to_vec(),
    })
    .unwrap();
    assert!(a.pump_until(|v| v.events.contains(&Event::SessionExited {
        session: s2,
        code: 5
    })));

    a.c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

fn spawn_sh(c: &mut plume_ipc::Client, script: &str) -> u64 {
    let Response::Spawned { session } = c
        .call(Request::Spawn(plume_ipc::SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), script.into()],
            env: vec![("KEEP".into(), "kept".into())],
            cols: 50,
            rows: 8,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected spawned")
    };
    session
}

fn list(c: &mut plume_ipc::Client) -> Vec<plume_ipc::SessionInfo> {
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!("expected sessions")
    };
    sessions
}

fn start_fast_saving(path: &Path) -> JoinHandle<anyhow::Result<()>> {
    let daemon = Daemon::bind(path)
        .unwrap()
        .save_every(Duration::from_millis(100));
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    })
}

/// M5-03：存不下來（這裡用資料庫的頁數上限模擬磁碟滿）時 daemon 照常跑，客戶端收到
/// `Event::Storage`，之後連上的客戶端在 hello 的回應裡拿到原因。
#[test]
fn a_full_disk_is_reported_to_clients() {
    let path = temp_socket();
    let daemon = Daemon::bind(&path)
        .unwrap()
        .save_every(Duration::from_millis(100))
        .limit_store_pages(40);
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    });
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    assert_eq!(c.storage, None);
    // 壓不小的輸出：回滾快照超過上限（40 頁 × 4 KB）。
    let s = spawn_sh(
        &mut c,
        "head -c 600000 /dev/urandom | od -An -tx1 | head -n 20000; echo noisy-done; sleep 30",
    );
    let mut v = Viewer::new(&path);
    v.c.call(Request::Attach { session: s }).unwrap();
    let problem = v.pump_until(|v| {
        v.events
            .iter()
            .any(|e| matches!(e, plume_ipc::Event::Storage { problem: Some(_) }))
    });
    assert!(problem, "沒有收到 Storage 事件：{:?}", v.events);
    let Some(plume_ipc::Event::Storage { problem: Some(p) }) = v
        .events
        .iter()
        .find(|e| matches!(e, plume_ipc::Event::Storage { .. }))
        .cloned()
    else {
        unreachable!()
    };
    assert!(p.starts_with("磁碟滿了"), "{p}");
    // 終端照常：還在跑、看得到輸出。
    assert!(v.pump_until(|v| v.text().contains("noisy-done")));
    let late = plume_ipc::connect(&path, "test").unwrap();
    assert_eq!(late.storage.as_deref(), Some(p.as_str()));
    drop(late);
    assert!(
        list(&mut c)
            .iter()
            .any(|i| i.id == s && i.exit_code.is_none())
    );
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

fn shutdown(path: &Path, server: JoinHandle<anyhow::Result<()>>) {
    let mut c = plume_ipc::connect(path, "test").unwrap();
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
}

/// M2-06：daemon 重啟後，終端依原來的順序回來，畫面與回滾還在；上次還在跑的是「待續」，
/// `Resume` 用原來的程式重新開始；關閉的終端不會回來；佈局也在。
#[test]
fn restarts_restore_terminals_layout_and_scrollback() {
    use plume_ipc::Event;
    let path = temp_socket();
    let server = start_fast_saving(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let running = spawn_sh(&mut c, "echo still-running-$((6*7))-$KEEP; sleep 30");
    let finished = spawn_sh(&mut c, "echo finished-early; exit 5");
    let closed = spawn_sh(&mut c, "echo will-be-closed; sleep 30");
    let mut v = Viewer::new(&path);
    v.c.call(Request::Attach { session: running }).unwrap();
    assert!(
        v.pump_until(|v| v.text().contains("still-running-42")),
        "{}",
        v.text()
    );
    // 等第二個結束、第三個被關掉，再讓快照存下來。
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while list(&mut c)
        .iter()
        .find(|s| s.id == finished)
        .and_then(|s| s.exit_code)
        != Some(5)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "second terminal never exited"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    c.call(Request::Kill { session: closed }).unwrap();
    while list(&mut c).iter().any(|s| s.id == closed) {
        assert!(
            std::time::Instant::now() < deadline,
            "third terminal never closed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    c.call(Request::SetLayout {
        layout: r#"{"mode":"split","weights":[2,1]}"#.into(),
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    drop(v);
    drop(c);
    shutdown(&path, server);
    // 資料庫在 socket 旁邊，權限 0600。
    let db = path.with_file_name("plume.db");
    assert_eq!(
        std::fs::metadata(&db).unwrap().permissions().mode() & 0o777,
        0o600
    );

    // 重啟。
    let server = start_fast_saving(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let sessions = list(&mut c);
    assert_eq!(sessions.len(), 2, "{sessions:?}");
    let (a, b) = (&sessions[0], &sessions[1]);
    // 會話 ID 不變：分頁、交接單記著的還是原來的終端。
    assert_eq!((a.id, b.id), (running, finished));
    assert!(a.pending && a.exit_code.is_none(), "{a:?}");
    assert!(!b.pending && b.exit_code == Some(5), "{b:?}");
    assert_eq!((a.program.as_str(), a.cols, a.rows), ("/bin/sh", 50, 8));
    assert_eq!(
        c.call(Request::GetLayout).unwrap(),
        Response::Layout {
            layout: Some(r#"{"mode":"split","weights":[2,1]}"#.into())
        }
    );

    let mut v = Viewer::new(&path);
    v.c.call(Request::Attach { session: b.id }).unwrap();
    assert!(
        v.pump_until(|v| v.text().contains("finished-early")),
        "{}",
        v.text()
    );
    // Viewer 一次只看一個會話（序號是每個會話各自的）。
    drop(v);
    let mut v = Viewer::new(&path);
    v.c.call(Request::Attach { session: a.id }).unwrap();
    assert!(
        v.pump_until(|v| v.text().contains("still-running-42")),
        "{}",
        v.text()
    );

    // 重新開始：原來的程式再跑一次（環境變數也是原來的），接在原來的畫面後面。
    v.c.call(Request::Resume { session: a.id }).unwrap();
    assert!(
        v.pump_until(|v| v.text().matches("still-running-42-kept").count() == 2),
        "{}",
        v.text()
    );
    let text = v.text();
    assert!(text.contains("重新開始"), "{text}");
    assert!(v.pump_until(|v| v.events.contains(&Event::SessionResumed { session: a.id })));
    assert!(
        v.c.call(Request::Resume { session: a.id }).is_err(),
        "resume twice"
    );
    let after = list(&mut c);
    assert!(
        !after[0].pending && after[0].exit_code.is_none(),
        "{:?}",
        after[0]
    );
    assert_eq!(v.checks_failed, 0);
    drop(v);
    drop(c);
    shutdown(&path, server);

    // 再重啟一次：重新開始過的又是待續，順序不變。
    let server = start_fast_saving(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let sessions = list(&mut c);
    assert_eq!(sessions.len(), 2);
    assert!(sessions[0].pending && sessions[1].exit_code == Some(5));
    drop(c);
    shutdown(&path, server);
}

#[test]
fn without_a_store_nothing_comes_back() {
    let path = temp_socket();
    let start_without = |path: &Path| {
        let daemon = Daemon::bind(path).unwrap().store(None);
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(daemon.serve(std::future::pending()))
        })
    };
    let server = start_without(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    spawn_sh(&mut c, "sleep 30");
    c.call(Request::SetLayout { layout: "x".into() }).unwrap();
    assert_eq!(
        c.call(Request::GetLayout).unwrap(),
        Response::Layout {
            layout: Some("x".into())
        }
    );
    drop(c);
    shutdown(&path, server);
    assert!(!path.with_file_name("plume.db").exists());
    let server = start_without(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    assert!(list(&mut c).is_empty());
    drop(c);
    shutdown(&path, server);
}

/// daemon 結束時把程式結束掉，但終端下次是「待續」：不能告訴客戶端「結束了、關了」，
/// 不然 Plume 會把面板拿掉，最後一個拿掉就整個退出。
#[test]
fn stopping_does_not_announce_closed_sessions() {
    use plume_ipc::Event;
    let path = temp_socket();
    let server = start(&path);
    let mut v = Viewer::new(&path);
    let session = spawn_sh(&mut v.c, "echo up; sleep 30");
    v.c.call(Request::Attach { session }).unwrap();
    assert!(v.pump_until(|v| v.text().contains("up")), "{}", v.text());
    shutdown(&path, server);
    // daemon 已經結束：它送出的東西都在 socket 裡，讀到斷線為止。
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        match v.c.recv() {
            Ok(Envelope::Control(b)) => {
                if let Ok(ServerMessage::Event { event }) = serde_json::from_slice(&b) {
                    v.events.push(event);
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    assert!(
        !v.events
            .iter()
            .any(|e| matches!(e, Event::SessionClosed { .. } | Event::SessionExited { .. })),
        "{:?}",
        v.events
    );
}

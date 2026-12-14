//! 一個終端會話：daemon 端的一切。
//!
//! ```text
//! PTY 讀取執行緒 ──┐
//!                  ├─→ 會話執行緒：權威引擎 → 序號器 → Outbox ─(編碼幀)→ wire 通道 → 客戶端
//! 客戶端控制訊息 ──┘        └─ 查詢回應（DSR 等）寫回 PTY
//! ```
//!
//! M0 先在 GUI 進程內跑，wire 通道代替 socket；M2 把它原封不動搬進 `plumed`。
//! libghostty 的型別是 `!Send`，所以權威引擎在會話執行緒上建立、只在那裡使用。

use std::io::Read;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use plume_proto::{
    ClientMessage, FramePayload, GridSize, Outbox, OutboxStats, Sequencer, SessionId, codec,
};
use plume_pty::{Pty, Spawn};
use plume_vt::{GhosttyEngine, VtEngine};

/// 會話的調校參數。
#[derive(Debug, Clone)]
pub struct Options {
    pub scrollback_lines: usize,
    /// 每個客戶端佇列的位元組上限；超過就丟掉積壓、改送快照。
    pub outbox_limit: usize,
    /// wire 通道能容納的批次數。滿了就讓幀留在 Outbox（模擬 socket 寫不進去）。
    pub wire_batches: usize,
    /// 一個 wire 批次的大約上限。
    pub batch_bytes: usize,
    /// 輸出停下多久之後送檢查點。
    pub checkpoint_after: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scrollback_lines: plume_vt::DEFAULT_SCROLLBACK_LINES,
            outbox_limit: 4 * 1024 * 1024,
            wire_batches: 32,
            batch_bytes: 256 * 1024,
            checkpoint_after: Duration::from_millis(120),
        }
    }
}

/// 客戶端持有的一端。
#[derive(Debug, Clone)]
pub struct SessionHandle {
    pub id: SessionId,
    /// 編碼後的幀，一個元素是一批（可含多幀）。
    pub wire: async_channel::Receiver<Vec<u8>>,
    pub control: mpsc::Sender<ClientMessage>,
}

/// 會話結束時的統計（`--bench` 與 M0 報告用）。
#[derive(Debug, Clone, Default)]
pub struct SessionReport {
    pub events: u64,
    pub bytes_in: u64,
    pub outbox: OutboxStats,
    pub exit_code: Option<i32>,
    /// 客戶端先離開（wire 關閉），會話結束了子進程。
    pub killed: bool,
    pub pid: Option<u32>,
}

enum Msg {
    Pty(Vec<u8>),
    PtyClosed,
    Client(ClientMessage),
}

/// 啟動一個會話。回傳客戶端控制柄與會話執行緒（結束時回傳統計）。
pub fn spawn(
    id: SessionId,
    spec: Spawn,
    size: GridSize,
    opts: Options,
) -> Result<(SessionHandle, thread::JoinHandle<SessionReport>)> {
    let (pty, reader) = Pty::spawn(&spec, size)?;
    let (tx, rx) = mpsc::channel::<Msg>();
    let (wire_tx, wire_rx) = async_channel::bounded::<Vec<u8>>(opts.wire_batches);

    let pty_tx = tx.clone();
    thread::Builder::new()
        .name(format!("pty-read-{}", id.0))
        .spawn(move || read_pty(reader, pty_tx))?;

    let (control_tx, control_rx) = mpsc::channel::<ClientMessage>();
    let fwd = tx;
    thread::Builder::new()
        .name(format!("session-ctl-{}", id.0))
        .spawn(move || {
            while let Ok(m) = control_rx.recv() {
                if fwd.send(Msg::Client(m)).is_err() {
                    break;
                }
            }
        })?;

    let join = thread::Builder::new()
        .name(format!("session-{}", id.0))
        .spawn(move || run(id, pty, size, opts, rx, wire_tx))?;

    Ok((
        SessionHandle {
            id,
            wire: wire_rx,
            control: control_tx,
        },
        join,
    ))
}

fn read_pty(mut reader: Box<dyn Read + Send>, tx: mpsc::Sender<Msg>) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if tx.send(Msg::Pty(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
        }
    }
    let _ = tx.send(Msg::PtyClosed);
}

fn run(
    id: SessionId,
    mut pty: Pty,
    size: GridSize,
    opts: Options,
    rx: mpsc::Receiver<Msg>,
    wire: async_channel::Sender<Vec<u8>>,
) -> SessionReport {
    let mut report = SessionReport {
        pid: pty.pid(),
        ..Default::default()
    };
    let mut engine = match GhosttyEngine::new(size, opts.scrollback_lines) {
        Ok(e) => e,
        Err(_) => return report,
    };
    let mut seq = Sequencer::new();
    let mut outbox = Outbox::new(id, opts.outbox_limit);
    let mut last_output: Option<Instant> = None;
    let mut closed = false;
    let mut last_exit_poll = Instant::now();

    loop {
        // 等下一個訊息；有未送的檢查點時最多等到該送的時候。
        let wait = match last_output {
            Some(t) => opts.checkpoint_after.saturating_sub(t.elapsed()),
            None => Duration::from_millis(250),
        };
        let first = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // 一次處理所有已到的訊息，讓輸出成批。
        for msg in first
            .into_iter()
            .chain(std::iter::from_fn(|| rx.try_recv().ok()))
        {
            match msg {
                Msg::Pty(bytes) => {
                    engine.feed(&bytes);
                    report.bytes_in += bytes.len() as u64;
                    report.events += 1;
                    let s = seq.advance();
                    outbox.push_event(s, FramePayload::Output(bytes));
                    let answers = engine.take_responses();
                    if !answers.is_empty() {
                        let _ = pty.write_all(&answers);
                    }
                    last_output = Some(Instant::now());
                }
                Msg::PtyClosed => {
                    let code = pty.wait().unwrap_or(-1);
                    report.exit_code = Some(code);
                    let s = seq.advance();
                    outbox.push_event(s, FramePayload::Exit(code));
                    closed = true;
                }
                Msg::Client(ClientMessage::Input(bytes)) => {
                    if !closed {
                        let _ = pty.write_all(&bytes);
                    }
                }
                Msg::Client(ClientMessage::Resize(new)) => {
                    if new != engine.size() && new.cols > 0 && new.rows > 0 && !closed {
                        let _ = pty.resize(new);
                        if engine.resize(new).is_ok() {
                            let s = seq.advance();
                            outbox.push_event(s, FramePayload::Resize(new));
                            // reflow 在快照還原的客戶端上不保證一致（libghostty 1.0.2 的邊角情況），
                            // 所以 resize 之後立刻送檢查點，對不上就由客戶端請求快照。
                            if let Ok(h) = engine.grid_hash() {
                                debug_check(id, s, &mut engine);
                                outbox.push_checkpoint(s, h);
                            }
                            last_output = Some(Instant::now());
                        }
                    }
                }
                Msg::Client(ClientMessage::Resync) => outbox.request_resync(),
            }
        }

        // ConPTY 在子進程結束後不會自己關閉輸出：發現子進程結束，就關掉 pseudoconsole，
        // 讀端吐完剩下的輸出後收到 EOF，照常走 PtyClosed。Unix 的讀端本來就會 EOF。
        if cfg!(windows)
            && !closed
            && !pty.is_closed()
            && last_exit_poll.elapsed() >= Duration::from_millis(100)
        {
            last_exit_poll = Instant::now();
            if let Ok(Some(_)) = pty.try_wait() {
                pty.close();
            }
        }

        if let Some(t) = last_output
            && t.elapsed() >= opts.checkpoint_after
        {
            if let Ok(h) = engine.grid_hash() {
                debug_check(id, seq.last(), &mut engine);
                outbox.push_checkpoint(seq.last(), h);
            }
            last_output = None;
        }

        if outbox.needs_snapshot()
            && let Ok(snap) = engine.snapshot()
        {
            outbox.push_snapshot(seq.last(), engine.size(), snap);
        }

        // 把佇列搬到 wire：通道滿了就留在 Outbox（可能因此溢位而改送快照）。
        while !outbox.is_empty() && !wire.is_full() {
            let mut batch = Vec::new();
            while batch.len() < opts.batch_bytes {
                let Some(f) = outbox.pop() else { break };
                codec::encode(&f, &mut batch);
            }
            if wire.try_send(batch).is_err() {
                break;
            }
        }
        if wire.is_closed() || (closed && outbox.is_empty()) {
            break;
        }
    }
    // M1 的會話跑在 GUI 程序裡：客戶端離開（關掉面板）就結束子進程，不留在背景。
    // M2 改由 daemon 持有會話後，客戶端離開不再代表結束。
    if !closed {
        let _ = pty.kill();
        let _ = pty.wait();
        report.killed = true;
    }
    report.outbox = outbox.stats();
    report
}

/// `PLUME_DEBUG_CHECKS=1`：每個檢查點印出 daemon 端的網格，和客戶端失敗時印出的對照。
fn debug_check(id: SessionId, seq: u64, engine: &mut GhosttyEngine) {
    if std::env::var_os("PLUME_DEBUG_CHECKS").is_some()
        && let Ok(dump) = engine.grid_dump()
    {
        eprintln!("[check daemon s{} seq {seq}]\n{}", id.0, dump.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plume_proto::{Receiver, Verdict};

    /// 端到端：真 PTY → 會話 → 編碼幀 → 客戶端引擎；中途 resize；兩端網格一致。
    #[test]
    fn client_mirrors_the_session() {
        // 卡住時讓 CI 盡快失敗，不要等到整個工作逾時。
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(60));
            eprintln!("client_mirrors_the_session: no exit after 60s");
            std::process::exit(1);
        });
        #[cfg(unix)]
        let spec = Spawn::new("/bin/sh").arg("-c").arg(
            "printf '\\033[1;34mPlume\\033[0m 終端\\n'; sleep 0.3; tput cols; for i in 1 2 3; do echo line-$i; done; sleep 0.3",
        );
        #[cfg(windows)]
        let spec = Spawn::new("cmd.exe")
            .arg("/c")
            .arg("echo Plume& ping -n 2 127.0.0.1 >nul& echo line-1");
        let (h, join) = spawn(
            SessionId(1),
            spec,
            GridSize::new(60, 10),
            Options::default(),
        )
        .unwrap();

        let mut rx = Receiver::new();
        let mut dec = codec::Decoder::new();
        let mut engine: Option<GhosttyEngine> = None;
        let mut checks = 0;
        let mut exit = None;
        let mut resized = false;
        while exit.is_none() {
            let Ok(batch) = h.wire.recv_blocking() else {
                break;
            };
            dec.push(&batch);
            while let Some(f) = dec.next_frame().unwrap() {
                match rx.accept(&f) {
                    Verdict::Reset => {
                        let FramePayload::Snapshot { vt, .. } = &f.payload else {
                            unreachable!()
                        };
                        engine = Some(GhosttyEngine::restore(vt, 1000).unwrap());
                    }
                    Verdict::Apply => {
                        let e = engine.as_mut().unwrap();
                        match &f.payload {
                            FramePayload::Output(b) => {
                                e.feed(b);
                                e.take_responses();
                            }
                            FramePayload::Resize(s) => e.resize(*s).unwrap(),
                            FramePayload::Exit(c) => exit = Some(*c),
                            _ => {}
                        }
                    }
                    Verdict::Check => {
                        let FramePayload::Checkpoint { grid_hash } = f.payload else {
                            unreachable!()
                        };
                        assert_eq!(engine.as_mut().unwrap().grid_hash().unwrap(), grid_hash);
                        checks += 1;
                    }
                    v => panic!("unexpected verdict {v:?}"),
                }
                // 第一個快照可能已經包含這行，所以每處理完一幀就檢查。
                if !resized
                    && engine
                        .as_mut()
                        .is_some_and(|e| e.plain_text().unwrap().contains("Plume"))
                {
                    h.control
                        .send(ClientMessage::Resize(GridSize::new(72, 12)))
                        .unwrap();
                    resized = true;
                }
            }
        }
        let report = join.join().unwrap();
        let text = engine.unwrap().plain_text().unwrap();
        assert_eq!(exit, Some(0));
        #[cfg(unix)]
        assert!(text.contains("Plume 終端"), "{text}");
        #[cfg(windows)]
        assert!(text.contains("Plume"), "{text}");
        assert!(text.contains("line-1"), "{text}");
        #[cfg(unix)]
        assert!(text.contains("72"), "tput cols after resize: {text}");
        assert!(checks >= 1, "expected at least one checkpoint");
        assert_eq!(report.outbox.overflows, 0);
    }

    /// 客戶端離開（關掉面板）時，子進程要跟著結束，不留在背景。
    #[test]
    fn closing_the_client_ends_the_program() {
        #[cfg(unix)]
        let spec = Spawn::new("/bin/sh").arg("-c").arg("sleep 30");
        #[cfg(windows)]
        let spec = Spawn::new("cmd.exe")
            .arg("/c")
            .arg("ping -n 30 127.0.0.1 >nul");
        let (h, join) =
            spawn(SessionId(9), spec, GridSize::new(40, 5), Options::default()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        h.wire.close();
        drop(h);
        let report = join.join().unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "session took {:?}",
            started.elapsed()
        );
        assert!(report.killed);
        assert_eq!(report.exit_code, None);
        #[cfg(unix)]
        {
            let pid = report.pid.expect("pid").to_string();
            let alive = std::process::Command::new("kill")
                .args(["-0", &pid])
                .status()
                .unwrap()
                .success();
            assert!(!alive, "child {pid} is still running");
        }
    }
}

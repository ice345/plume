//! 換成新版的 plumed，終端裡的程式繼續跑（`src/server/handover.rs`）。
//! 每個測試用自己的 plumed 程序與暫存 socket：換的時候整個程序會變成別的程式，不能和測試同一個。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use plume_agents::{AgentState, Report, Source};
use plume_handoff::{DiffMode, Spec, State as Step, Target};
use plume_ipc::{Client, Envelope, Request, Response, ServerMessage, SessionInfo};
use plume_proto::{FramePayload, SessionId, Verdict};
use plume_vt::{GhosttyEngine, VtEngine};

/// 一個測試用的 plumed：丟掉時請它結束。
struct Plumed {
    path: PathBuf,
}

impl Plumed {
    fn start(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pu{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("plumed.sock");
        plume_ipc::ensure_daemon(&path, &exe(), "test").unwrap();
        Self { path }
    }

    fn connect(&self) -> Client {
        plume_ipc::connect(&self.path, "test").unwrap()
    }

    fn upgrade(&self) {
        plume_ipc::upgrade(&self.path, &exe()).unwrap();
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.path.with_file_name("plumed.log")).unwrap()
    }
}

impl Drop for Plumed {
    fn drop(&mut self) {
        if let Ok(mut c) = plume_ipc::connect(&self.path, "test") {
            let _ = c.call(Request::Shutdown);
        }
        for _ in 0..200 {
            if !self.path.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(self.path.parent().unwrap());
    }
}

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_plumed"))
}

fn sh(c: &mut Client, script: &str) -> u64 {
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

fn list(c: &mut Client) -> Vec<SessionInfo> {
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!("expected sessions")
    };
    sessions
}

/// 畫面與回滾的全部文字。
fn all_text(e: &mut GhosttyEngine) -> String {
    e.select_all().unwrap();
    let text = e.selection_text().unwrap().unwrap_or_default();
    e.clear_selection().unwrap();
    text
}

/// 接上 `session`，把它的畫面（含回滾）讀到 `done` 為止。
fn read_until(
    path: &Path,
    session: u64,
    send: Option<&str>,
    done: impl Fn(&str) -> bool,
) -> String {
    let mut c = plume_ipc::connect(path, "test").unwrap();
    c.call(Request::Attach { session }).unwrap();
    if let Some(text) = send {
        c.send(&Envelope::Input {
            session: SessionId(session),
            bytes: text.as_bytes().to_vec(),
        })
        .unwrap();
    }
    c.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut dec = plume_proto::codec::Decoder::new();
    let mut rx = plume_proto::Receiver::new();
    let mut engine: Option<GhosttyEngine> = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = engine.as_mut().map(all_text).unwrap_or_default();
        if done(&text) {
            return text;
        }
        assert!(Instant::now() < deadline, "timed out: {text}");
        let Ok(Envelope::Frames { bytes, .. }) = c.recv() else {
            continue;
        };
        dec.push(&bytes);
        while let Some(f) = dec.next_frame().unwrap() {
            match (rx.accept(&f), &f.payload) {
                (Verdict::Reset, FramePayload::Snapshot { vt, .. }) => {
                    engine = Some(GhosttyEngine::restore(vt, 10_000).unwrap());
                }
                (Verdict::Apply, FramePayload::Output(b)) => {
                    let e = engine.as_mut().unwrap();
                    e.feed(b);
                    e.take_responses();
                }
                (Verdict::Apply, FramePayload::Resize(s)) => {
                    engine.as_mut().unwrap().resize(*s).unwrap()
                }
                _ => {}
            }
        }
    }
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 程式、畫面、代理的狀態都留著；之後照樣打得進字、收得到結束碼；已經結束的也還在。
#[test]
fn programs_keep_running_when_plumed_is_replaced() {
    let d = Plumed::start("keep");
    let mut c = d.connect();
    let pid = c.daemon_pid;
    let ended = sh(&mut c, "echo bye; exit 3");
    let id = sh(&mut c, "echo pid=$$; read x; echo got-$x-$KEEP; exit 7");
    let first = read_until(&d.path, id, None, |t| t.contains("pid="));
    c.call(Request::Report {
        session: Some(id),
        source: Source::Hook,
        report: Report {
            agent: Some("claude".into()),
            state: Some(AgentState::Working),
            detail: Some("改 auth.rs".into()),
            ..Default::default()
        },
    })
    .unwrap();
    wait("the first one ended", || {
        list(&mut c)
            .iter()
            .any(|s| s.id == ended && s.exit_code == Some(3))
    });
    let before = list(&mut c).into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(before.agent.state, AgentState::Working);

    d.upgrade();
    // 舊的連線斷了；連上去就是新的，同一個程序。
    assert!(c.call(Request::Ping).is_err(), "old connection is gone");
    let mut c = d.connect();
    assert_eq!(c.daemon_pid, pid, "exec keeps the process");
    assert!(d.log().contains("個終端裡的程式接著跑"), "{}", d.log());
    let after = list(&mut c);
    let live = after.iter().find(|s| s.id == id).unwrap();
    assert!(!live.pending && live.exit_code.is_none(), "{live:?}");
    assert_eq!(live.agent, before.agent, "agent status is carried over");
    assert_eq!(live.program, before.program);
    let gone = after.iter().find(|s| s.id == ended).unwrap();
    assert_eq!(gone.exit_code, Some(3));

    // 同一個程式：pid 那行還在，接著打字它就往下走。
    let text = read_until(&d.path, id, Some("hi\r"), |t| t.contains("got-hi-kept"));
    assert_eq!(text.lines().next(), first.lines().next(), "{text}");
    wait("exit code arrives", || {
        list(&mut c)
            .iter()
            .any(|s| s.id == id && s.exit_code == Some(7))
    });
    // 新開的終端編號接下去，不會撞到舊的。
    let next = sh(&mut c, "sleep 5");
    assert!(next > id);
}

/// 換的時候程式一直在輸出：一行都不少，也不重複，連換好幾次。
#[test]
fn output_written_during_the_switch_is_not_lost() {
    let d = Plumed::start("flow");
    let mut c = d.connect();
    let id = sh(
        &mut c,
        "i=0; while [ $i -lt 6000 ]; do i=$((i+1)); printf '\\033[3%dmrow-%d\\033[0m 終端\\n' $((i%8)) $i; \
         [ $((i%20)) = 0 ] && sleep 0.005; done; echo all-done; sleep 60",
    );
    for _ in 0..4 {
        d.upgrade();
        drop(d.connect());
        std::thread::sleep(Duration::from_millis(60));
    }
    assert!(
        !read_until(&d.path, id, None, |t| t.contains("row-")).contains("all-done"),
        "the switches happened while it was still printing"
    );
    let text = read_until(&d.path, id, None, |t| t.contains("all-done"));
    let rows: Vec<&str> = text.lines().map(str::trim_end).take(6000).collect();
    assert_eq!(rows.len(), 6000);
    assert_eq!(d.log().matches("個終端裡的程式接著跑").count(), 4);
    for (i, r) in rows.iter().enumerate() {
        assert_eq!(*r, format!("row-{} 終端", i + 1));
    }
}

/// 接不住的程式：說清楚，什麼都不動。
#[test]
fn a_program_that_cannot_take_over_is_refused() {
    let d = Plumed::start("refuse");
    let mut c = d.connect();
    let id = sh(&mut c, "echo here; read x; echo got-$x");
    for bad in ["/bin/echo", "/nowhere/plumed"] {
        let e = plume_ipc::upgrade(&d.path, Path::new(bad)).unwrap_err();
        assert!(format!("{e:#}").contains(bad), "{e:#}");
    }
    assert_eq!(c.call(Request::Ping).unwrap(), Response::Pong);
    read_until(&d.path, id, Some("still\r"), |t| t.contains("got-still"));
}

/// 排隊中的交接不算失敗：換過去之後還在等。
#[test]
fn queued_handoffs_stay_queued() {
    let d = Plumed::start("queue");
    let mut c = d.connect();
    let from = sh(&mut c, "sleep 60");
    let to = sh(&mut c, "sleep 60");
    c.call(Request::Report {
        session: Some(to),
        source: Source::Hook,
        report: Report {
            agent: Some("claude".into()),
            state: Some(AgentState::Working),
            ..Default::default()
        },
    })
    .unwrap();
    let Response::Handoff { handoff, .. } = c
        .call(Request::Handoff(Spec {
            from,
            to: Target::Terminal { session: to },
            task: "看一下".into(),
            acceptance: String::new(),
            summary: false,
            output: None,
            notes: None,
            diff: DiffMode::None,
            permission: Default::default(),
            draft: false,
        }))
        .unwrap()
    else {
        panic!("expected a handoff")
    };
    assert_eq!(handoff.state, Step::Queued);
    d.upgrade();
    let mut c = d.connect();
    let Response::Handoffs { handoffs } = c.call(Request::Handoffs).unwrap() else {
        panic!("expected handoffs")
    };
    assert_eq!(handoffs.len(), 1);
    assert_eq!(handoffs[0].state, Step::Queued, "{:?}", handoffs[0]);
}

/// 連上去之後第一句就說要換（協議版本不同的新版只會說這一句）；事件訂閱者看到連線斷掉。
#[test]
fn watchers_see_the_connection_end() {
    let d = Plumed::start("watch");
    let mut c = d.connect();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    d.upgrade();
    loop {
        match c.recv() {
            Ok(Envelope::Control(b)) => {
                let _: ServerMessage = serde_json::from_slice(&b).unwrap();
            }
            Ok(_) => {}
            Err(e) => {
                assert!(!format!("{e:#}").contains("timed out"), "{e:#}");
                break;
            }
        }
    }
    assert_eq!(d.connect().call(Request::Ping).unwrap(), Response::Pong);
}

//! M4-07：廣播經 plumed——收件者、不送的（沒有代理、在等你回答）、只限某個代理、貼上並按 Enter、審計日誌。
//! 終端裡跑 `cat`，把收到的輸入寫進檔案。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use plume_agents::{AgentState, BlockReason, Report, Source};
use plume_daemon::Daemon;
use plume_ipc::{BroadcastSpec, Delivery, Request, Response, SpawnRequest};

fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pbc{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn start(daemon: Daemon) -> JoinHandle<anyhow::Result<()>> {
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    })
}

/// 一個把收到的輸入寫進 `in<N>.txt` 的終端。
fn terminal(c: &mut plume_ipc::Client, dir: &Path, n: u32) -> u64 {
    let Response::Spawned { session } = c
        .call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec![
                "-c".into(),
                format!("cat > '{}'", dir.join(format!("in{n}.txt")).display()),
            ],
            cwd: Some(dir.to_path_buf()),
            cols: 80,
            rows: 24,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!()
    };
    session
}

fn hook(c: &mut plume_ipc::Client, session: u64, agent: &str, state: AgentState) {
    c.call(Request::Report {
        session: Some(session),
        source: Source::Hook,
        report: Report {
            agent: Some(agent.into()),
            state: Some(state),
            reason: (state == AgentState::Blocked).then_some(BlockReason::Permission),
            ..Report::default()
        },
    })
    .unwrap();
}

fn send(c: &mut plume_ipc::Client, spec: BroadcastSpec) -> anyhow::Result<Vec<Delivery>> {
    match c.call(Request::Broadcast(spec))? {
        Response::Broadcast { deliveries } => Ok(deliveries),
        other => panic!("{other:?}"),
    }
}

fn plan(ds: &[Delivery]) -> Vec<(u64, bool, Option<&str>)> {
    ds.iter()
        .map(|d| (d.session, d.send, d.reason.as_deref()))
        .collect()
}

fn wait_text(path: &Path, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.contains(needle) {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "{} never had {needle:?}: {text:?}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_broadcast_reaches_agents_that_can_take_it() {
    let dir = temp_dir();
    let sock = dir.join("s.sock");
    let server = start(Daemon::bind(&sock).unwrap().store(None));
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    let from = terminal(&mut c, &dir, 1);
    let working = terminal(&mut c, &dir, 2);
    let asking = terminal(&mut c, &dir, 3);
    let shell = terminal(&mut c, &dir, 4);
    let idle = terminal(&mut c, &dir, 5);
    hook(&mut c, from, "claude", AgentState::Working);
    hook(&mut c, working, "claude", AgentState::Working);
    hook(&mut c, asking, "codex", AgentState::Blocked);
    hook(&mut c, idle, "codex", AgentState::Idle);

    let spec = |to: Vec<u64>, agent: Option<&str>, dry_run| BroadcastSpec {
        from: Some(from),
        to,
        everywhere: false,
        agent: agent.map(str::to_owned),
        text: "  等 main rebase 完再繼續\n不要 push  ".into(),
        dry_run,
    };
    // 所有有代理的終端，不含自己；在等你回答的不送。
    let all = send(&mut c, spec(vec![], None, true)).unwrap();
    assert_eq!(
        plan(&all),
        [
            (working, true, None),
            (asking, false, Some("在等你回答（貼上會回答對話框）")),
            (idle, true, None),
        ]
    );
    assert_eq!(all[0].agent.as_deref(), Some("claude"));
    // 指名的終端：沒有代理的寫出原因；不存在的是錯誤。
    let named = send(&mut c, spec(vec![shell, idle], None, true)).unwrap();
    assert_eq!(
        plan(&named),
        [
            (
                shell,
                false,
                Some("沒有代理（貼進 shell 會被當成命令執行）")
            ),
            (idle, true, None),
        ]
    );
    assert!(send(&mut c, spec(vec![shell, 99], None, true)).is_err());
    // 只給 codex。
    let codex = send(&mut c, spec(vec![], Some("codex"), true)).unwrap();
    assert_eq!(
        plan(&codex).iter().map(|(s, _, _)| *s).collect::<Vec<_>>(),
        [asking, idle]
    );
    // 另一個專案的代理：明說「所有專案」才送。
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let away = terminal(&mut c, &other, 6);
    hook(&mut c, away, "claude", AgentState::Idle);
    let here = send(&mut c, spec(vec![], None, true)).unwrap();
    assert_eq!(plan(&here), plan(&all));
    let mut wide = spec(vec![], None, true);
    wide.everywhere = true;
    assert!(
        send(&mut c, wide.clone())
            .unwrap()
            .iter()
            .any(|d| d.session == away && d.send)
    );
    // 不在 Plume 的終端裡發：沒有「這個專案」，列出全部。
    (wide.everywhere, wide.from) = (false, None);
    assert_eq!(send(&mut c, wide).unwrap().len(), 5);
    c.call(Request::Kill { session: away }).unwrap();
    // 還沒寫內容：可以先看收件者，但不能送。
    let mut empty = spec(vec![], None, true);
    empty.text = "   ".into();
    assert_eq!(plan(&send(&mut c, empty.clone()).unwrap()), plan(&all));
    empty.dry_run = false;
    assert!(send(&mut c, empty).is_err());
    // 預演什麼都沒送、沒記。
    std::thread::sleep(Duration::from_millis(300));
    assert!(!dir.join("audit.log").exists());

    // 真的送：貼上（換行是 CR，在 bracketed paste 裡）、按 Enter；審計日誌記下送了誰、沒送誰。
    send(&mut c, spec(vec![], None, false)).unwrap();
    let got = wait_text(&dir.join("in2.txt"), "\x1b[201~");
    assert_eq!(
        got,
        "\x1b[200~[Plume 廣播 · 終端 1 的 claude] 等 main rebase 完再繼續\n不要 push\x1b[201~\n"
    );
    wait_text(&dir.join("in5.txt"), "不要 push");
    std::thread::sleep(Duration::from_millis(300));
    for n in [1, 3, 4] {
        let text = std::fs::read_to_string(dir.join(format!("in{n}.txt"))).unwrap_or_default();
        assert!(text.is_empty(), "in{n}: {text:?}");
    }
    let audit = std::fs::read_to_string(dir.join("audit.log")).unwrap();
    let entry: serde_json::Value = serde_json::from_str(audit.trim()).unwrap();
    assert_eq!(entry["action"], "broadcast");
    assert_eq!(entry["from"], from);
    assert_eq!(entry["sent"], serde_json::json!([working, idle]));
    assert_eq!(entry["skipped"][0]["session"], asking);

    // 你正在那裡打字：不送，不然會和打到一半的字黏在一起。
    let input = |c: &mut plume_ipc::Client, bytes: &[u8]| {
        c.send(&plume_ipc::Envelope::Input {
            session: plume_proto::SessionId(idle),
            bytes: bytes.to_vec(),
        })
        .unwrap();
    };
    input(&mut c, b"\x1b[200~half\x1b[201~");
    let held = send(&mut c, spec(vec![idle], None, true)).unwrap();
    assert_eq!(
        plan(&held),
        [(
            idle,
            false,
            Some("你正在那裡打字（貼上會和打到一半的字黏在一起）")
        )]
    );

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

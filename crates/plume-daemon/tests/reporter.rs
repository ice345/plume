//! 沒有指名終端的上報（hook、終端裡的 `plume report`）找得到自己的終端：
//! 終端裡的程序看祖先程序；不在任何終端裡的（Codex 在背景服務裡跑 hook）看代理的會話 ID、
//! 前景程序與工作目錄。環境裡的 `PLUME_TERMINAL` 不算數。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use plume_agents::{AgentState, Report, Source};
use plume_daemon::Daemon;
use plume_ipc::{Request, Response, SpawnRequest};

/// 在終端裡跑這支測試程式的這個「測試」，它用環境裡的 socket 上報（不指名終端）。
const HELPER: &str = "zz_report_from_inside_a_terminal";
const HELPER_ENV: &str = "PLUME_REPORTER_HELPER";

fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pr{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn start(path: &Path) -> JoinHandle<anyhow::Result<()>> {
    let daemon = Daemon::bind(path).unwrap().store(None);
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    })
}

fn spawn(
    c: &mut plume_ipc::Client,
    program: &Path,
    args: &[&str],
    cwd: &Path,
    env: &[(&str, &str)],
) -> u64 {
    let Response::Spawned { session } = c
        .call(Request::Spawn(SpawnRequest {
            program: Some(program.to_string_lossy().into_owned()),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: Some(cwd.to_path_buf()),
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            cols: 60,
            rows: 10,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected spawned")
    };
    session
}

fn hook(agent_session: &str, cwd: Option<&Path>, prompt: Option<&str>) -> Report {
    Report {
        state: Some(AgentState::Working),
        agent: Some("codex".into()),
        agent_session: Some(agent_session.into()),
        cwd: cwd.map(|d| d.to_string_lossy().into_owned()),
        prompt: prompt.map(str::to_owned),
        ..Report::default()
    }
}

fn unaddressed(c: &mut plume_ipc::Client, r: Report) -> anyhow::Result<Response> {
    c.call(Request::Report {
        session: None,
        source: Source::Hook,
        report: r,
    })
}

/// 一直送到某個終端對上這個會話為止（plumed 要先看過畫面，才知道前景程序、畫面動過）。
fn routes_to(c: &mut plume_ipc::Client, r: &Report, session: u64) {
    let want = r.agent_session.clone();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        unaddressed(c, r.clone()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        if agent_of(c, session).agent_session == want {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{want:?} never reached {session}"
        );
    }
}

/// 沒有任何終端對上這個會話。
fn nobody_has(c: &mut plume_ipc::Client, agent_session: &str) {
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    for s in sessions {
        assert_ne!(
            s.agent.agent_session.as_deref(),
            Some(agent_session),
            "terminal {}",
            s.id
        );
    }
}

fn agent_of(c: &mut plume_ipc::Client, session: u64) -> plume_agents::AgentStatus {
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    sessions
        .into_iter()
        .find(|s| s.id == session)
        .unwrap()
        .agent
}

/// 一個叫 codex 的程式：這支測試程式的拷貝（前景程序名就是 codex；系統程式的拷貝 macOS 不讓跑）。
/// 用 [`BUSY`] 的參數與 [`BUSY_ENV`] 跑 [`zz_busy_codex`]。
fn fake_codex(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let codex = bin.join("codex");
    std::fs::copy(std::env::current_exe().unwrap(), &codex).unwrap();
    codex
}

const BUSY: &[&str] = &[
    "--exact",
    "zz_busy_codex",
    "--nocapture",
    "--test-threads=1",
];
const BUSY_ENV: (&str, &str) = ("PLUME_REPORTER_BUSY", "1");
/// 假 codex 印在畫面上的「指示」。
const SAY: &str = "PLUME_REPORTER_SAY";

#[test]
fn hooks_from_outside_find_their_terminal() {
    let root = temp_dir();
    let path = root.join("plumed.sock");
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let codex = fake_codex(&root);
    let repo = root.join("repo");
    let other = root.join("other");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&other).unwrap();

    // 終端 a 在 repo 跑 codex；b 在別的目錄跑 codex，畫面上是同一段指示。
    let task = "審閱 calc.py 的變更";
    let a = spawn(&mut c, &codex, BUSY, &repo, &[BUSY_ENV, (SAY, task)]);
    let b = spawn(&mut c, &codex, BUSY, &other, &[BUSY_ENV, (SAY, task)]);

    // 測試程式不在任何終端裡（像 Codex 的背景服務）。還沒對上的會話只有開始（沒有指示）：不收。
    let start = Report {
        prompt: None,
        ..hook("t-1", Some(&repo), None)
    };
    assert!(unaddressed(&mut c, start).is_err());
    // 送出指示：工作目錄相同、畫面上看得到這段指示的是 a。
    let prompt = format!("[Plume 交接 h-1] 終端 1 的 claude 把一段工作交給你。\n{task}");
    routes_to(&mut c, &hook("t-1", Some(&repo), Some(&prompt)), a);
    assert_eq!(agent_of(&mut c, a).state, AgentState::Working);
    assert_eq!(agent_of(&mut c, b).state, AgentState::Unknown);
    // 之後同一個會話不帶工作目錄、指示也找得到（馬上回覆）。
    let done = Report {
        state: Some(AgentState::Done),
        ..hook("t-1", None, None)
    };
    unaddressed(&mut c, done).unwrap();
    assert_eq!(agent_of(&mut c, a).state, AgentState::Done);

    // 對不上的：不收（不記到別的終端上）。
    let elsewhere = root.join("nowhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    unaddressed(&mut c, hook("t-x", Some(&elsewhere), Some(task))).unwrap();
    unaddressed(
        &mut c,
        hook("t-y", Some(&repo), Some("畫面上沒有的另一段指示")),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    nobody_has(&mut c, "t-x");
    nobody_has(&mut c, "t-y");

    // 同一個目錄又開了一個 codex（例如 Plume 以外的終端裡也有一個時，畫面不同）：
    // 看指示認出是 d，不會搶走已經對上 a 的會話。
    let d = spawn(
        &mut c,
        &codex,
        BUSY,
        &repo,
        &[BUSY_ENV, (SAY, "另一個任務：加上測試")],
    );
    routes_to(
        &mut c,
        &hook("t-2", Some(&repo), Some("另一個任務：加上測試")),
        d,
    );
    assert_eq!(agent_of(&mut c, a).agent_session.as_deref(), Some("t-1"));

    // 終端裡的程序不指名終端上報：看祖先程序，環境裡錯的 PLUME_TERMINAL 不算數。
    let exe = std::env::current_exe().unwrap();
    let script = format!(
        "'{}' --exact {HELPER} --nocapture --test-threads=1 >/dev/null 2>&1; sleep 30",
        exe.display()
    );
    let e = spawn(
        &mut c,
        Path::new("/bin/sh"),
        &["-c", &script],
        &root,
        &[(HELPER_ENV, "1"), ("PLUME_TERMINAL", &a.to_string())],
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while agent_of(&mut c, e).state != AgentState::Working {
        assert!(Instant::now() < deadline, "the helper never reported");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(agent_of(&mut c, e).agent.as_deref(), Some("helper"));
    assert_eq!(
        agent_of(&mut c, a).state,
        AgentState::Done,
        "a is untouched"
    );

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// 假 codex：畫面一直在動（像代理在回應），之後等著。只在上面的測試把它開在終端裡時做事。
#[test]
fn zz_busy_codex() {
    if std::env::var_os(BUSY_ENV.0).is_none() {
        return;
    }
    println!("› {}", std::env::var(SAY).unwrap_or_default());
    for i in 0..16 {
        println!("{i}");
        std::thread::sleep(Duration::from_millis(500));
    }
    std::thread::sleep(Duration::from_secs(60));
}

/// 只在上面的測試把它開在終端裡時做事：不指名終端上報一次。
#[test]
fn zz_report_from_inside_a_terminal() {
    if std::env::var_os(HELPER_ENV).is_none() {
        return;
    }
    let socket = std::env::var_os("PLUME_SOCKET").expect("PLUME_SOCKET");
    let mut c = plume_ipc::connect(Path::new(&socket), "helper").unwrap();
    c.call(Request::Report {
        session: None,
        source: Source::Protocol,
        report: Report {
            state: Some(AgentState::Working),
            agent: Some("helper".into()),
            ..Report::default()
        },
    })
    .unwrap();
}

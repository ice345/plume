//! M4-06：並行執行經 plumed——每個代理一個 worktree、一張交接；做完後量變更、記下測試與用時；
//! 採用一個（套不上時什麼都不改）、清掉 worktree 與分支；daemon 重啟後還在。
//! 假的代理是 `/bin/sh` 腳本：記下收到的全文與工作目錄、改檔案，然後停著。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use plume_agents::{AgentState, Progress, Report, Source};
use plume_daemon::Daemon;
use plume_handoff::{Run, RunSpec, State};
use plume_ipc::{Envelope, Event, Request, Response, RunAction, ServerMessage, SpawnRequest};

const CLEAN: RunAction = RunAction::Clean {
    discard: false,
    open_terminals: false,
};
const CLEAN_ALL: RunAction = RunAction::Clean {
    discard: true,
    open_terminals: true,
};

fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ppa{}-{}",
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

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stderr(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// 假的代理：記下全文（第一個參數）與工作目錄，改檔案，然後停著。
fn fake(dir: &Path, name: &str, edits: &str) -> PathBuf {
    let path = dir.join(format!("fake-{name}"));
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nprintf '%s' \"$1\" > '{d}/{name}-prompt.txt'\n{edits}\npwd > '{d}/{name}-pwd.txt'\nsleep 60\n",
            d = dir.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    path
}

fn wait_file(path: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && !text.is_empty()
        {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_run(c: &mut plume_ipc::Client, what: &str, pred: impl Fn(&Run) -> bool) -> Run {
    c.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut last = None;
    while Instant::now() < deadline {
        if let Ok(Envelope::Control(b)) = c.recv()
            && let Ok(ServerMessage::Event {
                event: Event::Run { run },
            }) = serde_json::from_slice(&b)
        {
            if pred(&run) {
                c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                return *run;
            }
            last = Some(run);
        }
    }
    panic!("never {what}; last {last:?}");
}

fn report(c: &mut plume_ipc::Client, session: u64, agent: &str, report: Report) {
    c.call(Request::Report {
        session: Some(session),
        source: Source::Hook,
        report: Report {
            agent: Some(agent.into()),
            ..report
        },
    })
    .unwrap();
}

fn act(c: &mut plume_ipc::Client, run: u64, action: RunAction) -> anyhow::Result<Run> {
    match c.call(Request::RunAct { run, action })? {
        Response::Run { run } => Ok(*run),
        other => panic!("{other:?}"),
    }
}

/// 代理從「你現在看到的樣子」開始：沒提交的變更也在 worktree 裡，採用時只套代理改的。
#[test]
fn a_run_starts_from_the_working_tree_as_it_is() {
    let dir = temp_dir();
    let repo = dir.join("app");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("a.rs"), "fn a() {}\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let head = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    std::fs::write(repo.join("a.rs"), "fn a() { mine() }\n").unwrap();
    std::fs::write(repo.join("draft.rs"), "fn draft() {}\n").unwrap();
    // 代理看得到兩個檔案，改了一個、加了一個。
    let claude = fake(
        &dir,
        "claude",
        "grep -q mine a.rs && printf 'fn a() { mine(); more() }\\n' > a.rs\ncp draft.rs page.rs",
    );
    let sock = dir.join("s.sock");
    let server = start(
        Daemon::bind(&sock)
            .unwrap()
            .agent_command("claude", claude.to_str().unwrap()),
    );
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    let Response::Spawned { session: from } = c
        .call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), "sleep 60".into()],
            cwd: Some(repo.clone()),
            cols: 80,
            rows: 24,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!()
    };
    let Response::Run { run } = c
        .call(Request::Parallel(RunSpec {
            from,
            agents: vec!["claude".into()],
            task: "接著做".into(),
            acceptance: String::new(),
            committed_only: false,
        }))
        .unwrap()
    else {
        panic!()
    };
    assert_ne!(run.base, head);
    assert!(run.note.as_deref().unwrap().contains("加上沒提交的變更"));
    // 你的分支與暫存區沒有動。
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]).trim(), head);
    assert_eq!(
        git(&repo, &["status", "--porcelain"]),
        " M a.rs\n?? draft.rs\n"
    );
    wait_file(&dir.join("claude-pwd.txt"));
    let wt = repo.join(".plume/worktrees/p-1-claude");
    wait_file(&wt.join("page.rs"));

    let run = wait_run(&mut c, "sent", |r| r.lanes[0].state != State::Queued);
    let Response::Handoffs { handoffs } = c.call(Request::Handoffs).unwrap() else {
        panic!()
    };
    let s = handoffs[0].to_session.unwrap();
    report(&mut c, s, "claude", Report::state(AgentState::Working));
    report(&mut c, s, "claude", Report::state(AgentState::Done));
    let run = wait_run(&mut c, "measured", |r| {
        r.id == run.id && r.lanes[0].measured
    });
    assert_eq!(run.lanes[0].stat.map(|s| s.files), Some(2), "only its own");
    act(&mut c, run.id, RunAction::Adopt { lane: "1".into() }).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.join("a.rs")).unwrap(),
        "fn a() { mine(); more() }\n"
    );
    act(&mut c, run.id, RunAction::Undo).unwrap();
    assert_eq!(
        std::fs::read_to_string(repo.join("a.rs")).unwrap(),
        "fn a() { mine() }\n"
    );
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lanes_run_in_their_own_worktrees_and_one_is_adopted() {
    let dir = temp_dir();
    let repo = dir.join("app");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/auth.rs"), "fn login() {}\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let base = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    // 原本的工作目錄有沒提交的修改：lane 裡沒有，採用時會和 claude 的修改撞在一起。
    std::fs::write(repo.join("src/auth.rs"), "fn login() { mine() }\n").unwrap();

    let claude = fake(
        &dir,
        "claude",
        "printf 'fn login() { claude() }\\n' > auth.rs\nprintf 'pub fn page() {}\\n' > page.rs",
    );
    let codex = fake(
        &dir,
        "codex",
        "printf 'fn login() { codex() }\\n' > auth.rs",
    );
    let sock = dir.join("s.sock");
    let db = dir.join("plume.db");
    let server = start(
        Daemon::bind(&sock)
            .unwrap()
            .store(Some(db.clone()))
            .agent_command("claude", claude.to_str().unwrap())
            .agent_command("codex", codex.to_str().unwrap()),
    );
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    // 來源終端在倉庫的 src 裡。
    let Response::Spawned { session: from } = c
        .call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), "sleep 60".into()],
            cwd: Some(repo.join("src")),
            cols: 80,
            rows: 24,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!()
    };

    let spec = |agents: &[&str]| RunSpec {
        from,
        agents: agents.iter().map(|a| a.to_string()).collect(),
        task: "加上分頁".into(),
        acceptance: "cargo test 通過".into(),
        committed_only: true,
    };
    assert!(c.call(Request::Parallel(spec(&[]))).is_err());
    assert!(c.call(Request::Parallel(spec(&["vim"]))).is_err());
    let Response::Run { run } = c
        .call(Request::Parallel(spec(&["claude", "codex"])))
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(run.label(), "p-1");
    assert_eq!(run.base, base);
    assert!(
        run.note.as_deref().unwrap().contains("沒提交的變更"),
        "{run:?}"
    );
    let names: Vec<&str> = run.lanes.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["claude", "codex"]);
    let wt = |name: &str| repo.join(format!(".plume/worktrees/p-1-{name}"));
    assert_eq!(run.lanes[0].worktree, wt("claude"));
    assert_eq!(run.lanes[1].branch, "plume/p-1-codex");
    assert!(wt("codex").join("src/auth.rs").is_file());

    // 每個代理在自己的 worktree 的 src 裡開始，全文說明這是並行執行、可以修改檔案。
    let prompt = wait_file(&dir.join("claude-prompt.txt"));
    assert!(
        prompt.starts_with("[Plume 並行執行 p-1 · h-1] 終端 1 把同一個任務也交給了 codex"),
        "{prompt}"
    );
    assert!(prompt.contains("分支 plume/p-1-claude，從提交"), "{prompt}");
    assert!(prompt.contains("可以修改這個工作目錄裡的檔案"), "{prompt}");
    let pwd = wait_file(&dir.join("claude-pwd.txt"));
    assert_eq!(pwd.trim(), wt("claude").join("src").to_str().unwrap());
    wait_file(&dir.join("codex-pwd.txt"));
    // worktree 不出現在原本的變更裡（本機的 info/exclude）。
    let status = git(&repo, &["status", "--porcelain"]);
    assert_eq!(status.trim(), "M src/auth.rs", "{status}");

    // 兩個代理都做完：claude 測試全過，codex 少兩個。
    let Response::Handoffs { handoffs } = c.call(Request::Handoffs).unwrap() else {
        panic!()
    };
    // 為了這次並行執行開的終端說得出是哪一次、誰交出的（視窗把它們放在自己的分頁）。
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    let lanes: Vec<_> = sessions.iter().filter(|s| s.run == Some(run.id)).collect();
    assert_eq!(lanes.len(), 2);
    assert!(lanes.iter().all(|s| s.beside == Some(run.from.session)));
    let session = |h: u64| {
        handoffs
            .iter()
            .find(|x| x.id == h)
            .unwrap()
            .to_session
            .unwrap()
    };
    for (lane, passed, msg) in [
        (&run.lanes[0], 18, "加好了"),
        (&run.lanes[1], 16, "差兩個測試"),
    ] {
        let s = session(lane.handoff);
        let working = Report {
            state: Some(AgentState::Working),
            ..Report::default()
        };
        report(&mut c, s, &lane.agent, working);
        let done = Report {
            state: Some(AgentState::Done),
            tests: Some(Progress {
                done: passed,
                total: 18,
            }),
            message: Some(msg.into()),
            ..Report::default()
        };
        report(&mut c, s, &lane.agent, done);
    }
    let run = wait_run(&mut c, "measured", |r| {
        r.finished() && r.lanes.iter().all(|l| l.measured)
    });
    let (a, b) = (&run.lanes[0], &run.lanes[1]);
    assert_eq!((a.state, b.state), (State::Done, State::Done));
    assert_eq!(
        a.stat.map(|s| (s.files, s.insertions, s.deletions)),
        Some((2, 2, 1))
    );
    assert_eq!(b.stat.map(|s| s.files), Some(1));
    assert_eq!(a.tests.map(|t| (t.passed, t.total)), Some((18, 18)));
    assert_eq!(b.tests.map(|t| t.passed), Some(16));
    assert_eq!(b.result.as_deref(), Some("差兩個測試"));
    assert!(a.took.is_some());
    let table = run.compare();
    assert!(table.contains("18/18  2 個檔案 · +2 −1"), "{table}");

    // 採用 claude：原本的 auth.rs 也改了，套不上，什麼都不改。
    let err = act(
        &mut c,
        run.id,
        RunAction::Adopt {
            lane: "claude".into(),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("套不上去"), "{err}");
    assert!(err.contains("plume/p-1-claude"), "{err}");
    assert_eq!(
        std::fs::read_to_string(repo.join("src/auth.rs")).unwrap(),
        "fn login() { mine() }\n"
    );
    assert!(!repo.join("src/page.rs").exists());
    // 還沒採用：不加 force 不清。
    let err = act(&mut c, run.id, CLEAN).unwrap_err().to_string();
    assert!(err.contains("--force"), "{err}");

    // 放掉自己的修改再採用：claude 的修改與新檔案套到原本的工作目錄（沒提交、沒加進 index）。
    git(&repo, &["checkout", "--", "src/auth.rs"]);
    assert!(act(&mut c, run.id, RunAction::Adopt { lane: "3".into() }).is_err());
    let adopted = act(&mut c, run.id, RunAction::Adopt { lane: "1".into() }).unwrap();
    assert_eq!(adopted.adopted, Some(0));
    assert_eq!(
        std::fs::read_to_string(repo.join("src/auth.rs")).unwrap(),
        "fn login() { claude() }\n"
    );
    assert!(repo.join("src/page.rs").is_file());
    let status = git(&repo, &["status", "--porcelain"]);
    assert_eq!(status, " M src/auth.rs\n?? src/page.rs\n");
    // 復原：拿掉的剛好是套上去的；之後又改過同一行就不動，說拿不掉。
    std::fs::write(repo.join("src/auth.rs"), "fn login() { later() }\n").unwrap();
    let err = act(&mut c, run.id, RunAction::Undo)
        .unwrap_err()
        .to_string();
    assert!(err.contains("拿不掉"), "{err}");
    assert!(repo.join("src/page.rs").is_file());
    std::fs::write(repo.join("src/auth.rs"), "fn login() { claude() }\n").unwrap();
    let undone = act(&mut c, run.id, RunAction::Undo).unwrap();
    assert_eq!(undone.adopted, None);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    assert!(act(&mut c, run.id, RunAction::Undo).is_err());
    act(&mut c, run.id, RunAction::Adopt { lane: "1".into() }).unwrap();
    let err = act(
        &mut c,
        run.id,
        RunAction::Adopt {
            lane: "codex".into(),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("已經採用了 claude"), "{err}");

    // 做完之後又叫它做別的（交接單還是「已完成」）：代理在做事，怎麼都不清。
    let busy = session(run.lanes[0].handoff);
    report(&mut c, busy, "claude", Report::state(AgentState::Working));
    let err = act(&mut c, run.id, CLEAN_ALL).unwrap_err().to_string();
    assert!(
        err.contains(&format!("終端 {busy}（claude）")) && err.contains("還在做事"),
        "{err}"
    );
    assert!(repo.join(".plume/worktrees/p-1-claude").is_dir());
    report(&mut c, busy, "claude", Report::state(AgentState::Done));

    // 代理做完後終端還開著（停在 worktree 裡的 shell）：不清，說是哪幾個終端。
    let lanes = [session(run.lanes[0].handoff), session(run.lanes[1].handoff)];
    let err = act(&mut c, run.id, CLEAN).unwrap_err().to_string();
    assert!(
        err.contains(&format!("終端 {}（claude）", lanes[0]))
            && err.contains(&format!("終端 {}（codex）", lanes[1]))
            && err.contains("--force"),
        "{err}"
    );
    assert!(repo.join(".plume/worktrees/p-1-claude").is_dir());
    // 關掉它們再清。
    for s in lanes {
        c.call(Request::Kill { session: s }).unwrap();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
            panic!()
        };
        if sessions
            .iter()
            .filter(|x| lanes.contains(&x.id))
            .all(|x| x.exit_code.is_some())
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "lanes never exited");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    // 清掉：worktree、分支、空的 .plume 都不在了。
    let cleaned = act(&mut c, run.id, CLEAN).unwrap();
    assert!(cleaned.cleaned);
    assert!(!repo.join(".plume").exists());
    assert_eq!(git(&repo, &["branch", "--list", "plume/*"]).trim(), "");
    assert!(act(&mut c, run.id, CLEAN_ALL).is_err());

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();

    // daemon 重啟：並行執行還在（採用、清掉都記得），下一次從 p-2 開始。
    let server = start(Daemon::bind(&sock).unwrap().store(Some(db)));
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    let Response::Runs { runs } = c.call(Request::Runs).unwrap() else {
        panic!()
    };
    assert_eq!(runs.len(), 1);
    assert_eq!((runs[0].adopted, runs[0].cleaned), (Some(0), true));
    assert_eq!(runs[0].lanes[1].result.as_deref(), Some("差兩個測試"));
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

//! M4-03：交接經 plumed——開單、去重、等接手者空下來、貼上全文、依接手者的狀態推進、寫回結果；
//! 交給新的代理、取消與重試、接手的終端結束、daemon 重啟。假的代理用 `/bin/sh` 與 hook 上報。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use plume_agents::{AgentState, Report, Source};
use plume_daemon::Daemon;
use plume_handoff::{DiffMode, Handoff, Hold, Permission, Spec, State, Target};
use plume_ipc::{Envelope, Event, HandoffAction, Request, Response, ServerMessage, SpawnRequest};

fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pho{}-{}",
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

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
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
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?}");
}

/// 一個有提交、改了一個檔案的倉庫。
fn repo(dir: &Path) -> PathBuf {
    let repo = dir.join("app");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/auth.rs"), "fn login() {}\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    std::fs::write(repo.join("src/auth.rs"), "fn login() { check() }\n").unwrap();
    repo
}

fn spawn(c: &mut plume_ipc::Client, script: &str, cwd: &Path) -> u64 {
    let Response::Spawned { session } = c
        .call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), script.into()],
            cwd: Some(cwd.to_path_buf()),
            cols: 80,
            rows: 24,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected spawned")
    };
    session
}

/// 代理經 hook 上報。
fn hook(
    c: &mut plume_ipc::Client,
    session: u64,
    agent: &str,
    state: AgentState,
    msg: Option<&str>,
) {
    c.call(Request::Report {
        session: Some(session),
        source: Source::Hook,
        report: Report {
            agent: Some(agent.into()),
            state: Some(state),
            message: msg.map(str::to_owned),
            ..Report::default()
        },
    })
    .unwrap();
}

fn spec(from: u64, to: Target) -> Spec {
    Spec {
        from,
        to,
        task: "審閱登入的修改".into(),
        acceptance: "指出會讓測試失敗的地方".into(),
        summary: true,
        output: None,
        notes: None,
        diff: DiffMode::Files,
        permission: Permission::ReadOnly,
        draft: false,
    }
}

fn create(c: &mut plume_ipc::Client, s: Spec) -> (Handoff, bool) {
    match c.call(Request::Handoff(s)).unwrap() {
        Response::Handoff { handoff, duplicate } => (*handoff, duplicate),
        other => panic!("{other:?}"),
    }
}

fn act(c: &mut plume_ipc::Client, id: u64, action: HandoffAction) -> anyhow::Result<Handoff> {
    match c.call(Request::HandoffAct {
        handoff: id,
        action,
    })? {
        Response::Handoff { handoff, .. } => Ok(*handoff),
        other => panic!("{other:?}"),
    }
}

/// 等到某張交接單符合條件（中間的事件略過）。
fn wait_handoff(
    c: &mut plume_ipc::Client,
    id: u64,
    what: &str,
    pred: impl Fn(&Handoff) -> bool,
) -> Handoff {
    c.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = None;
    while Instant::now() < deadline {
        if let Ok(Envelope::Control(b)) = c.recv()
            && let Ok(ServerMessage::Event {
                event: Event::Handoff { handoff },
            }) = serde_json::from_slice(&b)
            && handoff.id == id
        {
            if pred(&handoff) {
                c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                return *handoff;
            }
            last = Some(handoff);
        }
    }
    panic!("h-{id}: never {what}; last {last:?}");
}

fn wait_file(path: &Path, needle: &str) -> String {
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
fn a_review_is_pasted_into_an_open_agent_and_its_answer_comes_back() {
    let dir = temp_dir();
    let repo = repo(&dir);
    let sock = dir.join("s.sock");
    let server = start(Daemon::bind(&sock).unwrap().store(None));
    let mut c = plume_ipc::connect(&sock, "test").unwrap();

    // 交出者：在倉庫裡、這一輪做完了（最後的回覆是摘要）。
    let from = spawn(&mut c, "sleep 60", &repo);
    hook(&mut c, from, "claude", AgentState::Working, None);
    hook(
        &mut c,
        from,
        "claude",
        AgentState::Done,
        Some("改好了登入流程。"),
    );
    // 接手者：收到什麼都寫進檔案（終端把 CR 換成換行）。
    let got = dir.join("got.txt");
    let to = spawn(&mut c, &format!("cat > '{}'", got.display()), &dir);
    // 還沒有代理的終端不能接手。
    let err = c
        .call(Request::Handoff(spec(
            from,
            Target::Terminal { session: to },
        )))
        .unwrap_err()
        .to_string();
    assert!(err.contains("沒有代理"), "{err}");
    assert!(
        c.call(Request::Handoff(spec(
            from,
            Target::Terminal { session: from }
        )))
        .is_err(),
        "不能交給自己"
    );
    hook(&mut c, to, "codex", AgentState::Idle, None);

    // 預覽就是接手者會收到的全文。
    let Response::Preview { text } = c
        .call(Request::HandoffPreview(spec(
            from,
            Target::Terminal { session: to },
        )))
        .unwrap()
    else {
        panic!()
    };
    assert!(
        text.starts_with(&format!(
            "[Plume 交接 h-1] 終端 {from} 的 claude 把一段工作交給你。"
        )),
        "{text}"
    );
    assert!(text.contains("分支 main，基準提交 "), "{text}");
    assert!(text.contains("- 修改 src/auth.rs（+1 −1）"), "{text}");
    assert!(
        text.contains("## 交出者最後的回覆\n改好了登入流程。"),
        "{text}"
    );

    let (h, dup) = create(&mut c, spec(from, Target::Terminal { session: to }));
    assert!(!dup);
    assert_eq!((h.id, h.state), (1, State::Queued));
    assert_eq!(h.worktree.as_ref().unwrap().stat.files, 1);
    // 同一個交出者、同一個基準提交：不開第二張。
    let (again, dup) = create(&mut c, spec(from, Target::Terminal { session: to }));
    assert!(dup);
    assert_eq!(again.id, 1);

    let sent = wait_handoff(&mut c, 1, "sent", |h| h.state == State::Sent);
    assert_eq!(sent.to_session, Some(to));
    // 全文用 bracketed paste 貼上，再按 Enter。
    let pasted = wait_file(&got, "\x1b[201~\n");
    assert!(
        pasted.starts_with("\x1b[200~[Plume 交接 h-1]"),
        "{pasted:?}"
    );
    assert!(pasted.contains("## 任務\n審閱登入的修改\n"), "{pasted:?}");
    // 送出的交接記進審計日誌（socket 旁的 audit.log）。
    let audit = std::fs::read_to_string(dir.join("audit.log")).unwrap();
    let entry: serde_json::Value = serde_json::from_str(audit.trim()).unwrap();
    assert_eq!(entry["action"], "handoff");
    assert_eq!(entry["handoff"], "h-1");
    assert_eq!(
        (entry["from"].as_u64(), entry["to"].as_u64()),
        (Some(from), Some(to))
    );
    assert_eq!(entry["task"], "審閱登入的修改");
    assert_eq!(entry["permission"], "read_only");

    hook(&mut c, to, "codex", AgentState::Working, None);
    wait_handoff(&mut c, 1, "running", |h| h.state == State::Running);
    hook(
        &mut c,
        to,
        "codex",
        AgentState::Done,
        Some("看過了：check() 沒有處理錯誤。"),
    );
    let done = wait_handoff(&mut c, 1, "done", |h| h.state == State::Done);
    assert_eq!(
        done.result.as_deref(),
        Some("看過了：check() 沒有處理錯誤。")
    );

    let Response::Handoffs { handoffs } = c.call(Request::Handoffs).unwrap() else {
        panic!()
    };
    assert_eq!(handoffs.len(), 1);
    assert_eq!(handoffs[0].state, State::Done);
    // 結束了就可以再交一次。
    let (next, dup) = create(&mut c, spec(from, Target::Terminal { session: to }));
    assert!(!dup);
    assert_eq!(next.id, 2);

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn busy_agents_queue_new_agents_start_and_handoffs_can_be_cancelled_and_retried() {
    let dir = temp_dir();
    let repo = repo(&dir);
    // 假的 codex：把收到的參數一行一個寫進檔案，然後停著。
    let fake = dir.join("fake-codex");
    let args = dir.join("args.txt");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nsleep 60\n",
            args.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let sock = dir.join("s.sock");
    let server = start(
        Daemon::bind(&sock)
            .unwrap()
            .store(None)
            .agent_command("codex", fake.to_str().unwrap()),
    );
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    let from = spawn(&mut c, "sleep 60", &repo);
    let to = spawn(&mut c, "sleep 60", &dir);
    hook(&mut c, to, "claude", AgentState::Working, None);

    // 接手者在忙：排隊，空下來才送。
    let (h, _) = create(&mut c, spec(from, Target::Terminal { session: to }));
    std::thread::sleep(Duration::from_millis(1500));
    let Response::Handoffs { handoffs } = c.call(Request::Handoffs).unwrap() else {
        panic!()
    };
    assert_eq!(handoffs[0].state, State::Queued);
    // 排隊中可以取消；取消的可以重試。
    assert_eq!(
        act(&mut c, h.id, HandoffAction::Cancel).unwrap().state,
        State::Cancelled
    );
    assert!(act(&mut c, h.id, HandoffAction::Send).is_err(), "不是草稿");
    let retried = act(&mut c, h.id, HandoffAction::Retry).unwrap();
    assert_eq!((retried.state, retried.attempt), (State::Queued, 2));
    hook(&mut c, to, "claude", AgentState::Idle, None);
    wait_handoff(&mut c, h.id, "sent", |h| h.state == State::Sent);
    // 已送出、接手者還沒開始時，它的終端結束了：失敗。
    c.call(Request::Kill { session: to }).unwrap();
    let failed = wait_handoff(&mut c, h.id, "failed", |h| h.state == State::Failed);
    assert_eq!(failed.error.as_deref(), Some("接手的終端結束了"));

    // 草稿不送，送出後才排隊。交給新的 codex：在交出者的目錄開終端，全文是第一個參數，唯讀沙盒。
    let mut s = spec(
        from,
        Target::New {
            agent: "codex".into(),
        },
    );
    s.draft = true;
    let (draft, _) = create(&mut c, s);
    assert_eq!(draft.state, State::Draft);
    assert!(act(&mut c, draft.id, HandoffAction::Retry).is_err());
    act(&mut c, draft.id, HandoffAction::Send).unwrap();
    let sent = wait_handoff(&mut c, draft.id, "sent", |h| h.state == State::Sent);
    let started = wait_file(&args, "read-only");
    let lines: Vec<&str> = started.lines().collect();
    assert!(
        lines[0].starts_with(&format!("[Plume 交接 h-{}]", draft.id)),
        "{started}"
    );
    assert_eq!(&lines[lines.len() - 2..], ["--sandbox", "read-only"]);
    let new = sent.to_session.unwrap();
    assert!(new != from && new != to);
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    let info = sessions.iter().find(|s| s.id == new).unwrap();
    assert_eq!(info.program, "/bin/sh");
    // 接手者開始工作以後，新會話的 SessionStart（空閒、沒有原因）晚到：不算中斷。
    hook(&mut c, new, "codex", AgentState::Working, None);
    wait_handoff(&mut c, draft.id, "running", |h| h.state == State::Running);
    hook(&mut c, new, "codex", AgentState::Idle, None);
    // 被中斷（Interrupt hook 帶著原因）：失敗，原因寫在交接單上。
    c.call(Request::Report {
        session: Some(new),
        source: Source::Hook,
        report: Report {
            agent: Some("codex".into()),
            state: Some(AgentState::Idle),
            detail: Some("中斷了，等你的新指示".into()),
            ..Report::default()
        },
    })
    .unwrap();
    let failed = wait_handoff(&mut c, draft.id, "failed", |h| h.state == State::Failed);
    assert_eq!(failed.error.as_deref(), Some("中斷了，等你的新指示"));
    assert!(
        act(&mut c, draft.id, HandoffAction::Cancel).is_err(),
        "已經結束"
    );

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 你在接手的終端打到一半：先不送，說在等什麼；清掉之後才送。換一件事、換一個接手者不算重複。
/// 新的代理沒裝：說它沒有啟動，不會一直停在「已送出」。
#[test]
fn half_typed_text_holds_a_handoff_and_a_missing_agent_fails_it() {
    let dir = temp_dir();
    let sock = dir.join("s.sock");
    let server = start(
        Daemon::bind(&sock)
            .unwrap()
            .store(None)
            .handoff_stall(Duration::from_secs(1))
            .agent_command("codex", dir.join("not-here").to_str().unwrap()),
    );
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    let from = spawn(&mut c, "sleep 60", &dir);
    let got = dir.join("got.txt");
    let to = spawn(&mut c, &format!("cat > '{}'", got.display()), &dir);
    hook(&mut c, to, "claude", AgentState::Idle, None);
    let typed = |c: &mut plume_ipc::Client, bytes: &[u8]| {
        c.send(&Envelope::Input {
            session: plume_proto::SessionId(to),
            bytes: bytes.to_vec(),
        })
        .unwrap();
    };
    typed(&mut c, b"please delete the old");
    let (h, _) = create(&mut c, spec(from, Target::Terminal { session: to }));
    let held = wait_handoff(&mut c, h.id, "held", |h| h.hold.is_some());
    assert_eq!((held.state, held.hold), (State::Queued, Some(Hold::Typing)));

    // 同一個交出者，另一件事、另一個接手者：各自一張。一模一樣的才是重複。
    let mut other = spec(from, Target::Terminal { session: to });
    other.task = "寫變更記錄".into();
    let (second, dup) = create(&mut c, other.clone());
    assert!(!dup && second.id != h.id);
    assert!(create(&mut c, other).1);
    let new = Target::New {
        agent: "codex".into(),
    };
    let (third, dup) = create(&mut c, spec(from, new));
    assert!(!dup);
    let failed = wait_handoff(&mut c, third.id, "failed", |h| h.state == State::Failed);
    assert!(
        failed.error.as_deref().unwrap().contains("codex 沒有啟動"),
        "{failed:?}"
    );

    // 清掉草稿：排在前面的那張先送，另一張等它做完。
    std::thread::sleep(Duration::from_millis(1500));
    assert!(std::fs::read_to_string(&got).unwrap_or_default().is_empty());
    typed(&mut c, b"\x15");
    let sent = wait_handoff(&mut c, h.id, "sent", |h| h.state == State::Sent);
    assert_eq!(sent.hold, None);
    wait_file(&got, "\x1b[201~\n");
    wait_handoff(&mut c, second.id, "waiting for the first", |h| {
        h.hold == Some(Hold::Earlier)
    });

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn handoffs_survive_a_restart_as_failed_or_draft() {
    let dir = temp_dir();
    let repo = repo(&dir);
    let sock = dir.join("s.sock");
    let db = dir.join("plume.db");
    let ids = {
        let server = start(Daemon::bind(&sock).unwrap().store(Some(db.clone())));
        let mut c = plume_ipc::connect(&sock, "test").unwrap();
        // 先開一個再關掉：照順序重新編號的話，後面兩個都會變。
        let gone = spawn(&mut c, "sleep 60", &dir);
        let from = spawn(&mut c, "sleep 60", &repo);
        let to = spawn(&mut c, "sleep 60", &dir);
        c.call(Request::Kill { session: gone }).unwrap();
        hook(&mut c, to, "claude", AgentState::Working, None);
        create(&mut c, spec(from, Target::Terminal { session: to }));
        let mut s = spec(from, Target::Terminal { session: to });
        s.draft = true;
        create(&mut c, s);
        c.call(Request::Shutdown).unwrap();
        server.join().unwrap().unwrap();
        (from, to)
    };
    let server = start(Daemon::bind(&sock).unwrap().store(Some(db)));
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    let Response::Handoffs { handoffs } = c.call(Request::Handoffs).unwrap() else {
        panic!()
    };
    let got: Vec<_> = handoffs
        .iter()
        .map(|h| (h.id, h.state, h.error.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (1, State::Failed, Some("plumed 重新啟動，交接中斷了")),
            (2, State::Draft, None)
        ]
    );
    // 交接單記著的終端還是同一個；新開的不會用到它們的 ID。
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    let now: Vec<u64> = sessions.iter().map(|s| s.id).collect();
    assert_eq!(now, [ids.0, ids.1]);
    assert_eq!(handoffs[1].from.session, ids.0);
    assert_eq!(handoffs[1].to, Target::Terminal { session: ids.1 });
    // 新的交接從下一個 ID 開始。
    let from = spawn(&mut c, "sleep 60", &repo);
    assert!(from > ids.1, "{from} {ids:?}");
    let mut s = spec(
        from,
        Target::New {
            agent: "claude".into(),
        },
    );
    s.draft = true;
    assert_eq!(create(&mut c, s).0.id, 3);
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 接手者只看得到畫面（沒有 hook）：開始工作、印出錯誤、停在輸入框，交接過一陣子失敗，
/// 原因是畫面上的錯誤（像 Codex 遇到帳號不支援的模型）。
#[test]
fn a_receiver_without_hooks_that_stops_fails_with_its_screen_error() {
    let dir = temp_dir();
    let repo = repo(&dir);
    // 假的 codex：這支測試程式的拷貝（前景程序名就是 codex，plumed 才會看它的畫面；
    // 系統程式的拷貝 macOS 不讓跑），跑 zz_codex_screen。
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let codex = bin.join("codex");
    std::fs::copy(std::env::current_exe().unwrap(), &codex).unwrap();
    let fake = dir.join("fake-codex");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPLUME_FAKE_CODEX_SCREEN=1 exec '{}' --exact zz_codex_screen --nocapture\n",
            codex.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let sock = dir.join("s.sock");
    let server = start(
        Daemon::bind(&sock)
            .unwrap()
            .store(None)
            .agent_command("codex", fake.to_str().unwrap())
            .handoff_stall(Duration::from_millis(1500)),
    );
    let mut c = plume_ipc::connect(&sock, "test").unwrap();
    let from = spawn(&mut c, "sleep 60", &repo);
    let (h, _) = create(
        &mut c,
        spec(
            from,
            Target::New {
                agent: "codex".into(),
            },
        ),
    );
    wait_handoff(&mut c, h.id, "running", |h| h.state == State::Running);
    let failed = wait_handoff(&mut c, h.id, "failed", |h| h.state == State::Failed);
    assert_eq!(
        failed.error.as_deref(),
        Some(
            "接手的代理停下來了：The 'gpt-x' model is not supported when using Codex with a ChatGPT account."
        )
    );

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 假 codex 的畫面：工作中，然後錯誤、停在輸入框。只在上面的測試把它開在終端裡時做事。
#[test]
fn zz_codex_screen() {
    use std::io::Write;
    if std::env::var_os("PLUME_FAKE_CODEX_SCREEN").is_none() {
        return;
    }
    let mut out = std::io::stdout();
    // 工作中：像 Codex 一樣一直更新計時（plumed 在終端有輸出時才更新前景程序、看畫面）。
    for i in 0..20 {
        write!(out, "\r• Working ({}s • esc to interrupt)", i / 5).unwrap();
        out.flush().unwrap();
        std::thread::sleep(Duration::from_millis(200));
    }
    write!(
        out,
        "\x1b[2J\x1b[H■ The 'gpt-x' model is not supported when using Codex with a ChatGPT account.\r\n\
         › Ask Codex to do anything\r\n  ? for shortcuts\r\n"
    )
    .unwrap();
    out.flush().unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

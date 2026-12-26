//! M3：代理狀態經 plumed 仲裁——OSC 7501、hook 上報、看過、程式結束、代理離開前景。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use plume_agents::{AgentState, AgentStatus, BlockReason, Report, Source};
use plume_daemon::Daemon;
use plume_ipc::{Envelope, Event, Request, Response, ServerMessage, SpawnRequest};
use plume_proto::SessionId;

fn temp_socket() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pa{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("plumed.sock")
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

fn spawn(c: &mut plume_ipc::Client, program: &str, args: &[&str], env: &[(&str, &str)]) -> u64 {
    let Response::Spawned { session } = c
        .call(Request::Spawn(SpawnRequest {
            program: Some(program.into()),
            args: args.iter().map(|a| a.to_string()).collect(),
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

/// 等到某個會話的代理狀態符合條件（中間的事件略過）。
fn wait_agent(
    c: &mut plume_ipc::Client,
    session: u64,
    what: &str,
    pred: impl Fn(&AgentStatus) -> bool,
) -> AgentStatus {
    c.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = None;
    while Instant::now() < deadline {
        if let Ok(Envelope::Control(b)) = c.recv()
            && let Ok(ServerMessage::Event {
                event: Event::Agent { session: s, status },
            }) = serde_json::from_slice(&b)
            && s == session
        {
            if pred(&status) {
                return *status;
            }
            last = Some(status);
        }
    }
    panic!("session {session}: never {what}; last {last:?}");
}

fn report(
    c: &mut plume_ipc::Client,
    session: u64,
    source: Source,
    r: Report,
) -> anyhow::Result<Response> {
    c.call(Request::Report {
        session: Some(session),
        source,
        report: r,
    })
}

fn foreground(c: &mut plume_ipc::Client, session: u64) -> Option<String> {
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    sessions.into_iter().find(|s| s.id == session)?.foreground
}

#[test]
fn osc_hooks_seen_and_exit() {
    let path = temp_socket();
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();

    // 程式自己用 OSC 7501 上報；終端裡拿得到 PLUME_TERMINAL 與 PLUME_SOCKET。
    let env_file = path.with_file_name("env.txt");
    let script = format!(
        "printf '\\033]7501;state=working;agent=demo;activity=thinking%%20hard\\007'; \
         echo \"$PLUME_TERMINAL $PLUME_SOCKET\" > '{}'; sleep 30",
        env_file.display()
    );
    let a = spawn(&mut c, "/bin/sh", &["-c", &script], &[]);
    let st = wait_agent(&mut c, a, "working", |s| s.state == AgentState::Working);
    assert_eq!(st.agent.as_deref(), Some("demo"));
    assert_eq!(st.activity.as_deref(), Some("thinking hard"));
    assert_eq!(st.source, Some(Source::Protocol));
    // shell 的 `>` 先建檔再寫：等到一整行寫完（負載高時會先讀到空檔案）。
    let deadline = Instant::now() + Duration::from_secs(5);
    let read = || std::fs::read_to_string(&env_file).unwrap_or_default();
    while !read().ends_with('\n') && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(read().trim(), format!("{a} {}", path.display()));

    // 公開標準的寫法（`:` 隔開）：先問終端認得什麼，拿到回答；回到提示列時「等你」作廢。
    // 沒有代理在說話的終端，程式的通知（OSC 9）轉給客戶端。
    let answer = path.with_file_name("answer.txt");
    let script = format!(
        "stty raw -echo; printf '\\033]7501;?\\033\\\\'; head -c 40 > '{}'; \
         printf '\\033]9;build finished\\007'; \
         printf '\\033]7501;state=blocked:kind=auth:app=deploy:msg=bG9nIGlu\\033\\\\'; sleep 1; \
         printf '\\033]133;A\\007'; sleep 30",
        answer.display()
    );
    let p = spawn(&mut c, "/bin/sh", &["-c", &script], &[]);
    let st = wait_agent(&mut c, p, "blocked", |s| s.state == AgentState::Blocked);
    assert_eq!(st.request.as_deref(), Some("q-1"));
    assert_eq!(st.reason, Some(BlockReason::Login));
    assert_eq!(st.agent.as_deref(), Some("deploy"));
    assert_eq!(st.detail.as_deref(), Some("log in"));
    assert_eq!(
        std::fs::read_to_string(&answer).unwrap(),
        plume_agents::program::CAPABILITIES[..40]
    );
    wait_agent(&mut c, p, "gone at the prompt", |s| {
        s.state == AgentState::Unknown && s.agent.is_none()
    });

    // hook 上報：等你有編號；同一個請求再報一次編號不變；完成 → 看過 → 空閒。
    let b = spawn(&mut c, "/bin/sh", &["-c", "sleep 30"], &[]);
    let blocked = Report {
        state: Some(AgentState::Blocked),
        reason: Some(BlockReason::Permission),
        detail: Some("Bash · rm -rf build".into()),
        agent: Some("claude".into()),
        ..Report::default()
    };
    report(&mut c, b, Source::Hook, blocked.clone()).unwrap();
    let st = wait_agent(&mut c, b, "blocked", |s| s.state == AgentState::Blocked);
    assert_eq!(st.request.as_deref(), Some("q-2"));
    assert_eq!(st.detail.as_deref(), Some("Bash · rm -rf build"));
    report(&mut c, b, Source::Hook, Report::state(AgentState::Done)).unwrap();
    wait_agent(&mut c, b, "done", |s| {
        s.state == AgentState::Done && s.request.is_none()
    });
    c.call(Request::Seen { session: b }).unwrap();
    wait_agent(&mut c, b, "idle", |s| s.state == AgentState::Idle);
    // 畫面判定只由 plumed 做；沒有的會話是錯誤。
    assert!(report(&mut c, b, Source::Screen, Report::state(AgentState::Idle)).is_err());
    assert!(report(&mut c, 999, Source::Hook, Report::state(AgentState::Idle)).is_err());

    // 程式結束：代理狀態清掉。
    let d = spawn(
        &mut c,
        "/bin/sh",
        &["-c", "printf '\\033]7501;state=working\\007'; sleep 0.5"],
        &[],
    );
    wait_agent(&mut c, d, "working", |s| s.state == AgentState::Working);
    wait_agent(&mut c, d, "reset", |s| s.state == AgentState::Unknown);

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 代理當掉、沒有送出結束的 hook：終端的前景回到 shell，代理狀態就清掉。
#[test]
fn an_agent_leaving_the_foreground_is_forgotten() {
    let path = temp_socket();
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let s = spawn(&mut c, "/bin/sh", &["-i"], &[("PS1", "$ "), ("ENV", "")]);
    let input = |c: &mut plume_ipc::Client, bytes: &[u8]| {
        c.send(&Envelope::Input {
            session: SessionId(s),
            bytes: bytes.to_vec(),
        })
        .unwrap();
    };
    let wait_fg = |c: &mut plume_ipc::Client, want: &dyn Fn(Option<&str>) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let fg = foreground(c, s);
            if want(fg.as_deref()) {
                return fg;
            }
            assert!(Instant::now() < deadline, "foreground stayed {fg:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait_fg(&mut c, &|fg| fg.is_some_and(|n| n.contains("sh")));
    input(&mut c, b"sleep 30\n");
    wait_fg(&mut c, &|fg| fg == Some("sleep"));
    let working = Report {
        state: Some(AgentState::Working),
        agent: Some("claude".into()),
        ..Report::default()
    };
    report(&mut c, s, Source::Hook, working).unwrap();
    wait_agent(&mut c, s, "working", |st| {
        st.agent.as_deref() == Some("claude")
    });
    input(&mut c, b"\x03");
    let st = wait_agent(&mut c, s, "forgotten", |st| st.agent.is_none());
    assert_eq!(st.state, AgentState::Unknown);

    // 在 shell 裡（前景就是 shell）上報的不會被清掉：例如腳本直接用 plume report。
    report(
        &mut c,
        s,
        Source::Protocol,
        Report::state(AgentState::Working),
    )
    .unwrap();
    wait_agent(&mut c, s, "working again", |st| {
        st.state == AgentState::Working
    });
    std::thread::sleep(Duration::from_millis(2500));
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    let info = sessions.into_iter().find(|x| x.id == s).unwrap();
    assert_eq!(info.agent.state, AgentState::Working);

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 畫面檢測：程式只說了自己是 claude（沒有狀態），畫面出現權限對話框就判成等你；
/// 換成輸入框就是空閒。PLUME_RECORD 錄下 hook 標註的畫面。
#[test]
fn screen_detection_and_recording() {
    let path = temp_socket();
    let record = path.with_file_name("samples");
    let daemon = Daemon::bind(&path)
        .unwrap()
        .store(None)
        .record(Some(record.clone()));
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    });
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let dialog = "Bash command\\n\\n  rm -rf build\\n\\n Do you want to proceed?\\n ❯ 1. Yes\\n   2. Yes, and do not ask again\\n   3. No, and tell Claude what to do differently (esc)\\n";
    let script = format!(
        "printf '\\033]7501;agent=claude\\007'; sleep 0.3; printf '{dialog}'; sleep 3; \
         printf '\\033[2J\\033[H done.\\n>\\n  ? for shortcuts\\n'; sleep 30"
    );
    let s = spawn(&mut c, "/bin/sh", &["-c", &script], &[]);
    let st = wait_agent(&mut c, s, "blocked from the screen", |st| {
        st.state == AgentState::Blocked
    });
    assert_eq!(
        (st.source, st.reason, st.agent.as_deref()),
        (
            Some(Source::Screen),
            Some(BlockReason::Permission),
            Some("claude")
        )
    );
    assert!(st.request.is_some());
    let st = wait_agent(&mut c, s, "idle from the screen", |st| {
        st.state == AgentState::Idle
    });
    assert_eq!(st.source, Some(Source::Screen));

    // hook 改變狀態 → 0.6 秒後錄下畫面，以 hook 的狀態標註。
    let blocked = Report {
        state: Some(AgentState::Blocked),
        reason: Some(BlockReason::Permission),
        agent: Some("claude".into()),
        ..Report::default()
    };
    report(&mut c, s, Source::Hook, blocked).unwrap();
    let dir = record.join("claude");
    let deadline = Instant::now() + Duration::from_secs(5);
    let file = loop {
        if let Some(f) = std::fs::read_dir(&dir)
            .ok()
            .and_then(|mut d| d.next())
            .and_then(|e| e.ok())
        {
            break f.path();
        }
        assert!(Instant::now() < deadline, "no sample recorded");
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("#! state=blocked reason=permission origin=recorded\n"),
        "{text}"
    );
    assert!(text.contains("? for shortcuts"), "{text}");

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 批准：必須指名請求；畫面上是對話框才送按鍵；寫審計日誌。
#[test]
fn approve_checks_the_screen_before_sending_keys() {
    let path = temp_socket();
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    // 一個假的 claude：說了自己在等權限（hook），但畫面上還沒有對話框；收到 go 之後才畫出來，
    // 再讀一個位元組（不等 Enter），印出收到什麼。
    let dialog = "Bash command\\n\\n  rm -rf build\\n\\n Do you want to proceed?\\n ❯ 1. Yes\\n   2. Yes, and do not ask again\\n   3. No, and tell Claude what to do differently (esc)\\n";
    let got = path.with_file_name("got");
    let script = format!(
        "read -r go; printf '{dialog}'; stty -icanon -echo min 1; \
         k=$(dd bs=1 count=1 2>/dev/null); printf %s \"$k\" > '{}'; \
         printf '\\033[2J\\033[Hgot it\\n'; sleep 30",
        got.display()
    );
    let s = spawn(&mut c, "/bin/sh", &["-c", &script], &[]);
    let asks = |cmd: &str| Report {
        agent: Some("claude".into()),
        state: Some(AgentState::Blocked),
        reason: Some(BlockReason::Permission),
        detail: Some(format!("Bash · {cmd}")),
        ask: plume_agents::Ask::command(cmd),
        ..Report::default()
    };
    report(&mut c, s, Source::Hook, asks("rm -rf build")).unwrap();
    let st = wait_agent(&mut c, s, "blocked", |st| st.state == AgentState::Blocked);
    assert!(st.answerable());
    let q = st.request.clone().unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();

    let answer = |c: &mut plume_ipc::Client, request: &str| {
        c.call(Request::Answer {
            request: request.into(),
            allow: true,
        })
    };
    // 畫面上沒有對話框：不送按鍵。
    let err = answer(&mut c, &q).unwrap_err().to_string();
    assert!(err.contains("沒有看到"), "{err}");
    assert!(answer(&mut c, "q-999").is_err());

    c.send(&Envelope::Input {
        session: SessionId(s),
        bytes: b"go\n".to_vec(),
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    // 另一個子代理的請求蓋過來了：記著的是 cargo test，畫面上問的還是 rm -rf build。不送。
    report(&mut c, s, Source::Hook, asks("cargo test")).unwrap();
    let other = wait_agent(&mut c, s, "the other request", |st| {
        st.request.as_deref().is_some_and(|r| r != q)
    });
    let err = answer(&mut c, other.request.as_deref().unwrap())
        .unwrap_err()
        .to_string();
    assert!(err.contains("不是這個請求"), "{err}");
    // 不知道全文的（計劃、只看得到畫面的）：也不送。
    let mut vague = asks("rm -rf build");
    vague.ask = None;
    vague.detail = Some("計劃".into());
    report(&mut c, s, Source::Hook, vague).unwrap();
    let st = wait_agent(&mut c, s, "a request without its text", |st| {
        st.detail.as_deref() == Some("計劃")
    });
    assert!(!st.answerable());
    assert!(answer(&mut c, st.request.as_deref().unwrap()).is_err());
    assert!(!got.exists());

    report(&mut c, s, Source::Hook, asks("rm -rf build")).unwrap();
    let st = wait_agent(&mut c, s, "the first request again", |st| st.answerable());
    let q = st.request.clone().unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let r = answer(&mut c, &q).unwrap();
    assert_eq!(
        r,
        Response::Answered {
            session: s,
            closed: true
        }
    );
    assert_eq!(std::fs::read_to_string(&got).unwrap(), "1");
    // 審計日誌：沒送出的兩次（寫明原因）、送進終端的 go、送出的允許。
    let audit = std::fs::read_to_string(path.with_file_name("audit.log")).unwrap();
    let entries: Vec<serde_json::Value> = audit
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let actions: Vec<(&str, bool)> = entries
        .iter()
        .map(|e| (e["action"].as_str().unwrap(), e.get("refused").is_some()))
        .collect();
    assert_eq!(
        actions,
        [
            ("approve", true),
            ("approve", true),
            ("send", false),
            ("approve", true),
            ("approve", true),
            ("approve", false)
        ],
        "{audit}"
    );
    assert!(entries[0]["refused"].as_str().unwrap().contains("沒有看到"));
    assert_eq!(entries[1]["request"], "q-999");
    assert_eq!(
        (entries[2]["session"].as_u64(), entries[2]["text"].as_str()),
        (Some(s), Some("go\n"))
    );
    assert_eq!(entries[5]["request"].as_str(), Some(q.as_str()));
    // 送出的那一次連畫面上的對話框一起記著。
    assert!(
        entries[5]["dialog"]
            .as_str()
            .unwrap()
            .contains("rm -rf build"),
        "{audit}"
    );

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 兩個子代理都在等：顯示畫面上問的那一個；允許之後換下一個，別的子代理做事不會把它們蓋掉。
#[test]
fn requests_of_several_sub_agents_are_answered_one_by_one() {
    let path = temp_socket();
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let dialog = |cmd: &str| {
        format!(
            "printf '\\033[2J\\033[HBash command\\n\\n  {cmd}\\n\\n Do you want to proceed?\\n ❯ 1. Yes\\n   2. Yes, and do not ask again\\n   3. No, and tell Claude what to do differently (esc)\\n'; k=$(dd bs=1 count=1 2>/dev/null)"
        )
    };
    let script = format!(
        "stty -icanon -echo min 1; {}; {}; printf '\\033[2J\\033[Hgot it\\n'; sleep 30",
        dialog("rm -rf build"),
        dialog("cargo test")
    );
    let s = spawn(&mut c, "/bin/sh", &["-c", &script], &[]);
    std::thread::sleep(Duration::from_millis(300));
    let hook = |event: &str, sub: &str, cmd: &str| {
        plume_agents::hooks::report(
            plume_agents::hooks::Agent::Claude,
            &serde_json::json!({
                "hook_event_name": event, "session_id": "s", "agent_id": sub,
                "tool_name": "Bash", "tool_input": {"command": cmd},
            }),
        )
    };
    let build = plume_agents::Ask::command("rm -rf build");
    let test = plume_agents::Ask::command("cargo test");
    report(
        &mut c,
        s,
        Source::Hook,
        hook("PermissionRequest", "a", "rm -rf build"),
    )
    .unwrap();
    report(
        &mut c,
        s,
        Source::Hook,
        hook("PermissionRequest", "b", "cargo test"),
    )
    .unwrap();
    // 第三個子代理一直在做事。
    report(&mut c, s, Source::Hook, hook("PreToolUse", "c", "ls")).unwrap();
    report(&mut c, s, Source::Hook, hook("PostToolUse", "c", "ls")).unwrap();
    let first = wait_agent(&mut c, s, "the one on the screen", |st| st.ask == build);
    let allow = |c: &mut plume_ipc::Client, request: &str| {
        // wait_agent 把它改短了。
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.call(Request::Answer {
            request: request.into(),
            allow: true,
        })
        .unwrap()
    };
    let closed = Response::Answered {
        session: s,
        closed: true,
    };
    assert_eq!(allow(&mut c, first.request.as_deref().unwrap()), closed);
    let next = wait_agent(&mut c, s, "the next one", |st| st.ask == test);
    assert_eq!(allow(&mut c, next.request.as_deref().unwrap()), closed);
    wait_agent(&mut c, s, "work", |st| st.state == AgentState::Working);

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// daemon 重啟後，待續的終端接回代理的會話：在代理的工作目錄用 `--resume <會話>` 重新開始。
/// 代理正常結束後就不再接回。用的是假的 claude（只把參數與目錄寫進檔案），不會執行真的代理。
#[test]
fn pending_terminals_resume_their_agent_session() {
    let path = temp_socket();
    let dir = path.parent().unwrap().to_path_buf();
    let bin = dir.join("bin");
    let work = dir.join("work");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let out = dir.join("out");
    let claude = bin.join("claude");
    std::fs::write(
        &claude,
        format!(
            // 像 Codex：接回（有參數）時不上報，要等使用者送出第一個指示。
            "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\" > '{}'\n\
             [ $# -gt 0 ] || printf '\\033]7501;agent=claude;session=sess-123;cwd={}\\007'\n\
             sleep 600\n",
            out.display(),
            work.display()
        ),
    )
    .unwrap();
    let mut perm = std::fs::metadata(&claude).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    std::fs::set_permissions(&claude, perm).unwrap();

    let serve = |path: &Path| {
        let daemon = Daemon::bind(path).unwrap();
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(daemon.serve(std::future::pending()))
        })
    };
    let read_out = |want_args: usize| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(t) = std::fs::read_to_string(&out)
                && t.lines().count() == want_args + 1
            {
                let _ = std::fs::remove_file(&out);
                return t.lines().map(str::to_owned).collect::<Vec<_>>();
            }
            assert!(Instant::now() < deadline, "the fake agent never ran");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let restart = |c: plume_ipc::Client, server: JoinHandle<anyhow::Result<()>>| {
        let mut c = c;
        c.call(Request::Shutdown).unwrap();
        server.join().unwrap().unwrap();
        let server = serve(&path);
        let c = plume_ipc::connect(&path, "test").unwrap();
        (c, server)
    };
    let only_session = |c: &mut plume_ipc::Client| {
        let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
            panic!("expected sessions")
        };
        assert_eq!(sessions.len(), 1);
        sessions.into_iter().next().unwrap()
    };
    let wait_agent_session = |c: &mut plume_ipc::Client, s: u64| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
                panic!("expected sessions")
            };
            if sessions
                .iter()
                .any(|x| x.id == s && x.agent.agent_session.as_deref() == Some("sess-123"))
            {
                return;
            }
            assert!(Instant::now() < deadline, "agent never reported");
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // 第一次：直接跑代理，它報上自己的會話。
    let server = serve(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let s = spawn(&mut c, claude.to_str().unwrap(), &[], &[]);
    assert_eq!(read_out(0).len(), 1);
    wait_agent_session(&mut c, s);

    // daemon 重啟：終端待續，知道裡面是 claude；按 Enter（resume）接回它的會話。
    let (mut c, server) = restart(c, server);
    let info = only_session(&mut c);
    assert!(info.pending);
    assert_eq!(info.agent.agent.as_deref(), Some("claude"));
    c.call(Request::Resume { session: info.id }).unwrap();
    let got = read_out(2);
    assert_eq!(got[1..], ["--resume".to_string(), "sess-123".to_string()]);
    assert_eq!(
        std::fs::canonicalize(&got[0]).unwrap(),
        std::fs::canonicalize(&work).unwrap()
    );
    // 接回的代理還沒上報：daemon 記著它是誰、哪個會話。
    wait_agent_session(&mut c, info.id);

    // 還沒上報就又重啟：照樣接回同一個會話。
    let (mut c, server) = restart(c, server);
    let info = only_session(&mut c);
    assert!(info.pending);
    assert_eq!(info.agent.agent_session.as_deref(), Some("sess-123"));
    c.call(Request::Resume { session: info.id }).unwrap();
    let got = read_out(2);
    assert_eq!(got[1..], ["--resume".to_string(), "sess-123".to_string()]);
    wait_agent_session(&mut c, info.id);

    // 代理正常結束（SessionEnd）：再重啟就照原樣重新開始，不接回。
    report(
        &mut c,
        info.id,
        Source::Hook,
        Report {
            ended: true,
            ..Report::default()
        },
    )
    .unwrap();
    let (mut c, server) = restart(c, server);
    let info = only_session(&mut c);
    assert_eq!(info.agent.agent, None);
    c.call(Request::Resume { session: info.id }).unwrap();
    assert_eq!(read_out(0).len(), 1);

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 剛開的 shell 沒用過，打了字就用過了。做完一輪的對話，終端關掉之後還找得到，
/// 接回去時在原來的資料夾；開著的時候、資料夾不見了的時候不列出來。
#[test]
fn past_conversations_can_be_continued_in_a_new_terminal() {
    let path = temp_socket();
    let dir = path.parent().unwrap().to_path_buf();
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let out = dir.join("out");
    let claude = dir.join("claude");
    std::fs::write(
        &claude,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\" > '{0}.new'\nmv '{0}.new' '{0}'\nsleep 600\n",
            out.display()
        ),
    )
    .unwrap();
    let mut perm = std::fs::metadata(&claude).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    std::fs::set_permissions(&claude, perm).unwrap();
    let daemon = Daemon::bind(&path)
        .unwrap()
        .agent_command("claude", claude.to_str().unwrap());
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    });
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    let info = |c: &mut plume_ipc::Client, id: u64| {
        let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
            panic!("expected sessions")
        };
        sessions.into_iter().find(|s| s.id == id)
    };
    let past = |c: &mut plume_ipc::Client| {
        let Response::Past { past } = c.call(Request::Past { limit: 5 }).unwrap() else {
            panic!("expected past")
        };
        past
    };
    let close = |c: &mut plume_ipc::Client, id: u64| {
        c.call(Request::Kill { session: id }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while info(c, id).is_some() {
            assert!(Instant::now() < deadline, "session {id} never closed");
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    let s = spawn(&mut c, "/bin/sh", &["-l"], &[]);
    assert!(!info(&mut c, s).unwrap().used);
    c.send(&Envelope::Input {
        session: SessionId(s),
        bytes: b"true\r".to_vec(),
    })
    .unwrap();
    assert!(info(&mut c, s).unwrap().used);
    let direct = spawn(&mut c, "/bin/sh", &["-c", "sleep 600"], &[]);
    assert!(info(&mut c, direct).unwrap().used);

    report(
        &mut c,
        s,
        Source::Hook,
        Report {
            state: Some(AgentState::Done),
            agent: Some("claude".into()),
            agent_session: Some("sess-9".into()),
            cwd: Some(work.to_string_lossy().into_owned()),
            branch: Some("main".into()),
            message: Some("改好了，測試都過。".into()),
            ..Report::default()
        },
    )
    .unwrap();
    assert!(past(&mut c).is_empty(), "開著的不算做過的");
    close(&mut c, s);
    let got = past(&mut c);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].agent_session, "sess-9");
    assert_eq!(got[0].message.as_deref(), Some("改好了，測試都過。"));
    assert_eq!(got[0].branch.as_deref(), Some("main"));
    assert!(got[0].at > 0);

    let again = |c: &mut plume_ipc::Client, session: &str| {
        c.call(Request::Continue {
            agent: "claude".into(),
            agent_session: session.into(),
            scrollback: None,
        })
    };
    assert!(again(&mut c, "sess-x").is_err());
    let Response::Spawned { session } = again(&mut c, "sess-9").unwrap() else {
        panic!("expected spawned")
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let ran = loop {
        if let Ok(t) = std::fs::read_to_string(&out) {
            break t.lines().map(str::to_owned).collect::<Vec<_>>();
        }
        assert!(Instant::now() < deadline, "the fake agent never ran");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(ran[1..], ["--resume".to_string(), "sess-9".to_string()]);
    assert_eq!(
        std::fs::canonicalize(&ran[0]).unwrap(),
        std::fs::canonicalize(&work).unwrap()
    );
    let now = info(&mut c, session).unwrap();
    assert_eq!(now.agent.agent_session.as_deref(), Some("sess-9"));
    assert!(now.used);
    assert!(past(&mut c).is_empty());

    close(&mut c, session);
    assert_eq!(past(&mut c).len(), 1);
    std::fs::rename(&work, dir.join("moved")).unwrap();
    assert!(past(&mut c).is_empty(), "資料夾不見了就接不回去");
    std::fs::rename(dir.join("moved"), &work).unwrap();
    assert_eq!(past(&mut c).len(), 1);
    c.call(Request::ForgetPast {
        agent: "claude".into(),
        agent_session: "sess-9".into(),
    })
    .unwrap();
    assert!(past(&mut c).is_empty(), "忘掉了就不再列");

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

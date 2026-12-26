//! `plume` 命令列（M2-05）：對一個測試自己的 plumed 跑真的 `plume` 執行檔，檢查輸出與結束碼。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use plume_daemon::Daemon;
use plume_ipc::{Request, SessionInfo};

/// macOS 的 socket 路徑上限 104 位元組：目錄名保持短。
fn temp_socket(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pc{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("plumed.sock")
}

fn plume(socket: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_plume"))
        .env("PLUME_LANG", "zh-TW")
        .args(args)
        .env("PLUME_SOCKET", socket)
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

#[test]
fn every_command_against_a_live_daemon() {
    let socket = temp_socket("a");
    let daemon = Daemon::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    });
    let run = |args: &[&str]| plume(&socket, args);

    let o = run(&["ls", "--json"]);
    assert_eq!((code(&o), stdout(&o).as_str()), (0, "[]"));

    let o = run(&[
        "spawn",
        "--size",
        "60x10",
        "--",
        "/bin/sh",
        "-c",
        "echo ready; read x; echo got:$x; exit 7",
    ]);
    assert_eq!(code(&o), 0, "{o:?}");
    let id = stdout(&o);
    assert_eq!(id, "1");

    let o = run(&["wait", &id, "--text", "ready", "--timeout", "10"]);
    assert_eq!(code(&o), 0, "{o:?}");
    let o = run(&["send", &id, "--enter", "banana"]);
    assert_eq!(code(&o), 0, "{o:?}");
    // wait 傳回程式自己的結束碼。
    let o = run(&["wait", &id, "--timeout", "10", "--json"]);
    assert_eq!(code(&o), 7, "{o:?}");
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(
        (v["session"].as_u64(), v["exit_code"].as_i64()),
        (Some(1), Some(7))
    );

    let o = run(&["capture", &id, "--json"]);
    assert_eq!(code(&o), 0, "{o:?}");
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["cols"], 60);
    assert_eq!(v["exit_code"], 7);
    let lines: Vec<&str> = v["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    assert!(lines.contains(&"got:banana"), "{lines:?}");

    // 60 欄放不下的一行：照畫面是兩列，--unwrap 接回一行。事件一行一個 JSON，讀完一個就走。
    let watcher = Command::new("/bin/sh")
        .args(["-c", "\"$0\" events --session 2 --timeout 10 | head -1"])
        .arg(env!("CARGO_BIN_EXE_plume"))
        .env("PLUME_SOCKET", &socket)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let long = "x".repeat(80);
    let script = format!("echo {long}; printf '\\033]9;all green\\007'; sleep 0.3");
    let o = run(&["spawn", "--size", "60x10", "--", "/bin/sh", "-c", &script]);
    let wide = stdout(&o);
    assert_eq!(wide, "2");
    assert_eq!(code(&run(&["wait", &wide, "--timeout", "10"])), 0);
    assert_eq!(
        stdout(&run(&["capture", &wide])),
        format!("{}\n{}", &long[..60], &long[60..])
    );
    assert_eq!(stdout(&run(&["capture", &wide, "--unwrap"])), long);
    let first = watcher.wait_with_output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(v["session"], 2, "{v}");
    assert_eq!(code(&run(&["kill", &wide])), 0);

    // 用法錯誤 2、沒有會話 4、逾時 124、被結束的程式 128 + 訊號。
    assert_eq!(code(&run(&["send"])), 2);
    assert_eq!(code(&run(&["spawn", "--size", "0x5"])), 2);
    assert_eq!(code(&run(&["capture", "99"])), 4);
    let o = run(&["spawn", "--", "/bin/sleep", "30"]);
    let sleeper = stdout(&o);
    assert_eq!(code(&run(&["wait", &sleeper, "--timeout", "0.3"])), 124);

    let o = run(&["ls", "--json"]);
    let sessions: Vec<SessionInfo> = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        (sessions[0].exit_code, sessions[1].exit_code),
        (Some(7), None)
    );
    // 欄位固定：還在跑的也有 exit_code（null）。
    let raw: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert!(raw[1].get("exit_code").is_some_and(|v| v.is_null()));

    // kill 結束程式並關閉會話；先在等的 wait 收到 128 + 訊號。
    let waiter = Command::new(env!("CARGO_BIN_EXE_plume"))
        .env("PLUME_LANG", "zh-TW")
        .args(["wait", &sleeper, "--timeout", "10"])
        .env("PLUME_SOCKET", &socket)
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(code(&run(&["kill", &sleeper])), 0);
    let killed = code(&waiter.wait_with_output().unwrap());
    assert!(killed > 128, "killed program reported {killed}");
    assert_eq!(code(&run(&["capture", &sleeper])), 4);

    // 已結束的會話不能送輸入；resume 用原來的程式重新開始。
    assert_eq!(code(&run(&["send", &id, "hi"])), 1);
    assert_eq!(code(&run(&["resume", &id])), 0);
    let o = run(&["wait", &id, "--text", "重新開始", "--timeout", "10"]);
    assert_eq!(code(&o), 0, "{o:?}");
    assert_eq!(code(&run(&["send", &id, "--enter", "again"])), 0);
    assert_eq!(code(&run(&["wait", &id, "--timeout", "10"])), 7);
    let o = run(&["capture", &id]);
    let text = stdout(&o);
    assert!(
        text.find("got:banana") < text.find("重新開始") && text.contains("got:again"),
        "{text}"
    );
    assert_eq!(code(&run(&["resume", "99"])), 4);

    // 在跑的 plumed 是哪一版。（換版會把整個程序換掉，在 plume-daemon 的 upgrade 測試裡。）
    let o = run(&["daemon"]);
    assert_eq!(code(&o), 0, "{o:?}");
    let want = format!(
        "plumed {}  pid {}",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    );
    assert_eq!(stdout(&o), want);
    assert_eq!(code(&run(&["daemon", "restart"])), 2);

    // 已結束的會話也用 kill 關閉。
    assert_eq!(code(&run(&["kill", &id])), 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while stdout(&run(&["ls", "--json"])) != "[]" {
        assert!(std::time::Instant::now() < deadline, "sessions not closed");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let mut c = plume_ipc::connect(&socket, "test").unwrap();
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
}

#[test]
fn without_a_daemon() {
    let socket = temp_socket("b");
    // 列出不啟動 daemon：沒有就是沒有會話。
    let o = plume(&socket, &["ls"]);
    assert_eq!(code(&o), 0);
    assert!(!socket.exists());
    assert_eq!(code(&plume(&socket, &["capture", "1"])), 3);
    assert_eq!(code(&plume(&socket, &["wait", "1"])), 3);
    let o = plume(&socket, &["help"]);
    assert_eq!(code(&o), 0);
    assert!(stdout(&o).contains("plume capture"));
}

/// 跑 `plume`，帶額外的環境變數與標準輸入。
fn plume_with(socket: &Path, args: &[&str], env: &[(&str, &str)], stdin: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_plume"))
        .env("PLUME_LANG", "zh-TW")
        .args(args)
        .env("PLUME_SOCKET", socket)
        .env_remove("PLUME_TERMINAL")
        .envs(env.iter().copied())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// M3：Claude Code 的 hook 經 `plume hook` 上報，`plume wait --until` 等到；`plume report` 給腳本用。
#[test]
fn agent_state_from_hooks_and_reports() {
    let socket = temp_socket("g");
    let daemon = Daemon::bind(&socket).unwrap().store(None);
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    });
    let run = |args: &[&str]| plume(&socket, args);
    let o = run(&["spawn", "--", "/bin/sh", "-c", "sleep 60"]);
    let id = stdout(&o);
    let inside = [("PLUME_TERMINAL", id.as_str())];

    let permission = r#"{"session_id":"abc-123","cwd":"/w","hook_event_name":"PermissionRequest",
        "tool_name":"Bash","tool_input":{"command":"rm -rf build"}}"#;
    let o = plume_with(&socket, &["hook", "claude"], &inside, permission);
    assert_eq!(
        (code(&o), stdout(&o).as_str()),
        (0, ""),
        "hook 不輸出任何東西：{o:?}"
    );
    let o = run(&[
        "wait",
        &id,
        "--until",
        "blocked",
        "--timeout",
        "5",
        "--json",
    ]);
    assert_eq!(code(&o), 0, "{o:?}");
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["agent"]["request"], "q-1");
    assert_eq!(v["agent"]["detail"], "Bash · rm -rf build");
    assert_eq!(v["agent"]["agent_session"], "abc-123");
    let o = run(&["ls"]);
    assert!(stdout(&o).contains("claude:blocked"), "{}", stdout(&o));

    let stop = r#"{"session_id":"abc-123","hook_event_name":"Stop","stop_hook_active":false}"#;
    assert_eq!(
        code(&plume_with(&socket, &["hook", "claude"], &inside, stop)),
        0
    );
    let o = run(&["wait", &id, "--until", "done,errored", "--timeout", "5"]);
    assert_eq!(code(&o), 0, "{o:?}");

    // 腳本直接上報；在終端裡可以省略 ID。
    let o = plume_with(
        &socket,
        &[
            "report",
            "--state",
            "working",
            "--activity",
            "整理 PR",
            "--plan",
            "2/5",
        ],
        &inside,
        "",
    );
    assert_eq!(code(&o), 0, "{o:?}");
    let o = run(&[
        "wait",
        &id,
        "--until",
        "working",
        "--timeout",
        "5",
        "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(
        (
            v["agent"]["activity"].as_str(),
            v["agent"]["plan"]["total"].as_u64()
        ),
        (Some("整理 PR"), Some(5))
    );
    let o = run(&["wait", &id, "--until", "errored", "--timeout", "0.3"]);
    assert_eq!(code(&o), 124, "{o:?}");

    // 用法錯誤；不在 Plume 的終端裡、載荷看不懂：hook 安靜地成功結束。
    assert_eq!(
        code(&plume_with(
            &socket,
            &["report", "--state", "sleeping"],
            &inside,
            ""
        )),
        2
    );
    assert_eq!(code(&run(&["report", "--state", "working"])), 2);
    assert_eq!(code(&run(&["wait", &id, "--until", "sleeping"])), 2);
    assert_eq!(
        code(&plume_with(&socket, &["hook", "nobody"], &inside, "{}")),
        2
    );
    let o = plume_with(&socket, &["hook", "claude"], &[], permission);
    assert_eq!((code(&o), stdout(&o).as_str()), (0, ""));
    let o = plume_with(&socket, &["hook", "claude"], &inside, "not json");
    assert_eq!((code(&o), stdout(&o).as_str()), (0, ""));
    let gone = temp_socket("g-none");
    let o = plume_with(&gone, &["hook", "codex"], &inside, permission);
    assert_eq!((code(&o), stdout(&o).as_str()), (0, ""));
    // 上面幾個都沒有改變狀態。
    let o = run(&["ls", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v[0]["agent"]["state"], "working");

    plume_ipc::connect(&socket, "test")
        .unwrap()
        .call(Request::Shutdown)
        .unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(socket.parent().unwrap());
}

/// M3-02：`plume integrate` 寫進暫存的 HOME（不碰真的設定），再照代理的方式（`bash -c`）
/// 執行設定檔裡的命令：在 Plume 的終端裡會上報，在外面什麼都不做。
#[test]
fn integrate_then_run_the_installed_hook() {
    let socket = temp_socket("i");
    let home = socket.with_file_name("home");
    std::fs::create_dir_all(&home).unwrap();
    let daemon = Daemon::bind(&socket).unwrap().store(None);
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
    });
    let home_env = [("HOME", home.to_str().unwrap())];
    let run_home = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_plume"));
        c.env("PLUME_LANG", "zh-TW")
            .args(args)
            .env("PLUME_SOCKET", &socket)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .envs(home_env.iter().copied());
        c.output().unwrap()
    };
    let settings = home.join(".claude/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, "{\n  \"model\": \"opus\"\n}\n").unwrap();

    let o = run_home(&["integrate", "claude", "--dry-run"]);
    assert_eq!(code(&o), 0, "{o:?}");
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        "{\n  \"model\": \"opus\"\n}\n",
        "試跑不寫檔"
    );
    let o = run_home(&["integrate", "claude"]);
    assert_eq!(code(&o), 0, "{o:?}");
    assert!(stdout(&o).contains("加入 13 個 hook"), "{}", stdout(&o));
    assert!(home.join(".claude/settings.json.before-plume").exists());
    assert!(home.join(".claude/skills/plume/SKILL.md").exists());
    let o = run_home(&["integrate", "claude", "--status"]);
    assert!(stdout(&o).contains("裝了 13 個"), "{}", stdout(&o));

    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(v["model"], "opus");
    let cmd = v["hooks"]["PermissionRequest"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .to_string();

    let o = plume(&socket, &["spawn", "--", "/bin/sh", "-c", "sleep 60"]);
    let id = stdout(&o);
    let payload = r#"{"session_id":"s","hook_event_name":"PermissionRequest","tool_name":"Edit","tool_input":{"file_path":"/w/a.rs"},"cwd":"/w"}"#;
    let hook = |terminal: Option<&str>| {
        use std::io::Write;
        let mut c = Command::new("/bin/bash");
        c.arg("-c")
            .arg(&cmd)
            .env("PLUME_SOCKET", &socket)
            .env_remove("PLUME_TERMINAL")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        if let Some(t) = terminal {
            c.env("PLUME_TERMINAL", t);
        }
        let mut child = c.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    // 在 Plume 以外：什麼都不做。
    let o = hook(None);
    assert_eq!((code(&o), stdout(&o).as_str()), (0, ""));
    let o = plume(&socket, &["ls", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v[0]["agent"]["state"], "unknown");
    // 在 Plume 的終端裡：上報。
    let o = hook(Some(&id));
    assert_eq!((code(&o), stdout(&o).as_str()), (0, ""));
    let o = plume(
        &socket,
        &[
            "wait",
            &id,
            "--until",
            "blocked",
            "--timeout",
            "5",
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "{o:?}");
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["agent"]["detail"], "Edit · a.rs");

    let o = run_home(&["integrate", "claude", "--uninstall"]);
    assert_eq!(code(&o), 0, "{o:?}");
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        "{\n  \"model\": \"opus\"\n}\n"
    );
    assert!(!home.join(".claude/skills/plume").exists());
    assert_eq!(code(&run_home(&["integrate", "nobody"])), 2);

    plume_ipc::connect(&socket, "test")
        .unwrap()
        .call(Request::Shutdown)
        .unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(socket.parent().unwrap());
}

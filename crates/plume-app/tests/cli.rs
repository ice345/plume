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

//! 終端所在的 git 工作目錄（M4-01）：變更摘要隨終端的動靜重算、`Changes` 與 `Diff`。
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use plume_daemon::Daemon;
use plume_ipc::{Envelope, Event, Request, Response, ServerMessage, SpawnRequest};

fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pgd{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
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

#[test]
fn terminals_follow_the_changes_of_their_worktree() {
    let dir = temp_dir();
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/a.rs"), "fn a() {}\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let path = dir.join("s.sock");
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    // 程式在 src 裡：工作目錄是倉庫的根。程式先改一個檔案、再新增一個；
    // 等測試建立 go 以後再改一次（行數不變），然後停著。
    let go = dir.join("go");
    let Response::Spawned { session } = c
        .call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec![
                "-c".into(),
                format!(
                    "sleep 0.3; printf 'fn a() {{ 1 }}\\n' > a.rs; printf 'x\\ny\\n' > b.rs; echo edited; \
                     while [ ! -e '{}' ]; do sleep 0.1; done; \
                     printf 'fn a() {{ 2 }}\\n' > a.rs; echo again; sleep 30",
                    go.display()
                ),
            ],
            cwd: Some(repo.join("src")),
            cols: 60,
            rows: 8,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected spawned")
    };

    // 輸出停下來後重算，摘要變了就發事件：2 個檔案 · +3 −1。
    c.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let summary = loop {
        assert!(Instant::now() < deadline, "no git event");
        let Ok(Envelope::Control(b)) = c.recv() else {
            continue;
        };
        if let Ok(ServerMessage::Event {
            event: Event::Git { session: s, git },
        }) = serde_json::from_slice(&b)
            && s == session
            && let Some(g) = git
            && g.stat.files == 2
        {
            break g;
        }
    };
    assert_eq!(summary.root.canonicalize().unwrap(), repo);
    assert_eq!(summary.branch.as_deref(), Some("main"));
    assert_eq!(
        (summary.stat.insertions, summary.stat.deletions),
        (3, 1),
        "{summary:?}"
    );
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();

    // `plume ls` 帶著摘要。
    let Response::Sessions { sessions } = c.call(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(sessions[0].git.as_ref().map(|g| g.stat), Some(summary.stat));

    let Response::Changes { root, changes } = c.call(Request::Changes { session }).unwrap() else {
        panic!("expected changes")
    };
    assert_eq!(root.unwrap().canonicalize().unwrap(), repo);
    let files: Vec<_> = changes
        .unwrap()
        .files
        .iter()
        .map(|f| (f.path.clone(), f.insertions, f.deletions))
        .collect();
    assert_eq!(
        files,
        [
            ("src/a.rs".to_string(), 1, 1),
            ("src/b.rs".to_string(), 2, 0)
        ]
    );

    let Response::Diff { diff } = c
        .call(Request::Diff {
            session,
            path: "src/a.rs".into(),
            old_path: None,
        })
        .unwrap()
    else {
        panic!("expected diff")
    };
    let texts: Vec<_> = diff.hunks[0]
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(texts, ["fn a() {}", "fn a() { 1 }"]);
    // 工作目錄外的路徑一律拒絕。
    for bad in ["../outside", "/etc/hosts"] {
        assert!(
            c.call(Request::Diff {
                session,
                path: bad.into(),
                old_path: None,
            })
            .is_err(),
            "{bad}"
        );
    }

    // 行數沒變、內容變了：照樣通知，diff 是新的內容。
    std::fs::write(&go, "").unwrap();
    c.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        assert!(
            Instant::now() < deadline,
            "no git event after a same-size edit"
        );
        let Ok(Envelope::Control(b)) = c.recv() else {
            continue;
        };
        if let Ok(ServerMessage::Event {
            event: Event::Git { session: s, git },
        }) = serde_json::from_slice(&b)
            && s == session
        {
            assert_eq!(git.map(|g| g.stat), Some(summary.stat));
            break;
        }
    }
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let Response::Diff { diff } = c
        .call(Request::Diff {
            session,
            path: "src/a.rs".into(),
            old_path: None,
        })
        .unwrap()
    else {
        panic!("expected diff")
    };
    let texts: Vec<_> = diff.hunks[0]
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(texts, ["fn a() {}", "fn a() { 2 }"]);

    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

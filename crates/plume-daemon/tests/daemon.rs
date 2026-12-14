//! plumed 的骨架（M2-01）：握手、權限、單實例、結束。每個測試用自己的暫存 socket。
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use plume_daemon::{BindError, Daemon};
use plume_ipc::{Call, Envelope, Request, Response, ServerMessage};

/// 暫存目錄裡的 socket。macOS 的 socket 路徑上限 104 位元組：目錄名保持短。
fn temp_socket() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pd{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("plumed.sock")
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

#[test]
fn handshake_ping_list_and_shutdown() {
    let path = temp_socket();
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    assert_eq!(c.daemon_pid, std::process::id());
    assert_eq!(c.call(Request::Ping).unwrap(), Response::Pong);
    assert_eq!(
        c.call(Request::List).unwrap(),
        Response::Sessions {
            sessions: Vec::new()
        }
    );
    assert!(
        c.call(Request::Hello {
            proto: plume_ipc::PROTOCOL,
            client: "again".into()
        })
        .is_err()
    );

    // 權限：目錄 0700、socket 0600。
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert_eq!(mode(&path), 0o600);

    // 單實例：同一個 socket 綁不上第二個。
    assert!(matches!(
        Daemon::bind(&path),
        Err(BindError::AlreadyRunning(_))
    ));

    assert_eq!(c.call(Request::Shutdown).unwrap(), Response::Done);
    server.join().unwrap().unwrap();
    assert!(!path.exists(), "socket removed on exit");
    // 鎖跟著釋放：可以再綁一次。同一個測試程序裡別的測試正在啟動 plumed 時，
    // fork 出來、還沒 exec 的子程序會短暫持有鎖的副本（鎖是 close-on-exec，exec 後就放掉），所以稍等一下。
    let rebound = (0..100).find_map(|_| match Daemon::bind(&path) {
        Ok(d) => Some(d),
        Err(BindError::AlreadyRunning(_)) => {
            std::thread::sleep(Duration::from_millis(20));
            None
        }
        Err(e) => panic!("{e}"),
    });
    assert!(rebound.is_some(), "lock released after shutdown");
    drop(rebound);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn rejects_calls_before_hello_and_other_protocols() {
    let path = temp_socket();
    let server = start(&path);

    // 沒握手就呼叫：收到錯誤，連線被關掉。
    {
        use std::io::{Read, Write};
        let mut s = std::os::unix::net::UnixStream::connect(&path).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let call = Envelope::control(&Call {
            id: 9,
            request: Request::Ping,
        });
        s.write_all(&call.to_vec()).unwrap();
        let mut got = Vec::new();
        s.read_to_end(&mut got).unwrap();
        let mut d = plume_ipc::Decoder::new();
        d.push(&got);
        let Some(Envelope::Control(b)) = d.next_envelope().unwrap() else {
            panic!("expected a reply")
        };
        let msg: ServerMessage = serde_json::from_slice(&b).unwrap();
        assert!(
            matches!(
                msg,
                ServerMessage::Reply {
                    id: 9,
                    result: plume_ipc::Reply::Error(_)
                }
            ),
            "{msg:?}"
        );
    }

    // 協議版本不同：握手失敗。
    {
        use std::io::Write;
        let mut s = std::os::unix::net::UnixStream::connect(&path).unwrap();
        let call = Envelope::control(&Call {
            id: 1,
            request: Request::Hello {
                proto: plume_ipc::PROTOCOL + 1,
                client: "future".into(),
            },
        });
        s.write_all(&call.to_vec()).unwrap();
    }

    let mut c = plume_ipc::connect(&path, "test").unwrap();
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn replaces_a_stale_socket() {
    let path = temp_socket();
    plume_ipc::private_dir(path.parent().unwrap()).unwrap();
    // 上次當掉留下的 socket：有檔案、沒人聽。
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    assert!(path.exists());
    assert!(plume_ipc::connect(&path, "test").is_err());
    let server = start(&path);
    let mut c = plume_ipc::connect(&path, "test").unwrap();
    c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn ensure_daemon_starts_plumed_detached() {
    let path = temp_socket();
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_plumed"));
    let mut c = plume_ipc::ensure_daemon(&path, &exe, "test").unwrap();
    assert_ne!(c.daemon_pid, std::process::id(), "a separate process");
    // 已經在跑：第二次直接連上同一個。
    let c2 = plume_ipc::ensure_daemon(&path, &exe, "test").unwrap();
    assert_eq!(c2.daemon_pid, c.daemon_pid);
    drop(c2);
    c.call(Request::Shutdown).unwrap();
    for _ in 0..100 {
        if !path.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!path.exists(), "plumed removed its socket");
    let log = std::fs::read_to_string(path.with_file_name("plumed.log")).unwrap();
    assert!(log.contains("plumed 結束"), "{log}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// 經 socket 收幀、照 GUI 的方式還原畫面的客戶端。
struct Viewer {
    c: plume_ipc::Client,
    dec: plume_proto::codec::Decoder,
    rx: plume_proto::Receiver,
    engine: Option<plume_vt::GhosttyEngine>,
    events: Vec<plume_ipc::Event>,
    exit: Option<i32>,
    checks_failed: u32,
}

impl Viewer {
    fn new(path: &Path) -> Self {
        let c = plume_ipc::connect(path, "test").unwrap();
        c.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        Self {
            c,
            dec: plume_proto::codec::Decoder::new(),
            rx: plume_proto::Receiver::new(),
            engine: None,
            events: Vec::new(),
            exit: None,
            checks_failed: 0,
        }
    }

    fn text(&mut self) -> String {
        use plume_vt::VtEngine;
        self.engine
            .as_mut()
            .map(|e| e.plain_text().unwrap())
            .unwrap_or_default()
    }

    fn pump_until(&mut self, mut until: impl FnMut(&mut Self) -> bool) -> bool {
        use plume_proto::{FramePayload, Verdict};
        use plume_vt::VtEngine;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if until(self) {
                return true;
            }
            let Ok(env) = self.c.recv() else { continue };
            match env {
                Envelope::Frames { bytes, .. } => {
                    self.dec.push(&bytes);
                    while let Some(f) = self.dec.next_frame().unwrap() {
                        match self.rx.accept(&f) {
                            Verdict::Reset => {
                                if let FramePayload::Snapshot { vt, .. } = &f.payload {
                                    self.engine =
                                        Some(plume_vt::GhosttyEngine::restore(vt, 1000).unwrap());
                                }
                            }
                            Verdict::Apply => {
                                let e = self.engine.as_mut().unwrap();
                                match &f.payload {
                                    FramePayload::Output(b) => {
                                        e.feed(b);
                                        e.take_responses();
                                    }
                                    FramePayload::Resize(s) => e.resize(*s).unwrap(),
                                    FramePayload::Exit(c) => self.exit = Some(*c),
                                    _ => {}
                                }
                            }
                            Verdict::Check => {
                                let FramePayload::Checkpoint { grid_hash } = f.payload else {
                                    unreachable!()
                                };
                                if self.engine.as_mut().unwrap().grid_hash().unwrap() != grid_hash {
                                    self.checks_failed += 1;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Envelope::Control(b) => {
                    if let Ok(ServerMessage::Event { event }) = serde_json::from_slice(&b) {
                        self.events.push(event);
                    }
                }
                Envelope::Input { .. } => panic!("daemon sent input"),
            }
        }
        until(self)
    }
}

#[test]
fn hosts_sessions_for_several_clients() {
    use plume_ipc::{Event, SpawnRequest};
    let path = temp_socket();
    let server = start(&path);

    let mut a = Viewer::new(&path);
    let Response::Spawned { session } =
        a.c.call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec![
                "-c".into(),
                "echo hi; read -r x; echo got-$x; exit 3".into(),
            ],
            cols: 40,
            rows: 6,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected spawned")
    };
    let Response::Sessions { sessions } = a.c.call(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        (sessions[0].id, sessions[0].program.as_str()),
        (session, "/bin/sh")
    );
    assert_eq!((sessions[0].cols, sessions[0].rows), (40, 6));

    assert_eq!(
        a.c.call(Request::Attach { session }).unwrap(),
        Response::Done
    );
    assert!(
        a.c.call(Request::Attach { session }).is_err(),
        "attach twice"
    );
    assert!(a.pump_until(|v| v.text().contains("hi")), "{}", a.text());

    // 第二個客戶端：接上後也看得到；兩個都接著。
    let mut b = Viewer::new(&path);
    b.c.call(Request::Attach { session }).unwrap();
    assert!(b.pump_until(|v| v.text().contains("hi")));
    let Response::Sessions { sessions } = b.c.call(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(sessions[0].clients, 2);

    // b 打字：兩邊都看到結果與結束碼；a 收到結束事件。
    b.c.send(&Envelope::Input {
        session: plume_proto::SessionId(session),
        bytes: b"yo\n".to_vec(),
    })
    .unwrap();
    for v in [&mut a, &mut b] {
        assert!(v.pump_until(|v| v.exit == Some(3)), "{}", v.text());
        assert!(v.text().contains("got-yo"));
        assert_eq!(v.checks_failed, 0);
    }
    assert!(a.pump_until(|v| {
        v.events
            .contains(&Event::SessionExited { session, code: 3 })
    }));

    // 結束後還留著（畫面保留），直到關閉。
    let Response::Sessions { sessions } = a.c.call(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(sessions[0].exit_code, Some(3));
    a.c.call(Request::Kill { session }).unwrap();
    assert!(a.pump_until(|v| v.events.contains(&Event::SessionClosed { session })));
    assert_eq!(
        a.c.call(Request::List).unwrap(),
        Response::Sessions {
            sessions: Vec::new()
        }
    );

    // 沒接上也能送輸入（CLI 的 send）。
    let Response::Spawned { session: s2 } =
        a.c.call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), "read -r x; exit $x".into()],
            cols: 20,
            rows: 4,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!()
    };
    a.c.send(&Envelope::Input {
        session: plume_proto::SessionId(s2),
        bytes: b"5\n".to_vec(),
    })
    .unwrap();
    assert!(a.pump_until(|v| v.events.contains(&Event::SessionExited {
        session: s2,
        code: 5
    })));

    a.c.call(Request::Shutdown).unwrap();
    server.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

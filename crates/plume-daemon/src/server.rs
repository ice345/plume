//! Unix socket 伺服器。

use std::fs::{File, TryLockError};
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use plume_ipc::{
    Call, Decoder, Envelope, PROTOCOL, Reply, Request, Response, ServerMessage, private_dir,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, mpsc};

#[derive(Debug)]
pub enum BindError {
    /// 同一個 socket 已有 daemon 在跑。
    AlreadyRunning(PathBuf),
    Other(anyhow::Error),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::AlreadyRunning(p) => write!(f, "plumed 已經在跑（{}）", p.display()),
            BindError::Other(e) => write!(f, "{e:#}"),
        }
    }
}

impl std::error::Error for BindError {}

impl From<anyhow::Error> for BindError {
    fn from(e: anyhow::Error) -> Self {
        BindError::Other(e)
    }
}

impl From<std::io::Error> for BindError {
    fn from(e: std::io::Error) -> Self {
        BindError::Other(e.into())
    }
}

/// 已取得單實例鎖、綁好 socket，還沒開始服務。
pub struct Daemon {
    listener: std::os::unix::net::UnixListener,
    path: PathBuf,
    /// 持有到程序結束：鎖在檔案描述子關閉時釋放，daemon 當掉也不會留下過期的鎖。
    _lock: File,
}

struct State {
    shutdown: Notify,
    uid: u32,
}

impl Daemon {
    /// 取得 `<socket>.lock` 的鎖，再綁定 socket（權限 0600，目錄 0700）。
    pub fn bind(path: &Path) -> Result<Self, BindError> {
        let dir = path
            .parent()
            .ok_or_else(|| anyhow!("socket 路徑沒有上層目錄"))?;
        private_dir(dir)?;
        let lock_path = path.with_extension("lock");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .with_context(|| format!("無法開啟 {}", lock_path.display()))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(BindError::AlreadyRunning(path.into())),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        // 拿到鎖就表示沒有活著的 daemon：留下來的 socket 是上次當掉的，刪掉重綁。
        match std::fs::remove_file(path) {
            Ok(()) => log::info!("移除過期的 socket {}", path.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let listener = std::os::unix::net::UnixListener::bind(path)
            .with_context(|| format!("無法綁定 {}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            path: path.into(),
            _lock: lock,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 服務到收到 `Shutdown` 或 `stop` 完成為止，結束時刪掉 socket。必須在 tokio 執行環境裡呼叫。
    pub async fn serve(self, stop: impl Future<Output = ()>) -> Result<()> {
        let listener = UnixListener::from_std(self.listener.try_clone()?)?;
        // SAFETY：getuid 沒有前置條件、不會失敗。
        let uid = unsafe { libc::getuid() };
        let state = Arc::new(State {
            shutdown: Notify::new(),
            uid,
        });
        log::info!(
            "plumed {} 在 {}",
            env!("CARGO_PKG_VERSION"),
            self.path.display()
        );
        tokio::pin!(stop);
        let result = loop {
            tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        let state = state.clone();
                        tokio::spawn(async move {
                            if let Err(e) = connection(stream, state).await {
                                log::debug!("連線結束：{e:#}");
                            }
                        });
                    }
                    Err(e) => break Err(anyhow::Error::from(e).context("accept 失敗")),
                },
                _ = state.shutdown.notified() => break Ok(()),
                _ = &mut stop => break Ok(()),
            }
        };
        let _ = std::fs::remove_file(&self.path);
        log::info!("plumed 結束");
        result
    }
}

async fn connection(stream: UnixStream, state: Arc<State>) -> Result<()> {
    // 目錄 0700、socket 0600 已經擋掉其他使用者；這裡再確認一次對方的 uid。
    let cred = stream.peer_cred()?;
    if cred.uid() != state.uid {
        bail!("拒絕 uid {} 的連線", cred.uid());
    }
    let (mut rd, mut wr) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let writer = tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            if wr.write_all(&bytes).await.is_err() {
                break;
            }
        }
    });
    let reply =
        |id: u64, result: Reply| Envelope::control(&ServerMessage::Reply { id, result }).to_vec();

    let mut dec = Decoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut client: Option<String> = None;
    'read: loop {
        let n = rd.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        dec.push(&buf[..n]);
        while let Some(env) = dec.next_envelope()? {
            let Envelope::Control(bytes) = env else {
                // 輸入在 M2-02 接上；客戶端不該送幀。
                continue;
            };
            let call: Call = match serde_json::from_slice(&bytes) {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(reply(0, Reply::Error(format!("無法解析的呼叫：{e}"))));
                    continue;
                }
            };
            let id = call.id;
            let result = match (&client, call.request) {
                (
                    None,
                    Request::Hello {
                        proto,
                        client: name,
                    },
                ) => {
                    if proto != PROTOCOL {
                        let _ = tx.send(reply(
                            id,
                            Reply::Error(format!(
                                "協議版本不符：plumed 是 {PROTOCOL}，客戶端是 {proto}"
                            )),
                        ));
                        break 'read;
                    }
                    log::debug!("{name} 連上（pid {:?}）", cred.pid());
                    client = Some(name);
                    Reply::Ok(Response::Welcome {
                        proto: PROTOCOL,
                        version: env!("CARGO_PKG_VERSION").into(),
                        pid: std::process::id(),
                    })
                }
                (None, _) => {
                    let _ = tx.send(reply(id, Reply::Error("第一個呼叫必須是 hello".into())));
                    break 'read;
                }
                (Some(_), Request::Hello { .. }) => Reply::Error("已經握手過了".into()),
                (Some(_), Request::Ping) => Reply::Ok(Response::Pong),
                (Some(_), Request::List) => Reply::Ok(Response::Sessions {
                    sessions: Vec::new(),
                }),
                (Some(_), Request::Shutdown) => {
                    let _ = tx.send(reply(id, Reply::Ok(Response::Done)));
                    // 先把回覆送出去再結束。
                    drop(tx);
                    let _ = writer.await;
                    state.shutdown.notify_one();
                    return Ok(());
                }
                (Some(_), other) => Reply::Error(format!("還不支援：{other:?}")),
            };
            let _ = tx.send(reply(id, result));
        }
    }
    drop(tx);
    let _ = writer.await;
    Ok(())
}

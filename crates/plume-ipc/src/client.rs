//! 阻塞式客戶端（Unix）。CLI 一問一答；GUI 在自己的執行緒上收幀。

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use plume_i18n::t;

use crate::{Call, Decoder, Envelope, PROTOCOL, Reply, Request, Response, ServerMessage, sibling};

pub struct Client {
    stream: UnixStream,
    decoder: Decoder,
    next_id: u64,
    /// 等回覆時收到的其他信封（事件、幀），之後由 [`Client::recv`] 交出。
    pending: VecDeque<Envelope>,
    /// daemon 的版本與 pid。
    pub daemon_version: String,
    pub daemon_pid: u32,
    /// daemon 存不下來的原因（見 [`crate::Event::Storage`]）。
    pub storage: Option<String>,
}

/// 握手時 daemon 說協議版本不符：在跑的 plumed 是別的版本（通常是更新 Plume 之前的舊版）。
/// 要用新版得先結束它；它裡面在跑的程式在新版 plumed 裡會是「待續」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolMismatch {
    /// 在跑的 plumed 的 pid（從 socket 讀到的；讀不到是 None）。
    pub daemon_pid: Option<u32>,
    /// daemon 的原話。
    pub message: String,
}

/// daemon 說協議版本不符時的字樣（中文是舊版 plumed 與中文介面；英文是英文介面）。
/// 和 plume-i18n 的 `d-protocol` 對得上（plume-i18n 的測試檢查）。
pub const MISMATCH: [&str; 2] = ["協議版本不符", "Protocol mismatch"];

impl std::fmt::Display for ProtocolMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.daemon_pid {
            Some(pid) => write!(
                f,
                "{}",
                t!("ipc-mismatch-pid", message = &self.message, pid = pid)
            ),
            None => write!(f, "{}", t!("ipc-mismatch", message = &self.message)),
        }
    }
}

impl std::error::Error for ProtocolMismatch {}

/// socket 另一端的程序 pid。
fn peer_pid(stream: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    #[cfg(target_os = "macos")]
    {
        let mut pid: libc::pid_t = 0;
        let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        // SAFETY：pid 與 len 指向足夠大的本地變數。
        let r = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&raw mut pid).cast(),
                &mut len,
            )
        };
        (r == 0 && pid > 0).then_some(pid as u32)
    }
    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY：cred 與 len 指向足夠大的本地變數。
        let r = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut len,
            )
        };
        (r == 0 && cred.pid > 0).then_some(cred.pid as u32)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = stream;
        None
    }
}

/// 連上 daemon 並完成握手。協議版本不符時錯誤是 [`ProtocolMismatch`]（用 `downcast_ref` 認）。
pub fn connect(path: &Path, client: &str) -> Result<Client> {
    connect_with(path, client, None)
}

/// 連上 daemon，讀寫最多等 `timeout`（hook 用：daemon 卡住時不能拖住代理）。
pub fn connect_timeout(path: &Path, client: &str, timeout: Duration) -> Result<Client> {
    connect_with(path, client, Some(timeout))
}

fn connect_with(path: &Path, client: &str, timeout: Option<Duration>) -> Result<Client> {
    let stream = UnixStream::connect(path)
        .with_context(|| t!("ipc-cant-connect", path = path.display().to_string()))?;
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let daemon_pid = peer_pid(&stream);
    let mut c = Client {
        stream,
        decoder: Decoder::new(),
        next_id: 1,
        pending: VecDeque::new(),
        daemon_version: String::new(),
        daemon_pid: 0,
        storage: None,
    };
    let hello = c.call(Request::Hello {
        proto: PROTOCOL,
        client: client.into(),
    });
    let hello = match hello {
        // 舊版 plumed 只會說中文；新版照它自己的介面語言。
        Err(e) if MISMATCH.iter().any(|m| format!("{e}").contains(m)) => {
            return Err(ProtocolMismatch {
                daemon_pid,
                message: format!("{e}"),
            }
            .into());
        }
        other => other?,
    };
    match hello {
        Response::Welcome {
            version,
            pid,
            storage,
            ..
        } => {
            c.daemon_version = version;
            c.daemon_pid = pid;
            c.storage = storage;
            Ok(c)
        }
        other => bail!(t!("ipc-bad-hello", reply = format!("{other:?}"))),
    }
}

/// 請在跑的 plumed 換成 `program`，終端裡的程式繼續跑。不握手：協議版本不同也能換。
/// 回傳時 plumed 已經答應要換；之後 [`connect`] 會等到新的那個回答。
/// 太舊、還不會換的 plumed 會回錯誤。
pub fn upgrade(path: &Path, program: &Path) -> Result<()> {
    let stream = UnixStream::connect(path)
        .with_context(|| t!("ipc-cant-connect", path = path.display().to_string()))?;
    let wait = Some(Duration::from_secs(15));
    stream.set_read_timeout(wait)?;
    stream.set_write_timeout(wait)?;
    let mut c = Client {
        stream,
        decoder: Decoder::new(),
        next_id: 1,
        pending: VecDeque::new(),
        daemon_version: String::new(),
        daemon_pid: 0,
        storage: None,
    };
    c.call(Request::Upgrade {
        program: program.into(),
    })
    .map(|_| ())
}

/// 連上 daemon；沒有在跑就啟動 `daemon_exe`。
///
/// daemon 放進自己的程序群組、標準輸出寫到 socket 旁的 `plumed.log`：GUI 關掉（或在終端按 ⌃C）
/// 不會連帶結束它，代理可以繼續跑。
pub fn ensure_daemon(path: &Path, daemon_exe: &Path, client: &str) -> Result<Client> {
    match connect(path, client) {
        Ok(c) => return Ok(c),
        // 舊版的 plumed 佔著 socket：再啟動一個也只會讓它說「已經在跑」，直接回報。
        Err(e) if e.downcast_ref::<ProtocolMismatch>().is_some() => return Err(e),
        Err(_) => {}
    }
    use std::os::unix::process::CommandExt;
    if let Some(dir) = path.parent() {
        private_dir(dir)?;
    }
    let log_path = sibling(path, "plumed.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| t!("ipc-cant-open", path = log_path.display().to_string()))?;
    std::process::Command::new(daemon_exe)
        .env("PLUME_SOCKET", path)
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .spawn()
        .with_context(|| t!("ipc-cant-start", path = daemon_exe.display().to_string()))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match connect(path, client) {
            Ok(c) => return Ok(c),
            Err(e) if Instant::now() >= deadline => {
                return Err(e.context(t!("ipc-start-timeout")));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(30)),
        }
    }
}

/// 建立 socket 所在的目錄，權限 0700：同一台機器上的其他使用者連不上。
pub fn private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| t!("ipc-cant-create", path = dir.display().to_string()))?;
    // 目錄可能早就存在（例如 Application Support/Plume 也放別的東西）：權限補成 0700。
    let mode = std::fs::metadata(dir)?.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

impl Client {
    pub fn send(&mut self, env: &Envelope) -> Result<()> {
        self.stream
            .write_all(&env.to_vec())
            .context(t!("daemon-write-failed"))
    }

    /// 呼叫並等待回覆。等待中收到的事件與幀留給 [`Client::recv`]。
    pub fn call(&mut self, request: Request) -> Result<Response> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&Envelope::control(&Call { id, request }))?;
        loop {
            let env = self.read_envelope()?;
            if let Envelope::Control(bytes) = &env {
                let msg: ServerMessage =
                    serde_json::from_slice(bytes).context(t!("ipc-bad-message"))?;
                if let ServerMessage::Reply { id: rid, result } = msg
                    && rid == id
                {
                    return match result {
                        Reply::Ok(r) => Ok(r),
                        Reply::Error(e) => Err(anyhow!(e)),
                    };
                }
            }
            self.pending.push_back(env);
        }
    }

    /// 下一個信封。連線關閉時回錯誤。
    pub fn recv(&mut self) -> Result<Envelope> {
        if let Some(e) = self.pending.pop_front() {
            return Ok(e);
        }
        self.read_envelope()
    }

    /// [`Client::recv`] 最多等多久（逾時回錯誤，連線仍可繼續使用）。
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> Result<()> {
        Ok(self.stream.set_read_timeout(timeout)?)
    }

    /// 另一個指向同一條連線的 socket（給 GUI 拆成讀、寫兩個執行緒）。
    pub fn try_clone_stream(&self) -> Result<UnixStream> {
        Ok(self.stream.try_clone()?)
    }

    /// 拆開：socket、解碼器（可能已有讀進來的位元組）、等回覆時收到的信封。
    /// GUI 握手後改用自己的讀寫執行緒。
    pub fn into_parts(self) -> (UnixStream, Decoder, VecDeque<Envelope>) {
        (self.stream, self.decoder, self.pending)
    }

    fn read_envelope(&mut self) -> Result<Envelope> {
        let mut buf = [0u8; 64 * 1024];
        loop {
            if let Some(e) = self.decoder.next_envelope()? {
                return Ok(e);
            }
            let n = self.stream.read(&mut buf).context(t!("ipc-read-failed"))?;
            if n == 0 {
                bail!(t!("ipc-closed"));
            }
            self.decoder.push(&buf[..n]);
        }
    }
}

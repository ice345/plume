//! 阻塞式客戶端（Unix）。CLI 一問一答；GUI 在自己的執行緒上收幀。

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};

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

/// 連上 daemon 並完成握手。
pub fn connect(path: &Path, client: &str) -> Result<Client> {
    connect_with(path, client, None)
}

/// 連上 daemon，讀寫最多等 `timeout`（hook 用：daemon 卡住時不能拖住代理）。
pub fn connect_timeout(path: &Path, client: &str, timeout: Duration) -> Result<Client> {
    connect_with(path, client, Some(timeout))
}

fn connect_with(path: &Path, client: &str, timeout: Option<Duration>) -> Result<Client> {
    let stream = UnixStream::connect(path)
        .with_context(|| format!("無法連上 plumed（{}）", path.display()))?;
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut c = Client {
        stream,
        decoder: Decoder::new(),
        next_id: 1,
        pending: VecDeque::new(),
        daemon_version: String::new(),
        daemon_pid: 0,
        storage: None,
    };
    match c.call(Request::Hello {
        proto: PROTOCOL,
        client: client.into(),
    })? {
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
        other => bail!("握手時收到意外的回覆：{other:?}"),
    }
}

/// 連上 daemon；沒有在跑就啟動 `daemon_exe`。
///
/// daemon 放進自己的程序群組、標準輸出寫到 socket 旁的 `plumed.log`：GUI 關掉（或在終端按 ⌃C）
/// 不會連帶結束它，代理可以繼續跑。
pub fn ensure_daemon(path: &Path, daemon_exe: &Path, client: &str) -> Result<Client> {
    if let Ok(c) = connect(path, client) {
        return Ok(c);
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
        .with_context(|| format!("無法開啟 {}", log_path.display()))?;
    std::process::Command::new(daemon_exe)
        .env("PLUME_SOCKET", path)
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .spawn()
        .with_context(|| format!("無法啟動 {}", daemon_exe.display()))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match connect(path, client) {
            Ok(c) => return Ok(c),
            Err(e) if Instant::now() >= deadline => {
                return Err(e.context("plumed 啟動後 5 秒內沒有回應"));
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
        .with_context(|| format!("無法建立 {}", dir.display()))?;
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
            .context("寫入 plumed 失敗")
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
                    serde_json::from_slice(bytes).context("plumed 送來無法解析的控制訊息")?;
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
            let n = self.stream.read(&mut buf).context("讀取 plumed 失敗")?;
            if n == 0 {
                bail!("plumed 關閉了連線");
            }
            self.decoder.push(&buf[..n]);
        }
    }
}

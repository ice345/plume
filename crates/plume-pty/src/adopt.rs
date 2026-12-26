//! 把執行中的 PTY 交給換上來的新程式（plumed 更新自己、不結束終端裡的程式）。
//!
//! plumed 用 `exec` 換成新版：程序還是同一個，所以終端裡的程式仍然是它的子程序、收得到結束碼；
//! 主控端的檔案描述元留著不關（平常是 close-on-exec），新的程式用號碼接手（[`crate::Pty::adopt`]）。
//!
//! 換之前要讓讀取執行緒停在兩次讀取之間：讀走卻還沒畫進快照的輸出，換了之後就沒有了。
//! 沒讀的留在核心的緩衝區裡，新的程式接著讀。

use std::cell::Cell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, Instant};

use portable_pty::{Child, ChildKiller, ExitStatus, MasterPty, PtySize};

/// 要停下來時，先把已經到的輸出讀完；一直有輸出的程式最多讀這麼久。
const DRAIN: Duration = Duration::from_millis(100);

/// `fd` 要不要留給 `exec` 之後的程式。
pub fn keep_across_exec(fd: RawFd, keep: bool) -> io::Result<()> {
    // SAFETY：F_GETFD、F_SETFD 只讀寫描述元的旗標；描述元不存在時回 -1。
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        let flags = if keep {
            flags & !libc::FD_CLOEXEC
        } else {
            flags | libc::FD_CLOEXEC
        };
        if libc::fcntl(fd, libc::F_SETFD, flags) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// 複製一份描述元（close-on-exec）。
fn dup(fd: RawFd) -> io::Result<OwnedFd> {
    // SAFETY：F_DUPFD_CLOEXEC 回傳新的描述元，歸這裡所有。
    unsafe {
        let new = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3);
        if new < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(new))
    }
}

/// 讀端與叫它停的人共用的。
#[derive(Default)]
struct Gate {
    asked: AtomicBool,
    /// 正在讀的執行緒；停下來或丟掉讀端時清掉，不會對著已經結束的執行緒送訊號。
    thread: Mutex<Option<libc::pthread_t>>,
}

impl Gate {
    fn thread(&self) -> MutexGuard<'_, Option<libc::pthread_t>> {
        self.thread.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 叫讀端停下來用的那一頭。
pub(crate) struct Stop(Arc<Gate>);

impl Stop {
    /// 叫讀端停，等到它停下來（最多 1 秒）。
    ///
    /// 讀端停在阻塞的 `read` 裡：用訊號讓它回 `EINTR`。訊號可能剛好落在它看過 `asked`、還沒進 `read`
    /// 的那一刻，所以重複送到它停為止。用 SIGURG：預設就是忽略，沒有人靠它。
    pub(crate) fn ask(&self) {
        static HANDLER: Once = Once::new();
        extern "C" fn nothing(_: libc::c_int) {}
        HANDLER.call_once(|| {
            // SAFETY：全零的 sigaction 是合法的值；處理函式什麼都不做，在任何時刻都安全。
            // 不設 SA_RESTART：設了 `read` 會自己重來，叫不醒。
            unsafe {
                let mut act: libc::sigaction = std::mem::zeroed();
                act.sa_sigaction = nothing as extern "C" fn(libc::c_int) as usize;
                libc::sigemptyset(&raw mut act.sa_mask);
                libc::sigaction(libc::SIGURG, &raw const act, std::ptr::null_mut());
            }
        });
        self.0.asked.store(true, Ordering::Release);
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            {
                let thread = self.0.thread();
                let Some(t) = *thread else { return };
                // SAFETY：執行緒還在（結束前會先把自己清掉，而我們拿著鎖）。
                unsafe { libc::pthread_kill(t, libc::SIGURG) };
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// PTY 的讀端，可以從別的執行緒叫它停（[`crate::Pty::pause`]）：停下來時回 `WouldBlock`。
///
/// 平常就是一個阻塞的 `read`。每讀一次都先 `poll`（或改成非阻塞）的話，大量輸出時吞吐少一成多：
/// macOS 的 PTY 一次只給 1 KB。
pub(crate) struct Reader {
    file: File,
    gate: Arc<Gate>,
    /// 記在 `gate` 裡的執行緒。
    thread: Option<libc::pthread_t>,
    leaving: Option<Instant>,
}

impl Reader {
    /// 讀端，與叫它停下來用的那一頭。
    pub(crate) fn new(master: RawFd) -> io::Result<(Self, Stop)> {
        let gate = Arc::new(Gate::default());
        Ok((
            Self {
                file: File::from(dup(master)?),
                gate: gate.clone(),
                thread: None,
                leaving: None,
            },
            Stop(gate),
        ))
    }

    /// 現在就有東西可以讀。
    fn ready(&self) -> bool {
        let mut fd = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY：一個有效的 pollfd。
        unsafe { libc::poll(&raw mut fd, 1, 0) > 0 }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        *self.gate.thread() = None;
    }
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY：沒有前置條件。
        let me = unsafe { libc::pthread_self() };
        if self.thread != Some(me) {
            // 先記下自己再看 `asked`：叫停的人要嘛看得到這個執行緒，要嘛我們看得到它叫停了。
            self.thread = Some(me);
            *self.gate.thread() = Some(me);
        }
        loop {
            if self.gate.asked.load(Ordering::Acquire) {
                let until = *self.leaving.get_or_insert_with(|| Instant::now() + DRAIN);
                if Instant::now() >= until || !self.ready() {
                    *self.gate.thread() = None;
                    return Err(io::ErrorKind::WouldBlock.into());
                }
            }
            match self.file.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                // Linux：另一端都關了。
                Err(e) if e.raw_os_error() == Some(libc::EIO) => return Ok(0),
                r => return r,
            }
        }
    }
}

/// 接手的主控端。
pub(crate) struct Master {
    fd: OwnedFd,
    took_writer: Cell<bool>,
}

impl Master {
    pub(crate) fn new(fd: OwnedFd) -> Self {
        Self {
            fd,
            took_writer: Cell::new(false),
        }
    }
}

impl MasterPty for Master {
    fn resize(&self, size: PtySize) -> anyhow::Result<()> {
        let ws = libc::winsize {
            ws_row: size.rows,
            ws_col: size.cols,
            ws_xpixel: size.pixel_width,
            ws_ypixel: size.pixel_height,
        };
        // SAFETY：ws 在呼叫期間有效。
        if unsafe { libc::ioctl(self.fd.as_raw_fd(), libc::TIOCSWINSZ as _, &raw const ws) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }

    fn get_size(&self) -> anyhow::Result<PtySize> {
        // SAFETY：winsize 全零是合法的值；ioctl 只寫進它。
        let ws = unsafe {
            let mut ws: libc::winsize = std::mem::zeroed();
            if libc::ioctl(self.fd.as_raw_fd(), libc::TIOCGWINSZ as _, &raw mut ws) != 0 {
                return Err(io::Error::last_os_error().into());
            }
            ws
        };
        Ok(PtySize {
            rows: ws.ws_row,
            cols: ws.ws_col,
            pixel_width: ws.ws_xpixel,
            pixel_height: ws.ws_ypixel,
        })
    }

    fn try_clone_reader(&self) -> anyhow::Result<Box<dyn Read + Send>> {
        Ok(Box::new(Reader::new(self.fd.as_raw_fd())?.0))
    }

    fn take_writer(&self) -> anyhow::Result<Box<dyn Write + Send>> {
        if self.took_writer.replace(true) {
            anyhow::bail!("cannot take writer more than once");
        }
        Ok(Box::new(File::from(dup(self.fd.as_raw_fd())?)))
    }

    fn process_group_leader(&self) -> Option<libc::pid_t> {
        // SAFETY：只讀取終端的前景程序群組。
        Some(unsafe { libc::tcgetpgrp(self.fd.as_raw_fd()) }).filter(|&p| p > 0)
    }

    fn as_raw_fd(&self) -> Option<RawFd> {
        Some(self.fd.as_raw_fd())
    }

    fn tty_name(&self) -> Option<PathBuf> {
        None
    }
}

/// 接手的子程序：`exec` 之前就是這個程序的子程序，用 pid 等它。
#[derive(Debug)]
pub(crate) struct Adopted {
    pid: libc::pid_t,
    /// 已經收過結束碼（只能收一次）。
    status: Option<ExitStatus>,
}

impl Adopted {
    /// 不是這個程序的子程序時是錯誤。
    pub(crate) fn new(pid: u32) -> io::Result<Self> {
        let mut c = Self {
            pid: pid as libc::pid_t,
            status: None,
        };
        c.reap(libc::WNOHANG)?;
        Ok(c)
    }

    fn reap(&mut self, options: libc::c_int) -> io::Result<Option<ExitStatus>> {
        if self.status.is_some() {
            return Ok(self.status.clone());
        }
        let mut raw = 0;
        loop {
            // SAFETY：raw 可寫；pid 是自己的子程序（不是就回 -1）。
            match unsafe { libc::waitpid(self.pid, &raw mut raw, options) } {
                0 => return Ok(None),
                n if n > 0 => {
                    self.status = Some(std::process::ExitStatus::from_raw(raw).into());
                    return Ok(self.status.clone());
                }
                _ => {
                    let e = io::Error::last_os_error();
                    if e.kind() != io::ErrorKind::Interrupted {
                        return Err(e);
                    }
                }
            }
        }
    }

    fn signal(&self, sig: libc::c_int) -> io::Result<()> {
        // SAFETY：還沒收過結束碼，這個 pid 不會被別的程序拿去用。
        if unsafe { libc::kill(self.pid, sig) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Child for Adopted {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.reap(libc::WNOHANG)
    }

    fn wait(&mut self) -> io::Result<ExitStatus> {
        self.reap(0)?
            .ok_or_else(|| io::Error::other("waitpid returned nothing"))
    }

    fn process_id(&self) -> Option<u32> {
        Some(self.pid as u32)
    }
}

impl ChildKiller for Adopted {
    /// 和 portable-pty 一樣：先 SIGHUP，給它一點時間收拾，還在就 SIGKILL。
    fn kill(&mut self) -> io::Result<()> {
        if self.status.is_some() {
            return Ok(());
        }
        self.signal(libc::SIGHUP)?;
        for attempt in 0..5 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(50));
            }
            if let Ok(Some(_)) = self.try_wait() {
                return Ok(());
            }
        }
        self.signal(libc::SIGKILL)
    }

    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(Self {
            pid: self.pid,
            status: self.status.clone(),
        })
    }
}

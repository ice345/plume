//! PTY 封裝。macOS 走 openpty，Windows 走 ConPTY（Win10 1809+），都經由 `portable-pty`。
//!
//! 讀端單獨交還給呼叫端：daemon 會在專屬執行緒上阻塞讀取，再把位元組送進序號器與權威引擎。
//!
//! Windows（ConPTY）和 Unix 有兩個不同，呼叫端要處理：
//! - 啟動時 ConPTY 會送出游標位置查詢 `ESC[6n`，**收到回覆前不會往下跑**（portable-pty 開了
//!   `PSEUDOCONSOLE_INHERIT_CURSOR`）。daemon 的終端引擎會自動回覆；直接用 PTY 的程式要自己回。
//! - 子進程結束時讀端**不會**收到 EOF，要等 pseudoconsole 關閉。發現子進程結束（[`Pty::try_wait`]）
//!   之後呼叫 [`Pty::close`]，讀端吐完剩下的輸出就會收到 EOF。

#[cfg(unix)]
mod adopt;
#[cfg(unix)]
pub use adopt::keep_across_exec;

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use plume_proto::GridSize;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

/// 要在 PTY 裡啟動的程式。
#[derive(Debug, Clone)]
pub struct Spawn {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(OsString, OsString)>,
}

impl Spawn {
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: None,
            env: Vec::new(),
        }
    }

    pub fn arg(mut self, a: impl Into<OsString>) -> Self {
        self.args.push(a.into());
        self
    }

    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    pub fn env(mut self, k: impl Into<OsString>, v: impl Into<OsString>) -> Self {
        self.env.push((k.into(), v.into()));
        self
    }

    /// 使用者的登入 shell：Unix 讀 `$SHELL`（預設 `/bin/zsh`）；Windows 用 `pwsh.exe`，沒有就 `cmd.exe`。
    pub fn login_shell() -> Self {
        #[cfg(unix)]
        {
            let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
            Self::new(shell).arg("-l")
        }
        #[cfg(windows)]
        {
            let pwsh = std::env::var_os("ProgramFiles").map(|p| {
                PathBuf::from(p)
                    .join("PowerShell")
                    .join("7")
                    .join("pwsh.exe")
            });
            match pwsh {
                Some(p) if p.exists() => Self::new(p.into_os_string()).arg("-NoLogo"),
                _ => Self::new("cmd.exe"),
            }
        }
    }
}

/// 一個執行中的 PTY 會話（不含讀端）。
pub struct Pty {
    /// `None`：已經 [`Pty::close`]。
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    child: Box<dyn Child + Send + Sync>,
    size: GridSize,
    /// 叫讀端停下來（見 [`adopt::Reader`]）。
    #[cfg(unix)]
    stop: Option<adopt::Stop>,
}

impl std::fmt::Debug for Pty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pty")
            .field("pid", &self.child.process_id())
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

fn pty_size(size: GridSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// 環境裡沒有 locale 時給終端程式的 LANG。
///
/// 從 Finder 或 Dock 開的 App 沒有 LANG，終端裡的程式會跑在 C locale，中文顯示成位元組碼。
/// 和 Terminal.app、Ghostty 一樣照系統的語言與地區補一個 UTF-8 的 locale；讀不到或系統沒有
/// 這個 locale 就用 en_US.UTF-8。
#[cfg(target_os = "macos")]
fn default_lang() -> &'static str {
    static LANG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LANG.get_or_init(|| {
        std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
            .ok()
            .and_then(|o| locale_name(String::from_utf8_lossy(&o.stdout).trim()))
            .map(|l| format!("{l}.UTF-8"))
            .filter(|l| std::path::Path::new("/usr/share/locale").join(l).is_dir())
            .unwrap_or_else(|| "en_US.UTF-8".into())
    })
}

/// macOS 的 AppleLocale（`en_US@rg=twzzzz`、`zh-Hant_TW`）→ POSIX 的 `語言_地區`；沒有地區就 None。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn locale_name(apple: &str) -> Option<String> {
    let base = apple.split('@').next()?;
    let (lang_part, region) = base.rsplit_once('_')?;
    let lang = lang_part.split('-').next()?;
    let ok = |s: &str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphabetic())
    };
    (ok(lang, 2..=3) && ok(region, 2..=2)).then(|| format!("{lang}_{region}"))
}

impl Pty {
    /// 啟動程式，回傳 PTY 與它的讀端。
    pub fn spawn(spec: &Spawn, size: GridSize) -> Result<(Pty, Box<dyn Read + Send>)> {
        let pair = native_pty_system()
            .openpty(pty_size(size))
            .context("openpty")?;
        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(&spec.args);
        if let Some(dir) = &spec.cwd {
            cmd.cwd(dir);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "Plume");
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        #[cfg(target_os = "macos")]
        if ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .all(|k| cmd.get_env(k).is_none_or(|v| v.is_empty()))
        {
            cmd.env("LANG", default_lang());
        }
        let child = pair
            .slave
            .spawn_command(cmd)
            .with_context(|| format!("spawn {:?}", spec.program))?;
        // 子進程已持有 slave 端；這裡關掉自己的副本，子進程結束時讀端才會收到 EOF。
        drop(pair.slave);
        let writer = pair.master.take_writer().context("take pty writer")?;
        let mut pty = Pty {
            master: Some(pair.master),
            writer: Some(writer),
            child,
            size,
            #[cfg(unix)]
            stop: None,
        };
        let reader = pty.reader()?;
        Ok((pty, reader))
    }

    /// 新的讀端。原來的要先停了（[`Pty::pause`]）才拿：兩個一起讀，輸出會分成兩半。
    pub fn reader(&mut self) -> Result<Box<dyn Read + Send>> {
        let master = self.master.as_ref().context("pty is closed")?;
        #[cfg(unix)]
        {
            let fd = master.as_raw_fd().context("pty has no descriptor")?;
            let (reader, stop) = adopt::Reader::new(fd).context("clone pty reader")?;
            self.stop = Some(stop);
            Ok(Box::new(reader))
        }
        #[cfg(not(unix))]
        {
            master.try_clone_reader().context("clone pty reader")
        }
    }

    /// 叫讀端停，等它停下來：把已經到的輸出讀完（最多 0.1 秒），之後 `read` 回 `WouldBlock`。
    #[cfg(unix)]
    pub fn pause(&mut self) {
        if let Some(s) = &self.stop {
            s.ask();
        }
    }

    /// 主控端的描述元與子程序，交給 `exec` 之後的程式用（[`Pty::adopt`]）。
    #[cfg(unix)]
    pub fn handle(&self) -> Option<(std::os::fd::RawFd, u32)> {
        Some((self.master.as_ref()?.as_raw_fd()?, self.pid()?))
    }

    /// 接手 `exec` 之前開著的 PTY（[`Pty::handle`] 的號碼）。
    ///
    /// # Safety
    ///
    /// `fd` 必須是開著的 PTY 主控端，而且沒有別人在用：之後由回傳的 [`Pty`] 關閉。
    #[cfg(unix)]
    pub unsafe fn adopt(
        fd: std::os::fd::RawFd,
        pid: u32,
        size: GridSize,
    ) -> Result<(Pty, Box<dyn Read + Send>)> {
        use std::os::fd::FromRawFd;
        keep_across_exec(fd, false).context("adopt pty")?;
        // SAFETY：呼叫端保證 fd 是開著的、歸我們所有。
        let master = adopt::Master::new(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) });
        let child = adopt::Adopted::new(pid).with_context(|| format!("adopt process {pid}"))?;
        let master: Box<dyn MasterPty + Send> = Box::new(master);
        let writer = master.take_writer().context("take pty writer")?;
        let mut pty = Pty {
            master: Some(master),
            writer: Some(writer),
            child: Box::new(child),
            size,
            stop: None,
        };
        let reader = pty.reader()?;
        Ok((pty, reader))
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.process_id()
    }

    /// 終端前景的程序：shell 跑命令時是那個命令，回到提示字元時是 shell 自己。
    /// 通常是前景程序群組的領頭程序；但沒有工作控制的 shell（`zsh -l -c 'claude --resume …; exec zsh -l'`）
    /// 跑命令時不換群組，領頭的還是 shell：這時是它在同一群組裡的子程序（最新的那個）。
    /// Windows 沒有這個概念，回 None。
    pub fn foreground(&self) -> Option<u32> {
        #[cfg(unix)]
        {
            let leader = self
                .master
                .as_ref()?
                .process_group_leader()
                .filter(|&p| p > 0)? as u32;
            if process_name(leader).is_some_and(|n| SHELLS.contains(&n.as_str()))
                && let Some(child) = group_child(leader)
            {
                return Some(child);
            }
            Some(leader)
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    /// 寫入鍵盤輸入（已由終端引擎編碼過的位元組）。
    pub fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        let w = self.writer.as_mut().context("pty is closed")?;
        w.write_all(bytes)?;
        w.flush()?;
        Ok(())
    }

    pub fn resize(&mut self, size: GridSize) -> Result<()> {
        if size != self.size {
            let m = self.master.as_ref().context("pty is closed")?;
            m.resize(pty_size(size)).context("resize pty")?;
            self.size = size;
        }
        Ok(())
    }

    /// 關掉主控端與寫端。Windows 上這會關閉 pseudoconsole，讀端吐完剩下的輸出後收到 EOF。
    /// Unix 上讀端持有自己的檔案描述元，不受影響（子進程結束時本來就會收到 EOF）。
    pub fn close(&mut self) {
        self.writer = None;
        self.master = None;
    }

    pub fn is_closed(&self) -> bool {
        self.master.is_none()
    }

    /// 子進程已結束則回傳結束碼（被訊號結束時照 shell 的慣例是 128 + 訊號編號）。
    pub fn try_wait(&mut self) -> Result<Option<i32>> {
        Ok(self.child.try_wait()?.map(|s| exit_code(&s)))
    }

    pub fn wait(&mut self) -> Result<i32> {
        Ok(exit_code(&self.child.wait()?))
    }

    pub fn kill(&mut self) -> Result<()> {
        self.child.kill()?;
        Ok(())
    }
}

/// 常見的 shell（程序名）。
pub const SHELLS: &[&str] = &["sh", "bash", "zsh", "fish", "dash", "ksh"];

/// `leader` 在自己的程序群組裡的子程序（有好幾個時取最新的）。
#[cfg(unix)]
fn group_child(leader: u32) -> Option<u32> {
    let children: Vec<u32> = {
        #[cfg(target_os = "macos")]
        {
            let mut buf = [0 as libc::pid_t; 64];
            // SAFETY：buf 可寫、長度以位元組計；回傳寫入的程序數（-1 是錯誤）。
            let n = unsafe {
                libc::proc_listchildpids(
                    leader as libc::pid_t,
                    buf.as_mut_ptr().cast(),
                    std::mem::size_of_val(&buf) as libc::c_int,
                )
            };
            let n = usize::try_from(n).ok()?.min(buf.len());
            buf[..n].iter().map(|&p| p as u32).collect()
        }
        #[cfg(not(target_os = "macos"))]
        {
            std::fs::read_to_string(format!("/proc/{leader}/task/{leader}/children"))
                .ok()?
                .split_whitespace()
                .filter_map(|p| p.parse().ok())
                .collect()
        }
    };
    children
        .into_iter()
        .filter(|&c| c > 0)
        // SAFETY：getpgid 只讀取程序資訊；程序已不在時回 -1。
        .filter(|&c| unsafe { libc::getpgid(c as libc::pid_t) } == leader as libc::pid_t)
        .max()
}

/// 程序目前的工作目錄（macOS：`proc_pidinfo`；Linux：`/proc/PID/cwd`）。拿不到（程序不在、不是自己的）是 None。
pub fn process_cwd(pid: u32) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        // SAFETY：info 可寫、大小正確；成功時回傳寫入的位元組數。
        let n = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                (&mut info as *mut libc::proc_vnodepathinfo).cast(),
                size,
            )
        };
        if n != size {
            return None;
        }
        // vip_path 是 MAXPATHLEN 個 c_char（libc 寫成 32×32），以 NUL 結尾。
        let raw: &[libc::c_char] = info.pvi_cdir.vip_path.as_flattened();
        let bytes: Vec<u8> = raw
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        use std::os::unix::ffi::OsStringExt;
        (!bytes.is_empty()).then(|| std::ffi::OsString::from_vec(bytes).into())
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

/// 程序的父程序（macOS：`proc_pidinfo` 的 BSD 資訊；Linux：`/proc/PID/stat` 第 4 欄）。
/// 拿不到（程序不在、不是自己的）是 None。
pub fn process_parent(pid: u32) -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY：info 可寫、大小正確；成功時回傳寫入的位元組數。
        let n = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                libc::PROC_PIDTBSDINFO,
                0,
                (&mut info as *mut libc::proc_bsdinfo).cast(),
                size,
            )
        };
        (n == size).then_some(info.pbi_ppid)
    }
    #[cfg(target_os = "linux")]
    {
        // 「pid (comm) state ppid …」：comm 可能有空白與括號，從最後一個「)」之後數。
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rest = &stat[stat.rfind(')')? + 1..];
        rest.split_whitespace().nth(1)?.parse().ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

/// 程序的名字（macOS：核心記的執行檔名，最多 32 個位元組；Linux：`/proc/PID/comm`）。
pub fn process_name(pid: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let mut buf = [0u8; 64];
        // SAFETY：buf 可寫、長度正確；proc_name 最多寫入 buffersize 個位元組，回傳寫入的長度。
        let n = unsafe {
            libc::proc_name(
                pid as libc::c_int,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
            )
        };
        (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|s| s.trim_end().to_owned())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

/// portable-pty 把被訊號結束的子進程記成結束碼 1 加上 `strsignal(n)` 的名稱；
/// 用同一個函式找回 n，回報 128 + n（和 shell 的 `$?` 一樣）。
fn exit_code(status: &portable_pty::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(name) = status.signal() {
        for n in 1..65 {
            // SAFETY: strsignal 回傳指向以 NUL 結尾字串的指標（可能是執行緒自己的暫存區），
            // 在下一次呼叫前有效；這裡立刻比對完。
            let p = unsafe { libc::strsignal(n) };
            if !p.is_null() && unsafe { std::ffi::CStr::from_ptr(p) }.to_bytes() == name.as_bytes()
            {
                return 128 + n;
            }
        }
    }
    status.exit_code() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_locales_become_posix_names() {
        assert_eq!(locale_name("en_US").as_deref(), Some("en_US"));
        assert_eq!(locale_name("en_US@rg=twzzzz").as_deref(), Some("en_US"));
        assert_eq!(locale_name("zh-Hant_TW").as_deref(), Some("zh_TW"));
        assert_eq!(locale_name("zh_TW").as_deref(), Some("zh_TW"));
        assert_eq!(locale_name("ja"), None);
        assert_eq!(locale_name(""), None);
        assert_eq!(locale_name("en_001"), None);
    }

    /// 環境裡沒有 locale（從 Finder 開的 App）：終端程式拿到 UTF-8 的 LANG；有的話不動。
    #[cfg(target_os = "macos")]
    #[test]
    fn programs_get_a_utf8_lang_when_none_is_set() {
        let run = |env: &[(&str, &str)]| {
            let mut spec = Spawn::new("/bin/sh")
                .arg("-c")
                .arg("printf '%s|%s' \"$LANG\" \"$LC_ALL\"");
            for (k, v) in env {
                spec = spec.env(*k, *v);
            }
            let (mut pty, mut reader) = Pty::spawn(&spec, GridSize::new(80, 24)).unwrap();
            let mut out = Vec::new();
            let _ = reader.read_to_end(&mut out);
            pty.wait().unwrap();
            String::from_utf8_lossy(&out).into_owned()
        };
        // 測試程序自己可能有 LANG：用空值蓋掉，模擬沒有 locale。
        let got = run(&[("LANG", ""), ("LC_ALL", ""), ("LC_CTYPE", "")]);
        assert!(got.contains(".UTF-8|"), "{got}");
        let got = run(&[("LANG", "fr_FR.UTF-8")]);
        assert!(got.starts_with("fr_FR.UTF-8|"), "{got}");
    }

    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 跑到結束，回傳輸出與結束碼。照 daemon 的做法：回覆 ConPTY 的游標查詢、
    /// 子進程結束就關掉 PTY（Windows 上讀端這時才會 EOF）。最多等 30 秒。
    fn run(spec: Spawn) -> (String, i32) {
        let (mut pty, mut reader) = Pty::spawn(&spec, GridSize::new(97, 31)).unwrap();
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            // macOS 在 slave 關閉後回 EIO，視同 EOF。
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut out = Vec::new();
        let mut code = None;
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(chunk) => {
                    if chunk.windows(4).any(|w| w == b"\x1b[6n") {
                        let _ = pty.write_all(b"\x1b[1;1R");
                    }
                    out.extend_from_slice(&chunk);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if code.is_none()
                && let Some(c) = pty.try_wait().unwrap()
            {
                code = Some(c);
                pty.close();
            }
            assert!(
                Instant::now() < deadline,
                "timed out (exit {code:?}); output so far: {:?}",
                String::from_utf8_lossy(&out)
            );
        }
        let code = code.unwrap_or_else(|| pty.wait().unwrap());
        (String::from_utf8_lossy(&out).into_owned(), code)
    }

    #[test]
    fn runs_a_program_and_reports_exit_code() {
        #[cfg(unix)]
        let spec = Spawn::new("/bin/sh")
            .arg("-c")
            .arg("printf 'cols=%s\\n' \"$(tput cols)\"; printf 'term=%s\\n' \"$TERM\"; exit 3");
        #[cfg(windows)]
        let spec = Spawn::new("cmd.exe")
            .arg("/c")
            .arg("echo term=%TERM%& exit /b 3");
        let (out, code) = run(spec);
        assert!(out.contains("term=xterm-256color"), "{out:?}");
        #[cfg(unix)]
        assert!(out.contains("cols=97"), "{out:?}");
        assert_eq!(code, 3);
    }

    /// 互動 shell 跑命令時，前景換成那個命令；命令結束回到 shell。
    #[cfg(unix)]
    #[test]
    fn foreground_follows_job_control() {
        let spec = Spawn::new("/bin/sh")
            .arg("-i")
            .env("PS1", "$ ")
            .env("ENV", "");
        let (mut pty, mut reader) = Pty::spawn(&spec, GridSize::new(80, 24)).unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while matches!(reader.read(&mut buf), Ok(n) if n > 0) {}
        });
        let shell = pty.pid().unwrap();
        let wait_for = |pty: &Pty, want: &dyn Fn(Option<u32>) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let fg = pty.foreground();
                if want(fg) {
                    return fg;
                }
                assert!(Instant::now() < deadline, "foreground stayed {fg:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait_for(&pty, &|fg| fg == Some(shell));
        pty.write_all(b"sleep 30\n").unwrap();
        let fg = wait_for(&pty, &|fg| fg.is_some_and(|p| p != shell)).unwrap();
        assert_eq!(process_name(fg).as_deref(), Some("sleep"));
        assert!(process_name(shell).is_some_and(|n| n.contains("sh")));
        pty.write_all(b"\x03").unwrap();
        wait_for(&pty, &|fg| fg == Some(shell));
        pty.kill().unwrap();
        pty.wait().unwrap();
    }

    /// 沒有工作控制的 shell（`sh -c '…; …'`）跑命令時前景群組不變：前景是 shell 在群組裡的子程序，
    /// 它結束後回到 shell。接回代理用的就是這種 shell。
    #[cfg(unix)]
    #[test]
    fn foreground_sees_through_a_shell_without_job_control() {
        let spec = Spawn::new("/bin/sh")
            .arg("-c")
            .arg("sleep 1; exec sleep 30");
        let (mut pty, mut reader) = Pty::spawn(&spec, GridSize::new(80, 24)).unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while matches!(reader.read(&mut buf), Ok(n) if n > 0) {}
        });
        let shell = pty.pid().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let fg = loop {
            let fg = pty.foreground();
            if fg.is_some_and(|p| p != shell) {
                break fg.unwrap();
            }
            assert!(Instant::now() < deadline, "foreground stayed {fg:?}");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(process_name(fg).as_deref(), Some("sleep"));
        // 第一個 sleep 結束後，shell 自己 exec 成第二個 sleep：前景就是它（領頭的，pid 不變）。
        let deadline = Instant::now() + Duration::from_secs(5);
        while pty.foreground() != Some(shell) {
            assert!(Instant::now() < deadline, "never came back to the leader");
            std::thread::sleep(Duration::from_millis(20));
        }
        pty.kill().unwrap();
        pty.wait().unwrap();
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn reads_the_working_directory_of_a_process() {
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        let got = process_cwd(std::process::id())
            .unwrap()
            .canonicalize()
            .unwrap();
        assert_eq!(got, here);
        assert_eq!(process_cwd(u32::MAX - 1), None);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn reads_the_parent_of_a_process() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        assert_eq!(process_parent(child.id()), Some(std::process::id()));
        assert_eq!(
            process_parent(std::process::id()),
            Some(std::os::unix::process::parent_id())
        );
        assert_eq!(process_parent(u32::MAX - 1), None);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn resize_reaches_the_child() {
        let spec = Spawn::new("/bin/sh")
            .arg("-c")
            .arg("sleep 0.4; stty size; tput cols");
        let (mut pty, mut reader) = Pty::spawn(&spec, GridSize::new(60, 10)).unwrap();
        let t = std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = reader.read_to_end(&mut out);
            out
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        pty.resize(GridSize::new(72, 12)).unwrap();
        pty.wait().unwrap();
        drop(pty);
        let out = String::from_utf8_lossy(&t.join().unwrap()).into_owned();
        assert!(out.contains("12 72"), "stty size: {out:?}");
        assert!(
            out.contains("\n72") || out.contains("\r\n72"),
            "tput cols: {out:?}"
        );
    }
}

#[cfg(all(test, unix))]
mod signal_tests {
    use super::*;

    /// 被訊號結束：回報 128 + 訊號編號，和 shell 一樣。
    #[test]
    fn a_signalled_child_reports_128_plus_the_signal() {
        let spec = Spawn::new("/bin/sh")
            .arg("-c")
            .arg("kill -TERM $$; sleep 5");
        let (mut pty, _reader) = Pty::spawn(&spec, GridSize::new(40, 5)).unwrap();
        assert_eq!(pty.wait().unwrap(), 128 + libc::SIGTERM);

        let spec = Spawn::new("/bin/sleep").arg("5");
        let (mut pty, _reader) = Pty::spawn(&spec, GridSize::new(40, 5)).unwrap();
        pty.kill().unwrap();
        let code = pty.wait().unwrap();
        assert!(code > 128, "killed child reported {code}");
    }

    /// 貼上一大段、程式過一陣子才開始讀：一個位元組都不少。
    #[cfg(unix)]
    #[test]
    fn a_large_write_waits_for_a_slow_reader() {
        let (mut pty, mut reader) = Pty::spawn(
            &Spawn::new("/bin/sh").arg("-c").arg(
                "stty raw -echo; echo go; sleep 0.3; head -c 300000 | cksum; echo end; sleep 0.1",
            ),
            GridSize::new(80, 24),
        )
        .unwrap();
        let out = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let seen = out.clone();
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                seen.lock()
                    .unwrap()
                    .push_str(&String::from_utf8_lossy(&buf[..n]));
            }
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !out.lock().unwrap().contains("go") {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let data: Vec<u8> = (0..300_000u32).map(|i| b'a' + (i % 23) as u8).collect();
        pty.write_all(&data).unwrap();
        assert_eq!(pty.wait().unwrap(), 0);
        t.join().unwrap();
        let mut cksum = std::process::Command::new("cksum")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut cksum.stdin.take().unwrap(), &data).unwrap();
        let want = String::from_utf8(cksum.wait_with_output().unwrap().stdout).unwrap();
        let out = out.lock().unwrap().clone();
        let words = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        assert!(
            words(&out).windows(2).any(|w| w == words(&want)),
            "{out} vs {want}"
        );
    }
}

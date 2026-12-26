//! `plumed`：Plume 的常駐程序。通常由 GUI 或 CLI 在需要時自動啟動。
//!
//! 用法：
//!
//! ```text
//! plumed [--version]
//! plumed launchagent print|install|uninstall|status   # macOS：登入時啟動、當掉自動重啟
//! ```
//!
//! socket 位置見 `plume_ipc::socket_path`（`PLUME_SOCKET` 可覆蓋）。log 層級由 `PLUME_LOG` 決定（預設 info）。

const USAGE: &str = "\
plumed — Plume 的常駐程序：持有所有終端，GUI 與 plume 命令列都是它的客戶端。
通常不用自己啟動：Plume 或 plume 命令需要時會在背景啟動它。

  plumed                                      在前景跑（socket 見下面）
  plumed --version                            版本
  plumed launchagent print                    印出 LaunchAgent 的 plist（macOS）
  plumed launchagent install                  登入時啟動、當掉自動重啟
  plumed launchagent uninstall                拿掉 LaunchAgent
  plumed launchagent status                   LaunchAgent 裝了沒、在不在跑

環境變數：
  PLUME_SOCKET    socket 的位置（預設 ~/Library/Application Support/Plume/plumed.sock）；
                  資料庫 plume.db、log plumed.log、審計日誌 audit.log 都在它旁邊
  PLUME_LOG       log 層級：error、warn、info（預設）、debug
  PLUME_RECORD    hook 改變代理狀態時錄下畫面樣本的目錄（標註黃金測試用）
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // 錯誤訊息與交給代理的文字照介面語言（設定檔改了會在下一個呼叫時重新決定）。
    plume_config::apply_language();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("plumed {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return;
    }
    // 舊的 plumed 換成這個之前先問接不接得住。
    #[cfg(unix)]
    if args.first().is_some_and(|a| a == "--handover-format") {
        println!("{}", plume_daemon::HANDOVER_FORMAT);
        return;
    }
    let handover = args
        .first()
        .and_then(|a| a.strip_prefix("--handover="))
        .and_then(|n| n.parse::<i32>().ok());
    if let Some(a) = args.first()
        && a != "launchagent"
        && handover.is_none()
    {
        eprint!("plumed：不認得的參數 {a}\n\n{USAGE}");
        std::process::exit(2);
    }
    if args.first().map(String::as_str) == Some("launchagent") {
        #[cfg(target_os = "macos")]
        std::process::exit(launchagent(args.get(1).map(String::as_str)));
        #[cfg(not(target_os = "macos"))]
        {
            eprintln!("plumed launchagent 只在 macOS 上有");
            std::process::exit(2);
        }
    }
    init_log();
    #[cfg(unix)]
    std::process::exit(unix::run(handover));
    #[cfg(not(unix))]
    {
        let _ = handover;
        eprintln!("plumed：Windows 版在 M2-07（named pipe）");
        std::process::exit(2);
    }
}

#[cfg(unix)]
mod unix {
    use plume_daemon::{BindError, Daemon};

    /// 清掉繼承來的訊號遮罩；回傳原本被擋住的訊號。
    ///
    /// 子程序繼承啟動它的那個執行緒的訊號遮罩（std 的 posix_spawn 刻意不重設）。GUI 重連時在背景執行緒
    /// （macOS 是 GCD 的工作執行緒，擋住所有訊號）上啟動 plumed，plumed 就收不到 SIGTERM、SIGINT，
    /// 停不掉；它跑的 git 也會繼承。在建立任何執行緒之前清掉，之後的執行緒與子程序都從乾淨的遮罩開始。
    fn clear_signal_mask() -> Vec<i32> {
        // SAFETY：sigset_t 用 sigemptyset 初始化；pthread_sigmask 只讀寫這兩個集合。
        unsafe {
            let mut old: libc::sigset_t = std::mem::zeroed();
            let mut empty: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut old);
            libc::sigemptyset(&mut empty);
            libc::pthread_sigmask(libc::SIG_SETMASK, &empty, &mut old);
            (1..32)
                .filter(|s| libc::sigismember(&old, *s) == 1)
                .collect()
        }
    }

    /// `handover`：上一個 plumed 換成這個程式時留下的交接檔（見 `server/handover.rs`）。
    pub fn run(handover: Option<i32>) -> i32 {
        let blocked = clear_signal_mask();
        if !blocked.is_empty() {
            log::info!(
                "啟動時有 {} 個訊號被擋住（繼承自啟動 plumed 的執行緒），已解除",
                blocked.len()
            );
        }
        let path = plume_ipc::socket_path();
        plume_ipc::logfile::trim_stderr(&plume_ipc::sibling(&path, "plumed.log"));
        let bound = match handover {
            Some(fd) => Daemon::take_over(fd).map_err(BindError::from),
            None => Daemon::bind(&path),
        };
        let daemon = match bound {
            Ok(d) => d.follow_language().manifests(plume_config::manifests_dir()),
            Err(BindError::AlreadyRunning(p)) => {
                log::info!("plumed 已經在跑（{}），這個程序結束", p.display());
                return 0;
            }
            Err(e) => {
                log::error!("{e}");
                return 1;
            }
        };
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                log::error!("無法建立 tokio 執行環境：{e}");
                return 1;
            }
        };
        let result = rt.block_on(async {
            let stop = async {
                use tokio::signal::unix::{SignalKind, signal};
                let mut term = signal(SignalKind::terminate()).expect("SIGTERM");
                let mut int = signal(SignalKind::interrupt()).expect("SIGINT");
                tokio::select! {
                    _ = term.recv() => log::info!("收到 SIGTERM"),
                    _ = int.recv() => log::info!("收到 SIGINT"),
                }
            };
            daemon.serve(stop).await
        });
        match result {
            Ok(()) => 0,
            Err(e) => {
                log::error!("{e:#}");
                1
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn launchagent(cmd: Option<&str>) -> i32 {
    use plume_daemon::launchagent as la;
    let socket = plume_ipc::socket_path();
    let (plumed, dir) = match (std::env::current_exe(), la::agents_dir()) {
        (Ok(p), Ok(d)) => (p, d),
        (Err(e), _) => {
            eprintln!("找不到 plumed 自己的路徑：{e}");
            return 1;
        }
        (_, Err(e)) => {
            eprintln!("{e:#}");
            return 1;
        }
    };
    match cmd {
        Some("print") => {
            let custom = std::env::var_os("PLUME_SOCKET").is_some();
            let log = plume_ipc::sibling(&socket, "plumed.log");
            print!(
                "{}",
                la::plist(&plumed, &log, custom.then_some(socket.as_path()))
            );
            0
        }
        Some("install") => match la::install(&plumed, &dir, &socket, true) {
            Ok(p) => {
                println!(
                    "已安裝 {}：登入時啟動 plumed，當掉時自動重啟。",
                    p.display()
                );
                println!("移除：plumed launchagent uninstall");
                0
            }
            Err(e) => {
                eprintln!("plumed launchagent install：{e:#}");
                1
            }
        },
        Some("uninstall") => match la::uninstall(&dir, true) {
            Ok(true) => {
                println!(
                    "已移除 {}（plumed 與它的會話已結束）。",
                    la::plist_path(&dir).display()
                );
                0
            }
            Ok(false) => {
                println!("沒有安裝。");
                0
            }
            Err(e) => {
                eprintln!("plumed launchagent uninstall：{e:#}");
                1
            }
        },
        Some("status") => {
            let installed = la::plist_path(&dir).is_file();
            println!(
                "plist {}：{}；launchd：{}",
                la::plist_path(&dir).display(),
                if installed { "有" } else { "沒有" },
                if la::loaded() {
                    "已載入"
                } else {
                    "未載入"
                }
            );
            0
        }
        _ => {
            eprintln!("用法：plumed launchagent print|install|uninstall|status");
            2
        }
    }
}

struct StderrLog(log::LevelFilter);

impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= self.0
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            eprintln!("{secs} [{}] {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

fn init_log() {
    let level = std::env::var("PLUME_LOG")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(log::LevelFilter::Info);
    if log::set_boxed_logger(Box::new(StderrLog(level))).is_ok() {
        log::set_max_level(level);
    }
}

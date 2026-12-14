//! `plumed`：Plume 的常駐程序。通常由 GUI 或 CLI 在需要時自動啟動。
//!
//! 用法：`plumed [--version]`。socket 位置見 `plume_ipc::socket_path`（`PLUME_SOCKET` 可覆蓋）。
//! log 層級由 `PLUME_LOG` 決定（預設 info）。

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("plumed {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    init_log();
    #[cfg(unix)]
    std::process::exit(unix::run());
    #[cfg(not(unix))]
    {
        eprintln!("plumed：Windows 版在 M2-07（named pipe）");
        std::process::exit(2);
    }
}

#[cfg(unix)]
mod unix {
    use plume_daemon::{BindError, Daemon};

    pub fn run() -> i32 {
        let path = plume_ipc::socket_path();
        let daemon = match Daemon::bind(&path) {
            Ok(d) => d,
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

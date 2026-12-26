//! plumed：持有所有終端會話的常駐程序。
//!
//! GUI 與 CLI 都是它的客戶端（見 `plume-ipc`）。GUI 關掉後會話與代理繼續跑，下次打開再接回來。
//!
//! M2-01 是骨架：單實例、socket 權限、握手、ping、列出會話（目前是空的）、結束。
//! 會話管理在 M2-02 搬進來。

#[cfg(unix)]
mod draft;
#[cfg(unix)]
mod gitwatch;
#[cfg(target_os = "macos")]
pub mod launchagent;
#[cfg(unix)]
mod server;
#[cfg(unix)]
mod storage;
#[cfg(unix)]
pub use server::{BindError, Daemon, HANDOVER_FORMAT};

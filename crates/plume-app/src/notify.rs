//! 通知的送出端（M3-06）：Dock 徽章、Dock 圖示跳動、通知橫幅。
//!
//! 策略（什麼時候送）在 `plume_agents::notify`。這裡只管送到哪裡。
//!
//! `PLUME_NOTIFY`：
//! - `banner`（預設）：橫幅 + Dock。
//! - `dock`：只有 Dock 徽章與跳動。
//! - `log`：不送，寫進 log（測試、量測用）。
//! - `off`：都不送（徽章也不顯示）。
//!
//! 橫幅：通知中心（UNUserNotificationCenter）只給打包成 .app 的程式用；M5 打包前用
//! `osascript` 的 `display notification`（通知中心把它記在「工序指令編寫程式」名下，點了不會回到 Plume）。

use plume_agents::notify::Notice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Banner,
    Dock,
    Log,
    Off,
}

impl Mode {
    pub fn from_env() -> Self {
        match std::env::var("PLUME_NOTIFY").as_deref() {
            Ok("dock") => Self::Dock,
            Ok("log") => Self::Log,
            Ok("off") => Self::Off,
            _ => Self::Banner,
        }
    }
}

/// 送出一則通知。`urgent` 的（等你）也讓 Dock 圖示跳一下。
/// `away`：Plume 不在前景。在前景時不送（提示列、側欄就看得到）；log 模式照樣記下，量測用。
pub fn post(mode: Mode, n: &Notice, away: bool) {
    if !away && mode != Mode::Log {
        return;
    }
    match mode {
        Mode::Off => {}
        Mode::Log => log::info!(
            "通知{}{}：{}{}",
            if n.urgent { "（立即）" } else { "" },
            if away { "" } else { "（在前景：不送）" },
            n.title,
            if n.body.is_empty() {
                String::new()
            } else {
                format!(" — {}", n.body)
            }
        ),
        Mode::Dock => {
            if n.urgent {
                bounce();
            }
        }
        Mode::Banner => {
            if n.urgent {
                bounce();
            }
            banner(&n.title, &n.body);
        }
    }
}

/// Dock 徽章：等你的終端數；0 拿掉。
pub fn badge(mode: Mode, waiting: usize) {
    if mode == Mode::Off {
        return;
    }
    if mode == Mode::Log {
        log::debug!("Dock 徽章：{waiting}");
        return;
    }
    #[cfg(target_os = "macos")]
    mac::badge(waiting);
    #[cfg(not(target_os = "macos"))]
    let _ = waiting;
}

fn bounce() {
    #[cfg(target_os = "macos")]
    mac::bounce();
}

#[cfg(target_os = "macos")]
fn banner(title: &str, body: &str) {
    // 文字經 argv 傳給腳本：不必跳脫，內容也不會被當成 AppleScript 執行。
    let spawned = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title \"Plume\" subtitle (item 1 of argv)",
            "-e",
            "end run",
            "--",
            title,
            body,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match spawned {
        // 收掉結束的子程序，不留殭屍。
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => log::warn!("送不出通知：{e}"),
    }
}

#[cfg(not(target_os = "macos"))]
fn banner(title: &str, _body: &str) {
    // Windows 的 Toast 在 Windows 階段做。
    log::info!("通知：{title}");
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};
    use objc2_foundation::NSString;

    /// 只能在主執行緒呼叫（GPUI 的更新都在主執行緒）；不在時什麼都不做。
    pub fn badge(waiting: usize) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let tile = NSApplication::sharedApplication(mtm).dockTile();
        let label = (waiting > 0).then(|| NSString::from_str(&waiting.to_string()));
        tile.setBadgeLabel(label.as_deref());
    }

    pub fn bounce() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // 跳一下就好（Critical 會一直跳到使用者回來）。
        NSApplication::sharedApplication(mtm)
            .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
}

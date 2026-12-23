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
//! 橫幅：在打包好的 Plume.app 裡用通知中心（UNUserNotificationCenter；點了回到 Plume，
//! 「系統設定 → 通知」裡是 Plume 自己的一項）。第一次啟動時問一次權限。從終端機直接跑的開發版
//! 沒有 bundle，通知中心不能用，改用 `osascript` 的 `display notification`（記在「工序指令編寫程式」
//! 名下，點了不會回到 Plume）。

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

/// 啟動時呼叫：打包好的 App 在橫幅模式下先問通知權限（之後的通知才送得出去）。
pub fn init(mode: Mode) {
    #[cfg(target_os = "macos")]
    if mode == Mode::Banner && center::available() {
        center::authorize();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = mode;
}

/// 送出一則通知。`urgent` 的（等你）也讓 Dock 圖示跳一下。
/// `away`：Plume 不在前景。在前景時不送（側欄與視窗底部就看得到）；log 模式照樣記下，量測用。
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
    if center::available() {
        center::post(title, body);
        return;
    }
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

/// 通知中心。只有在 .app 裡（有 bundle ID）才能用：沒有 bundle 的程序一呼叫就會被系統中止。
#[cfg(target_os = "macos")]
mod center {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};

    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNUserNotificationCenter,
    };

    pub fn available() -> bool {
        static OK: OnceLock<bool> = OnceLock::new();
        *OK.get_or_init(|| {
            let bundle = NSBundle::mainBundle();
            bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
        })
    }

    pub fn authorize() {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let done = RcBlock::new(|granted: Bool, err: *mut NSError| {
            if granted.as_bool() {
                log::info!("通知中心：已允許");
            } else if err.is_null() {
                log::info!("通知中心：沒有允許（系統設定 → 通知 → Plume 可以打開）");
            } else {
                // SAFETY：系統給的錯誤物件在回呼期間有效。
                let e = unsafe { &*err };
                log::warn!("通知中心：問權限失敗：{}", e.localizedDescription());
            }
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &done,
        );
    }

    pub fn post(title: &str, body: &str) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        if !body.is_empty() {
            content.setBody(&NSString::from_str(body));
        }
        let id = format!(
            "plume-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&id),
            &content,
            None,
        );
        let done = RcBlock::new(|err: *mut NSError| {
            if !err.is_null() {
                // SAFETY：同上。
                let e = unsafe { &*err };
                log::warn!("送不出通知：{}", e.localizedDescription());
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&done));
    }
}

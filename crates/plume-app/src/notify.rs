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
//! 橫幅：在打包好的 Plume.app 裡用通知中心（UNUserNotificationCenter；點了回到那個終端，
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

/// 點了通知：要去的終端（會話 ID）。整個程序只有一個通道，第一次叫的拿走；沒有通知中心時是 None。
pub fn clicks(mode: Mode) -> Option<async_channel::Receiver<u64>> {
    #[cfg(target_os = "macos")]
    if mode == Mode::Banner && center::available() {
        return center::clicks();
    }
    let _ = mode;
    None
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
            banner(n);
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
fn banner(n: &Notice) {
    let (title, body) = (n.title.as_str(), n.body.as_str());
    if center::available() {
        center::post(title, body, n.session);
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
fn banner(n: &Notice) {
    // Windows 的 Toast 在 Windows 階段做。
    log::info!("通知：{}", n.title);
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

    use block2::{DynBlock, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AnyThread, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };

    /// 點通知要去的終端送到這裡（系統不保證在哪個執行緒叫我們）。
    static CLICKS: OnceLock<async_channel::Sender<u64>> = OnceLock::new();

    define_class!(
        // SAFETY: NSObject 沒有子類別的特別要求；Delegate 沒有實作 Drop。
        #[unsafe(super(NSObject))]
        #[name = "PlumeNotificationDelegate"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn clicked(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                done: &DynBlock<dyn Fn()>,
            ) {
                let id = response.notification().request().identifier().to_string();
                if let (Some(tx), Some(session)) = (CLICKS.get(), session_in(&id)) {
                    let _ = tx.try_send(session);
                }
                done.call(());
            }
        }
    );

    impl Delegate {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY：NSObject 的 init。
            unsafe { msg_send![super(this), init] }
        }
    }

    pub fn clicks() -> Option<async_channel::Receiver<u64>> {
        let (tx, rx) = async_channel::bounded(16);
        CLICKS.set(tx).ok()?;
        let delegate = Delegate::new();
        UNUserNotificationCenter::currentNotificationCenter()
            .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // 通知中心不持有它的 delegate：留到程序結束。
        std::mem::forget(delegate);
        Some(rx)
    }

    /// 通知的編號：這次執行、第幾則、哪個終端。
    fn id_of(n: u64, session: u64) -> String {
        format!("plume-{}-{n}-{session}", std::process::id())
    }

    /// 編號裡的終端；上一次執行送的不算（那時的會話可能已經是別的）。
    fn session_in(id: &str) -> Option<u64> {
        let rest = id.strip_prefix(&format!("plume-{}-", std::process::id()))?;
        rest.split_once('-')?.1.parse().ok()
    }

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

    pub fn post(title: &str, body: &str, session: u64) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        if !body.is_empty() {
            content.setBody(&NSString::from_str(body));
        }
        let id = id_of(NEXT.fetch_add(1, Ordering::Relaxed), session);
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

    #[cfg(test)]
    mod tests {
        use super::*;

        /// 編號來回一樣；別次執行送的不算。做一個 delegate：系統會核對方法的簽名。
        #[test]
        fn a_click_knows_its_terminal() {
            assert_eq!(session_in(&id_of(3, 42)), Some(42));
            assert_eq!(session_in("plume-0-3-42"), None);
            assert_eq!(session_in("other"), None);
            let d = Delegate::new();
            let _: &ProtocolObject<dyn UNUserNotificationCenterDelegate> =
                ProtocolObject::from_ref(&*d);
        }
    }
}

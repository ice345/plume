//! 選單列（B8，PRODUCT §14）：單色的單根羽毛；有人等你時旁邊一個粉點（只有出錯時是紅點）。
//! 點開是等你的清單：誰在等、在哪個工作區、要什麼、等了多久，等最久的在上面；點一項回到那個終端。
//!
//! 點選單項發生在 AppKit 那邊（主執行緒，但在 GPUI 之外）：經通道送回工作台。
//! 選單在打開的那一刻才照最新的資料排（等了多久才會是現在的）。
//! 只有 macOS 有選單列；其他平台只用到資料的部分。
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use plume_i18n::t;

/// 清單的一項。
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub session: u64,
    /// 誰（代理的名稱）。
    pub who: String,
    /// 在哪個工作區。
    pub place: Option<String>,
    /// 要什麼（命令、問題）。
    pub what: String,
    /// 開始等的時刻（Unix 毫秒）。
    pub since: u64,
}

/// 選單列上要顯示的：等你的（等最久的在前）、有沒有出錯的。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub waiting: Vec<Entry>,
    pub failed: bool,
}

/// 選單列上點了什麼。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// 回到這個終端。
    Session(u64),
    /// 打開 Plume（拿到前面）。
    Open,
}

/// 羽毛旁邊的記號：等你是粉點，只有出錯時是紅點，其他時候沒有。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    None,
    Waiting,
    Failed,
}

impl State {
    pub fn dot(&self) -> Dot {
        if !self.waiting.is_empty() {
            Dot::Waiting
        } else if self.failed {
            Dot::Failed
        } else {
            Dot::None
        }
    }
}

/// 一項的標題：「Claude Code · plume — cargo test」。
pub fn label(e: &Entry) -> String {
    let who = match &e.place {
        Some(p) => format!("{} · {p}", e.who),
        None => e.who.clone(),
    };
    // 選單項是一行：太長的請求截短。
    let what: String = if e.what.chars().count() > 48 {
        e.what.chars().take(47).chain(['…']).collect()
    } else {
        e.what.clone()
    };
    format!("{who} — {what}")
}

/// 等了多久（給人看）：不到一分鐘是「剛剛」。
pub fn waited(since: u64, now: u64) -> String {
    let min = now.saturating_sub(since) / 60_000;
    if min == 0 {
        t!("menubar-just-now")
    } else {
        t!("menubar-waited", min = min)
    }
}

#[cfg(target_os = "macos")]
pub use mac::{hide, install, update};

#[cfg(not(target_os = "macos"))]
pub fn install() -> Option<async_channel::Receiver<Pick>> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn update(_: &State) {}

#[cfg(not(target_os = "macos"))]
pub fn hide() {}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSCellImagePosition, NSColor, NSForegroundColorAttributeName, NSImage, NSMenu,
        NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    };
    use objc2_foundation::{
        NSAttributedString, NSData, NSDictionary, NSObject, NSObjectProtocol, NSSize, NSString,
    };
    use plume_i18n::t;

    use super::{Dot, Pick, State, label, waited};

    /// 單色的羽毛（`scripts/menubar-icon.swift` 畫的，36×36，選單列的 18pt）。
    const FEATHER: &[u8] = include_bytes!("../../../assets/menubar-feather.png");

    /// 選單項的 tag：0 以上是會話 ID；-1 是「打開 Plume」。
    const TAG_OPEN: isize = -1;

    struct Installed {
        item: Retained<NSStatusItem>,
        menu: Retained<NSMenu>,
        target: Retained<Target>,
        state: State,
        dot: Option<Dot>,
        picks: async_channel::Sender<Pick>,
    }

    thread_local! {
        static INSTALLED: RefCell<Option<Installed>> = const { RefCell::new(None) };
    }

    define_class!(
        // SAFETY: NSObject 沒有子類別的特別要求；Target 沒有實作 Drop。
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "PlumeMenuBarTarget"]
        struct Target;

        impl Target {
            /// 點了一項：照 tag 送回工作台。
            #[unsafe(method(pick:))]
            fn pick(&self, sender: &NSMenuItem) {
                let tag = sender.tag();
                let pick = if tag == TAG_OPEN {
                    Pick::Open
                } else {
                    Pick::Session(tag as u64)
                };
                INSTALLED.with_borrow(|i| {
                    if let Some(i) = i {
                        let _ = i.picks.try_send(pick);
                    }
                });
            }
        }

        unsafe impl NSObjectProtocol for Target {}

        unsafe impl NSMenuDelegate for Target {
            /// 選單要打開了：照最新的資料重排（等了多久才是現在的）。
            #[unsafe(method(menuNeedsUpdate:))]
            fn menu_needs_update(&self, menu: &NSMenu) {
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                INSTALLED.with_borrow(|i| {
                    if let Some(i) = i {
                        fill(menu, &i.state, self, mtm);
                    }
                });
            }
        }
    );

    impl Target {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            unsafe { msg_send![super(this), init] }
        }
    }

    fn item(
        title: &str,
        tag: isize,
        target: &Target,
        mtm: MainThreadMarker,
    ) -> Retained<NSMenuItem> {
        let it = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &NSString::from_str(title),
                Some(sel!(pick:)),
                &NSString::from_str(""),
            )
        };
        it.setTag(tag);
        unsafe { it.setTarget(Some(target as &AnyObject)) };
        it
    }

    /// 說明用的一行（灰、不能點）。
    fn note(title: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
        let it = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &NSString::from_str(title),
                None,
                &NSString::from_str(""),
            )
        };
        it.setEnabled(false);
        it
    }

    fn fill(menu: &NSMenu, state: &State, target: &Target, mtm: MainThreadMarker) {
        menu.removeAllItems();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if state.waiting.is_empty() {
            menu.addItem(&note(&t!("menubar-nobody"), mtm));
        } else {
            menu.addItem(&note(&t!("menubar-waiting", n = state.waiting.len()), mtm));
            for e in &state.waiting {
                let title = t!(
                    "menubar-item",
                    label = label(e),
                    waited = waited(e.since, now)
                );
                menu.addItem(&item(&title, e.session as isize, target, mtm));
            }
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&item(&t!("menubar-open"), TAG_OPEN, target, mtm));
    }

    /// 羽毛旁邊的點：用按鈕的標題畫（彩色的字），羽毛本身是 template，跟著選單列的深淺。
    fn set_dot(item: &NSStatusItem, dot: Dot, mtm: MainThreadMarker) {
        let Some(button) = item.button(mtm) else {
            return;
        };
        let (text, rgb) = match dot {
            Dot::None => ("", (0.0, 0.0, 0.0)),
            // 粉：和介面的「等你」同一個粉（voice_b）。
            Dot::Waiting => ("●", (0.80, 0.33, 0.53)),
            Dot::Failed => ("●", (0.80, 0.22, 0.20)),
        };
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(rgb.0, rgb.1, rgb.2, 1.0);
        let attrs: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(
            &[unsafe { NSForegroundColorAttributeName }],
            &[color.as_ref() as &AnyObject],
        );
        let title =
            unsafe { NSAttributedString::new_with_attributes(&NSString::from_str(text), &attrs) };
        button.setAttributedTitle(&title);
        button.setImagePosition(if text.is_empty() {
            NSCellImagePosition::ImageOnly
        } else {
            NSCellImagePosition::ImageLeft
        });
    }

    /// 放上羽毛；回傳點選單項的通道。已經放了、或不在主執行緒時是 None。
    pub fn install() -> Option<async_channel::Receiver<Pick>> {
        let mtm = MainThreadMarker::new()?;
        if INSTALLED.with_borrow(|i| i.is_some()) {
            return None;
        }
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            let data = NSData::with_bytes(FEATHER);
            if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
                image.setSize(NSSize::new(18.0, 18.0));
                image.setTemplate(true);
                button.setImage(Some(&image));
            }
            button.setImagePosition(NSCellImagePosition::ImageOnly);
            button.setToolTip(Some(&NSString::from_str("Plume")));
        }
        let target = Target::new(mtm);
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        item.setMenu(Some(&menu));
        let (tx, rx) = async_channel::bounded(16);
        INSTALLED.with_borrow_mut(|i| {
            *i = Some(Installed {
                item,
                menu,
                target,
                state: State::default(),
                dot: None,
                picks: tx,
            })
        });
        Some(rx)
    }

    /// 換上新的資料：點跟著換；選單在下次打開時重排。
    pub fn update(state: &State) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        INSTALLED.with_borrow_mut(|i| {
            let Some(i) = i else { return };
            if i.state == *state && i.dot.is_some() {
                return;
            }
            i.state = state.clone();
            let dot = state.dot();
            if i.dot != Some(dot) {
                set_dot(&i.item, dot, mtm);
                i.dot = Some(dot);
            }
            // 選單開著時也跟著換。
            fill(&i.menu, &i.state, &i.target, mtm);
        });
    }

    /// 拿掉羽毛（設定關掉時）。
    pub fn hide() {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let gone = INSTALLED.with_borrow_mut(|i| i.take());
        if let Some(i) = gone {
            NSStatusBar::systemStatusBar().removeStatusItem(&i.item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(who: &str, place: Option<&str>, what: &str) -> Entry {
        Entry {
            session: 1,
            who: who.into(),
            place: place.map(Into::into),
            what: what.into(),
            since: 0,
        }
    }

    #[test]
    fn labels_and_dots() {
        assert_eq!(
            label(&entry("Claude Code", Some("plume"), "cargo test")),
            "Claude Code · plume — cargo test"
        );
        assert_eq!(label(&entry("Codex", None, "要登入")), "Codex — 要登入");
        let long = "x".repeat(80);
        assert_eq!(
            label(&entry("Codex", None, &long)).chars().count(),
            "Codex — ".chars().count() + 48
        );

        let mut s = State::default();
        assert_eq!(s.dot(), Dot::None);
        s.failed = true;
        assert_eq!(s.dot(), Dot::Failed);
        s.waiting.push(entry("Codex", None, "要登入"));
        assert_eq!(s.dot(), Dot::Waiting);
    }

    #[test]
    fn waiting_time_reads_in_minutes() {
        assert_eq!(waited(0, 59_000), t!("menubar-just-now"));
        assert_eq!(waited(0, 3 * 60_000 + 5), t!("menubar-waited", min = 3));
        // 時鐘倒退：當成剛剛。
        assert_eq!(waited(10_000, 0), t!("menubar-just-now"));
    }
}

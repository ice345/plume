//! 主視窗：標題列、側欄、終端、右欄、底部一條。
//!
//! ```text
//! ┌ 紅綠燈 ─────────┬ 分頁（兩個以上才有） ───────── 變更　交接　命令 ⌘K ┐
//! │ 等你            │ 登入頁的錯誤   plume · main              ◔ 執行中 │
//! │  Claude Code …  │ ━━━━━━━━━━━━━━━（焦點：兩倍粗的藍線）━━━━━━━━━━━━ │
//! │ plume      main │                                                   │
//! │  登入頁的錯誤    │  白紙：有焦點的終端                                │
//! │  zsh            │  灰綠的玻璃：只是看著的終端                        │
//! ├─────────────────┴───────────────────────────────────────────────────┤
//! │ ⊕ 新增終端 ⌘T      誰在等你、哪裡出了問題                 ● 前往 ⌘↵ │
//! └─────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! 樣子照 bluebird 設計 skill 3.2 定案的工具畫面：白紙、宋體標題、單線、圓；沒有方框。
//! 右欄（變更、交接、開始）要看時才開。看不見的面板照常解析輸出，只是不繪製。

use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use std::collections::HashMap;

use plume_agents::{AgentState, AgentStatus, BlockReason};
use plume_i18n::{t, tr};

use crate::split::{self, Axis};
use gpui::{
    App, Context, DragMoveEvent, Empty, Entity, FocusHandle, Focusable, Global, MouseButton,
    Pixels, SharedString, StyleRefinement, Subscription, Window, actions, div, prelude::*, px,
};
use plume_kit::plume_theme::{Light, fonts};
use plume_kit::{
    Button, Command, Glyph, Mark, Nav, Palette, PaletteEvent, Tone, color, hair, heading, mincho,
};
use plume_proto::{GridSize, SessionId};
use plume_pty::Spawn;
use plume_term_view::{TerminalEvent, TerminalStyle, TerminalTheme, TerminalView, ViewStats};

#[path = "frame.rs"]
mod frame;
#[path = "past.rs"]
mod past;

actions!(
    plume,
    [
        Quit,
        NextPane,
        PrevPane,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        NewPane,
        ClosePane,
        LayoutSolo,
        LayoutDuet,
        LayoutGrid,
        SplitRight,
        SplitDown,
        ToggleZoom,
        CycleLight,
        LightDay,
        LightNight,
        ShowChanges,
        ShowHandoffs,
        OpenPalette,
        GoToRequest,
        ContinueLast,
        OpenProject,
        NewClaude,
        NewCodex,
        OpenHandoff,
        ReviewHandoff,
        StartParallel,
        OpenBroadcast,
        ShowLicenses,
        OpenSettings,
        ShowWelcome,
        ShowOnboarding,
        NewTab,
        NextTab,
        PrevTab,
        MoveToNewTab,
        RenameTab,
        CloseTab,
        ToggleSidebar,
        Minimize,
        ZoomWindow,
        ToggleFullScreen,
        FontBigger,
        FontSmaller,
        FontReset,
        About,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectTab9,
        Hide,
        HideOthers,
        ShowAll
    ]
);

/// 右欄放什麼。平常關著，要看時才開。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// 焦點終端改了哪些檔案。
    Changes,
    /// 交接單與並行執行。
    Handoffs,
    /// 首次啟動的引導（開著時才有）。
    #[cfg_attr(not(unix), allow(dead_code))]
    Start,
}

/// 動作 → 快捷鍵（`cmd-t`），由 app 綁定鍵位時記下，命令面板與畫面上的提示用。
#[derive(Default)]
pub struct KeyHints(pub HashMap<String, String>);

impl Global for KeyHints {}

/// `cmd-shift-t` → `⌘⇧T`；多段按鍵以空白分隔。
pub fn pretty_keys(keys: &str) -> String {
    keys.split(' ')
        .map(|stroke| {
            // 最後一段是鍵本身（可能就是 `-`），前面是修飾鍵。
            let (mods, key) = match stroke.rsplit_once('-') {
                Some((m, "")) => (m.strip_suffix('-').unwrap_or(m), "-"),
                Some((m, k)) => (m, k),
                None => ("", stroke),
            };
            let mut out: String = mods
                .split('-')
                .filter(|m| !m.is_empty())
                .map(|m| match m {
                    "cmd" => "⌘",
                    "ctrl" => "⌃",
                    "alt" => "⌥",
                    "shift" => "⇧",
                    "fn" => "fn ",
                    _ => "",
                })
                .collect();
            out.push_str(&match key {
                "left" => "←".to_string(),
                "right" => "→".to_string(),
                "up" => "↑".to_string(),
                "down" => "↓".to_string(),
                "enter" => "↵".to_string(),
                "escape" => "Esc".to_string(),
                "space" => "Space".to_string(),
                "backspace" => "⌫".to_string(),
                k => k.to_uppercase(),
            });
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn hint(cx: &App, action: &str) -> Option<String> {
    cx.try_global::<KeyHints>()
        .and_then(|h| h.0.get(action))
        .map(|k| pretty_keys(k))
}

/// 命令面板裡「前往某個終端」的名稱：後面是會話 ID。
const GO_TO: &str = "terminal-session:";

/// 命令面板裡的命令。
fn commands(cx: &App) -> Vec<Command> {
    let c = |action: &'static str, group: &str, title: &str, words: &'static str| {
        // 搜尋時中英文都找得到：關鍵字本來就混著兩種語言。
        let cmd = Command::new(action, tr(group, &[]), tr(title, &[])).keywords(words);
        match hint(cx, action) {
            Some(k) => cmd.keys(k),
            None => cmd,
        }
    };
    vec![
        c(
            "plume::NewPane",
            "group-terminal",
            "cmd-new-pane",
            "new terminal pane tab 新增終端",
        ),
        c(
            "plume::ClosePane",
            "group-terminal",
            "cmd-close-pane",
            "close kill 關閉終端",
        ),
        c(
            "plume::NextPane",
            "group-terminal",
            "cmd-next-pane",
            "next focus 下一個",
        ),
        c(
            "plume::PrevPane",
            "group-terminal",
            "cmd-prev-pane",
            "previous focus 上一個",
        ),
        c(
            "plume::NewTab",
            "group-terminal",
            "cmd-new-tab",
            "new tab 新分頁 分頁",
        ),
        c(
            "plume::OpenProject",
            "group-terminal",
            "cmd-open-project",
            "open project folder directory workspace 打開 專案 資料夾",
        ),
        c(
            "plume::NewClaude",
            "group-agent",
            "cmd-new-claude",
            "new start agent claude code 新的 開始 代理",
        ),
        c(
            "plume::NewCodex",
            "group-agent",
            "cmd-new-codex",
            "new start agent codex 新的 開始 代理",
        ),
        c(
            "plume::NextTab",
            "group-terminal",
            "cmd-next-tab",
            "next tab 下一個分頁",
        ),
        c(
            "plume::PrevTab",
            "group-terminal",
            "cmd-prev-tab",
            "previous tab 上一個分頁",
        ),
        c(
            "plume::RenameTab",
            "group-terminal",
            "cmd-rename-tab",
            "rename name tab 分頁 名稱 改名 取名",
        ),
        c(
            "plume::CloseTab",
            "group-terminal",
            "cmd-close-tab",
            "close tab 關閉 分頁",
        ),
        c(
            "plume::MoveToNewTab",
            "group-terminal",
            "cmd-move-to-new-tab",
            "move tab split 移到新分頁 分頁",
        ),
        c(
            "plume::OpenHandoff",
            "group-agent",
            "cmd-handoff",
            "handoff cue 交接 交給 另一個代理",
        ),
        c(
            "plume::ReviewHandoff",
            "group-agent",
            "cmd-review",
            "review handoff cue codex claude 審閱 唯讀",
        ),
        c(
            "plume::StartParallel",
            "group-agent",
            "cmd-parallel",
            "parallel divisi worktree 並行 比較 採用",
        ),
        c(
            "plume::OpenBroadcast",
            "group-agent",
            "cmd-broadcast",
            "broadcast tutti 廣播 所有代理 告訴",
        ),
        c(
            "plume::GoToRequest",
            "group-agent",
            "cmd-go-to-request",
            "blocked waiting permission request approve agent 等你 前往",
        ),
        c(
            "plume::ContinueLast",
            "group-agent",
            "cmd-continue-last",
            "resume recent last session conversation 接著做 接回 最近 昨天",
        ),
        c(
            "plume::SplitRight",
            "group-layout",
            "cmd-split-right",
            "split right vertical side 分割 左右 並排",
        ),
        c(
            "plume::SplitDown",
            "group-layout",
            "cmd-split-down",
            "split down horizontal below 分割 上下",
        ),
        c(
            "plume::ToggleZoom",
            "group-layout",
            "cmd-zoom",
            "zoom maximize solo single 放大 還原 單欄",
        ),
        c(
            "plume::ToggleSidebar",
            "group-layout",
            "cmd-sidebar",
            "sidebar hide show 側欄 收起 打開",
        ),
        c(
            "plume::ToggleFullScreen",
            "group-layout",
            "cmd-full-screen",
            "full screen 全螢幕",
        ),
        c(
            "plume::LayoutDuet",
            "group-layout",
            "cmd-arrange-row",
            "arrange side by side row layout 排 並排",
        ),
        c(
            "plume::LayoutGrid",
            "group-layout",
            "cmd-arrange-grid",
            "arrange grid tutti layout 排 網格",
        ),
        c("terminal::Copy", "group-edit", "cmd-copy", "copy 複製"),
        c("terminal::Paste", "group-edit", "cmd-paste", "paste 貼上"),
        c(
            "terminal::SelectAll",
            "group-edit",
            "cmd-select-all",
            "select all 全選",
        ),
        c(
            "terminal::Find",
            "group-edit",
            "cmd-find",
            "find search 搜尋 尋找",
        ),
        c(
            "terminal::ClearScrollback",
            "group-edit",
            "cmd-clear-scrollback",
            "clear scrollback buffer history 清除 清空 回滾",
        ),
        c(
            "terminal::ScrollToTop",
            "group-edit",
            "cmd-scroll-top",
            "scroll top beginning 捲動 最上面 開頭",
        ),
        c(
            "terminal::ScrollToBottom",
            "group-edit",
            "cmd-scroll-bottom",
            "scroll bottom end 捲動 最下面 底部",
        ),
        c(
            "plume::FontBigger",
            "group-layout",
            "cmd-font-bigger",
            "font size zoom in bigger larger 字級 放大 大一點",
        ),
        c(
            "plume::FontSmaller",
            "group-layout",
            "cmd-font-smaller",
            "font size zoom out smaller 字級 縮小 小一點",
        ),
        c(
            "plume::FontReset",
            "group-layout",
            "cmd-font-reset",
            "font size zoom reset actual 字級 原本 還原",
        ),
        c(
            "plume::ShowChanges",
            "group-layout",
            "cmd-show-changes",
            "changes diff git files 變更 右欄 檔案",
        ),
        c(
            "plume::ShowHandoffs",
            "group-layout",
            "cmd-show-handoffs",
            "handoffs parallel list 交接 右欄 並行",
        ),
        c(
            "plume::LightDay",
            "group-light",
            "light-day",
            "day morning light theme 白天 淺色",
        ),
        c(
            "plume::LightNight",
            "group-light",
            "light-night",
            "night dusk dark theme 夜 深色",
        ),
        c(
            "plume::ShowLicenses",
            "group-plume",
            "cmd-licenses",
            "licenses credits open source 授權 開源",
        ),
        c(
            "plume::OpenSettings",
            "group-plume",
            "cmd-settings",
            "settings preferences 設定 偏好 字級 光線 配色 語言 language hook 命令列",
        ),
        c(
            "plume::ShowWelcome",
            "group-plume",
            "cmd-welcome",
            "welcome guide first handoff 引導 開始 教學",
        ),
        c(
            "plume::ShowOnboarding",
            "group-plume",
            "cmd-onboarding",
            "welcome onboarding setup import ghostty kitty iterm alacritty 歡迎 設定 匯入",
        ),
        c("plume::Quit", "group-plume", "cmd-quit", "quit exit 結束"),
    ]
}

/// ⌘＋、⌘－ 能調到的字級。
const FONT_MIN: f32 = 6.0;
const FONT_MAX: f32 = 40.0;

/// 佈局的動作：單欄（放大焦點終端）、排成並排、排成網格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Solo,
    Duet,
    Grid,
}

/// 一個分頁：一組終端，自由分割（B7，見 [`crate::split`]）。名稱沒取就用第一個終端的工作區。
#[derive(Clone, Debug, Default, PartialEq)]
struct Tab {
    name: Option<String>,
    root: Option<split::Node>,
}

impl Tab {
    fn with(root: Option<split::Node>) -> Tab {
        Tab { name: None, root }
    }

    /// 分頁裡的終端，照畫面的閱讀順序。
    fn sessions(&self) -> Vec<u64> {
        self.root
            .as_ref()
            .map(|r| r.reading_order())
            .unwrap_or_default()
    }

    fn contains(&self, s: u64) -> bool {
        self.root.as_ref().is_some_and(|r| r.contains(s))
    }
}

/// 會話跑在哪裡。
pub enum Backend {
    /// 在 GUI 程序裡（量測、找不到 plumed 時）：關掉 Plume，會話跟著結束。
    Local(plume_session::Options),
    /// 在 plumed 裡：關掉 Plume，會話與代理繼續跑，下次打開再接回來。
    #[cfg(unix)]
    Daemon(crate::remote::Remote),
}

/// 請 plumed 換成新版之後最多等多久（它會先把做到一半的事做完）。
#[cfg(unix)]
const SWITCH_WAIT: Duration = Duration::from_secs(20);

/// 重新連上 plumed 前各等多久（M5-03）：第一次很快（daemon 重啟通常不到一秒），之後拉長。
#[cfg(unix)]
const RECONNECT_WAITS: [Duration; 6] = [
    Duration::from_millis(300),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(3),
    Duration::from_secs(5),
    Duration::from_secs(5),
];

/// 開新終端需要的東西。
pub struct Spawner {
    pub style: TerminalStyle,
    pub backend: Backend,
    /// 終端主題跟著介面光線（設定檔的 `terminal.theme = "auto"`）。
    pub theme_follows_light: bool,
    pub theme: TerminalTheme,
    pub next_id: u64,
    /// 每個會話開在哪個資料夾（側欄把終端分到工作區用；倉庫的根由 plumed 的 git 摘要補上）。
    pub cwds: HashMap<u64, std::path::PathBuf>,
}

impl Spawner {
    pub fn spawn(
        &mut self,
        spec: Spawn,
        cx: &mut Context<Workbench>,
    ) -> anyhow::Result<Entity<TerminalView>> {
        let cwd = spec.cwd.clone();
        let handle = match &self.backend {
            Backend::Local(opts) => {
                let id = SessionId(self.next_id);
                self.next_id += 1;
                plume_session::spawn(id, spec, GridSize::new(80, 24), opts.clone())?.0
            }
            #[cfg(unix)]
            Backend::Daemon(r) => {
                let id = r.spawn(&spec, self.style.scrollback)?;
                r.attach(id)?
            }
        };
        if let Some(cwd) = cwd {
            self.cwds.insert(handle.id.0, cwd);
        }
        Ok(self.view(handle, None, false, cx))
    }

    /// 接回 daemon 裡已有的會話（上次關掉 Plume 時留下的）。
    #[cfg(unix)]
    pub fn reattach(
        &mut self,
        info: &plume_ipc::SessionInfo,
        cx: &mut Context<Workbench>,
    ) -> anyhow::Result<Entity<TerminalView>> {
        let Backend::Daemon(r) = &self.backend else {
            anyhow::bail!(t!("err-no-daemon"));
        };
        let handle = r.attach(info.id)?;
        if let Some(cwd) = &info.cwd {
            self.cwds.insert(info.id, cwd.clone());
        }
        let view = self.view(handle, info.exit_code, info.pending, cx);
        let used = info.used;
        view.update(cx, |v, _| v.touched = used);
        Ok(view)
    }

    /// 開一個終端接回做過的對話（plumed 裡才有）。
    pub fn continue_past(
        &mut self,
        p: &plume_ipc::PastAgent,
        cx: &mut Context<Workbench>,
    ) -> anyhow::Result<Entity<TerminalView>> {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.backend {
            let handle = r.attach(r.continue_past(p, self.style.scrollback)?)?;
            if let Some(cwd) = &p.cwd {
                self.cwds.insert(handle.id.0, cwd.clone());
            }
            let view = self.view(handle, None, false, cx);
            view.update(cx, |v, _| v.touched = true);
            return Ok(view);
        }
        let _ = (p, cx);
        anyhow::bail!(t!("err-no-daemon"))
    }

    fn view(
        &self,
        handle: plume_session::SessionHandle,
        exit_code: Option<i32>,
        pending: bool,
        cx: &mut Context<Workbench>,
    ) -> Entity<TerminalView> {
        let theme = self.theme.clone();
        let style = self.style.clone();
        let resumable = !matches!(self.backend, Backend::Local(_));
        cx.new(|cx| {
            let mut v = TerminalView::new(handle, theme, &style, cx);
            // 在 Plume 關著的時候就結束了：快照之後不會再收到結束幀。
            v.exit_code = exit_code;
            v.pending = pending;
            v.resumable = resumable;
            v
        })
    }

    /// 待續或已結束的會話用原來的程式重新開始（只有 daemon 做得到）。
    pub fn resume(&self, session: SessionId) {
        match &self.backend {
            Backend::Local(_) => {
                let _ = session;
            }
            #[cfg(unix)]
            Backend::Daemon(r) => r.resume(session.0),
        }
    }

    /// 使用者關掉面板：結束裡面的程式。進程內的會話在面板丟掉時自己結束。
    pub fn close(&self, session: SessionId) {
        match &self.backend {
            // 進程內的會話在面板放掉 handle 時就結束了。
            Backend::Local(_) => {
                let _ = session;
            }
            #[cfg(unix)]
            Backend::Daemon(r) => r.kill(session.0),
        }
    }
}

/// 拖曳中的分隔條：分割樹裡 `path` 那個節點的第 `index` 條（在第 index 與 index+1 個子節點之間）。
#[derive(Clone, Debug, PartialEq, Eq)]
struct SplitDrag {
    path: Vec<usize>,
    index: usize,
}

/// 終端之間的白（也是拖曳的分隔條），與終端的最小寬高。
const SPLIT: f32 = 12.0;

/// 打開 diff 之後，留給終端的寬不到這麼多就收起側欄（左右兩個終端各約四十欄）。
const ROOM_FOR_PANES: f32 = 700.0;

/// 可以拖的兩條邊；右欄打開 diff 時記的是另一個寬。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Side,
    Panel,
    Diff,
}
const MIN_PANE_W: f32 = 220.0;
const MIN_PANE_H: f32 = 120.0;

/// 拖曳後的比例：分隔條 `index` 兩側的兩格按游標位置重新分配，其他格不動。
/// `weights` 是各格的權重，`origin`、`extent` 是容器的起點與總長，`pos` 是游標位置。
fn drag_split(weights: &mut [f32], index: usize, origin: f32, extent: f32, pos: f32, min: f32) {
    let n = weights.len();
    if index + 1 >= n {
        return;
    }
    let available = extent - SPLIT * (n - 1) as f32;
    let total: f32 = weights.iter().sum();
    if available <= 0.0 || total <= 0.0 {
        return;
    }
    let px_of = |w: f32| w / total * available;
    let left: f32 = weights[..index].iter().map(|&w| px_of(w)).sum::<f32>() + SPLIT * index as f32;
    let pair = weights[index] + weights[index + 1];
    let pair_px = px_of(pair);
    let min = min.min(pair_px / 2.0);
    let first_px = (pos - origin - left - SPLIT / 2.0).clamp(min, pair_px - min);
    weights[index] = first_px / available * total;
    weights[index + 1] = pair - weights[index];
}

pub struct Workbench {
    pub panes: Vec<Entity<TerminalView>>,
    /// 做過的對話（最近幾段），與玻璃上看的是哪一段。
    past: Vec<plume_ipc::PastAgent>,
    past_at: usize,
    pub focused: usize,
    /// 分頁（B6）：每個終端在剛好一個分頁裡；畫面只畫目前分頁的終端。
    tabs: Vec<Tab>,
    tab: usize,
    /// 每個面板的會話 ID（畫面開始前對齊；沒有 cx 時用）。
    pane_ids: Vec<u64>,
    /// 側欄收起的工作區。
    collapsed: std::collections::HashSet<std::path::PathBuf>,
    /// 上一個焦點（關掉終端或切回分頁時回到它）。
    partner: usize,
    /// 單欄：只畫焦點終端（⌘⇧↵ 切換）；分割的樣子留著，還原時回來。
    zoomed: bool,
    /// 側欄收起來了。
    side_hidden: bool,
    /// 打開 diff 而視窗不夠寬：先讓出側欄；關掉 diff 就回來。
    side_tight: bool,
    /// 這時候使用者又把側欄叫出來了。
    side_forced: bool,
    /// 側欄、右欄（清單、diff）的寬度：拖邊上的線調整。
    side_w: f32,
    panel_w: f32,
    diff_w: f32,
    /// 右鍵選單（開著時）。
    menu: Option<crate::menu::Menu>,
    /// ⌘＋、⌘－ 調了幾點。
    font_step: f32,
    /// 主視窗現在的位置；變了就記下來，下次開在同一個地方。
    #[cfg(unix)]
    frame: Option<crate::setup::Frame>,
    #[cfg(unix)]
    frame_saved: Option<crate::setup::Frame>,
    /// 右欄：開著哪一頁。
    side: Option<Side>,
    palette: Option<(Entity<Palette>, Subscription)>,
    /// 打開的交接單（M4-04）。
    sheet: Option<(Entity<crate::handoffs::Sheet>, Subscription)>,
    /// 打開的廣播（M4-07）。
    tutti: Option<(Entity<crate::tutti::Tutti>, Subscription)>,
    /// 為分頁取名。
    rename: Option<(Entity<crate::rename::Rename>, Subscription)>,
    /// 打開的設定（M5-02）。
    #[cfg(unix)]
    /// 設定視窗（⌘,）：開著時再按一次只把它拿到前面。
    settings: Option<(
        gpui::WindowHandle<crate::settings::Settings>,
        Entity<crate::settings::Settings>,
        Subscription,
    )>,
    /// 首次啟動引導（右欄的「開始」）。
    #[cfg(unix)]
    welcome: Option<crate::welcome::Guide>,
    /// 歡迎設定（B5）：蓋住整個視窗。
    #[cfg(unix)]
    onboarding: Option<(Entity<crate::onboarding::Onboarding>, Subscription)>,
    /// 交接單（plumed 送來的；依 ID）。
    handoffs: std::collections::BTreeMap<u64, plume_handoff::Handoff>,
    /// 並行執行（plumed 送來的；依 ID）。
    runs: std::collections::BTreeMap<u64, plume_handoff::Run>,
    /// 等使用者確認清掉的並行執行（還沒採用任何一個）。
    confirm: Option<crate::handoffs::Confirm>,
    /// 每次並行執行開了哪些終端（它們放在同一個分頁）。
    #[cfg_attr(not(unix), allow(dead_code))]
    lanes: HashMap<u64, Vec<u64>>,
    /// `PLUME_SHOW=changes|handoffs|sheet|review|preview|parallel|tutti|settings|settings-分類|welcome|welcome-agents`：
    /// 打開時切到「交接」分頁、打開交接單、打開審閱的交接單並預覽全文、打開並行執行、打開廣播、
    /// 打開設定、打開引導、打開引導並按「並排打開」（截圖與端到端測試用，不必送按鍵）。
    #[cfg_attr(not(unix), allow(dead_code))]
    show: Option<String>,
    /// 目前套用的設定、設定檔的修改時間、寫錯的項目（顯示在底部那條）。
    config: plume_config::Config,
    config_stamp: Option<SystemTime>,
    config_note: Option<SharedString>,
    /// plumed 的連線斷了（會話還在 daemon 裡，重開 Plume 會接回來）。
    daemon_lost: bool,
    /// 正在重新連上 plumed（M5-03）。
    #[cfg_attr(not(unix), allow(dead_code))]
    reconnecting: bool,
    /// 重試幾次都連不上：原因（底部那條，點一下再試）。
    daemon_error: Option<SharedString>,
    /// plumed 存不下來的原因（磁碟滿、沒有權限）。
    storage: Option<SharedString>,
    /// 啟動時連不上 plumed、終端改在 Plume 裡跑的原因。
    local_reason: Option<SharedString>,
    /// 連不上是因為更新前的舊版 plumed 還在跑：它的 pid（在底部那條重新啟動它）。
    old_daemon: Option<u32>,
    /// 正在把 plumed 換成新版。
    #[cfg(unix)]
    switching: bool,
    /// 每個會話的代理狀態（plumed 仲裁後送來；沒有代理的不在表上）。
    agents: HashMap<u64, AgentStatus>,
    /// 每個會話開的程式與前景程序（plumed 每兩秒問一次）：一般的 shell 顯示「zsh · 空閒」或「cargo · 執行中」。
    procs: HashMap<u64, Proc>,
    /// 計劃進度上一次的比例（雙線從這裡滑到現在的比例）。
    plan_from: HashMap<u64, f32>,
    /// 每個會話所在的工作目錄相對 HEAD 的變更摘要（plumed 送來；不在倉庫裡的不在表上）。
    git_stats: HashMap<u64, plume_git::DiffStat>,
    /// 每個會話所在的倉庫與分支（面板標題、標題列用）。
    git_info: HashMap<u64, plume_ipc::GitSummary>,
    /// 右欄的「變更」：焦點終端的變更清單與打開的 diff。
    changes: crate::changes::Panel,
    /// `PLUME_SHOW_DIFF=<路徑>`：清單第一次載入後打開這個檔案的 diff（截圖用，不必送點擊）。
    #[cfg_attr(not(unix), allow(dead_code))]
    show_diff: Option<String>,
    /// 正在回答的請求，與回答的結果（出錯時；幾秒後消失）。
    answering: std::collections::HashSet<String>,
    /// 底部那條的一句話：內容、什麼時候、是不是錯誤（8 秒後消失；錯誤先說）。
    prompt_note: Option<(SharedString, Instant, bool)>,
    /// 通知：策略與送到哪裡。
    #[cfg(unix)]
    notices: plume_agents::notify::Policy,
    #[cfg(unix)]
    notify_mode: crate::notify::Mode,
    /// 選單列的羽毛（B8）：放上去了就是上次送出的狀態；沒放是 None。
    menubar: Option<crate::menubar::State>,
    /// 主視窗（選單列的點擊在 GPUI 之外發生，經它回到視窗）。
    window_handle: Option<gpui::AnyWindowHandle>,
    /// 設定監看計時器走了幾秒。
    seconds: u64,
    /// 聲音（預設關）。
    sounds: crate::sound::Sounds,
    /// 最後送給 plumed 的佈局（變了才再送）。
    #[cfg(unix)]
    layout_sent: Option<String>,
    focus: FocusHandle,
    spawner: Spawner,
    /// 工作區：目前就是啟動時的目錄。M2 起由 daemon 管理多個工作區。
    workspace: SharedString,
    workspace_path: SharedString,
    // 量測
    pub started: Instant,
    pub last_tick: Instant,
    pub last: ViewStats,
    /// `last` 是哪個面板的統計：焦點換了就重新起算，不能拿兩個面板的累計值相減。
    last_pane: Option<gpui::EntityId>,
    pub bench: Option<Duration>,
    pub samples: Vec<(f64, f64)>,
    /// 視窗畫了幾幀（Workbench 每幀都會 render；面板是快取的，沒變就不重畫）。
    pub frames: u64,
    pub last_frames: u64,
}

impl Workbench {
    pub fn new(
        panes: Vec<Entity<TerminalView>>,
        spawner: Spawner,
        bench: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> Self {
        let cwd = std::env::current_dir().unwrap_or_default();
        let workspace = cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| t!("workspace"));
        for (j, p) in panes.iter().enumerate() {
            p.update(cx, |v, _| v.set_active(j == 0));
            Self::subscribe(p, cx);
        }
        Self {
            partner: if panes.len() > 1 { 1 } else { 0 },
            panes,
            past: Vec::new(),
            past_at: 0,
            focused: 0,
            tabs: vec![Tab::default()],
            tab: 0,
            pane_ids: Vec::new(),
            collapsed: Default::default(),
            zoomed: false,
            side_hidden: false,
            side_tight: false,
            side_forced: false,
            side_w: frame::SIDE_W,
            panel_w: frame::PANEL_W,
            diff_w: crate::changes::WIDE,
            menu: None,
            font_step: 0.0,
            #[cfg(unix)]
            frame: None,
            #[cfg(unix)]
            frame_saved: None,
            side: None,
            palette: None,
            sheet: None,
            tutti: None,
            rename: None,
            #[cfg(unix)]
            settings: None,
            #[cfg(unix)]
            welcome: None,
            #[cfg(unix)]
            onboarding: None,
            handoffs: Default::default(),
            runs: Default::default(),
            confirm: None,
            lanes: HashMap::new(),
            show: std::env::var("PLUME_SHOW").ok(),
            config: plume_config::Config::default(),
            config_stamp: None,
            config_note: None,
            daemon_lost: false,
            reconnecting: false,
            daemon_error: None,
            storage: None,
            local_reason: None,
            old_daemon: None,
            #[cfg(unix)]
            switching: false,
            agents: HashMap::new(),
            procs: HashMap::new(),
            plan_from: HashMap::new(),
            git_stats: HashMap::new(),
            git_info: HashMap::new(),
            changes: Default::default(),
            show_diff: std::env::var("PLUME_SHOW_DIFF").ok(),
            answering: Default::default(),
            prompt_note: None,
            #[cfg(unix)]
            notices: plume_agents::notify::Policy::default(),
            #[cfg(unix)]
            notify_mode: crate::notify::Mode::from_env(),
            menubar: None,
            window_handle: None,
            seconds: 0,
            sounds: Default::default(),
            #[cfg(unix)]
            layout_sent: None,
            focus: cx.focus_handle(),
            spawner,
            workspace: workspace.into(),
            workspace_path: tilde(&cwd).into(),
            started: Instant::now(),
            last_tick: Instant::now(),
            last: ViewStats::default(),
            last_pane: None,
            bench,
            samples: Vec::new(),
            frames: 0,
            last_frames: 0,
        }
    }

    // ---------- 焦點 ----------

    pub fn focus_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.focused;
        let i = i % self.panes.len();
        // 焦點換到別的分頁的終端：跟著切過去。
        let session = self.panes[i].read(cx).session_id().0;
        if let Some(t) = self.tab_of(session) {
            self.tab = t;
        }
        if i != before {
            self.partner = before;
        }
        self.focused = i;
        for (j, p) in self.panes.iter().enumerate() {
            p.update(cx, |v, _| v.set_active(j == i));
        }
        let h = self.panes[i].read(cx).focus_handle(cx);
        window.focus(&h, cx);
        let session = self.panes[i].read(cx).session_id().0;
        self.mark_seen(session);
        // 面板是快取的：游標要在實心與空心之間切換，得通知兩邊重畫。
        for j in [before, i] {
            if let Some(p) = self.panes.get(j) {
                p.update(cx, |_, cx| cx.notify());
            }
        }
        cx.notify();
    }

    /// 焦點落在工作台這一層（不是終端、也不是哪個輸入框）時，還給焦點終端。
    fn refocus_if_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(unix)]
        if self.onboarding.is_some() {
            return;
        }
        if !self.focus.is_focused(window)
            || self.palette.is_some()
            || self.sheet.is_some()
            || self.tutti.is_some()
            || self.panes.is_empty()
        {
            return;
        }
        let h = self.panes[self.focused.min(self.panes.len() - 1)]
            .read(cx)
            .focus_handle(cx);
        window.focus(&h, cx);
        if let Some(p) = self.panes.get(self.focused) {
            p.update(cx, |_, cx| cx.notify());
        }
    }

    /// 同一個分頁裡的下一個、上一個終端。
    fn step_pane(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let in_tab = self.tab_panes();
        if in_tab.is_empty() {
            return;
        }
        let at = in_tab.iter().position(|&i| i == self.focused).unwrap_or(0) as isize;
        let n = in_tab.len() as isize;
        let j = in_tab[((at + step).rem_euclid(n)) as usize];
        self.focus_pane(j, window, cx);
    }

    fn next_pane(&mut self, _: &NextPane, window: &mut Window, cx: &mut Context<Self>) {
        self.step_pane(1, window, cx);
    }

    fn prev_pane(&mut self, _: &PrevPane, window: &mut Window, cx: &mut Context<Self>) {
        self.step_pane(-1, window, cx);
    }

    /// 會話所在的面板索引（用畫面開始前對齊的 ID；不必讀面板）。
    fn index_of(&self, session: u64) -> Option<usize> {
        self.pane_ids.iter().position(|s| *s == session)
    }

    /// 目前分頁裡的面板，照畫面的閱讀順序（還沒分到分頁的新面板排在最後）。
    fn tab_panes(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self
            .tabs
            .get(self.tab)
            .map(|t| t.sessions())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| self.index_of(s))
            .collect();
        for (i, s) in self.pane_ids.iter().enumerate() {
            if !self.tabs.iter().any(|t| t.contains(*s)) {
                v.push(i);
            }
        }
        v
    }

    /// 目前畫出來的面板：單欄時只有焦點終端，否則是分頁裡的全部。
    fn visible(&self) -> Vec<usize> {
        let in_tab = self.tab_panes();
        if self.zoomed {
            let focused = if in_tab.contains(&self.focused) {
                Some(self.focused)
            } else {
                in_tab.first().copied()
            };
            return focused.into_iter().collect();
        }
        in_tab
    }

    /// 分頁與面板對齊（見 [`tidy_tabs`]）。
    fn tidy_tabs(&mut self, cx: &App) {
        self.pane_ids = self
            .panes
            .iter()
            .map(|p| p.read(cx).session_id().0)
            .collect();
        let focused = self.pane_ids.get(self.focused).copied();
        tidy_tabs(&mut self.tabs, &mut self.tab, &self.pane_ids, focused);
    }

    fn tab_of(&self, session: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.contains(session))
    }

    /// 分頁的名稱：取過的名稱；裡面只有一個終端時是它的名稱；好幾個時是它們的工作區。同名的加上序號。
    fn tab_name(&self, i: usize, cx: &App) -> String {
        let base = |t: &Tab| {
            let sessions = t.sessions();
            if let Some(n) = &t.name {
                return n.clone();
            }
            self.automatic_tab_name(&sessions, cx)
        };
        let Some(tab) = self.tabs.get(i) else {
            return String::new();
        };
        let name = base(tab);
        match self.tabs[..i].iter().filter(|t| base(t) == name).count() {
            0 => name,
            n => format!("{name} {}", n + 1),
        }
    }

    /// 沒取名的分頁叫什麼：裡面只有一個終端時是它的名稱；好幾個時是它們的工作區。
    fn automatic_tab_name(&self, sessions: &[u64], cx: &App) -> String {
        if let [one] = sessions {
            return self
                .index_of(*one)
                .map_or_else(|| t!("terminal"), |i| self.name_of(i, cx).title.to_string());
        }
        let mut places: Vec<String> = Vec::new();
        for p in sessions.iter().filter_map(|s| self.workspace_of(*s)) {
            if let Some(n) = p.file_name().map(|n| n.to_string_lossy().into_owned())
                && !places.contains(&n)
            {
                places.push(n);
            }
        }
        if places.is_empty() {
            t!("terminal")
        } else {
            places.join(" · ")
        }
    }

    /// 一個終端的工作區：(名稱, 路徑)。終端所在的工作區，不知道時是視窗打開時的那個。
    fn place_of(&self, session: Option<u64>) -> (SharedString, SharedString) {
        match session.and_then(|s| self.workspace_of(s)) {
            Some(p) => (
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.to_string_lossy().into_owned())
                    .into(),
                tilde(p).into(),
            ),
            None => (self.workspace.clone(), self.workspace_path.clone()),
        }
    }

    /// 終端所在的工作區：倉庫的根（plumed 的 git 摘要），否則開的資料夾。
    fn workspace_of(&self, session: u64) -> Option<&std::path::Path> {
        self.git_info
            .get(&session)
            .map(|g| g.root.as_path())
            .or_else(|| self.spawner.cwds.get(&session).map(|p| p.as_path()))
    }

    /// 切到第 i 個分頁：焦點到它上次的焦點（或第一個終端）。
    fn select_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(i) else {
            return;
        };
        let sessions = tab.sessions();
        let target = sessions
            .iter()
            .filter_map(|s| self.index_of(*s))
            .find(|&j| j == self.partner)
            .or_else(|| sessions.first().and_then(|s| self.index_of(*s)));
        self.tab = i;
        if let Some(j) = target {
            self.focus_pane(j, window, cx);
        }
        cx.notify();
    }

    /// 為分頁取名（連按兩下分頁、命令面板）。
    fn rename_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(i) else {
            return;
        };
        let (now, sessions) = (tab.name.clone(), tab.sessions());
        let automatic = self.automatic_tab_name(&sessions, cx);
        let sheet = cx.new(|cx| crate::rename::Rename::new(now, automatic, window, cx));
        let sub = cx.subscribe_in(&sheet, window, move |this, _, ev, window, cx| {
            if let crate::rename::RenameEvent::Set(name) = ev {
                // 取名的時候分頁可能少了、換了位置：照裡面的終端找。
                if let Some(t) = this
                    .tabs
                    .iter_mut()
                    .find(|t| sessions.iter().any(|s| t.contains(*s)))
                {
                    t.name = (!name.is_empty()).then(|| name.clone());
                }
            }
            this.close_sheet(window, cx);
        });
        window.focus(&sheet.focus_handle(cx), cx);
        self.rename = Some((sheet, sub));
        cx.notify();
    }

    /// 關掉整個分頁：裡面還有東西在跑時問一次。
    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let sessions = self.tabs[self.tab].sessions();
        if let [one] = sessions[..] {
            self.with_fresh_procs(window, cx, move |wb, window, cx| {
                wb.close_or_ask(one, window, cx)
            });
            return;
        }
        self.with_fresh_procs(window, cx, move |wb, window, cx| {
            let n = wb.running(&sessions, cx).len();
            let close = move |wb: &mut Workbench, window: &mut Window, cx: &mut Context<Self>| {
                for s in &sessions {
                    wb.close_session(*s, window, cx);
                }
            };
            if n == 0 {
                close(wb, window, cx);
                return;
            }
            let answer = window.prompt(
                gpui::PromptLevel::Warning,
                &t!("close-tab-ask", n = n),
                Some(&t!("close-tab-detail")),
                &[
                    gpui::PromptButton::ok(t!("close-anyway")),
                    gpui::PromptButton::cancel(t!("cancel")),
                ],
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                if answer.await == Ok(0) {
                    let _ = this.update_in(cx, close);
                }
            })
            .detach();
        });
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.tabs.len();
        self.select_tab((self.tab + 1) % n, window, cx);
    }

    fn prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.tabs.len();
        self.select_tab((self.tab + n - 1) % n, window, cx);
    }

    /// 新分頁：開一個終端放進去（在焦點終端的工作區）。
    fn new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self
            .pane_ids
            .get(self.focused)
            .and_then(|s| self.workspace_of(*s).map(|p| p.to_path_buf()));
        self.tabs.push(Tab::default());
        self.tab = self.tabs.len() - 1;
        self.open_pane(cwd, window, cx);
    }

    /// 焦點終端搬到一個新分頁。
    fn move_to_new_tab(&mut self, _: &MoveToNewTab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&s) = self.pane_ids.get(self.focused) else {
            return;
        };
        if self
            .tab_of(s)
            .is_some_and(|t| self.tabs[t].sessions().len() <= 1)
        {
            return;
        }
        for t in &mut self.tabs {
            split::remove(&mut t.root, s);
        }
        self.tabs.push(Tab::with(Some(split::Node::Leaf(s))));
        self.tab = self.tabs.len() - 1;
        let i = self.focused;
        self.focus_pane(i, window, cx);
    }

    /// 方向鍵移動焦點：往那一邊最近的終端；單欄時等同上一個、下一個。
    fn move_focus(&mut self, dx: isize, dy: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.zoomed {
            self.step_pane(if dx + dy > 0 { 1 } else { -1 }, window, cx);
            return;
        }
        let Some(&from) = self.pane_ids.get(self.focused) else {
            return;
        };
        let target = self
            .tabs
            .get(self.tab)
            .and_then(|t| t.root.as_ref())
            .and_then(|r| split::neighbor(r, from, dx as i32, dy as i32))
            .and_then(|s| self.index_of(s));
        if let Some(i) = target {
            self.focus_pane(i, window, cx);
        }
    }

    // ---------- 分割 ----------

    /// 分割焦點終端：在它的工作區開一個新終端，放在右邊（`Row`）或下面（`Column`）。
    fn split_focused(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self
            .pane_ids
            .get(self.focused)
            .and_then(|s| self.workspace_of(*s).map(|p| p.to_path_buf()));
        self.zoomed = false;
        self.open_pane_at(cwd, Some(axis), window, cx);
    }

    fn split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
        self.split_focused(Axis::Row, window, cx);
    }

    fn split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
        self.split_focused(Axis::Column, window, cx);
    }

    fn toggle_zoom(&mut self, _: &ToggleZoom, _: &mut Window, cx: &mut Context<Self>) {
        self.zoomed = !self.zoomed;
        cx.notify();
    }

    // ---------- 面板 ----------

    fn new_pane(&mut self, _: &NewPane, window: &mut Window, cx: &mut Context<Self>) {
        // 在焦點終端的工作區開（沒有就是打開 Plume 的資料夾）。
        let cwd = self
            .pane_ids
            .get(self.focused)
            .and_then(|s| self.workspace_of(*s).map(|p| p.to_path_buf()));
        self.open_pane(cwd, window, cx);
    }

    /// 開一個登入 shell 的終端，放進目前的分頁（自動找位置）。
    fn open_pane(
        &mut self,
        cwd: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_pane_at(cwd, None, window, cx);
    }

    /// 開一個登入 shell 的終端，放進目前的分頁：`split` 有值時分割焦點終端，否則自動找位置。
    fn open_pane_at(
        &mut self,
        cwd: Option<std::path::PathBuf>,
        split: Option<Axis>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = Spawn::login_shell();
        let spec = match cwd.or_else(|| std::env::current_dir().ok()) {
            Some(d) => spec.cwd(d),
            None => spec,
        };
        match self.spawner.spawn(spec, cx) {
            Ok(pane) => {
                Self::subscribe(&pane, cx);
                let session = pane.read(cx).session_id().0;
                let focused = self.pane_ids.get(self.focused).copied();
                if let Some(t) = self.tabs.get_mut(self.tab) {
                    let placed = match (split, focused, t.root.as_mut()) {
                        (Some(axis), Some(f), Some(root)) => root.split(f, session, axis),
                        _ => false,
                    };
                    if !placed {
                        split::auto_insert(&mut t.root, session, focused);
                    }
                }
                self.panes.push(pane);
                self.tidy_tabs(cx);
                self.focus_pane(self.panes.len() - 1, window, cx);
            }
            Err(e) => {
                log::error!("無法開新終端：{e:#}");
                self.note_error(t!("err-open-terminal", e = format!("{e:#}")));
                cx.notify();
            }
        }
    }

    /// 開一個終端，用 `plume licenses` 翻閱第三方授權（按 q 離開）。
    fn show_licenses(&mut self, _: &ShowLicenses, window: &mut Window, cx: &mut Context<Self>) {
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                self.note_error(t!("err-own-path", e = e.to_string()));
                cx.notify();
                return;
            }
        };
        let mut spec = Spawn::new(exe).arg("licenses");
        if let Some(home) = std::env::var_os("HOME") {
            spec = spec.cwd(home);
        }
        match self.spawner.spawn(spec, cx) {
            Ok(pane) => {
                Self::subscribe(&pane, cx);
                self.panes.push(pane);
                self.focus_pane(self.panes.len() - 1, window, cx);
            }
            Err(e) => {
                self.note_error(t!("err-open-terminal", e = format!("{e:#}")));
                cx.notify();
            }
        }
    }

    /// 面板的事件：待續或已結束的面板按了 Enter，請 daemon 重新開始。
    fn subscribe(pane: &Entity<TerminalView>, cx: &mut Context<Self>) {
        cx.subscribe(pane, |wb, pane, ev: &TerminalEvent, cx| match ev {
            TerminalEvent::Resume => {
                let session = pane.read(cx).session_id();
                wb.spawner.resume(session);
            }
            TerminalEvent::Menu(at) => wb.open_menu(&pane, *at, cx),
        })
        .detach();
    }

    /// ⌘W：有浮層時關浮層；否則關掉焦點終端（裡面還有東西在跑就先問）。
    /// 只剩一個還沒用過的 shell 時收起視窗（和紅色按鈕一樣），不結束 Plume。
    fn close_pane(&mut self, _: &ClosePane, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_overlay(window, cx) {
            return;
        }
        let i = self.focused;
        let session = self.panes[i].read(cx).session_id().0;
        if self.panes.len() == 1 && self.unused(i, cx) {
            put_away(cx);
            return;
        }
        self.with_fresh_procs(window, cx, move |wb, window, cx| {
            wb.close_or_ask(session, window, cx)
        });
    }

    /// 前景程式每兩秒才問一次：剛打的 `npm run dev` 可能還沒看到，關之前再問一次。
    fn with_fresh_procs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let task = cx.background_spawn(async move { r.list() });
            cx.spawn_in(window, async move |this, cx| {
                let fresh = task.await;
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                    if let Ok(list) = fresh {
                        wb.procs = list.iter().map(|s| (s.id, Proc::of(s))).collect();
                    }
                    then(wb, window, cx);
                });
            })
            .detach();
            return;
        }
        then(self, window, cx);
    }

    /// 裡面還有代理或程式在跑：先問；閒著的 shell、待續、已結束的直接關。
    fn close_or_ask(&mut self, session: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.pane_of(session, cx) else {
            return;
        };
        let v = self.panes[i].read(cx);
        let running = if v.pending || v.exit_code.is_some() {
            None
        } else {
            running_in(self.agents.get(&session), self.procs.get(&session))
        };
        let Some(running) = running else {
            self.close_session(session, window, cx);
            return;
        };
        let (title, detail) = running.question();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &title,
            Some(&detail),
            &[
                gpui::PromptButton::ok(t!("close-anyway")),
                gpui::PromptButton::cancel(t!("cancel")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                    wb.close_session(session, window, cx)
                });
            }
        })
        .detach();
    }

    /// 這些終端裡還在跑的東西（代理、程式）。
    fn running(&self, sessions: &[u64], cx: &App) -> Vec<Running> {
        self.panes
            .iter()
            .filter_map(|p| {
                let v = p.read(cx);
                let s = v.session_id().0;
                if v.pending || v.exit_code.is_some() || !sessions.contains(&s) {
                    return None;
                }
                running_in(self.agents.get(&s), self.procs.get(&s))
            })
            .collect()
    }

    /// ⌘Q。終端跑在 plumed 裡，結束 Plume 之後代理還在做事，但有人等你時沒有東西會通知你：先說，
    /// 收起來就還會通知。跑在 Plume 裡時相反，會一起結束。沒有這些事就直接結束。
    pub fn quit_or_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = self.running(&self.pane_ids, cx);
        let local = matches!(self.spawner.backend, Backend::Local(_));
        let busy = running
            .iter()
            .filter(|r| local || matches!(r, Running::AgentBusy(_)))
            .count();
        if busy == 0 || self.bench.is_some() {
            cx.quit();
            return;
        }
        // 可能是在設定視窗按的、或主視窗縮小了：問題要看得到。
        window.activate_window();
        let (title, detail, buttons) = if local {
            (
                t!("quit-local", n = busy),
                t!("quit-local-detail"),
                vec![
                    gpui::PromptButton::ok(t!("quit-now")),
                    gpui::PromptButton::cancel(t!("cancel")),
                ],
            )
        } else {
            (
                t!("quit-agents", n = busy),
                t!("quit-agents-detail"),
                vec![
                    gpui::PromptButton::ok(t!("quit-now")),
                    gpui::PromptButton::new(t!("quit-put-away")),
                    gpui::PromptButton::cancel(t!("cancel")),
                ],
            )
        };
        let answer = window.prompt(gpui::PromptLevel::Info, &title, Some(&detail), &buttons, cx);
        cx.spawn(async move |_, cx| {
            let answer = answer.await;
            cx.update(|cx| match answer {
                Ok(0) => cx.quit(),
                Ok(1) if !local => put_away(cx),
                _ => {}
            });
        })
        .detach();
    }

    /// 關掉這個終端（結束裡面的程式）。
    fn close_session(&mut self, session: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.pane_of(session, cx) {
            self.spawner.close(SessionId(session));
            self.remove_pane(i, window, cx);
        }
    }

    /// 還沒用過的 shell：Plume 自己開的、沒有輸入過、沒有代理。
    fn unused(&self, i: usize, cx: &App) -> bool {
        let v = self.panes[i].read(cx);
        !v.touched
            && !v.pending
            && v.exit_code.is_none()
            && !self.agents.contains_key(&v.session_id().0)
    }

    // ---------- 浮層 ----------

    fn onboarding_open(&self) -> bool {
        #[cfg(unix)]
        return self.onboarding.is_some();
        #[cfg(not(unix))]
        false
    }

    // ---------- 右鍵選單 ----------

    /// 終端的右鍵選單：複製貼上、分割、交接；指著連結時多兩項。
    fn open_menu(
        &mut self,
        pane: &Entity<TerminalView>,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        use crate::menu::{Item, Menu};
        let Some(i) = self.panes.iter().position(|p| p == pane) else {
            return;
        };
        self.focused = i;
        let v = pane.read(cx);
        let mut items = Vec::new();
        if let Some(url) = v.link_under(at) {
            items.push(Item::open_link(t!("menu-open-link"), url.clone()));
            items.push(Item::copy_link(t!("menu-copy-link"), url));
            items.push(Item::Separator);
        }
        let act =
            |action: &'static str, key: &str| Item::action(action, tr(key, &[]), hint(cx, action));
        items.extend([
            act("terminal::Copy", "cmd-copy").enabled(v.has_selection()),
            act("terminal::Paste", "cmd-paste"),
            act("terminal::SelectAll", "cmd-select-all"),
            Item::Separator,
            act("terminal::Find", "cmd-find"),
            act("terminal::ClearScrollback", "cmd-clear-scrollback"),
            Item::Separator,
            act("plume::SplitRight", "cmd-split-right"),
            act("plume::SplitDown", "cmd-split-down"),
            Item::Separator,
            act("plume::OpenHandoff", "cmd-handoff"),
            act("plume::ClosePane", "cmd-close-pane"),
        ]);
        self.menu = Some(Menu::new(at, items));
        cx.notify();
    }

    fn run_menu(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        use crate::menu::Run;
        let Some(menu) = self.menu.take() else {
            return;
        };
        cx.notify();
        match menu.run(i) {
            Some(Run::Action(name)) => self.run_command(name, window, cx),
            Some(Run::Open(url)) => cx.open_url(&url),
            Some(Run::Copy(text)) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            }
            None => {}
        }
    }

    /// 選單開著時鍵盤歸它：↑↓ 選、Enter 執行，其他鍵收起來。
    fn menu_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        cx.stop_propagation();
        match ev.keystroke.key.as_str() {
            "up" => menu.step(-1),
            "down" => menu.step(1),
            "enter" | "space" => {
                if let Some(i) = menu.selected() {
                    return self.run_menu(i, window, cx);
                }
            }
            _ => self.menu = None,
        }
        cx.notify();
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let menu = self.menu.as_ref()?;
        let this = cx.entity().downgrade();
        let pick = std::rc::Rc::new(move |i: usize, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |wb, cx| wb.run_menu(i, window, cx));
        });
        Some(
            menu.render(plume_kit::tokens(cx), pick)
                .on_mouse_down_out(cx.listener(|wb, _, _, cx| {
                    wb.menu = None;
                    cx.notify();
                })),
        )
        .map(|m| crate::menu::place(menu.at, m))
    }

    /// 終端的字級：設定的，加上 ⌘＋、⌘－ 調的（只到關掉 Plume 為止）。
    fn style(&self, config: &plume_config::Config) -> TerminalStyle {
        let mut s = crate::style_of(config);
        s.font_size = (s.font_size + self.font_step).clamp(FONT_MIN, FONT_MAX);
        s
    }

    fn step_font(&mut self, by: f32, cx: &mut Context<Self>) {
        let size = (self.config.font.size + self.font_step + by).clamp(FONT_MIN, FONT_MAX);
        self.set_font_step(size - self.config.font.size, cx);
    }

    fn set_font_step(&mut self, step: f32, cx: &mut Context<Self>) {
        self.font_step = step;
        let style = self.style(&self.config);
        if style != self.spawner.style {
            self.spawner.style = style.clone();
            for p in &self.panes {
                p.update(cx, |v, cx| v.set_style(&style, cx));
            }
        }
    }

    /// 有浮層（歡迎設定、交接單、廣播、命令面板）蓋在終端上：鍵盤與滑鼠都是它的。
    fn overlay_open(&self) -> bool {
        self.onboarding_open()
            || self.sheet.is_some()
            || self.tutti.is_some()
            || self.rename.is_some()
            || self.palette.is_some()
    }

    /// 終端與分頁的動作：有浮層蓋著時不理會（不然會動到後面看不到的終端）。
    fn uncovered<A: 'static>(
        f: fn(&mut Self, &A, &mut Window, &mut Context<Self>),
    ) -> impl Fn(&mut Self, &A, &mut Window, &mut Context<Self>) {
        move |this, action, window, cx| {
            if !this.overlay_open() {
                f(this, action, window, cx)
            }
        }
    }

    /// ⌘W 在浮層裡：關掉最上面那個（歡迎設定不理會：它有自己的「略過」）。沒有浮層時回 false。
    fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.onboarding_open() {
            return true;
        }
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return true;
        }
        if self.sheet.is_some() || self.tutti.is_some() || self.rename.is_some() {
            self.close_sheet(window, cx);
            return true;
        }
        false
    }

    /// 視窗的兩件事：紅色按鈕收起 Plume（終端與代理本來就繼續跑，通知也要繼續來）；
    /// 焦點落空時（拿著焦點的輸入框不見了）還給焦點終端，不然鍵盤沒有人收。
    pub fn watch_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        window.on_window_should_close(cx, |_, cx| {
            put_away(cx);
            false
        });
        #[cfg(unix)]
        cx.observe_window_bounds(window, |wb, window, cx| wb.note_frame(window, cx))
            .detach();
        cx.set_global(MainWindow {
            window: window.window_handle(),
            workbench: cx.entity().downgrade(),
        });
        cx.on_focus_lost(window, |wb, window, cx| {
            if !wb.overlay_open()
                && let Some(p) = wb.panes.get(wb.focused)
            {
                let h = p.read(cx).focus_handle(cx);
                window.focus(&h, cx);
            }
        })
        .detach();
    }

    /// 記住視窗在哪裡（全螢幕時記回來之後的大小）。拖動時每一格都會叫：每秒才寫一次檔。
    #[cfg(unix)]
    fn note_frame(&mut self, window: &Window, cx: &App) {
        let (gpui::WindowBounds::Windowed(b)
        | gpui::WindowBounds::Maximized(b)
        | gpui::WindowBounds::Fullscreen(b)) = window.window_bounds();
        let Some(display) = window.display(cx).and_then(|d| d.uuid().ok()) else {
            return;
        };
        self.frame = Some(crate::setup::Frame {
            display: display.to_string(),
            x: b.origin.x.into(),
            y: b.origin.y.into(),
            w: b.size.width.into(),
            h: b.size.height.into(),
        });
    }

    /// 使用者看到這個終端了：代理的「已完成」變成「空閒」（plumed 會廣播新的狀態）。
    fn mark_seen(&self, session: u64) {
        #[cfg(unix)]
        if self.agents.get(&session).map(|a| a.state) == Some(AgentState::Done)
            && let Backend::Daemon(r) = &self.spawner.backend
        {
            r.seen(session);
        }
        #[cfg(not(unix))]
        let _ = session;
    }

    /// 拿掉第 i 個面板（不碰裡面的程式）。最後一個拿掉之前先開一個新的 shell 補上：
    /// Plume 不會因為關了一個終端就整個結束。開不起來時留著原來的面板。
    fn remove_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() <= 1 {
            let session = self.panes[i].read(cx).session_id().0;
            let cwd = self
                .workspace_of(session)
                .map(|p| p.to_path_buf())
                .filter(|p| p.is_dir())
                .or_else(|| std::env::current_dir().ok());
            let spec = match cwd {
                Some(d) => Spawn::login_shell().cwd(d),
                None => Spawn::login_shell(),
            };
            match self.spawner.spawn(spec, cx) {
                Ok(pane) => {
                    Self::subscribe(&pane, cx);
                    self.panes.push(pane);
                    self.tidy_tabs(cx);
                }
                Err(e) => {
                    self.note_error(t!("err-open-terminal", e = format!("{e:#}")));
                    cx.notify();
                    return;
                }
            }
        }
        let gone = self.panes[i].read(cx).session_id().0;
        // 同一個分頁裡還有別的終端：焦點留在這個分頁。
        let same_tab: Vec<u64> = self
            .tab_of(gone)
            .map(|t| self.tabs[t].sessions())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| *s != gone)
            .collect();
        self.panes.remove(i);
        if i < self.pane_ids.len() {
            self.pane_ids.remove(i);
        }
        for t in &mut self.tabs {
            split::remove(&mut t.root, gone);
        }
        let n = self.panes.len();
        let fix = |j: usize| if j > i { j - 1 } else { j.min(n - 1) };
        let in_same = |j: usize| self.pane_ids.get(j).is_some_and(|s| same_tab.contains(s));
        let next = if self.partner != i && (same_tab.is_empty() || in_same(fix(self.partner))) {
            fix(self.partner)
        } else if let Some(j) = (0..n).find(|&j| in_same(j)) {
            j
        } else {
            i.min(n - 1)
        };
        self.partner = fix(self.partner);
        self.focused = next;
        self.focus_pane(next, window, cx);
    }

    // ---------- plumed ----------

    /// 啟動時的連線狀態：連不上的原因（終端改在 Plume 裡跑），或連上時 daemon 存不存得下來。
    #[cfg(unix)]
    pub fn set_daemon_status(&mut self, local_reason: Option<(String, Option<u32>)>) {
        self.old_daemon = local_reason.as_ref().and_then(|(_, pid)| *pid);
        self.local_reason = local_reason.map(|(why, _)| why.into());
        if let Backend::Daemon(r) = &self.spawner.backend {
            self.storage = r.storage().map(Into::into);
        }
    }

    /// 打開設定視窗（⌘,）；已經開著就拿到前面。
    #[cfg(unix)]
    fn open_settings(
        &mut self,
        category: Option<crate::settings::Category>,
        cx: &mut Context<Self>,
    ) {
        use crate::settings::{Category, Settings, SettingsEvent};
        if let Some((handle, entity, _)) = &self.settings
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            if let Some(cat) = category {
                entity.update(cx, |s, cx| s.show(cat, cx));
            }
            return;
        }
        let config = self.config.clone();
        let daemon = match &self.spawner.backend {
            Backend::Daemon(r) => Some(r.daemon_pid()),
            Backend::Local(_) => None,
        };
        let category = category.unwrap_or(Category::General);
        let bounds = gpui::Bounds::centered(None, gpui::size(px(920.0), px(660.0)), cx);
        let opened = cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(t!("settings-title").into()),
                    appears_transparent: true,
                    traffic_light_position: Some(gpui::point(px(14.0), px(14.0))),
                }),
                window_min_size: Some(gpui::size(px(640.0), px(420.0))),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| Settings::new(config, daemon, category, window, cx)),
        );
        cx.spawn(async move |this, cx| {
            let handle = match opened.await {
                Ok(h) => h,
                Err(e) => {
                    log::warn!("無法打開設定視窗：{e:#}");
                    return;
                }
            };
            let Ok(entity) = handle.update(cx, |_, _, cx| cx.entity()) else {
                return;
            };
            this.update(cx, |this, cx| {
                let sub = cx.subscribe(&entity, |this, _, ev: &SettingsEvent, cx| match ev {
                    SettingsEvent::Changed => {
                        this.config_stamp = Self::config_stamp();
                        this.reload_config(cx);
                    }
                    // 在設定裡可能讓 Plume 認得了代理：引導重新檢查。
                    SettingsEvent::Acted => {
                        if this.welcome.is_some() {
                            this.recheck_welcome(cx);
                        }
                    }
                });
                this.settings = Some((handle, entity, sub));
            })
            .ok();
        })
        .detach();
    }

    /// 打開歡迎設定（第一次打開時、命令面板的「歡迎設定」）。
    #[cfg(unix)]
    fn open_onboarding(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        use crate::onboarding::{Onboarding, OnboardingEvent};
        self.sheet = None;
        self.tutti = None;
        self.palette = None;
        let config = self.config.clone();
        let cwd = std::env::current_dir().ok();
        let o = cx.new(|cx| Onboarding::new(config, step, cwd, cx));
        let sub = cx.subscribe_in(
            &o,
            window,
            |this, o, ev: &OnboardingEvent, window, cx| match ev {
                OnboardingEvent::Changed => {
                    this.config_stamp = Self::config_stamp();
                    this.reload_config(cx);
                }
                OnboardingEvent::TestNotification => {
                    let n = plume_agents::notify::Notice {
                        title: t!("onb-test-title"),
                        body: t!("onb-test-body"),
                        urgent: false,
                        session: 0,
                    };
                    crate::notify::post(this.notify_mode, &n, true);
                    o.update(cx, |o, cx| o.notified(cx));
                }
                OnboardingEvent::Finish(projects) => {
                    let projects = projects.clone();
                    this.finish_onboarding(projects, window, cx);
                }
            },
        );
        window.focus(&o.focus_handle(cx), cx);
        self.onboarding = Some((o, sub));
        cx.notify();
    }

    /// 歡迎設定做完（或略過）：記下來，每個選了的資料夾開一個終端，再打開右欄的引導。
    #[cfg(unix)]
    fn finish_onboarding(
        &mut self,
        projects: Vec<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.onboarding = None;
        crate::setup::set_onboarded();
        // 打開 Plume 時開的那個 shell（在家目錄、沒有代理）：歡迎設定蓋著它，沒有用過；
        // 選了資料夾就換成那些。
        // 用過的（從命令面板再打開歡迎設定）不動。
        let starter = (self.panes.len() == 1 && !projects.is_empty() && self.unused(0, cx))
            .then(|| self.panes[0].read(cx).session_id())
            .filter(|s| self.workspace_of(s.0).map(|p| p.to_path_buf()) == dirs::home_dir());
        let mut last = None;
        for p in &projects {
            match self.spawner.spawn(Spawn::login_shell().cwd(p.clone()), cx) {
                Ok(pane) => {
                    Self::subscribe(&pane, cx);
                    self.panes.push(pane);
                    last = Some(self.panes.len() - 1);
                }
                Err(e) => self.note_error(t!("err-open-terminal", e = format!("{e:#}"))),
            }
        }
        if let (Some(s), Some(_)) = (starter, last) {
            self.spawner.close(s);
            self.focus_pane(1, window, cx);
            self.remove_pane(0, window, cx);
            last = Some(self.panes.len() - 1);
        }
        match last {
            Some(i) => self.focus_pane(i, window, cx),
            None => {
                if let Some(p) = self.panes.get(self.focused) {
                    let h = p.read(cx).focus_handle(cx);
                    window.focus(&h, cx);
                }
            }
        }
        if !crate::setup::welcomed() {
            self.start_welcome(cx);
            if let (Some(g), Some(p)) = (&mut self.welcome, projects.first()) {
                g.set_project(p.clone());
            }
        }
        cx.notify();
    }

    #[cfg(unix)]
    fn onboarding_overlay(&self) -> Option<Entity<crate::onboarding::Onboarding>> {
        self.onboarding.as_ref().map(|(o, _)| o.clone())
    }

    #[cfg(not(unix))]
    fn onboarding_overlay(&self) -> Option<gpui::Empty> {
        None
    }

    /// 打開首次啟動引導（第一次連上 plumed 時、命令面板的「開始使用」）。
    #[cfg(unix)]
    fn start_welcome(&mut self, cx: &mut Context<Self>) {
        if self.welcome.is_none() {
            let project = std::env::current_dir().unwrap_or_default();
            let first = self.handoffs.keys().max().copied().unwrap_or(0);
            self.welcome = Some(crate::welcome::Guide::new(project, first));
        }
        self.side = Some(Side::Start);
        self.recheck_welcome(cx);
        cx.notify();
    }

    /// 重新檢查代理（在背景：要問登入 shell 的 PATH）。
    #[cfg(unix)]
    fn recheck_welcome(&mut self, cx: &mut Context<Self>) {
        let Some((plume, home, shell)) = crate::setup_ui::context() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let setup = cx
                .background_spawn(async move { crate::setup::check(&plume, &home, &shell) })
                .await;
            this.update(cx, |wb: &mut Workbench, cx| {
                if let Some(g) = &mut wb.welcome {
                    g.setup = Some(setup);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    #[cfg(unix)]
    fn welcome_facts(&self) -> crate::welcome::Facts {
        let first = self.welcome.as_ref().map_or(0, |g| g.first_handoff);
        crate::welcome::Facts {
            agents_running: self.agents.values().filter(|a| a.agent.is_some()).count(),
            handoff_done: self
                .handoffs
                .values()
                .any(|h| h.id > first && h.state == plume_handoff::State::Done),
        }
    }

    /// 每秒看一次引導是不是都完成了：完成就記下看過了，切回「開始」分頁說用了多久。
    #[cfg(unix)]
    fn check_welcome(&mut self, cx: &mut Context<Self>) {
        let facts = self.welcome_facts();
        let Some(g) = &mut self.welcome else {
            return;
        };
        if g.update(&facts) {
            cx.notify();
        }
        if g.finished.is_none() && g.complete() {
            g.finished = Some(g.started.elapsed());
            log::info!("首次啟動引導完成：{:?}", g.finished);
            crate::setup::set_welcomed();
            self.side = Some(Side::Start);
            cx.notify();
        }
    }

    #[cfg(unix)]
    fn welcome_act(
        &mut self,
        act: crate::welcome::Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::welcome::Act;
        match act {
            Act::Integrate(agent) => {
                let Some((plume, home, _)) = crate::setup_ui::context() else {
                    return;
                };
                if let Some(g) = &mut self.welcome {
                    g.busy = true;
                    g.note = None;
                }
                cx.spawn(async move |this, cx| {
                    let r = cx
                        .background_spawn(
                            async move { crate::setup::integrate(agent, &plume, &home) },
                        )
                        .await;
                    this.update(cx, |wb: &mut Workbench, cx| {
                        if let Some(g) = &mut wb.welcome {
                            g.busy = false;
                            g.note = Some(match r {
                                Ok(m) if agent == plume_agents::hooks::Agent::Codex => {
                                    (t!("hooks-codex-trust", m = m).into(), false)
                                }
                                Ok(m) => (m.into(), false),
                                Err(e) => (e.into(), true),
                            });
                        }
                        wb.recheck_welcome(cx);
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
                cx.notify();
            }
            Act::Folder => {
                let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(t!("use-this-folder").into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = rx.await
                        && let Some(p) = paths.into_iter().next()
                    {
                        this.update(cx, |wb: &mut Workbench, cx| {
                            if let Some(g) = &mut wb.welcome {
                                g.set_project(p);
                            }
                            cx.notify();
                        })
                        .ok();
                    }
                })
                .detach();
            }
            Act::OpenAgents => self.open_agent_pair(window, cx),
            Act::Review => {
                // 從第一個代理的終端開審閱的交接單。
                let first = self
                    .welcome
                    .as_ref()
                    .and_then(|g| g.pair().first().map(|a| a.command));
                if let Some(i) = self.panes.iter().position(|p| {
                    let s = p.read(cx).session_id().0;
                    self.agents.get(&s).and_then(|a| a.agent.as_deref()) == first
                }) {
                    self.focus_pane(i, window, cx);
                }
                self.open_sheet(crate::handoffs::Prefill::review(), window, cx);
            }
            Act::Close => {
                crate::setup::set_welcomed();
                self.welcome = None;
                if self.side == Some(Side::Start) {
                    self.side = None;
                }
                cx.notify();
            }
        }
    }

    /// 在專案裡並排開兩個代理：各開一個登入 shell，打進啟動代理的命令（代理結束後回到 shell）。
    #[cfg(unix)]
    fn open_agent_pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = &self.welcome else {
            return;
        };
        let launches: Vec<String> = g.pair().iter().map(|a| a.launch()).collect();
        let project = g.project.clone();
        let mut opened = Vec::new();
        for launch in launches {
            match self
                .spawner
                .spawn(Spawn::login_shell().cwd(project.clone()), cx)
            {
                Ok(pane) => {
                    Self::subscribe(&pane, cx);
                    let line = format!("{launch}\r");
                    pane.update(cx, |v, _| v.inject_input(line.as_bytes()));
                    self.panes.push(pane);
                    opened.push(self.panes.len() - 1);
                }
                Err(e) => self.note_error(t!("err-open-terminal", e = format!("{e:#}"))),
            }
        }
        match opened[..] {
            [a, b] => {
                // 新的分頁，左右各一個。
                let ids: Vec<u64> = [a, b]
                    .iter()
                    .map(|&i| self.panes[i].read(cx).session_id().0)
                    .collect();
                self.tabs.push(Tab::with(split::row(&ids)));
                self.tab = self.tabs.len() - 1;
                self.zoomed = false;
                self.focus_pane(b, window, cx);
                self.focus_pane(a, window, cx);
            }
            [a] => self.focus_pane(a, window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// 換介面光線並記進設定檔（下次打開還是它）。
    fn choose_light(&mut self, light: Light, cx: &mut Context<Self>) {
        self.set_light(light, cx);
        let Some(path) = plume_config::path() else {
            return;
        };
        let change =
            plume_config::Change::new("ui", "light", plume_config::Value::Str(light.name().into()));
        match plume_config::write(&path, &[change]) {
            Ok(()) => {
                self.config.ui.light = light;
                self.config.ui.auto_light = false;
                self.config_stamp = Self::config_stamp();
            }
            Err(e) => self.note_error(t!("err-save-light", e = e.to_string())),
        }
    }

    /// 把在跑的 plumed 換成這一版的，終端裡的程式繼續跑。連不上舊版時開的終端跑在 Plume 裡，
    /// 換過去就關掉了：裡面有東西在跑先問。太舊、不會換的 plumed 只能重新啟動（也先問）。
    #[cfg(unix)]
    pub(super) fn update_daemon(&mut self, pid: u32, window: &mut Window, cx: &mut Context<Self>) {
        let local = matches!(self.spawner.backend, Backend::Local(_));
        let n = self.running(&self.pane_ids, cx).len();
        if !local || n == 0 {
            self.switch_daemon(pid, window, cx);
            return;
        }
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &t!("update-ask"),
            Some(&t!("update-ask-local", n = n)),
            &[
                gpui::PromptButton::ok(t!("strip-update")),
                gpui::PromptButton::cancel(t!("cancel")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                    wb.switch_daemon(pid, window, cx)
                });
            }
        })
        .detach();
    }

    #[cfg(unix)]
    fn switch_daemon(&mut self, pid: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plumed) = crate::plumed_path() else {
            return;
        };
        if std::mem::replace(&mut self.switching, true) {
            return;
        }
        self.note(t!("updating-daemon"));
        cx.notify();
        let socket = plume_ipc::socket_path();
        cx.spawn_in(window, async move |this, cx| {
            let asked = cx
                .background_spawn(async move { plume_ipc::upgrade(&socket, &plumed) })
                .await;
            let agreed = asked.is_ok();
            let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| match asked {
                // 接在 plumed 上的：連線斷了自己會重新連上。
                Ok(()) if matches!(wb.spawner.backend, Backend::Daemon(_)) => {}
                Ok(()) => wb.reconnect(window, cx),
                Err(e) => {
                    log::warn!("plumed（pid {pid}）換不成新版：{e:#}");
                    wb.switching = false;
                    wb.ask_restart_daemon(pid, window, cx);
                }
            });
            if !agreed {
                return;
            }
            // 答應了卻一直沒換（還有事做不完）：說一聲，之後可以再按一次。
            cx.background_executor().timer(SWITCH_WAIT).await;
            let _ = this.update(cx, |wb: &mut Workbench, cx| {
                if wb.switching && !wb.daemon_lost && !wb.reconnecting {
                    wb.switching = false;
                    wb.note_error(t!("err-update-daemon"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 重新啟動換不成新版的 plumed 之前先問：在跑的程式會停下來。
    #[cfg(unix)]
    pub(super) fn ask_restart_daemon(
        &mut self,
        pid: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = match &self.spawner.backend {
            // 協議不合、連不上的舊版：不知道裡面有什麼。
            Backend::Local(_) => t!("restart-ask-unknown"),
            Backend::Daemon(_) => match self.running(&self.pane_ids, cx).len() {
                0 => t!("restart-ask-none"),
                n => t!("restart-ask-running", n = n),
            },
        };
        let detail = format!("{}\n{detail}", t!("restart-ask-old"));
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &t!("restart-ask"),
            Some(&detail),
            &[
                gpui::PromptButton::ok(t!("strip-restart")),
                gpui::PromptButton::cancel(t!("cancel")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                    wb.restart_old_daemon(pid, window, cx)
                });
            }
        })
        .detach();
    }

    /// 結束更新前的舊版 plumed（它會存好終端、放開 socket），再連上新版：終端從資料庫接回，
    /// 之前在跑的程式是「待續」。現在在 Plume 裡跑的終端會被換掉。
    #[cfg(unix)]
    fn restart_old_daemon(&mut self, pid: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.old_daemon = None;
        self.note(t!("restarting-daemon"));
        let socket = plume_ipc::socket_path();
        cx.spawn_in(window, async move |this, cx| {
            let stopped = cx
                .background_spawn(async move {
                    let sent = std::process::Command::new("/bin/kill")
                        .args(["-TERM", &pid.to_string()])
                        .status()
                        .is_ok_and(|s| s.success());
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while sent && Instant::now() < deadline {
                        if !socket.exists() {
                            return true;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    false
                })
                .await;
            let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                if stopped {
                    wb.reconnect(window, cx);
                } else {
                    wb.old_daemon = Some(pid);
                    wb.note_error(t!("err-old-daemon-alive", pid = pid));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// daemon 的事件：別處關掉的會話，面板跟著拿掉；連線斷了就在底部那條說。
    #[cfg(unix)]
    pub fn watch_daemon(
        &mut self,
        events: async_channel::Receiver<plume_ipc::Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_past(cx);
        if let Backend::Daemon(r) = &self.spawner.backend
            && let Ok(list) = r.list()
        {
            for s in list {
                self.procs.insert(s.id, Proc::of(&s));
                if let Some(g) = s.git {
                    self.git_stats.insert(s.id, g.stat);
                    self.git_info.insert(s.id, g);
                }
                if !s.agent.is_unknown() {
                    // 開窗前就在等的不通知（使用者正看著），只算進徽章。
                    let _ = self.notices.observe(s.id, &s.agent, now_ms());
                    self.agents.insert(s.id, s.agent);
                }
            }
            crate::notify::badge(self.notify_mode, self.notices.waiting());
        }
        if let Backend::Daemon(r) = &self.spawner.backend
            && let Ok(list) = r.handoffs()
        {
            self.handoffs = list.into_iter().map(|h| (h.id, h)).collect();
        }
        if let Backend::Daemon(r) = &self.spawner.backend
            && let Ok(list) = r.runs()
        {
            self.runs = list.into_iter().map(|r| (r.id, r)).collect();
        }
        let show = self.show.take();
        match show.as_deref() {
            Some("handoffs") => self.side = Some(Side::Handoffs),
            Some("changes") => self.side = Some(Side::Changes),
            Some("parallel") => self.open_sheet(crate::handoffs::Prefill::parallel(), window, cx),
            Some("tutti") => self.open_tutti(window, cx),
            Some("settings") => self.open_settings(None, cx),
            // onboarding、onboarding-3：從第幾步打開歡迎設定（截圖用）。
            Some(other) if other == "onboarding" || other.starts_with("onboarding-") => {
                let step = other
                    .strip_prefix("onboarding-")
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(1);
                self.open_onboarding(step.saturating_sub(1), window, cx)
            }
            // settings-terminal 之類：打開那個分類（截圖用）。
            Some(other)
                if let Some(cat) = other
                    .strip_prefix("settings-")
                    .and_then(crate::settings::Category::from_slug) =>
            {
                self.open_settings(Some(cat), cx)
            }
            Some("welcome") => self.start_welcome(cx),
            // 檢查完代理就「並排打開」（端到端測試用，不必送點擊）。
            Some("welcome-agents") => {
                self.start_welcome(cx);
                cx.spawn_in(window, async move |this, cx| {
                    for _ in 0..100 {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let done = this
                            .update_in(cx, |wb: &mut Workbench, window, cx| {
                                let checked =
                                    wb.welcome.as_ref().is_some_and(|g| g.setup.is_some());
                                if checked {
                                    wb.open_agent_pair(window, cx);
                                }
                                checked
                            })
                            .unwrap_or(true);
                        if done {
                            break;
                        }
                    }
                })
                .detach();
            }
            Some("sheet") => self.open_sheet(crate::handoffs::Prefill::blank(), window, cx),
            Some("review") => self.open_sheet(crate::handoffs::Prefill::review(), window, cx),
            Some("preview") => {
                self.open_sheet(crate::handoffs::Prefill::review(), window, cx);
                if let Some((s, _)) = &self.sheet {
                    s.update(cx, |s, cx| s.preview(cx));
                }
            }
            _ => {}
        }
        // 第一次用 Plume：先做歡迎設定，做完再打開右欄的引導。
        if show.is_none() && self.onboarding.is_none() && !crate::setup::onboarded() {
            self.open_onboarding(crate::setup::onboarding_step(), window, cx);
        } else if show.is_none() && self.welcome.is_none() && !crate::setup::welcomed() {
            // 已經做過交接的（更新之前就在用）不必看。
            if self
                .handoffs
                .values()
                .any(|h| h.state == plume_handoff::State::Done)
            {
                crate::setup::set_welcomed();
            } else {
                self.start_welcome(cx);
            }
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(ev) = events.recv().await {
                if let plume_ipc::Event::Handoff { handoff } = ev {
                    let alive = this.update(cx, |wb: &mut Workbench, cx| {
                        // 交接做完：合上（看著它從進行中變成做完的才響，每個最多一次）。
                        if handoff.state == plume_handoff::State::Done {
                            match wb.handoffs.get(&handoff.id).map(|h| h.state) {
                                Some(before) if before != plume_handoff::State::Done => {
                                    wb.sounds.chime(handoff.id, Instant::now());
                                }
                                _ => wb.sounds.seen_done(handoff.id),
                            }
                        }
                        wb.handoffs.insert(handoff.id, *handoff);
                        cx.notify();
                    });
                    if alive.is_err() {
                        return;
                    }
                    continue;
                }
                if let plume_ipc::Event::Notified {
                    session,
                    title,
                    body,
                } = ev
                {
                    let alive = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                        let place = wb.pane_of(session, cx).map(|i| wb.pane_label(i, cx));
                        let n = plume_agents::notify::Notice {
                            title: title.or(place).unwrap_or_else(|| "Plume".into()),
                            body,
                            urgent: false,
                            session,
                        };
                        crate::notify::post(wb.notify_mode, &n, !window.is_window_active());
                    });
                    if alive.is_err() {
                        return;
                    }
                    continue;
                }
                if let plume_ipc::Event::Storage { problem } = ev {
                    let alive = this.update(cx, |wb: &mut Workbench, cx| {
                        wb.storage = problem.map(Into::into);
                        cx.notify();
                    });
                    if alive.is_err() {
                        return;
                    }
                    continue;
                }
                if let plume_ipc::Event::Run { run } = ev {
                    let alive = this.update(cx, |wb: &mut Workbench, cx| {
                        wb.runs.insert(run.id, *run);
                        cx.notify();
                    });
                    if alive.is_err() {
                        return;
                    }
                    continue;
                }
                if let plume_ipc::Event::Git { session, git } = ev {
                    let alive = this.update(cx, |wb: &mut Workbench, cx| {
                        match git {
                            Some(g) => {
                                wb.git_stats.insert(session, g.stat);
                                wb.git_info.insert(session, g);
                            }
                            None => {
                                wb.git_stats.remove(&session);
                                wb.git_info.remove(&session);
                            }
                        };
                        // 正看著的清單：重新拿一次（摘要變了，清單或 diff 也變了）。
                        if wb.changes.session == Some(session) {
                            wb.load_changes(session, cx);
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        return;
                    }
                    continue;
                }
                if let plume_ipc::Event::Agent { session, status } = ev {
                    let alive = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                        let done = status.state == AgentState::Done;
                        wb.notice(session, &status, window, cx);
                        let before = wb.agents.get(&session).and_then(|a| plan_ratio(a.plan));
                        if before != plan_ratio(status.plan) {
                            match before {
                                Some(r) => wb.plan_from.insert(session, r),
                                None => wb.plan_from.remove(&session),
                            };
                        }
                        if status.is_unknown() {
                            wb.agents.remove(&session);
                            wb.refresh_past(cx);
                        } else {
                            wb.agents.insert(session, *status);
                        }
                        wb.sync_menubar();
                        // 正看著的終端做完了：直接算看過。
                        let focused = wb.panes.get(wb.focused).map(|p| p.read(cx).session_id().0);
                        if done && focused == Some(session) && window.is_window_active() {
                            wb.mark_seen(session);
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        return;
                    }
                    continue;
                }
                // 別處（`plume spawn`、代理、交接）開的會話：加一個面板，不搶焦點。
                if let plume_ipc::Event::SessionAdded { session } = ev {
                    let asked = this.update(cx, |wb: &mut Workbench, cx| {
                        let Backend::Daemon(r) = &wb.spawner.backend else {
                            return None;
                        };
                        if wb.pane_of(session, cx).is_some() {
                            return None;
                        }
                        let r = r.clone();
                        Some(cx.background_spawn(async move { r.list() }))
                    });
                    let info = match asked {
                        Ok(Some(task)) => task
                            .await
                            .ok()
                            .and_then(|l| l.into_iter().find(|s| s.id == session)),
                        Ok(None) => None,
                        Err(_) => return,
                    };
                    let Some(info) = info else { continue };
                    if this
                        .update(cx, |wb: &mut Workbench, cx| wb.add_session(&info, cx))
                        .is_err()
                    {
                        return;
                    }
                    continue;
                }
                if let plume_ipc::Event::SessionResumed { session } = ev {
                    let alive = this.update(cx, |wb: &mut Workbench, cx| {
                        for p in &wb.panes {
                            if p.read(cx).session_id().0 == session {
                                p.update(cx, |v, cx| {
                                    v.exit_code = None;
                                    v.pending = false;
                                    cx.notify();
                                });
                            }
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        return;
                    }
                    continue;
                }
                if let plume_ipc::Event::SessionClosed { session } = ev {
                    let alive = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                        let found = wb
                            .panes
                            .iter()
                            .position(|p| p.read(cx).session_id().0 == session);
                        wb.agents.remove(&session);
                        wb.refresh_past(cx);
                        wb.plan_from.remove(&session);
                        wb.notices.forget(session);
                        crate::notify::badge(wb.notify_mode, wb.notices.waiting());
                        wb.sync_menubar();
                        if let Some(i) = found {
                            wb.remove_pane(i, window, cx);
                        }
                    });
                    if alive.is_err() {
                        return;
                    }
                }
            }
            // 連線斷了（daemon 結束、重啟、升級）：重新連上，接回終端。
            let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                wb.daemon_lost = true;
                wb.reconnect(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 別處開的會話：接上，放進它該在的分頁，不搶焦點。
    #[cfg(unix)]
    fn add_session(&mut self, info: &plume_ipc::SessionInfo, cx: &mut Context<Self>) {
        // 等清單的時候可能已經有了（這個視窗自己開的）。
        if self.pane_of(info.id, cx).is_some() {
            return;
        }
        match self.spawner.reattach(info, cx) {
            Ok(pane) => {
                Self::subscribe(&pane, cx);
                self.panes.push(pane);
                let focused = self.focused;
                for (j, p) in self.panes.iter().enumerate() {
                    p.update(cx, |v, _| v.set_active(j == focused));
                }
                if let Some(run) = info.run {
                    self.lanes.entry(run).or_default().push(info.id);
                }
                let run = info.run.map(|r| {
                    (
                        t!("tab-run", run = plume_handoff::run::run_label(r)),
                        self.lanes[&r].clone(),
                    )
                });
                place(&mut self.tabs, info.id, info.beside, run);
                // 視窗收起來時不重畫：分頁現在就對齊，下一個開在它旁邊的才找得到它。
                self.tidy_tabs(cx);
                cx.notify();
            }
            Err(e) => log::error!("無法接上會話 {}：{e:#}", info.id),
        }
    }

    /// 重新連上 plumed（沒在跑就啟動它：會話從資料庫回來，之前在跑的是「待續」）。
    /// 間隔遞增，試幾次都不行就停下來，底部那條寫出原因，點一下再試（避免 plumed 一啟動就崩潰時一直重開）。
    #[cfg(unix)]
    fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reconnecting {
            return;
        }
        let Some(plumed) = crate::plumed_path() else {
            return;
        };
        self.reconnecting = true;
        self.daemon_error = None;
        let socket = plume_ipc::socket_path();
        cx.spawn_in(window, async move |this, cx| {
            let mut last = String::new();
            for wait in RECONNECT_WAITS {
                cx.background_executor().timer(wait).await;
                let (s, p) = (socket.clone(), plumed.clone());
                let tried = cx
                    .background_spawn(async move { crate::remote::Remote::connect(&s, &p) })
                    .await;
                match tried {
                    Ok((r, events)) => {
                        let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                            wb.reconnected(r, events, window, cx)
                        });
                        return;
                    }
                    Err(e) => {
                        log::warn!("重新連上 plumed 失敗：{e:#}");
                        last = format!("{e:#}");
                    }
                }
            }
            let _ = this.update(cx, |wb: &mut Workbench, cx| {
                wb.reconnecting = false;
                wb.switching = false;
                wb.daemon_error = Some(last.into());
                cx.notify();
            });
        })
        .detach();
    }

    /// 連上了：照原來的順序接回每個終端（daemon 重啟過的話會話 ID 會變，就照它的順序），
    /// 代理狀態、變更、交接、並行執行重新讀一次。
    #[cfg(unix)]
    fn reconnected(
        &mut self,
        r: crate::remote::Remote,
        events: async_channel::Receiver<plume_ipc::Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old: Vec<u64> = self
            .panes
            .iter()
            .map(|p| p.read(cx).session_id().0)
            .collect();
        self.storage = r.storage().map(Into::into);
        self.spawner.backend = Backend::Daemon(r.clone());
        if let Some((_, s, _)) = &self.settings {
            let pid = r.daemon_pid();
            s.update(cx, |s, cx| s.set_daemon(Some(pid), cx));
        }
        let mut list = r.list().unwrap_or_else(|e| {
            log::error!("無法列出會話：{e:#}");
            Vec::new()
        });
        if list.iter().all(|s| old.contains(&s.id)) {
            list.sort_by_key(|s| old.iter().position(|o| *o == s.id));
        }
        let mut panes = Vec::new();
        for info in &list {
            match self.spawner.reattach(info, cx) {
                Ok(p) => panes.push(p),
                Err(e) => log::error!("無法接回會話 {}：{e:#}", info.id),
            }
        }
        if panes.is_empty() {
            let spec = plume_pty::Spawn::login_shell();
            match self.spawner.spawn(spec, cx) {
                Ok(p) => panes.push(p),
                Err(e) => {
                    self.daemon_error = Some(format!("{e:#}").into());
                    self.reconnecting = false;
                    cx.notify();
                    return;
                }
            }
        }
        for p in &panes {
            Self::subscribe(p, cx);
        }
        let n = panes.len();
        // 舊的面板（連線已經斷了）丟掉：視圖關掉自己的通道。
        drop(std::mem::replace(&mut self.panes, panes));
        self.focused = self.focused.min(n - 1);
        self.partner = self.partner.min(n - 1);
        for s in old {
            self.plan_from.remove(&s);
            self.notices.forget(s);
        }
        self.agents.clear();
        self.git_stats.clear();
        self.handoffs.clear();
        self.runs.clear();
        self.confirm = None;
        self.daemon_lost = false;
        self.reconnecting = false;
        self.daemon_error = None;
        self.local_reason = None;
        self.old_daemon = None;
        match (std::mem::take(&mut self.switching), r.other_version()) {
            (true, None) => self.note(t!("daemon-updated", n = n)),
            (true, Some(_)) => self.note_error(t!("err-update-daemon")),
            _ => self.note(t!("reconnected", n = n, pid = r.daemon_pid())),
        }
        log::info!("重新連上 plumed（pid {}），接回 {n} 個終端", r.daemon_pid());
        self.watch_daemon(events, window, cx);
        // 正在寫的交接單、廣播留著：焦點也還給它。
        if !self.overlay_open() {
            self.focus_pane(self.focused, window, cx);
        }
        cx.notify();
    }

    // ---------- 設定檔 ----------

    fn config_stamp() -> Option<SystemTime> {
        plume_config::path()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
    }

    /// 選單列的羽毛：照設定放上或拿掉（量測時不放）。
    pub fn watch_menubar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        self.window_handle = Some(handle);
        // 點了通知：和點選單列的那一項一樣，回到那個終端。
        #[cfg(unix)]
        if let Some(rx) = crate::notify::clicks(self.notify_mode) {
            cx.spawn(async move |this, cx| {
                while let Ok(s) = rx.recv().await {
                    let alive = cx.update_window(handle, |_, window, cx| {
                        this.update(cx, |wb, cx| {
                            wb.on_menubar_pick(crate::menubar::Pick::Session(s), window, cx)
                        })
                    });
                    if !matches!(alive, Ok(Ok(()))) {
                        break;
                    }
                }
            })
            .detach();
        }
        let on = self.config.ui.menu_bar;
        self.set_menubar(on, cx);
    }

    fn set_menubar(&mut self, on: bool, cx: &mut Context<Self>) {
        match (on && self.bench.is_none(), self.menubar.is_some()) {
            (true, false) => {
                let (Some(rx), Some(handle)) = (crate::menubar::install(), self.window_handle)
                else {
                    return;
                };
                self.menubar = Some(crate::menubar::State::default());
                cx.spawn(async move |this, cx| {
                    while let Ok(pick) = rx.recv().await {
                        let alive = cx.update_window(handle, |_, window, cx| {
                            this.update(cx, |wb, cx| wb.on_menubar_pick(pick, window, cx))
                        });
                        if !matches!(alive, Ok(Ok(()))) {
                            break;
                        }
                    }
                })
                .detach();
                cx.notify();
            }
            (false, true) => {
                crate::menubar::hide();
                self.menubar = None;
            }
            _ => {}
        }
    }

    /// 選單列上點了一項、或點了通知：Plume 拿到前面，回到那個終端。
    fn on_menubar_pick(
        &mut self,
        pick: crate::menubar::Pick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.activate(true);
        window.activate_window();
        if let crate::menubar::Pick::Session(s) = pick
            && let Some(i) = self.pane_of(s, cx)
        {
            self.focus_pane(i, window, cx);
        }
    }

    /// 選單列跟著側欄的「等你」：等你的（等最久的在前）、有沒有出錯的。
    /// 狀態一變就叫（Plume 隱藏或縮小時視窗不重畫，選單列也要跟著），畫之前也比對一次。
    fn sync_menubar(&mut self) {
        if self.menubar.is_none() {
            return;
        }
        let mut waiting: Vec<crate::menubar::Entry> = self
            .agents
            .iter()
            .filter(|(_, a)| a.state == AgentState::Blocked)
            .map(|(s, a)| crate::menubar::Entry {
                session: *s,
                who: a.agent.clone().unwrap_or_else(|| t!("terminal")),
                place: self
                    .workspace_of(*s)
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
                what: request_text(a),
                since: a.since,
            })
            .collect();
        waiting.sort_by_key(|e| (e.since, e.session));
        let failed = self.agents.values().any(|a| a.state == AgentState::Errored);
        let state = crate::menubar::State { waiting, failed };
        if self.menubar.as_ref() != Some(&state) {
            crate::menubar::update(&state);
            self.menubar = Some(state);
        }
    }

    /// 問 plumed 每個終端前景在跑什麼（在背景問，變了才重畫）。
    #[cfg(unix)]
    fn poll_procs(&mut self, cx: &mut Context<Self>) {
        let Backend::Daemon(r) = &self.spawner.backend else {
            return;
        };
        let r = r.clone();
        cx.spawn(async move |this, cx| {
            let Ok(list) = cx.background_spawn(async move { r.list() }).await else {
                return;
            };
            this.update(cx, |wb: &mut Workbench, cx| {
                let procs: HashMap<u64, Proc> = list.iter().map(|s| (s.id, Proc::of(s))).collect();
                if procs != wb.procs {
                    wb.procs = procs;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// 記下啟動時的設定，之後每秒檢查設定檔，改了就重新載入。
    pub fn watch_config(
        &mut self,
        config: plume_config::Config,
        warnings: &[String],
        cx: &mut Context<Self>,
    ) {
        self.sounds.on = config.ui.sound;
        self.config = config;
        self.config_stamp = Self::config_stamp();
        self.set_config_note(warnings);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |wb: &mut Workbench, cx| {
                    let stamp = Self::config_stamp();
                    if stamp != wb.config_stamp {
                        wb.config_stamp = stamp;
                        wb.reload_config(cx);
                    }
                    #[cfg(unix)]
                    wb.sync_layout();
                    #[cfg(unix)]
                    wb.check_welcome(cx);
                    // 自動光線：系統的深淺色變了就換。
                    if wb.config.ui.auto_light && wb.config.ui.resolve(crate::system_dark(cx)) {
                        wb.set_light(wb.config.ui.light, cx);
                    }
                    // 活動軌跡跟著時間往左移、「N 分鐘前」要更新：有代理在跑時每 5 秒重畫側欄。
                    wb.seconds += 1;
                    #[cfg(unix)]
                    if wb.seconds.is_multiple_of(2) {
                        wb.poll_procs(cx);
                    }
                    if wb
                        .prompt_note
                        .as_ref()
                        .is_some_and(|(_, at, _)| at.elapsed() > Duration::from_secs(8))
                    {
                        wb.prompt_note = None;
                        cx.notify();
                    }
                    if wb.seconds.is_multiple_of(5)
                        && wb
                            .agents
                            .values()
                            .any(|a| !a.trail.is_empty() || a.state == AgentState::Working)
                    {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn set_config_note(&mut self, warnings: &[String]) {
        self.config_note = match warnings {
            [] => None,
            [one] => Some(t!("config-warning", w = one).into()),
            many => Some(t!("config-warnings", n = many.len(), w = &many[0]).into()),
        };
    }

    /// 套用新的設定：光線、終端主題、字體、鍵位。scrollback 只影響之後新開的終端。
    fn reload_config(&mut self, cx: &mut Context<Self>) {
        let mut loaded = plume_config::load();
        // 語言換了：先換上、重畫所有視窗，再讀一次讓警告也照新的語言。
        if crate::lang::resolve(loaded.config.ui.language) != plume_i18n::language() {
            crate::lang::apply(loaded.config.ui.language);
            cx.set_menus(crate::app_menus());
            cx.refresh_windows();
            loaded = plume_config::load();
        }
        let mut new = loaded.config;
        new.ui.resolve(crate::system_dark(cx));
        self.sounds.on = new.ui.sound;
        self.set_menubar(new.ui.menu_bar, cx);
        let mut warnings = loaded.warnings;
        if new.keys != self.config.keys {
            cx.clear_key_bindings();
            warnings.extend(crate::bind_keys(cx, &new.keys));
        }
        for w in &warnings {
            log::warn!("設定：{w}");
        }
        self.set_config_note(&warnings);

        self.spawner.theme_follows_light = new.terminal.theme.is_none();
        if new.font.size != self.config.font.size {
            // 在設定裡改了字級：照設定的，不再加上 ⌘＋、⌘－ 的。
            self.font_step = 0.0;
        }
        let style = self.style(&new);
        if style != self.spawner.style {
            self.spawner.style = style.clone();
            for p in &self.panes {
                p.update(cx, |v, cx| v.set_style(&style, cx));
            }
        }
        match &mut self.spawner.backend {
            Backend::Local(opts) => opts.scrollback_lines = new.terminal.scrollback,
            // daemon 的會話在開的時候帶上 scrollback（見 Spawner::spawn）。
            #[cfg(unix)]
            Backend::Daemon(_) => {}
        }
        if new.ui.light != plume_kit::light(cx) {
            self.set_light(new.ui.light, cx);
        }
        let theme = crate::terminal_theme_of(&new);
        if theme != self.spawner.theme {
            self.spawner.theme = theme.clone();
            for p in &self.panes {
                let theme = theme.clone();
                p.update(cx, |v, cx| v.set_theme(theme, cx));
            }
        }
        self.config = new;
        #[cfg(unix)]
        if let Some((_, s, _)) = &self.settings {
            let config = self.config.clone();
            s.update(cx, |s, cx| s.set_config(config, cx));
        }
        #[cfg(unix)]
        if let Some((o, _)) = &self.onboarding {
            let config = self.config.clone();
            o.update(cx, |o, cx| o.set_config(config, cx));
        }
        log::info!("設定已重新載入");
        cx.notify();
    }

    // ---------- 命令面板 ----------

    fn open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((p, _)) = &self.palette {
            window.focus(&p.focus_handle(cx), cx);
            return;
        }
        if self.overlay_open() {
            return;
        }
        let mut commands = commands(cx);
        // 也找得到終端：打它的名稱或資料夾就過去。
        if self.panes.len() > 1 {
            commands.extend(
                (0..self.panes.len())
                    .filter(|i| *i != self.focused)
                    .map(|i| {
                        let s = self.panes[i].read(cx).session_id().0;
                        let place = self.place_of(Some(s)).0;
                        Command::new(
                            format!("{GO_TO}{s}"),
                            t!("group-go-to"),
                            self.pane_label_from(i, self.focused_session(cx), cx),
                        )
                        .keywords(format!("go to switch 前往 切換 {place}"))
                    }),
            );
        }
        let palette = cx.new(|cx| Palette::new(commands, window, cx));
        let sub = cx.subscribe_in(
            &palette,
            window,
            |this, _, ev: &PaletteEvent, window, cx| match ev {
                PaletteEvent::Run(name) => this.run_command(name, window, cx),
                PaletteEvent::Dismiss => this.close_palette(window, cx),
            },
        );
        window.focus(&palette.focus_handle(cx), cx);
        self.palette = Some((palette, sub));
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            let h = self.panes[self.focused].read(cx).focus_handle(cx);
            window.focus(&h, cx);
            cx.notify();
        }
    }

    /// 關掉面板，把動作送到焦點面板（終端的動作在那裡處理，其他的往上傳到 Workbench）。
    fn run_command(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette(window, cx);
        if let Some(i) = name
            .strip_prefix(GO_TO)
            .and_then(|s| s.parse().ok())
            .and_then(|s| self.pane_of(s, cx))
        {
            self.focus_pane(i, window, cx);
            return;
        }
        match cx.build_action(name, None) {
            Ok(action) => {
                // 延後到這次更新結束：動作可能冒泡回 Workbench 自己，同步送會重入。
                let h = self.panes[self.focused].read(cx).focus_handle(cx);
                window.defer(cx, move |window, cx| {
                    h.dispatch_action(&*action, window, cx)
                });
            }
            Err(e) => log::warn!("命令面板：無法執行 {name}：{e}"),
        }
    }

    // ---------- 通知 ----------

    /// 代理狀態變了：等你立即通知，完成與出錯 2.4 秒合併。Plume 在前景時不送（側欄與視窗底部就看得到），
    /// Dock 徽章一直跟著等你的終端數。
    #[cfg(unix)]
    fn notice(
        &mut self,
        session: u64,
        status: &AgentStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use plume_agents::notify::Next;
        let now = now_ms();
        let next = self.notices.observe(session, status, now);
        crate::notify::badge(self.notify_mode, self.notices.waiting());
        let away = !window.is_window_active();
        match next {
            Next::Nothing => {}
            Next::Now(n) => {
                if n.urgent {
                    self.sounds.tap(Instant::now());
                }
                crate::notify::post(self.notify_mode, &n, away)
            }
            Next::FlushAt(at) => {
                let wait = Duration::from_millis(at.saturating_sub(now));
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update_in(cx, |wb: &mut Workbench, window, _| {
                        if let Some(n) = wb.notices.flush(now_ms()) {
                            crate::notify::post(wb.notify_mode, &n, !window.is_window_active());
                        }
                    });
                })
                .detach();
            }
        }
    }

    // ---------- 等你的請求 ----------

    /// ⌘↵ 要去的請求：等最久的那個；已經在一個請求上時是下一個（先不回答它，繞一圈回來）。
    fn next_request(&self, cx: &App) -> Option<usize> {
        let mut list: Vec<(u64, usize)> = self
            .panes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let a = self.agents.get(&p.read(cx).session_id().0)?;
                (a.state == AgentState::Blocked).then_some((a.since, i))
            })
            .collect();
        list.sort();
        let here = list.iter().position(|(_, i)| *i == self.focused);
        let next = here.map_or(0, |n| (n + 1) % list.len());
        list.get(next).map(|(_, i)| *i)
    }

    /// ⌘↵：把焦點移到等你的請求，不代為回答；再按一次去下一個。在交接單、廣播裡是「送出」（按鈕上寫著 ⌘↵）：
    /// 焦點在輸入框時 GPUI 先找到的是這個沒有範圍的鍵位，不是交接單的。
    fn go_to_request(&mut self, _: &GoToRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_some() || self.tutti.is_some() {
            window.dispatch_action(Box::new(crate::handoffs::Send), cx);
            return;
        }
        if self.overlay_open() {
            return;
        }
        if let Some(i) = self.next_request(cx) {
            self.focus_pane(i, window, cx);
        } else if self.past_fit(self.focused, cx).is_some() {
            // 沒有人在等，眼前是還沒用過的終端：接著做最近的一段（畫面底部就是這麼寫的）。
            self.continue_past(0, window, cx);
        }
    }

    // ---------- 交接（M4-04） ----------

    fn pane_of(&self, session: u64, cx: &App) -> Option<usize> {
        self.panes
            .iter()
            .position(|p| p.read(cx).session_id().0 == session)
    }

    /// 打開交接單：從焦點的終端交出。接手者的選項是其他開著代理的終端，與新的 Claude Code、Codex；
    /// 預設選和交出者不同的代理（開著的優先）。
    fn open_sheet(
        &mut self,
        prefill: crate::handoffs::Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::handoffs::{Choice, Sheet, SheetEvent};
        use plume_handoff::Target;
        if self.onboarding_open() {
            return;
        }
        if matches!(self.spawner.backend, Backend::Local(_)) {
            self.needs_daemon(cx);
            return;
        }
        self.tutti = None;
        self.palette = None;
        if let Some(from) = self.focused_session(cx) {
            let agent_of = |s: u64| self.agents.get(&s).and_then(|a| a.agent.clone());
            let from_agent = agent_of(from);
            let mut from_label = self.pane_label(self.focused, cx);
            if let Some(st) = self.git_stats.get(&from) {
                from_label.push_str(&format!(" · {st}"));
            }
            let mut choices: Vec<Choice> = Vec::new();
            for (i, p) in self.panes.iter().enumerate() {
                let s = p.read(cx).session_id().0;
                if s == from {
                    continue;
                }
                if agent_of(s).is_some() {
                    choices.push(Choice {
                        label: self.pane_label_from(i, Some(from), cx).into(),
                        target: Target::Terminal { session: s },
                    });
                }
            }
            for (agent, label) in [
                ("claude", t!("new-agent", agent = "Claude Code")),
                ("codex", t!("new-agent", agent = "Codex")),
            ] {
                choices.push(Choice {
                    label: label.into(),
                    target: Target::New {
                        agent: agent.into(),
                    },
                });
            }
            let other = |c: &Choice| match &c.target {
                Target::Terminal { session } => agent_of(*session) != from_agent,
                Target::New { agent } => from_agent.as_deref() != Some(agent.as_str()),
            };
            let choice = choices.iter().position(other).unwrap_or(0);
            let dirty = self.git_stats.get(&from).is_some_and(|st| st.files > 0);
            let sheet = cx.new(|cx| {
                let mut s = Sheet::new(from, from_label, choices, choice, prefill, window, cx);
                s.dirty = dirty;
                s
            });
            let sub = cx.subscribe_in(
                &sheet,
                window,
                |this, sheet, ev: &SheetEvent, window, cx| match ev {
                    SheetEvent::Dismiss => this.close_sheet(window, cx),
                    SheetEvent::Preview(spec) => {
                        this.preview_handoff(sheet.clone(), spec.clone(), cx)
                    }
                    SheetEvent::Send(spec) => {
                        this.send_handoff(sheet.clone(), spec.clone(), window, cx)
                    }
                    SheetEvent::Parallel(spec) => {
                        this.start_parallel(sheet.clone(), spec.clone(), window, cx)
                    }
                },
            );
            window.focus(&sheet.focus_handle(cx), cx);
            // 哪些代理沒裝：問登入 shell 要一點時間，先打開，查到了再標。
            #[cfg(unix)]
            {
                let sheet = sheet.clone();
                self.with_setup(window, cx, move |_, setup, _, cx| {
                    let missing = setup
                        .agents
                        .iter()
                        .filter(|a| a.exe.is_none())
                        .map(|a| a.command)
                        .collect();
                    sheet.update(cx, |s, cx| s.set_missing(missing, cx));
                });
            }
            self.sheet = Some((sheet, sub));
            cx.notify();
        }
    }

    /// 沒有 plumed 時不能做的事：說一聲，不要按了沒反應。
    fn needs_daemon(&mut self, cx: &mut Context<Self>) {
        self.note_error(t!("err-needs-daemon"));
        cx.notify();
    }

    /// 檢查裝了哪些代理（在背景跑登入 shell），好了再做 `then`。
    #[cfg(unix)]
    fn with_setup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, crate::setup::Setup, &mut Window, &mut Context<Self>) + 'static,
    ) {
        // 測試不跑使用者的登入 shell。
        if cfg!(test) {
            return;
        }
        let Some((plume, home, shell)) = crate::setup_ui::context() else {
            return;
        };
        let task = cx.background_spawn(async move { crate::setup::check(&plume, &home, &shell) });
        cx.spawn_in(window, async move |this, cx| {
            let setup = task.await;
            let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                then(wb, setup, window, cx)
            });
        })
        .detach();
    }

    // ---------- 專案與新的代理 ----------

    /// ⌘O：選一個資料夾，在新分頁打開。
    fn open_project(&mut self, _: &OpenProject, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("open-project-button").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                    wb.open_folder(dir, window, cx)
                });
            }
        })
        .detach();
    }

    /// 在新分頁打開一個資料夾；眼前是還沒用過的終端時直接換掉它。
    pub(super) fn open_folder(
        &mut self,
        dir: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self
            .unused(self.focused, cx)
            .then(|| self.focused_session(cx))
            .flatten();
        let before = self.panes.len();
        self.tabs.push(Tab::default());
        self.tab = self.tabs.len() - 1;
        self.open_pane(Some(dir), window, cx);
        if self.panes.len() > before
            && let Some(old) = old
        {
            self.close_session(old, window, cx);
        }
    }

    /// 在焦點終端的工作區開始一個新的代理：眼前是還沒用過的終端就用它，不然開一個。
    #[cfg(unix)]
    fn new_agent(&mut self, command: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.with_setup(window, cx, move |wb, setup, window, cx| {
            let Some(agent) = setup.agents.iter().find(|a| a.command == command) else {
                return;
            };
            if agent.exe.is_none() {
                wb.note_error(t!("err-agent-missing", agent = agent.label));
                cx.notify();
                return;
            }
            let before = wb.panes.len();
            if !wb.unused(wb.focused, cx) {
                wb.new_pane(&NewPane, window, cx);
                if wb.panes.len() == before {
                    return;
                }
            }
            let line = format!("{}\r", agent.launch());
            wb.panes[wb.focused].update(cx, |v, _| v.inject_input(line.as_bytes()));
            cx.notify();
        });
    }

    /// 打開廣播：從焦點的終端發（不送給它自己），先列出收件者。
    fn open_tutti(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::tutti::{Tutti, TuttiEvent};
        if self.onboarding_open() {
            return;
        }
        if matches!(self.spawner.backend, Backend::Local(_)) {
            self.needs_daemon(cx);
            return;
        }
        self.sheet = None;
        self.palette = None;
        let from = self.focused_session(cx);
        let mut from_label = self.pane_label(self.focused, cx);
        from_label.push_str(&t!("not-to-self"));
        let tutti = cx.new(|cx| Tutti::new(from, from_label, window, cx));
        let sub = cx.subscribe_in(
            &tutti,
            window,
            |this, tutti, ev: &TuttiEvent, window, cx| match ev {
                TuttiEvent::Dismiss => this.close_sheet(window, cx),
                TuttiEvent::Recipients(spec) => {
                    this.broadcast(tutti.clone(), spec.clone(), window, cx)
                }
                TuttiEvent::Send(spec) => this.broadcast(tutti.clone(), spec.clone(), window, cx),
            },
        );
        tutti.update(cx, |t, cx| t.refresh(cx));
        window.focus(&tutti.focus_handle(cx), cx);
        self.tutti = Some((tutti, sub));
        cx.notify();
    }

    /// 廣播（或只列出收件者）：交給 plumed。送出後關上、底部那條說送給了幾個。
    fn broadcast(
        &mut self,
        tutti: Entity<crate::tutti::Tutti>,
        spec: plume_ipc::BroadcastSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let dry_run = spec.dry_run;
            let task = cx.background_spawn(async move { r.broadcast(spec) });
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| {
                    let list = result.map(|d| wb.recipients(&d, cx));
                    match (dry_run, list) {
                        (true, list) => {
                            tutti.update(cx, |t, cx| {
                                t.set_recipients(list.map_err(|e| format!("{e:#}")), cx)
                            });
                        }
                        (false, Ok(list)) => {
                            let sent: Vec<&str> = list
                                .iter()
                                .filter(|r| r.send)
                                .map(|r| r.label.as_ref())
                                .collect();
                            let skipped = list.len() - sent.len();
                            let mut note = if sent.is_empty() {
                                t!("broadcast-none")
                            } else {
                                t!("broadcast-sent", to = sent.join(&t!("list-sep")))
                            };
                            if skipped > 0 && !sent.is_empty() {
                                note.push_str(&t!("broadcast-skipped", n = skipped));
                            }
                            if sent.is_empty() {
                                wb.note_error(note);
                            } else {
                                wb.note(note);
                            }
                            wb.close_sheet(window, cx);
                        }
                        (false, Err(e)) => tutti.update(cx, |t, cx| t.failed(format!("{e:#}"), cx)),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (tutti, spec, window, cx);
    }

    /// 第 i 個終端給人看：「修登入頁 · Codex」，和側欄同一個名稱；有別的終端也這樣叫時加上是第幾個。
    fn pane_label(&self, i: usize, cx: &App) -> String {
        let name = |i: usize| {
            let n = self.name_of(i, cx);
            let mut s: String = n.title.chars().take(24).collect();
            if s.len() < n.title.len() {
                s.push('…');
            }
            if let Some(a) = n.agent.as_deref().map(frame::agent_name)
                && a != s
            {
                s.push_str(&format!(" · {a}"));
            }
            s
        };
        self.numbered(i, name)
    }

    /// 好幾個終端的名稱一樣時加上第幾個。
    fn numbered(&self, i: usize, name: impl Fn(usize) -> String) -> String {
        let mine = name(i);
        let same: Vec<usize> = (0..self.panes.len()).filter(|&j| name(j) == mine).collect();
        match same.iter().position(|&j| j == i) {
            Some(n) if same.len() > 1 => format!("{mine} ({})", n + 1),
            _ => mine,
        }
    }

    /// 交接單、並行執行的卡片上「從誰到誰」：代理的名字，不是任務（卡片的第一行就是任務）。
    /// 開著不只一個工作區時加上在哪裡。
    fn party_label(&self, i: usize, cx: &App) -> String {
        let session = |i: usize| self.panes[i].read(cx).session_id().0;
        let here = self.workspace_of(session(i));
        let several = (0..self.panes.len()).any(|j| self.workspace_of(session(j)) != here);
        self.numbered(i, |i| {
            let n = self.name_of(i, cx);
            let who = match n.agent.as_deref() {
                Some(a) => frame::agent_name(a).to_owned(),
                None => n.title.to_string(),
            };
            if several {
                let place = self.place_of(Some(session(i))).0;
                t!("party-at", who = &who, place = place.as_ref())
            } else {
                who
            }
        })
    }

    /// 同上，和 `from` 不在同一個工作區時加上它在哪裡：「修登入頁 · Codex · website」。
    fn pane_label_from(&self, i: usize, from: Option<u64>, cx: &App) -> String {
        let label = self.pane_label(i, cx);
        let there = self.panes.get(i).map(|p| p.read(cx).session_id().0);
        let at = |s: Option<u64>| s.and_then(|s| self.workspace_of(s));
        if from.is_none() || at(there) == at(from) {
            return label;
        }
        let place = self.place_of(there).0;
        // 沒有別的名稱時，名稱就是資料夾：不說兩次。
        if label.contains(place.as_ref()) {
            label
        } else {
            format!("{label} · {place}")
        }
    }

    /// 收件者給人看：終端的名稱（在這個視窗裡）或「終端 7 · codex」。
    #[cfg_attr(not(unix), allow(dead_code))]
    fn recipients(&self, list: &[plume_ipc::Delivery], cx: &App) -> Vec<crate::tutti::Recipient> {
        list.iter()
            .map(|d| {
                let label = match self.pane_of(d.session, cx) {
                    Some(i) => self.pane_label_from(i, self.focused_session(cx), cx),
                    None => {
                        let agent = d.agent.clone().unwrap_or_else(|| t!("terminal"));
                        t!("recipient-session", id = d.session, agent = &agent)
                    }
                };
                crate::tutti::Recipient {
                    label: label.into(),
                    send: d.send,
                    reason: d.reason.clone().map(Into::into),
                }
            })
            .collect()
    }

    fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.take().is_some() | self.tutti.take().is_some() | self.rename.take().is_some()
        {
            let h = self.panes[self.focused].read(cx).focus_handle(cx);
            window.focus(&h, cx);
            cx.notify();
        }
    }

    fn preview_handoff(
        &mut self,
        sheet: Entity<crate::handoffs::Sheet>,
        spec: plume_handoff::Spec,
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let task = cx.background_spawn(async move { r.handoff_preview(spec) });
            cx.spawn(async move |_, cx| {
                let result = task.await.map_err(|e| format!("{e:#}"));
                sheet.update(cx, |s, cx| s.set_preview(result, cx));
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (sheet, spec, cx);
    }

    /// 送出交接單：成功就關上它、切到「交接」分頁；plumed 拒絕時留著它、寫出原因。
    fn send_handoff(
        &mut self,
        sheet: Entity<crate::handoffs::Sheet>,
        spec: plume_handoff::Spec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let task = cx.background_spawn(async move { r.handoff(spec) });
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| match result {
                    Ok((h, duplicate)) => {
                        if duplicate {
                            wb.note(t!(
                                "handoff-duplicate-kept",
                                label = h.label(),
                                state = h.state.name()
                            ));
                        }
                        wb.handoffs.insert(h.id, h);
                        wb.side = Some(Side::Handoffs);
                        wb.close_sheet(window, cx);
                        cx.notify();
                    }
                    Err(e) => sheet.update(cx, |s, cx| s.failed(format!("{e:#}"), cx)),
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (sheet, spec, window, cx);
    }

    /// 開始並行執行：成功就關上交接單、切到「交接」分頁；plumed 拒絕時留著它、寫出原因。
    fn start_parallel(
        &mut self,
        sheet: Entity<crate::handoffs::Sheet>,
        spec: plume_handoff::RunSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let task = cx.background_spawn(async move { r.parallel(spec) });
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                let _ = this.update_in(cx, |wb: &mut Workbench, window, cx| match result {
                    Ok(run) => {
                        wb.runs.insert(run.id, run);
                        wb.side = Some(Side::Handoffs);
                        wb.close_sheet(window, cx);
                        cx.notify();
                    }
                    Err(e) => sheet.update(cx, |s, cx| s.failed(format!("{e:#}"), cx)),
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (sheet, spec, window, cx);
    }

    /// 並行執行卡片上的按鈕：前往 lane 的終端、採用、清掉（還沒採用時先問一次）。
    fn run_action(
        &mut self,
        id: u64,
        action: crate::handoffs::RunCardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::handoffs::{Confirm, RunCardAction};
        let Some(run) = self.runs.get(&id) else {
            return;
        };
        let act = match action {
            RunCardAction::Go(i) => {
                if let Some(p) = run
                    .lanes
                    .get(i)
                    .and_then(|l| self.handoffs.get(&l.handoff))
                    .and_then(|h| h.to_session)
                    .and_then(|s| self.pane_of(s, cx))
                {
                    self.focus_pane(p, window, cx);
                }
                return;
            }
            RunCardAction::Never => {
                self.confirm = None;
                cx.notify();
                return;
            }
            RunCardAction::Clean if run.adopted.is_none() => {
                self.confirm = Some(Confirm::Clean(id));
                cx.notify();
                return;
            }
            RunCardAction::Adopt(i) => {
                self.confirm = Some(Confirm::Adopt(id, i));
                cx.notify();
                return;
            }
            RunCardAction::Cancel(i) => {
                if let Some(h) = run.lanes.get(i).map(|l| l.handoff) {
                    self.act_on_handoff(h, crate::handoffs::CardAction::Cancel, cx);
                }
                return;
            }
            RunCardAction::Clean => plume_ipc::RunAction::Clean {
                discard: false,
                open_terminals: false,
            },
            // 確認的是「丟掉沒採用的變更」。裡面還開著終端時照樣先說是哪幾個。
            RunCardAction::ConfirmClean => plume_ipc::RunAction::Clean {
                discard: true,
                open_terminals: false,
            },
            RunCardAction::Undo => plume_ipc::RunAction::Undo,
            RunCardAction::ConfirmAdopt(i) => plume_ipc::RunAction::Adopt {
                lane: (i + 1).to_string(),
            },
        };
        self.confirm = None;
        #[cfg(not(unix))]
        let _ = act;
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let undo = act == plume_ipc::RunAction::Undo;
            let task = cx.background_spawn(async move { r.run_act(id, act) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    match result {
                        Ok(run) => {
                            // plumed 的事件可能先到了：看做的是什麼，不看之前的狀態。
                            match (undo, run.adopted.and_then(|i| run.lanes.get(i))) {
                                (true, _) => wb.note(t!("run-undone", run = run.label())),
                                (false, Some(l)) if !run.cleaned => {
                                    wb.note(t!("run-adopted", run = run.label(), lane = &l.name))
                                }
                                _ => {}
                            }
                            wb.runs.insert(run.id, run);
                        }
                        Err(e) => wb.note_error(format!("{e:#}")),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// 交接卡片上的按鈕。
    fn handoff_action(
        &mut self,
        id: u64,
        action: crate::handoffs::CardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::handoffs::CardAction;
        if action == CardAction::Go {
            if let Some(i) = self
                .handoffs
                .get(&id)
                .and_then(|h| h.to_session)
                .and_then(|s| self.pane_of(s, cx))
            {
                self.focus_pane(i, window, cx);
            }
        } else {
            self.act_on_handoff(id, action, cx);
        }
    }

    /// 送出、取消、重試：交給 plumed。
    fn act_on_handoff(
        &mut self,
        id: u64,
        action: crate::handoffs::CardAction,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(unix))]
        let _ = (id, action, cx);
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            use crate::handoffs::CardAction;
            let r = r.clone();
            let act = match action {
                CardAction::Send => plume_ipc::HandoffAction::Send,
                CardAction::Cancel => plume_ipc::HandoffAction::Cancel,
                _ => plume_ipc::HandoffAction::Retry,
            };
            let task = cx.background_spawn(async move { r.handoff_act(id, act) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    match result {
                        Ok((h, false)) => {
                            wb.handoffs.insert(h.id, h);
                        }
                        Ok((h, true)) => wb.note(t!(
                            "handoff-duplicate",
                            label = h.label(),
                            state = h.state.name()
                        )),
                        Err(e) => wb.note_error(format!("{e:#}")),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// 「等你」裡的「允許」「拒絕」：指名這個請求交給 plumed（它先確認畫面上是對話框）。
    fn answer_request(&mut self, request: String, allow: bool, cx: &mut Context<Self>) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            self.answering.insert(request.clone());
            self.prompt_note = None;
            cx.notify();
            let asked = request.clone();
            let task = cx.background_spawn(async move { r.answer(&asked, allow) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    wb.answering.remove(&request);
                    wb.prompt_note = match result {
                        Ok(true) => None,
                        Ok(false) => Some(t!("prompt-still-there").into()),
                        Err(e) => Some(format!("{e:#}").into()),
                    }
                    .map(|n| (n, Instant::now(), true));
                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (request, allow, cx);
    }

    /// 底部那條說一句話（成功、說明）。
    #[cfg_attr(not(unix), allow(dead_code))]
    fn note(&mut self, text: impl Into<SharedString>) {
        self.prompt_note = Some((text.into(), Instant::now(), false));
    }

    /// 底部那條說一句錯誤。
    pub(crate) fn note_error(&mut self, text: impl Into<SharedString>) {
        self.prompt_note = Some((text.into(), Instant::now(), true));
    }

    // ---------- 佈局與光線 ----------

    /// 單欄：放大焦點終端；並排、網格：把目前分頁重新排過（原來的分割不留）。
    fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        match layout {
            Layout::Solo => self.zoomed = true,
            Layout::Duet | Layout::Grid => {
                self.zoomed = false;
                if let Some(t) = self.tabs.get_mut(self.tab) {
                    let ids = t.sessions();
                    t.root = if layout == Layout::Duet {
                        split::row(&ids)
                    } else {
                        split::grid(&ids)
                    };
                }
            }
        }
        cx.notify();
    }

    fn cycle_light(&mut self, _: &CycleLight, _: &mut Window, cx: &mut Context<Self>) {
        let next = match plume_kit::light(cx) {
            Light::Day => Light::Night,
            Light::Night => Light::Day,
        };
        self.choose_light(next, cx);
    }

    pub fn set_light(&mut self, light: Light, cx: &mut Context<Self>) {
        plume_kit::set_light(cx, light);
        if self.spawner.theme_follows_light {
            let theme = crate::terminal_theme_for(light);
            if theme.name != self.spawner.theme.name {
                self.spawner.theme = theme.clone();
                for p in &self.panes {
                    let theme = theme.clone();
                    p.update(cx, |v, cx| v.set_theme(theme, cx));
                }
            }
        }
        cx.notify();
    }

    // ---------- 畫面 ----------

    /// 最急的狀態（工作區、機器的彙總）。
    fn worst_mark(&self, panes: &[usize], cx: &App) -> Mark {
        panes
            .iter()
            .map(|&i| {
                let v = self.panes[i].read(cx);
                pane_status(
                    v,
                    self.agents.get(&v.session_id().0),
                    self.procs.get(&v.session_id().0),
                    false,
                )
                .mark
            })
            .max_by_key(|m| m.urgency())
            .unwrap_or(Mark::Idle)
    }

    /// 佈局存在 plumed（JSON）：daemon 重啟或 Plume 重開後恢復。
    #[cfg(unix)]
    fn layout_json(&self) -> String {
        let tabs: Vec<serde_json::Value> = self
            .tabs
            .iter()
            .map(|t| {
                serde_json::json!({
                    "name": t.name,
                    "tree": t.root.as_ref().map(|r| r.to_json()),
                })
            })
            .collect();
        serde_json::json!({
            "zoom": self.zoomed,
            "tabs": tabs,
            "tab": self.tab,
            "side": !self.side_hidden,
            "widths": [self.side_w, self.panel_w, self.diff_w],
        })
        .to_string()
    }

    /// 套用 plumed 存的佈局（看不懂的欄位略過）。
    #[cfg(unix)]
    pub fn apply_layout(&mut self, json: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
            return;
        };
        (self.tabs, self.tab, self.zoomed) = parse_layout(&v);
        self.side_hidden = v["side"].as_bool() == Some(false);
        for (edge, i) in [(Edge::Side, 0), (Edge::Panel, 1), (Edge::Diff, 2)] {
            if let Some(w) = v["widths"][i].as_f64() {
                self.set_edge(edge, w as f32);
            }
        }
        self.layout_sent = Some(json.to_string());
    }

    /// 佈局變了就送給 plumed（每秒看一次，不必在每個改佈局的地方各自通知）。
    #[cfg(unix)]
    fn sync_layout(&mut self) {
        let Backend::Daemon(r) = &self.spawner.backend else {
            return;
        };
        if self.bench.is_some() {
            return;
        }
        if self.frame != self.frame_saved {
            if let Some(f) = &self.frame {
                f.save();
            }
            self.frame_saved = self.frame.clone();
        }
        let json = self.layout_json();
        if self.layout_sent.as_deref() != Some(json.as_str()) {
            r.set_layout(json.clone());
            self.layout_sent = Some(json);
        }
    }

    // ---------- 側欄與右欄的寬 ----------

    fn side_shown(&self) -> bool {
        !self.side_hidden && !self.side_tight
    }

    fn diff_open(&self) -> bool {
        self.side == Some(Side::Changes) && self.changes.open.is_some()
    }

    /// 打開 diff 時，扣掉兩邊剩下的寬不夠放終端，就先收起側欄。
    fn make_room(&mut self, width: f32) {
        let diff = self.diff_open();
        self.side_forced &= diff;
        self.side_tight = diff
            && !self.side_hidden
            && !self.side_forced
            && width - self.side_w - self.diff_w < ROOM_FOR_PANES;
    }

    fn toggle_sidebar(&mut self) {
        if self.side_tight {
            self.side_forced = true;
        } else {
            self.side_hidden = !self.side_hidden;
        }
    }

    fn set_edge(&mut self, edge: Edge, w: f32) {
        match edge {
            Edge::Side => self.side_w = w.clamp(220.0, 440.0),
            Edge::Panel => self.panel_w = w.clamp(300.0, 640.0),
            Edge::Diff => self.diff_w = w.clamp(380.0, 1400.0),
        }
    }

    /// 拖的是右欄時，看現在開著的是清單還是 diff。
    fn edge_now(&self, edge: Edge) -> Edge {
        match edge {
            Edge::Panel if self.diff_open() => Edge::Diff,
            e => e,
        }
    }

    fn reset_edge(&mut self, edge: Edge) {
        let w = match self.edge_now(edge) {
            Edge::Side => frame::SIDE_W,
            Edge::Panel => frame::PANEL_W,
            Edge::Diff => crate::changes::WIDE,
        };
        self.set_edge(self.edge_now(edge), w);
    }

    fn on_edge_drag(
        &mut self,
        ev: &DragMoveEvent<Edge>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let x: f32 = ev.event.position.x.into();
        let right: f32 = window.viewport_size().width.into();
        let edge = self.edge_now(*ev.drag(cx));
        // 右欄畫出來最多是六成：從看得到的寬開始拖，不從記著的寬。
        let side = if self.side_shown() { self.side_w } else { 0.0 };
        self.set_edge(
            edge,
            match edge {
                Edge::Side => x,
                _ => (right - x).min((right - side) * 0.6),
            },
        );
        cx.notify();
    }

    /// 拖分隔條：每一層分割都收得到，只有路徑對得上的那一層照游標重新分配。
    fn on_split_drag(
        &mut self,
        path: &[usize],
        ev: &DragMoveEvent<SplitDrag>,
        cx: &mut Context<Self>,
    ) {
        let drag = ev.drag(cx).clone();
        if drag.path != path {
            return;
        }
        let Some(split::Node::Split { axis, children }) = self
            .tabs
            .get_mut(self.tab)
            .and_then(|t| t.root.as_mut())
            .and_then(|r| r.at_mut(path))
        else {
            return;
        };
        let mut w: Vec<f32> = children.iter().map(|c| c.0).collect();
        let b = ev.bounds;
        let f = |p: Pixels| f32::from(p);
        match axis {
            Axis::Row => drag_split(
                &mut w,
                drag.index,
                f(b.origin.x),
                f(b.size.width),
                f(ev.event.position.x),
                MIN_PANE_W,
            ),
            Axis::Column => drag_split(
                &mut w,
                drag.index,
                f(b.origin.y),
                f(b.size.height),
                f(ev.event.position.y),
                MIN_PANE_H,
            ),
        }
        for (c, x) in children.iter_mut().zip(w) {
            c.0 = x;
        }
        cx.notify();
    }

    // ---------- 變更（M4-02） ----------

    fn focused_session(&self, cx: &App) -> Option<u64> {
        self.panes
            .get(self.focused)
            .map(|p| p.read(cx).session_id().0)
    }

    /// 右欄開著「變更」、焦點換到別的終端時，換成它的清單。
    fn sync_changes(&mut self, cx: &mut Context<Self>) {
        if self.side != Some(Side::Changes) {
            return;
        }
        let focused = self.focused_session(cx);
        if focused != self.changes.session {
            self.changes = crate::changes::Panel {
                session: focused,
                ..Default::default()
            };
            if let Some(session) = focused {
                self.load_changes(session, cx);
            }
        }
    }

    /// 向 plumed 拿這個終端的變更（背景執行；回來時焦點換了就丟掉）。打開的 diff 也重新拿。
    fn load_changes(&mut self, session: u64, cx: &mut Context<Self>) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            self.changes.loading = true;
            let task = cx.background_spawn(async move { r.changes(session) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    let p = &mut wb.changes;
                    if p.session != Some(session) {
                        return;
                    }
                    p.loading = false;
                    match result {
                        Ok((root, changes)) => {
                            p.error = None;
                            p.root = root;
                            p.changes = changes;
                        }
                        Err(e) => p.error = Some(format!("{e:#}").into()),
                    }
                    if p.open.is_none()
                        && let Some(want) = wb.show_diff.take()
                        && let Some(i) = p
                            .changes
                            .as_ref()
                            .and_then(|c| c.files.iter().position(|f| f.path == want))
                    {
                        wb.open_change(i, cx);
                        cx.notify();
                        return;
                    }
                    // 打開的檔案已經不在清單上（還原了、提交了）：回到清單；還在就重新拿 diff。
                    let p = &mut wb.changes;
                    if let Some(o) = &p.open {
                        let still = p
                            .changes
                            .as_ref()
                            .is_some_and(|c| c.files.iter().any(|f| f.path == o.path));
                        if still {
                            let (path, old) = (o.path.clone(), o.old_path.clone());
                            wb.load_diff(session, path, old, cx);
                        } else {
                            p.open = None;
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (session, cx);
    }

    /// 打開清單上第 i 個檔案的 diff；再點一次同一個檔案就關上。
    fn open_change(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(session), Some(ch)) = (self.changes.session, &self.changes.changes) else {
            return;
        };
        let Some(f) = ch.files.get(i) else { return };
        if self.changes.open.as_ref().is_some_and(|o| o.path == f.path) {
            self.changes.open = None;
            cx.notify();
            return;
        }
        let (path, old) = (f.path.clone(), f.old_path.clone());
        self.changes.open = Some(crate::changes::Open {
            session,
            path: path.clone(),
            old_path: old.clone(),
            rows: None,
            binary: f.binary,
            truncated: false,
            error: None,
        });
        self.load_diff(session, path, old, cx);
        cx.notify();
    }

    fn load_diff(
        &mut self,
        session: u64,
        path: String,
        old_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let want = path.clone();
            let task = cx.background_spawn(async move {
                r.diff(session, path, old_path).map(|d| {
                    let rows = crate::changes::flatten(&d);
                    (d, rows)
                })
            });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    let Some(o) = wb.changes.open.as_mut() else {
                        return;
                    };
                    if o.session != session || o.path != want {
                        return;
                    }
                    match result {
                        Ok((d, rows)) => {
                            o.binary = d.binary;
                            o.truncated = d.truncated;
                            o.rows = Some(std::rc::Rc::new(rows));
                            o.error = None;
                        }
                        Err(e) => o.error = Some(format!("{e:#}").into()),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (session, path, old_path, cx);
    }

    /// 「開始」分頁的內容（引導開著、選了那一頁時）。
    #[cfg(unix)]
    fn render_welcome(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let g = self.welcome.as_ref()?;
        let wb = cx.entity().downgrade();
        Some(crate::welcome::render(
            g,
            &self.welcome_facts(),
            hint(cx, "plume::OpenHandoff"),
            plume_kit::tokens(cx),
            std::rc::Rc::new(move |act, window, cx| {
                wb.update(cx, |this, cx| this.welcome_act(act, window, cx))
                    .ok();
            }),
        ))
    }

    #[cfg(not(unix))]
    fn render_welcome(&self, _: &mut Context<Self>) -> Option<gpui::AnyElement> {
        None
    }

    fn has_welcome(&self) -> bool {
        #[cfg(unix)]
        return self.welcome.is_some();
        #[cfg(not(unix))]
        false
    }

    // ---------- 量測 ----------

    /// 每秒一次：印出聚焦面板的幀數與繪製時間；量測模式到時結束。
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        if dt < 1.0 {
            return;
        }
        self.last_tick = now;
        let pane = &self.panes[self.focused];
        let s = pane.read(cx).stats.clone();
        // 焦點換到別的面板：上一秒的基準是另一個面板的累計值，這一秒從零算起。
        if self.last_pane != Some(pane.entity_id()) {
            self.last_pane = Some(pane.entity_id());
            self.last = ViewStats::default();
        }
        let d = StatsDelta::between(&s, &self.last);
        let painted = d.frames;
        let paint = d.paint.as_secs_f64() * 1000.0;
        let fps = self.frames.saturating_sub(self.last_frames) as f64 / dt;
        self.last_frames = self.frames;
        let avg = if painted > 0 {
            paint / painted as f64
        } else {
            0.0
        };
        let mb = d.bytes as f64 / dt / 1e6;
        if self.bench.is_some() {
            eprintln!(
                "t={:>4.1}s  window fps {:>6.1}  focused pane paint avg {:>5.2}ms max {:>5.2}ms  in {:>6.2} MB/s  checks ok {} failed {}  resets {}",
                self.started.elapsed().as_secs_f64(),
                fps,
                avg,
                s.max_paint.as_secs_f64() * 1000.0,
                mb,
                s.checks_ok,
                s.checks_failed,
                s.resets
            );
            self.samples.push((fps, avg));
        }
        self.last = s;
        if let Some(limit) = self.bench
            && self.started.elapsed() >= limit
        {
            self.print_bench_summary(cx);
            // 量測開的會話不留在 daemon 裡。
            for p in &self.panes {
                self.spawner.close(p.read(cx).session_id());
            }
            cx.quit();
        }
    }

    fn print_bench_summary(&self, cx: &App) {
        let (mut failed, mut ok, mut resets, mut healed) = (0, 0, 0, 0);
        let (mut busy_time, mut bytes) = (Duration::ZERO, 0u64);
        for p in &self.panes {
            let s = &p.read(cx).stats;
            busy_time += s.parse_time + s.paint_time;
            bytes += s.bytes;
            failed += s.checks_failed;
            healed += s.healed_after_resize;
            ok += s.checks_ok;
            resets += s.resets;
        }
        let busy: Vec<&(f64, f64)> = self.samples.iter().skip(1).collect();
        let mean_fps = busy.iter().map(|s| s.0).sum::<f64>() / busy.len().max(1) as f64;
        let min_fps = busy.iter().map(|s| s.0).fold(f64::INFINITY, f64::min);
        let focused = &self.panes[self.focused].read(cx).stats;
        let echo = |p| {
            focused
                .echo_percentile(p)
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "-".into())
        };
        let elapsed = self.started.elapsed().as_secs_f64();
        let apply = |p| {
            plume_term_view::percentile_ms(&focused.echo_apply_latency, p)
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "-".into())
        };
        eprintln!(
            "BENCH main_thread_busy={:.1}% wire_in={:.1}MB/s echo_apply_p50_ms={} echo_apply_p99_ms={}",
            busy_time.as_secs_f64() / elapsed * 100.0,
            bytes as f64 / elapsed / 1e6,
            apply(0.5),
            apply(0.99)
        );
        eprintln!(
            "BENCH panes={} mean_fps={:.1} min_fps={:.1} echo_n={} echo_p50_ms={} echo_p99_ms={} checks_ok={} healed_after_resize={} checks_failed={} resets={}",
            self.panes.len(),
            mean_fps,
            if min_fps.is_finite() { min_fps } else { 0.0 },
            focused.echo_latency.len(),
            echo(0.5),
            echo(0.99),
            ok,
            healed,
            failed,
            resets
        );
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        if self.overlay_open() {
            self.menu = None;
        }
        self.tidy_tabs(cx);
        self.sync_menubar();
        self.tick(cx);
        self.sync_changes(cx);
        self.make_room(window.viewport_size().width.into());
        if self.bench.is_some() {
            window.request_animation_frame();
        }
        let t = plume_kit::tokens(cx);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(fonts::SANS)
            .text_size(px(14.0))
            .text_color(color(t.color.ink_body))
            .track_focus(&self.focus)
            // 點在分隔條、標題列、側欄的空白處：GPUI 會把焦點給這一層（它可以拿焦點），
            // 終端就收不到鍵盤了。放開滑鼠時還給焦點終端（有浮層時不動，浮層自己管焦點）。
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.refocus_if_lost(window, cx)),
            )
            .on_action(cx.listener(Self::uncovered(Self::next_pane)))
            .on_action(cx.listener(Self::uncovered(Self::next_tab)))
            .on_action(cx.listener(Self::uncovered(Self::prev_tab)))
            .on_action(cx.listener(Self::uncovered(Self::new_tab)))
            .on_action(cx.listener(Self::uncovered(Self::move_to_new_tab)))
            .on_action(cx.listener(Self::uncovered(Self::close_tab)))
            .on_action(cx.listener(Self::uncovered(|this, _: &RenameTab, w, cx| {
                this.rename_tab(this.tab, w, cx)
            })))
            .on_action(
                cx.listener(Self::uncovered(|this, _: &ToggleSidebar, _, cx| {
                    this.toggle_sidebar();
                    cx.notify();
                })),
            )
            .on_action(cx.listener(|_, _: &ToggleFullScreen, w, _| w.toggle_fullscreen()))
            .on_action(cx.listener(|this, _: &FontBigger, _, cx| this.step_font(1.0, cx)))
            .on_action(cx.listener(|this, _: &FontSmaller, _, cx| this.step_font(-1.0, cx)))
            .on_action(cx.listener(|this, _: &FontReset, _, cx| this.set_font_step(0.0, cx)))
            .capture_key_down(cx.listener(Self::menu_key))
            .on_action(cx.listener(|_, _: &ZoomWindow, w, _| w.zoom_window()))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab1, w, cx| {
                this.select_tab(0, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab2, w, cx| {
                this.select_tab(1, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab3, w, cx| {
                this.select_tab(2, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab4, w, cx| {
                this.select_tab(3, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab5, w, cx| {
                this.select_tab(4, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab6, w, cx| {
                this.select_tab(5, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab7, w, cx| {
                this.select_tab(6, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab8, w, cx| {
                this.select_tab(7, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &SelectTab9, w, cx| {
                this.select_tab(8, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(Self::prev_pane)))
            .on_action(cx.listener(Self::uncovered(|this, _: &FocusLeft, w, cx| {
                this.move_focus(-1, 0, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &FocusRight, w, cx| {
                this.move_focus(1, 0, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &FocusUp, w, cx| {
                this.move_focus(0, -1, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &FocusDown, w, cx| {
                this.move_focus(0, 1, w, cx)
            })))
            .on_action(cx.listener(Self::uncovered(Self::new_pane)))
            // 有浮層時關浮層（close_pane 自己判斷）。
            .on_action(cx.listener(Self::close_pane))
            .on_action(cx.listener(Self::uncovered(|this, _: &LayoutSolo, _, cx| {
                this.set_layout(Layout::Solo, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &LayoutDuet, _, cx| {
                this.set_layout(Layout::Duet, cx)
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &LayoutGrid, _, cx| {
                this.set_layout(Layout::Grid, cx)
            })))
            .on_action(cx.listener(Self::uncovered(Self::split_right)))
            .on_action(cx.listener(Self::uncovered(Self::split_down)))
            .on_action(cx.listener(Self::uncovered(Self::toggle_zoom)))
            .on_action(
                cx.listener(Self::uncovered(|this, _: &ContinueLast, w, cx| {
                    this.continue_past(0, w, cx)
                })),
            )
            .on_action(cx.listener(Self::uncovered(Self::open_project)))
            .on_action(cx.listener(Self::uncovered(|this, _: &NewClaude, w, cx| {
                #[cfg(unix)]
                this.new_agent("claude", w, cx);
                #[cfg(not(unix))]
                let _ = (this, w, cx);
            })))
            .on_action(cx.listener(Self::uncovered(|this, _: &NewCodex, w, cx| {
                #[cfg(unix)]
                this.new_agent("codex", w, cx);
                #[cfg(not(unix))]
                let _ = (this, w, cx);
            })))
            .on_action(cx.listener(Self::cycle_light))
            .on_action(cx.listener(|this, _: &LightDay, _, cx| this.choose_light(Light::Day, cx)))
            .on_action(cx.listener(Self::uncovered(|this, _: &ShowChanges, _, cx| {
                this.toggle_side(Side::Changes, cx)
            })))
            .on_action(
                cx.listener(Self::uncovered(|this, _: &ShowHandoffs, _, cx| {
                    this.toggle_side(Side::Handoffs, cx)
                })),
            )
            .on_action(
                cx.listener(|this, _: &LightNight, _, cx| this.choose_light(Light::Night, cx)),
            )
            .on_action(cx.listener(Self::open_palette))
            .on_action(cx.listener(|this, _: &OpenHandoff, w, cx| {
                this.open_sheet(crate::handoffs::Prefill::blank(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ReviewHandoff, w, cx| {
                this.open_sheet(crate::handoffs::Prefill::review(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &StartParallel, w, cx| {
                this.open_sheet(crate::handoffs::Prefill::parallel(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenBroadcast, w, cx| this.open_tutti(w, cx)))
            .on_action(cx.listener(Self::uncovered(Self::show_licenses)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                #[cfg(unix)]
                this.open_settings(None, cx);
                #[cfg(not(unix))]
                let _ = (this, cx);
            }))
            .on_action(cx.listener(|this, _: &About, _, cx| {
                #[cfg(unix)]
                this.open_settings(Some(crate::settings::Category::Advanced), cx);
                #[cfg(not(unix))]
                let _ = (this, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowWelcome, _, cx| {
                #[cfg(unix)]
                this.start_welcome(cx);
                #[cfg(not(unix))]
                let _ = (this, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowOnboarding, w, cx| {
                #[cfg(unix)]
                this.open_onboarding(0, w, cx);
                #[cfg(not(unix))]
                let _ = (this, w, cx);
            }))
            .on_action(cx.listener(Self::go_to_request))
            .bg(color(t.color.surface_paper))
            .child(self.render_title(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(Self::on_edge_drag))
                    .children(self.side_shown().then(|| self.render_side(cx)))
                    .child(self.render_stage(cx))
                    .children(self.render_panel(window, cx)),
            )
            .child(self.render_strip(cx))
            .children(
                self.sheet
                    .as_ref()
                    .map(|(s, _)| overlay("overlay-sheet", plume_kit::veil(t), s.clone())),
            )
            .children(
                self.tutti
                    .as_ref()
                    .map(|(s, _)| overlay("overlay-tutti", plume_kit::veil(t), s.clone())),
            )
            .children(
                self.rename
                    .as_ref()
                    .map(|(s, _)| overlay("overlay-rename", plume_kit::veil(t), s.clone())),
            )
            .children(
                self.palette
                    .as_ref()
                    .map(|(p, _)| overlay("overlay-palette", plume_kit::veil(t), p.clone())),
            )
            .children(self.onboarding_overlay())
            .children(self.render_menu(cx))
    }
}

/// 主視窗與它的 Workbench：⌘Q 可能是在設定視窗裡按的。
struct MainWindow {
    window: gpui::AnyWindowHandle,
    workbench: gpui::WeakEntity<Workbench>,
}

impl gpui::Global for MainWindow {}

/// 結束 Plume；還有代理在做事時主視窗先問。
pub fn quit(cx: &mut App) {
    let main = cx
        .try_global::<MainWindow>()
        .map(|m| (m.window, m.workbench.clone()));
    // 動作還在送的時候那個視窗借出去了：等這一輪結束。
    cx.defer(move |cx| {
        let asked = main.is_some_and(|(window, wb)| {
            window
                .update(cx, |_, window, cx| {
                    wb.update(cx, |wb, cx| wb.quit_or_ask(window, cx)).is_ok()
                })
                .unwrap_or(false)
        });
        if !asked {
            cx.quit();
        }
    });
}

/// 收起 Plume（不結束）：Dock、選單列的羽毛、⌘Tab 都叫得回來。
fn put_away(cx: &mut App) {
    #[cfg(not(test))]
    cx.hide();
    // GPUI 測試用的平台沒有「隱藏」。
    #[cfg(test)]
    {
        let _ = cx;
        PUT_AWAY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
static PUT_AWAY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 浮在上面的面板（命令面板、交接單、廣播確認）：不取代下面，從下面 4px 淡入。
/// 整個視窗都擋住滑鼠：點在面板上不會點到後面的終端，點在外面只是關掉它。
/// 後面蓋一層薄紙，所有的字都還在，只是淡了。
fn overlay(id: &'static str, veil: gpui::Hsla, child: impl IntoElement) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(veil)
        .child(plume_kit::rise(
            id,
            60.0,
            div()
                .absolute()
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(child),
        ))
}

/// 家目錄換成 `~`（標題列不顯示使用者名稱）。
pub(crate) fn tilde(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from)
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// 活動軌跡畫最近多久。
const TRAIL_WINDOW_MS: u64 = 10 * 60 * 1000;

/// 別處開的會話放哪裡：並行執行的在自己的分頁（一起做的放在一起），接手的在交出者的分頁裡、它旁邊；
/// 其他的不管，由 [`tidy_tabs`] 放進目前的分頁。
#[cfg_attr(not(unix), allow(dead_code))]
fn place(tabs: &mut Vec<Tab>, s: u64, beside: Option<u64>, run: Option<(String, Vec<u64>)>) {
    if tabs.iter().any(|t| t.contains(s)) {
        return;
    }
    if let Some((name, lanes)) = run {
        match tabs.iter_mut().find(|t| {
            t.name.as_deref() == Some(name.as_str()) && lanes.iter().any(|l| t.contains(*l))
        }) {
            Some(t) => split::auto_insert(&mut t.root, s, None),
            None => tabs.push(Tab {
                name: Some(name),
                root: Some(split::Node::Leaf(s)),
            }),
        }
    } else if let Some(from) = beside
        && let Some(t) = tabs.iter_mut().find(|t| t.contains(from))
    {
        split::auto_insert(&mut t.root, s, Some(from));
    }
}

/// 代理的工具呼叫 → 側欄軌跡上的刻度（最近 10 分鐘；最新且 15 秒內的是藍色）。
/// 分頁與面板對齊：拿掉已經不在（或重複）的會話、沒有分頁的會話自動放進目前的分頁、
/// 空的分頁拿掉（至少留一個）；焦點終端在別的分頁時切過去。
fn tidy_tabs(tabs: &mut Vec<Tab>, tab: &mut usize, live: &[u64], focused: Option<u64>) {
    let mut seen = std::collections::HashSet::new();
    for t in tabs.iter_mut() {
        for s in t.sessions() {
            if !live.contains(&s) || !seen.insert(s) {
                split::remove(&mut t.root, s);
            }
        }
    }
    if tabs.is_empty() {
        tabs.push(Tab::default());
    }
    *tab = (*tab).min(tabs.len() - 1);
    for &s in live {
        if !tabs.iter().any(|t| t.contains(s)) {
            let prefer = focused.filter(|f| tabs[*tab].contains(*f));
            split::auto_insert(&mut tabs[*tab].root, s, prefer);
        }
    }
    let mut i = 0;
    while i < tabs.len() && tabs.len() > 1 {
        if tabs[i].root.is_none() {
            tabs.remove(i);
            if *tab > i || *tab == tabs.len() {
                *tab = tab.saturating_sub(1);
            }
        } else {
            i += 1;
        }
    }
    if let Some(s) = focused
        && !tabs[*tab].contains(s)
        && let Some(t) = tabs.iter().position(|t| t.contains(s))
    {
        *tab = t;
    }
}

/// 讀回 plumed 存的佈局：分頁與各自的分割樹、目前的分頁、單欄。
/// 舊的格式也讀得懂：B6 的分頁只有 `sessions`（兩個以下並排，多的排成網格）；
/// Alpha 沒有分頁（全部由 [`tidy_tabs`] 放進第一個分頁），`layout = "solo"` 是單欄。
#[cfg(unix)]
fn parse_layout(v: &serde_json::Value) -> (Vec<Tab>, usize, bool) {
    let old_mode = if v["chosen"].as_bool() == Some(true) {
        v["layout"].as_str()
    } else {
        None
    };
    let zoomed = v["zoom"].as_bool().unwrap_or(old_mode == Some("solo"));
    let tabs: Vec<Tab> = v["tabs"]
        .as_array()
        .map(|tabs| {
            tabs.iter()
                .map(|t| {
                    let root = split::Node::from_json(&t["tree"]).or_else(|| {
                        let ids: Vec<u64> = t["sessions"]
                            .as_array()?
                            .iter()
                            .filter_map(|x| x.as_u64())
                            .collect();
                        if old_mode == Some("duet") {
                            split::row(&ids)
                        } else {
                            split::grid(&ids)
                        }
                    });
                    Tab {
                        name: t["name"].as_str().map(String::from),
                        root,
                    }
                })
                .filter(|t| t.root.is_some())
                .collect()
        })
        .unwrap_or_default();
    if tabs.is_empty() {
        return (vec![Tab::default()], 0, zoomed);
    }
    let tab = (v["tab"].as_u64().unwrap_or(0) as usize).min(tabs.len() - 1);
    (tabs, tab, zoomed)
}

/// 終端裡還在跑的東西（關掉之前先問）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Running {
    /// 代理正在做事、或停下來等人。
    AgentBusy(String),
    /// 代理開著但閒著：關掉會結束這段對話（之後可以用它自己的 resume 接回）。
    AgentIdle(String),
    Program(String),
}

impl Running {
    /// 確認視窗的標題與說明。
    fn question(&self) -> (String, String) {
        match self {
            Running::AgentBusy(a) => (
                t!("close-agent-busy", agent = a),
                t!("close-agent-busy-detail"),
            ),
            Running::AgentIdle(a) => (
                t!("close-agent-idle", agent = a),
                t!("close-agent-idle-detail"),
            ),
            Running::Program(p) => (t!("close-program", program = p), t!("close-program-detail")),
        }
    }
}

/// 這個終端裡有什麼在跑；只有回到提示字元的 shell 時是 None。
fn running_in(agent: Option<&AgentStatus>, proc: Option<&Proc>) -> Option<Running> {
    if let Some(a) = agent
        && let Some(name) = &a.agent
    {
        return Some(match a.state {
            AgentState::Working | AgentState::Blocked => Running::AgentBusy(name.clone()),
            _ => Running::AgentIdle(name.clone()),
        });
    }
    proc.and_then(Proc::busy)
        .map(|p| Running::Program(p.to_owned()))
}

/// 等你的請求要什麼：代理給的說明（命令、問題），沒有就照原因說。
fn request_text(a: &AgentStatus) -> String {
    a.detail.clone().unwrap_or_else(|| match a.reason {
        Some(BlockReason::Question) => t!("reason-question"),
        Some(BlockReason::Login) => t!("reason-login"),
        _ => t!("reason-permission-long"),
    })
}

/// 最近十分鐘裡的一次工具呼叫：在細線上的位置（0 最舊、1 現在）。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tick {
    pos: f32,
    kind: TickKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TickKind {
    Step,
    Failed,
    /// 剛剛（十五秒內）。
    Now,
}

fn trail_ticks(agent: Option<&AgentStatus>, now: u64) -> Vec<Tick> {
    let Some(a) = agent else { return Vec::new() };
    let n = a.trail.len();
    a.trail
        .iter()
        .enumerate()
        .filter(|(_, s)| now.saturating_sub(s.at) < TRAIL_WINDOW_MS)
        .map(|(i, s)| Tick {
            pos: 1.0 - now.saturating_sub(s.at) as f32 / TRAIL_WINDOW_MS as f32,
            kind: if s.failed {
                TickKind::Failed
            } else if i + 1 == n && now.saturating_sub(s.at) < 15_000 {
                TickKind::Now
            } else {
                TickKind::Step
            },
        })
        .collect()
}

/// 待續的終端裡有沒結束的代理（daemon 重啟前在跑）：重新開始會接回它的會話。
fn resumes<'a>(v: &TerminalView, agent: Option<&'a AgentStatus>) -> Option<&'a str> {
    agent
        .filter(|a| v.pending && a.agent_session.is_some())
        .and_then(|a| a.agent.as_deref())
}

/// 側欄與標題列上一個終端的狀態。
struct PaneStatus {
    word: String,
    tone: Tone,
    mark: Mark,
    /// 進入這個狀態的時刻：等你的外環每次新的請求呼吸三次。
    since: u64,
    /// 一行說明：活動、等你的內容、計劃與測試進度。
    meta: Option<String>,
}

/// 計劃完成的比例（沒有計劃、或計劃是空的就沒有）。
fn plan_ratio(p: Option<plume_agents::Progress>) -> Option<f32> {
    p.filter(|p| p.total > 0)
        .map(|p| (p.done as f32 / p.total as f32).min(1.0))
}

/// 代理狀態優先；沒有代理時看程式本身（待續、執行中、已結束）。
/// 一個會話開的程式與前景程序（plumed 的 `SessionInfo`）。
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(not(unix), allow(dead_code))]
struct Proc {
    /// 開的程式的檔名（zsh）。
    program: String,
    /// 前景程序（回到提示字元時是 shell 自己）。
    foreground: Option<String>,
}

impl Proc {
    #[cfg(unix)]
    fn of(s: &plume_ipc::SessionInfo) -> Self {
        let program = std::path::Path::new(&s.program)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| s.program.clone());
        Proc {
            program,
            foreground: s.foreground.clone(),
        }
    }

    /// 前景在跑的程式（不是 shell）：回到提示字元時是 None。
    /// login shell 的程序名前面有「-」；前景是任何一種 shell（巢狀的、腳本包著的）都算回到了提示字元。
    /// 還不知道前景時看開的程式：開的就是程式（`plume spawn -- npm run dev`）算在跑。
    fn busy(&self) -> Option<&str> {
        let fg = self
            .foreground
            .as_deref()
            .map(|f| f.trim_start_matches('-'))
            .filter(|f| !f.is_empty());
        match fg {
            Some(f) => (!is_shell(f)).then_some(f),
            None => (!is_shell(&self.program)).then_some(self.program.as_str()),
        }
    }
}

/// 是 shell 嗎：常見的幾種，加上使用者的 `$SHELL`。
fn is_shell(name: &str) -> bool {
    const SHELLS: [&str; 15] = [
        "zsh", "bash", "sh", "fish", "dash", "ksh", "mksh", "tcsh", "csh", "nu", "elvish", "xonsh",
        "pwsh", "yash", "osh",
    ];
    static LOGIN: std::sync::LazyLock<Option<String>> = std::sync::LazyLock::new(|| {
        let s = std::env::var_os("SHELL")?;
        let name = std::path::Path::new(&s).file_name()?;
        Some(name.to_string_lossy().into_owned())
    });
    SHELLS.contains(&name) || LOGIN.as_deref() == Some(name)
}

fn pane_status(
    v: &TerminalView,
    agent: Option<&AgentStatus>,
    proc: Option<&Proc>,
    with_plan: bool,
) -> PaneStatus {
    let plain = |word: String, tone, mark| PaneStatus {
        word,
        tone,
        mark,
        since: 0,
        meta: None,
    };
    match (v.pending, v.exit_code) {
        (true, _) => {
            return PaneStatus {
                meta: resumes(v, agent).map(|n| t!("meta-resume", name = n)),
                ..plain(t!("state-pending"), Tone::Pending, Mark::Pending)
            };
        }
        (_, Some(0)) => return plain(t!("state-exited"), Tone::Quiet, Mark::Idle),
        (_, Some(c)) => return plain(t!("state-exited-code", code = c), Tone::Error, Mark::Error),
        _ => {}
    }
    let Some(a) = agent else {
        // 沒有代理：前景有程式在跑是執行中，回到提示字元是空閒。轉動的弧只給代理：
        // 編輯器、REPL、伺服器開著就一直「在跑」，看不出是在做事還是在等你打字。
        return match proc.and_then(Proc::busy) {
            Some(_) => plain(t!("state-running"), Tone::Quiet, Mark::Idle),
            None => plain(t!("state-idle"), Tone::Quiet, Mark::Idle),
        };
    };
    let (word, tone, lead) = match a.state {
        AgentState::Blocked => (
            t!("state-needs-you"),
            Tone::NeedsYou,
            a.detail.clone().or_else(|| {
                a.reason.map(|r| match r {
                    BlockReason::Permission => t!("reason-permission"),
                    BlockReason::Question => t!("reason-question"),
                    BlockReason::Login => t!("reason-login"),
                })
            }),
        ),
        // 很久沒有新的活動：寫出多久以前（長時間的建置、或代理卡住了）。
        AgentState::Working => (t!("state-running"), Tone::Quiet, {
            let idle = now_ms().saturating_sub(a.activity_at) / 1000;
            match (&a.activity, a.activity_at) {
                (Some(act), at) if at > 0 && idle >= 60 => {
                    Some(t!("activity-ago", act = act, min = idle / 60))
                }
                (act, _) => act.clone(),
            }
        }),
        AgentState::Done => (t!("state-done"), Tone::Now, None),
        AgentState::Idle => (t!("state-idle"), Tone::Quiet, a.detail.clone()),
        AgentState::Errored => (t!("state-errored"), Tone::Error, a.detail.clone()),
        AgentState::Unknown => (t!("state-running"), Tone::Quiet, a.activity.clone()),
    };
    let mut parts: Vec<String> = lead.into_iter().collect();
    if let Some(p) = a.plan.filter(|_| with_plan) {
        parts.push(t!("meta-plan", plan = p.to_string()));
    }
    if let Some(t) = a.tests {
        parts.push(t!("meta-tests", tests = t.to_string()));
    }
    if a.failures >= 2 {
        parts.push(t!("meta-failures", n = a.failures));
    }
    PaneStatus {
        word,
        tone,
        mark: agent_mark(a.state),
        since: a.since,
        meta: (!parts.is_empty()).then(|| parts.join(" · ")),
    }
}

/// 代理狀態的記號（PRODUCT §4.2）。認不得的狀態不轉：只有確定在做事時才轉動。
fn agent_mark(state: AgentState) -> Mark {
    match state {
        AgentState::Blocked => Mark::NeedsYou,
        AgentState::Errored => Mark::Error,
        AgentState::Done => Mark::Done,
        AgentState::Working => Mark::Working,
        AgentState::Idle | AgentState::Unknown => Mark::Idle,
    }
}

/// 面板統計兩次取樣之間的差。統計是累計的，但基準可能來自另一個面板（焦點換了）：
/// 一律不會是負的（`Duration` 相減小於零會 panic，GUI 曾因此整個結束）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StatsDelta {
    frames: u64,
    paint: Duration,
    bytes: u64,
}

impl StatsDelta {
    fn between(now: &ViewStats, last: &ViewStats) -> Self {
        Self {
            frames: now.frames_painted.saturating_sub(last.frames_painted),
            paint: now.paint_time.saturating_sub(last.paint_time),
            bytes: now.bytes.saturating_sub(last.bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(sessions: &[u64]) -> Tab {
        Tab::with(split::row(sessions))
    }

    /// 終端在不在跑：前景是 shell 就是回到提示字元了。
    #[test]
    fn busy_means_a_program_other_than_a_shell() {
        let p = |program: &str, fg: Option<&str>| Proc {
            program: program.into(),
            foreground: fg.map(Into::into),
        };
        assert_eq!(p("zsh", Some("zsh")).busy(), None);
        assert_eq!(p("zsh", Some("-zsh")).busy(), None);
        assert_eq!(p("zsh", None).busy(), None);
        // 腳本包著的 shell、巢狀的 shell 都算回到提示字元。
        assert_eq!(p("fakeshell", Some("bash")).busy(), None);
        assert_eq!(p("zsh", Some("cargo")).busy(), Some("cargo"));
        assert_eq!(p("zsh", Some("nvim")).busy(), Some("nvim"));
        // 開的就是程式：還在跑就是在跑。
        assert_eq!(p("htop", Some("htop")).busy(), Some("htop"));
        assert_eq!(p("npm", None).busy(), Some("npm"));
    }

    /// 分頁對齊：關掉的拿掉、新的進目前的分頁、空的分頁拿掉、焦點在別的分頁時跟過去。
    #[test]
    fn tabs_follow_the_panes() {
        // 新開的終端進目前的分頁。
        let (mut tabs, mut at) = (vec![tab(&[1, 2]), tab(&[3])], 1);
        tidy_tabs(&mut tabs, &mut at, &[1, 2, 3, 4], Some(4));
        assert_eq!(tabs, vec![tab(&[1, 2]), tab(&[3, 4])]);
        assert_eq!(at, 1);
        // 第二個分頁的終端都關了：分頁拿掉，回到第一個。
        tidy_tabs(&mut tabs, &mut at, &[1, 2], Some(1));
        assert_eq!(tabs, vec![tab(&[1, 2])]);
        assert_eq!(at, 0);
        // 焦點在別的分頁：切過去。
        let (mut tabs, mut at) = (vec![tab(&[1]), tab(&[2])], 0);
        tidy_tabs(&mut tabs, &mut at, &[1, 2], Some(2));
        assert_eq!(at, 1);
        // 前面的分頁空了：目前的分頁往前挪，還是同一個。
        let (mut tabs, mut at) = (vec![tab(&[1]), tab(&[2]), tab(&[3])], 2);
        tidy_tabs(&mut tabs, &mut at, &[2, 3], Some(3));
        assert_eq!(tabs, vec![tab(&[2]), tab(&[3])]);
        assert_eq!(at, 1);
        // 什麼都沒有：留一個空的分頁。
        let (mut tabs, mut at) = (Vec::new(), 5);
        tidy_tabs(&mut tabs, &mut at, &[], None);
        assert_eq!((tabs.len(), at), (1, 0));
        // 重開後存的分頁：不在的會話拿掉，沒記到的進目前的分頁。
        let (mut tabs, mut at) = (vec![tab(&[7, 8]), tab(&[9])], 0);
        tidy_tabs(&mut tabs, &mut at, &[8, 9, 10], Some(8));
        assert_eq!(tabs, vec![tab(&[8, 10]), tab(&[9])]);
    }

    /// 別處開的終端：並行執行的在自己的分頁、接手的在交出者旁邊，都不動目前的分頁。
    #[test]
    fn sessions_from_elsewhere_open_where_they_belong() {
        let run = |lanes: &[u64]| Some(("並行 p-1".to_owned(), lanes.to_vec()));
        let mut tabs = vec![tab(&[1]), tab(&[2])];
        place(&mut tabs, 5, None, run(&[5]));
        place(&mut tabs, 6, None, run(&[5, 6]));
        assert_eq!(tabs[..2], [tab(&[1]), tab(&[2])]);
        assert_eq!(tabs[2].name.as_deref(), Some("並行 p-1"));
        assert_eq!(tabs[2].sessions(), [5, 6]);
        // 同名的分頁裡沒有這次的 lane（使用者自己取的名字）：不擠進去。
        let mut other = vec![Tab {
            name: Some("並行 p-1".into()),
            ..tab(&[1])
        }];
        place(&mut other, 5, None, run(&[5]));
        assert_eq!(other.len(), 2);
        // 接手的：交出者的分頁。
        place(&mut tabs, 7, Some(1), None);
        assert_eq!(tabs[0].sessions(), [1, 7]);
        assert_eq!(tabs[1], tab(&[2]));
        // 已經有位置的、不知道從哪來的：不動（後者由 tidy_tabs 放進目前的分頁）。
        let before = tabs.clone();
        place(&mut tabs, 7, Some(2), None);
        place(&mut tabs, 8, Some(99), None);
        place(&mut tabs, 9, None, None);
        assert_eq!(tabs, before);
    }

    #[test]
    fn agent_states_map_to_marks() {
        assert_eq!(agent_mark(AgentState::Blocked), Mark::NeedsYou);
        assert_eq!(agent_mark(AgentState::Errored), Mark::Error);
        assert_eq!(agent_mark(AgentState::Done), Mark::Done);
        assert_eq!(agent_mark(AgentState::Working), Mark::Working);
        // 認不得的狀態不轉動：只有確定在做事時才轉。
        assert_eq!(agent_mark(AgentState::Unknown), Mark::Idle);
        assert_eq!(agent_mark(AgentState::Idle), Mark::Idle);
    }

    #[test]
    fn stats_deltas_never_go_negative() {
        let busy = ViewStats {
            frames_painted: 900,
            paint_time: Duration::from_millis(800),
            bytes: 50_000_000,
            ..Default::default()
        };
        let quiet = ViewStats {
            frames_painted: 10,
            paint_time: Duration::from_millis(9),
            bytes: 2_000,
            ..Default::default()
        };
        // 焦點從忙的面板換到安靜的：基準比現在大。
        assert_eq!(
            StatsDelta::between(&quiet, &busy),
            StatsDelta {
                frames: 0,
                paint: Duration::ZERO,
                bytes: 0
            }
        );
        assert_eq!(
            StatsDelta::between(&busy, &quiet),
            StatsDelta {
                frames: 890,
                paint: Duration::from_millis(791),
                bytes: 49_998_000
            }
        );
    }

    #[test]
    fn keys_are_pretty() {
        assert_eq!(pretty_keys("cmd-t"), "⌘T");
        assert_eq!(pretty_keys("cmd-shift-c"), "⌘⇧C");
        assert_eq!(pretty_keys("cmd-alt-left"), "⌘⌥←");
        assert_eq!(pretty_keys("cmd-]"), "⌘]");
        assert_eq!(pretty_keys("cmd--"), "⌘-");
        assert_eq!(pretty_keys("ctrl-a k"), "⌃A K");
    }

    #[test]
    fn dragging_a_split_moves_only_its_two_neighbours() {
        // 三欄、總寬 1024：可分配 1000，每欄 333.3。
        let mut w = vec![1.0, 1.0, 1.0];
        // 把第 0 條拖到 x=400：第 0 欄變 394，第 1 欄補差，第 2 欄不動。
        drag_split(&mut w, 0, 0.0, 1024.0, 400.0, 220.0);
        let px: Vec<f32> = w.iter().map(|x| x / 3.0 * 1000.0).collect();
        assert!((px[0] - 394.0).abs() < 0.5, "{px:?}");
        assert!((px[2] - 333.33).abs() < 0.5, "{px:?}");
        assert!((w.iter().sum::<f32>() - 3.0).abs() < 1e-4);
        // 拖過頭：留最小寬度給右邊。
        drag_split(&mut w, 0, 0.0, 1024.0, 2000.0, 220.0);
        let px: Vec<f32> = w.iter().map(|x| x / 3.0 * 1000.0).collect();
        assert!((px[1] - 220.0).abs() < 0.5, "{px:?}");
    }

    /// 讀回存的佈局：新的分割樹、B6 只有 sessions 的分頁、Alpha 沒有分頁。
    #[cfg(unix)]
    #[test]
    fn saved_layouts_load() {
        let tree = split::Node::Split {
            axis: Axis::Row,
            children: vec![(3.0, split::Node::Leaf(1)), (1.0, split::Node::Leaf(2))],
        };
        let v = serde_json::json!({
            "zoom": true,
            "tab": 1,
            "tabs": [
                { "name": null, "tree": tree.to_json() },
                { "name": "伺服器", "tree": { "leaf": 3 } },
                { "name": "空的", "tree": null },
            ],
        });
        let (tabs, tab, zoomed) = parse_layout(&v);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].root, Some(tree));
        assert_eq!(tabs[1].name.as_deref(), Some("伺服器"));
        assert_eq!((tab, zoomed), (1, true));

        // B6：分頁只有 sessions；兩個以下並排，多的排成網格。
        let v = serde_json::json!({
            "layout": "grid", "chosen": true, "tab": 9,
            "tabs": [{ "name": null, "sessions": [1, 2, 3, 4] }, { "name": null, "sessions": [5, 6] }],
        });
        let (tabs, tab, zoomed) = parse_layout(&v);
        assert_eq!(tabs[0].root, split::grid(&[1, 2, 3, 4]));
        assert_eq!(tabs[1].root, split::row(&[5, 6]));
        assert_eq!((tab, zoomed), (1, false));

        // Alpha：沒有分頁，單欄。
        let v = serde_json::json!({ "layout": "solo", "chosen": true, "cols": [1.0, 2.0] });
        let (tabs, tab, zoomed) = parse_layout(&v);
        assert_eq!(tabs, vec![Tab::default()]);
        assert_eq!((tab, zoomed), (0, true));
    }
}

/// 視窗測試：真的 Workbench（見檔案開頭的說明）。
#[cfg(all(test, target_os = "macos"))]
#[path = "window_tests.rs"]
mod window_tests;

#[cfg(all(test, target_os = "macos"))]
#[path = "shots.rs"]
mod shots;

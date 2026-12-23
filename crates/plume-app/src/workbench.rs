//! 窗口殼（M1-01）與佈局（M1-02）。
//!
//! ```text
//! ┌ app bar：紅綠燈 · Plume · 工作區路徑 ───────────────────────────────┐
//! │ 側欄 252px   │ 終端區                               │ 詳情 300px    │
//! │ 工作區        │ 工作區 / 並排        [單欄|並排|網格] │ 變更 交接 筆記 │
//! │ I  終端 …    │ ┌ I 終端 ──────┐ ┌ II 終端 ─────┐    │               │
//! │ II 終端 …    │ │              │ │              │    │               │
//! │ + 新增終端    │ └──────────────┘ └──────────────┘    │               │
//! └ 狀態列：終端數 · 介面光線 · 終端主題 ─────────────────── 快捷鍵 ─────┘
//! ```
//!
//! 佈局：單欄只顯示焦點面板；並排顯示焦點與上一個焦點；網格顯示全部。
//! 看不見的面板照常解析輸出，只是不繪製。

use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use std::collections::HashMap;

use plume_agents::{AgentState, AgentStatus, BlockReason};
use plume_i18n::{t, tr};

use crate::split::{self, Axis};
use gpui::{
    App, Context, DragMoveEvent, Empty, Entity, FocusHandle, Focusable, FontWeight, Global,
    MouseButton, Pixels, SharedString, StyleRefinement, Subscription, Window, actions, div,
    prelude::*, px,
};
use plume_kit::plume_theme::{Light, SHAPE, fonts};
use plume_kit::{
    Command, Mark, Palette, PaletteEvent, QuietButton, Row, Segmented, Tabs, Tone, color, hair,
    numeral, roman,
};
use plume_proto::{GridSize, SessionId};
use plume_pty::Spawn;
use plume_term_view::{TerminalEvent, TerminalStyle, TerminalTheme, TerminalView, ViewStats};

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
        LightMorning,
        LightAfternoon,
        LightNight,
        OpenPalette,
        GoToRequest,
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
        Hide,
        HideOthers,
        ShowAll
    ]
);

/// 詳情欄的「開始」分頁（首次啟動引導開著時才有）。
#[cfg(unix)]
const WELCOME_TAB: usize = 3;

/// 動作 → 快捷鍵（`cmd-t`），由 app 綁定鍵位時記下，命令面板與狀態列顯示用。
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
            "plume::LightMorning",
            "group-light",
            "light-morning",
            "morning glass light theme 晨",
        ),
        c(
            "plume::LightAfternoon",
            "group-light",
            "light-afternoon",
            "afternoon warm light theme 午後",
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
        // 之前（或別處）開的：不知道有沒有用過，當作用過。
        view.update(cx, |v, _| v.touched = true);
        Ok(view)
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

/// 分隔條的寬度（也就是面板之間的間距）與面板的最小寬高。
const SPLIT: f32 = 12.0;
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
    inspector_tab: usize,
    palette: Option<(Entity<Palette>, Subscription)>,
    /// 打開的交接單（M4-04）。
    sheet: Option<(Entity<crate::handoffs::Sheet>, Subscription)>,
    /// 打開的廣播（M4-07）。
    tutti: Option<(Entity<crate::tutti::Tutti>, Subscription)>,
    /// 打開的設定（M5-02）。
    #[cfg(unix)]
    /// 設定視窗（⌘,）：開著時再按一次只把它拿到前面。
    settings: Option<(
        gpui::WindowHandle<crate::settings::Settings>,
        Entity<crate::settings::Settings>,
        Subscription,
    )>,
    /// 首次啟動引導（詳情欄的「開始」分頁）。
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
    confirm_clean: Option<u64>,
    /// `PLUME_SHOW=handoffs|sheet|review|preview|parallel|tutti|settings|settings-分類|welcome|welcome-agents`：
    /// 打開時切到「交接」分頁、打開交接單、打開審閱的交接單並預覽全文、打開並行執行、打開廣播、
    /// 打開設定、打開引導、打開引導並按「並排打開」（截圖與端到端測試用，不必送按鍵）。
    #[cfg_attr(not(unix), allow(dead_code))]
    show: Option<String>,
    /// 目前套用的設定、設定檔的修改時間、寫錯的項目（顯示在狀態列）。
    config: plume_config::Config,
    config_stamp: Option<SystemTime>,
    config_note: Option<SharedString>,
    /// plumed 的連線斷了（會話還在 daemon 裡，重開 Plume 會接回來）。
    daemon_lost: bool,
    /// 正在重新連上 plumed（M5-03）。
    #[cfg_attr(not(unix), allow(dead_code))]
    reconnecting: bool,
    /// 重試幾次都連不上：原因（狀態列，點一下再試）。
    daemon_error: Option<SharedString>,
    /// plumed 存不下來的原因（磁碟滿、沒有權限）。
    storage: Option<SharedString>,
    /// 啟動時連不上 plumed、終端改在 Plume 裡跑的原因。
    local_reason: Option<SharedString>,
    /// 連不上是因為更新前的舊版 plumed 還在跑：它的 pid（點狀態列重新啟動它）。
    old_daemon: Option<u32>,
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
    /// 詳情欄的「變更」分頁：焦點終端的變更清單與打開的 diff。
    changes: crate::changes::Panel,
    /// `PLUME_SHOW_DIFF=<路徑>`：清單第一次載入後打開這個檔案的 diff（截圖用，不必送點擊）。
    #[cfg_attr(not(unix), allow(dead_code))]
    show_diff: Option<String>,
    /// 提示列：正在回答的請求，與回答的結果（出錯時；幾秒後消失）。
    answering: Option<String>,
    /// 提示列上的一句話：內容、什麼時候、是不是錯誤（8 秒後消失；沒有等你的請求時提示列只顯示它）。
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
            focused: 0,
            tabs: vec![Tab::default()],
            tab: 0,
            pane_ids: Vec::new(),
            collapsed: Default::default(),
            zoomed: false,
            inspector_tab: 0,
            palette: None,
            sheet: None,
            tutti: None,
            #[cfg(unix)]
            settings: None,
            #[cfg(unix)]
            welcome: None,
            #[cfg(unix)]
            onboarding: None,
            handoffs: Default::default(),
            runs: Default::default(),
            confirm_clean: None,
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
            agents: HashMap::new(),
            procs: HashMap::new(),
            plan_from: HashMap::new(),
            git_stats: HashMap::new(),
            git_info: HashMap::new(),
            changes: Default::default(),
            show_diff: std::env::var("PLUME_SHOW_DIFF").ok(),
            answering: None,
            prompt_note: None,
            #[cfg(unix)]
            notices: plume_agents::notify::Policy::default(),
            #[cfg(unix)]
            notify_mode: {
                let mode = crate::notify::Mode::from_env();
                // 還沒做歡迎設定：等那一步按了「允許」才問通知權限。
                if crate::setup::onboarded() {
                    crate::notify::init(mode);
                }
                mode
            },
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

    /// 分頁的名稱：取過的名稱，否則第一個終端的工作區（同名的加上序號）。
    fn tab_name(&self, i: usize) -> String {
        let Some(tab) = self.tabs.get(i) else {
            return String::new();
        };
        if let Some(n) = &tab.name {
            return n.clone();
        }
        let base = |t: &Tab| {
            t.sessions()
                .first()
                .and_then(|s| self.workspace_of(*s))
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| t!("terminal"))
        };
        let name = base(tab);
        let same = self.tabs[..i]
            .iter()
            .filter(|t| t.name.is_none() && base(t) == name)
            .count();
        if same == 0 {
            name
        } else {
            format!("{name} {}", same + 1)
        }
    }

    /// 標題列與提示列寫的工作區：(名稱, 路徑)。終端所在的工作區，不知道時是視窗打開時的那個。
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
            Err(e) => log::error!("無法開新終端：{e:#}"),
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
        // 前景程式每兩秒才問一次：剛打的 `npm run dev` 可能還沒看到，關之前再問一次。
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
                    wb.close_or_ask(session, window, cx);
                });
            })
            .detach();
            return;
        }
        self.close_or_ask(session, window, cx);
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

    /// 有浮層（歡迎設定、交接單、廣播、命令面板）蓋在終端上：鍵盤與滑鼠都是它的。
    fn overlay_open(&self) -> bool {
        self.onboarding_open()
            || self.sheet.is_some()
            || self.tutti.is_some()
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
        if self.sheet.is_some() || self.tutti.is_some() {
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
                    crate::notify::init(this.notify_mode);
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
        crate::notify::init(self.notify_mode);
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
        self.inspector_tab = WELCOME_TAB;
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
        if g.finished.is_none() && g.complete(&facts) {
            g.finished = Some(g.started.elapsed());
            log::info!("首次啟動引導完成：{:?}", g.finished);
            crate::setup::set_welcomed();
            self.inspector_tab = WELCOME_TAB;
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
                if self.inspector_tab == WELCOME_TAB {
                    self.inspector_tab = 0;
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

    /// daemon 的事件：別處關掉的會話，面板跟著拿掉；連線斷了就在狀態列說。
    #[cfg(unix)]
    pub fn watch_daemon(
        &mut self,
        events: async_channel::Receiver<plume_ipc::Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            Some("handoffs") => self.inspector_tab = 1,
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
            self.open_onboarding(0, window, cx);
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
                // 別處（`plume spawn`、代理）開的會話：加一個面板，不搶焦點。
                if let plume_ipc::Event::SessionAdded { session } = ev {
                    let alive = this.update(cx, |wb: &mut Workbench, cx| {
                        if wb
                            .panes
                            .iter()
                            .any(|p| p.read(cx).session_id().0 == session)
                        {
                            return;
                        }
                        let Backend::Daemon(r) = &wb.spawner.backend else {
                            return;
                        };
                        let info = r
                            .list()
                            .ok()
                            .and_then(|l| l.into_iter().find(|s| s.id == session));
                        let Some(info) = info else { return };
                        match wb.spawner.reattach(&info, cx) {
                            Ok(pane) => {
                                Self::subscribe(&pane, cx);
                                wb.panes.push(pane);
                                let focused = wb.focused;
                                for (j, p) in wb.panes.iter().enumerate() {
                                    p.update(cx, |v, _| v.set_active(j == focused));
                                }
                                cx.notify();
                            }
                            Err(e) => log::error!("無法接上會話 {session}：{e:#}"),
                        }
                    });
                    if alive.is_err() {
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

    /// 重新連上 plumed（沒在跑就啟動它：會話從資料庫回來，之前在跑的是「待續」）。
    /// 間隔遞增，試幾次都不行就停下來，狀態列寫出原因，點一下再試（避免 plumed 一啟動就崩潰時一直重開）。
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
        self.confirm_clean = None;
        self.sheet = None;
        self.tutti = None;
        self.daemon_lost = false;
        self.reconnecting = false;
        self.daemon_error = None;
        self.local_reason = None;
        self.old_daemon = None;
        self.note(t!("reconnected", n = n, pid = r.daemon_pid()));
        log::info!("重新連上 plumed（pid {}），接回 {n} 個終端", r.daemon_pid());
        self.watch_daemon(events, window, cx);
        self.focus_pane(self.focused, window, cx);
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
        self.window_handle = Some(window.window_handle());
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

    /// 選單列上點了一項：Plume 拿到前面，回到那個終端。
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

    /// 選單列跟著收件匣：等你的（等最久的在前）、有沒有出錯的。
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
                    // 自動光線：系統外觀或時間變了就換。
                    if wb.config.ui.auto_light {
                        let (dark, hour) = crate::light_inputs(cx);
                        if wb.config.ui.resolve(dark, hour) {
                            wb.set_light(wb.config.ui.light, cx);
                        }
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
        let (dark, hour) = crate::light_inputs(cx);
        new.ui.resolve(dark, hour);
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
        let style = crate::style_of(&new);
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
        let commands = commands(cx);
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

    /// 代理狀態變了：等你立即通知，完成與出錯 2.4 秒合併。Plume 在前景時不送（提示列、側欄就看得到），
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

    // ---------- 等你的請求（提示列） ----------

    /// 最早的等你請求：(面板, 會話, 狀態)。
    fn oldest_request(&self, cx: &App) -> Option<(usize, u64, &AgentStatus)> {
        self.panes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let s = p.read(cx).session_id().0;
                let a = self.agents.get(&s)?;
                (a.state == AgentState::Blocked).then_some((i, s, a))
            })
            .min_by_key(|(_, _, a)| a.since)
    }

    /// ⌘↵：把焦點移到最早的請求，不代為回答。在交接單、廣播裡是「送出」（按鈕上寫著 ⌘↵）：
    /// 焦點在輸入框時 GPUI 先找到的是這個沒有範圍的鍵位，不是交接單的。
    fn go_to_request(&mut self, _: &GoToRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_some() || self.tutti.is_some() {
            window.dispatch_action(Box::new(crate::handoffs::Send), cx);
            return;
        }
        if self.overlay_open() {
            return;
        }
        if let Some((i, _, _)) = self.oldest_request(cx) {
            self.focus_pane(i, window, cx);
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
        self.tutti = None;
        self.palette = None;
        if !matches!(self.spawner.backend, Backend::Local(_))
            && let Some(from) = self.focused_session(cx)
        {
            let agent_of = |s: u64| self.agents.get(&s).and_then(|a| a.agent.clone());
            let from_agent = agent_of(from);
            // 「Ⅰ claude」：代理的名字，沒有代理就是終端的名稱（zsh）。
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
                if let Some(a) = agent_of(s) {
                    choices.push(Choice {
                        label: format!("{} {a}", roman(i + 1)).into(),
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
            self.sheet = Some((sheet, sub));
            cx.notify();
        }
    }

    /// 打開廣播：從焦點的終端發（不送給它自己），先列出收件者。
    fn open_tutti(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::tutti::{Tutti, TuttiEvent};
        if matches!(self.spawner.backend, Backend::Local(_)) || self.onboarding_open() {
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

    /// 廣播（或只列出收件者）：交給 plumed。送出後關上、提示列說送給了幾個。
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

    /// 第 i 個終端給人看：「Ⅱ codex」（有代理）或「Ⅱ zsh」。
    fn pane_label(&self, i: usize, cx: &App) -> String {
        let Some(p) = self.panes.get(i) else {
            return String::new();
        };
        let v = p.read(cx);
        let s = v.session_id().0;
        let name = match self.agents.get(&s).and_then(|a| a.agent.clone()) {
            Some(a) => a,
            None => pane_name(v, self.procs.get(&s)).to_string(),
        };
        format!("{} {name}", roman(i + 1))
    }

    /// 收件者給人看：「II codex」（終端在這個工作區）或「終端 7 · codex」。
    #[cfg_attr(not(unix), allow(dead_code))]
    fn recipients(&self, list: &[plume_ipc::Delivery], cx: &App) -> Vec<crate::tutti::Recipient> {
        list.iter()
            .map(|d| {
                let agent = d.agent.clone().unwrap_or_else(|| t!("terminal"));
                let label = match self.pane_of(d.session, cx) {
                    Some(i) => format!("{} {agent}", roman(i + 1)),
                    None => t!("recipient-session", id = d.session, agent = &agent),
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
        if self.sheet.take().is_some() | self.tutti.take().is_some() {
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
                        wb.inspector_tab = 1;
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
                        wb.inspector_tab = 1;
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
        use crate::handoffs::RunCardAction;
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
            RunCardAction::KeepClean => {
                self.confirm_clean = None;
                cx.notify();
                return;
            }
            RunCardAction::Clean if run.adopted.is_none() => {
                self.confirm_clean = Some(id);
                cx.notify();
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
            RunCardAction::Adopt(i) => plume_ipc::RunAction::Adopt {
                lane: (i + 1).to_string(),
            },
        };
        self.confirm_clean = None;
        #[cfg(not(unix))]
        let _ = act;
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let task = cx.background_spawn(async move { r.run_act(id, act) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    match result {
                        Ok(run) => {
                            if let Some(l) = run.adopted.and_then(|i| run.lanes.get(i))
                                && wb.runs.get(&id).is_some_and(|r| r.adopted.is_none())
                            {
                                wb.note(t!("run-adopted", run = run.label(), lane = &l.name));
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

    /// 提示列上的「允許」「拒絕」：指名這個請求交給 plumed（它先確認畫面上是對話框）。
    fn answer_request(&mut self, request: String, allow: bool, cx: &mut Context<Self>) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            self.answering = Some(request.clone());
            self.prompt_note = None;
            cx.notify();
            let task = cx.background_spawn(async move { r.answer(&request, allow) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    wb.answering = None;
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

    /// 有代理在等你時，終端區下方的一列：代理、工作區、分支、請求內容；前往（⌘↵）、拒絕、允許。
    /// 「允許」不是主按鈕；問題與登入只能前往。
    /// 提示列說一句話（成功、說明）。
    #[cfg_attr(not(unix), allow(dead_code))]
    fn note(&mut self, text: impl Into<SharedString>) {
        self.prompt_note = Some((text.into(), Instant::now(), false));
    }

    /// 提示列說一句錯誤。
    fn note_error(&mut self, text: impl Into<SharedString>) {
        self.prompt_note = Some((text.into(), Instant::now(), true));
    }

    fn render_prompt(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let note_color = |error: bool| color(if error { c.state_error } else { c.ink_body });
        let Some((_, session, a)) = self.oldest_request(cx) else {
            // 沒有等你的請求：只有提示時單獨顯示一列。
            let (text, _, error) = self.prompt_note.clone()?;
            return Some(
                div()
                    .id("prompt-note")
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(36.0))
                    .px(px(14.0))
                    .border_t_1()
                    .border_color(hair(t))
                    .text_size(px(13.0))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(note_color(error))
                    .child(text)
                    .into_any_element(),
            );
        };
        let waiting = self
            .panes
            .iter()
            .filter(|p| {
                self.agents
                    .get(&p.read(cx).session_id().0)
                    .is_some_and(|a| a.state == AgentState::Blocked)
            })
            .count();
        let who = [
            a.agent.clone(),
            Some(self.place_of(Some(session)).0.to_string()),
            a.branch.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let what = request_text(a);
        let permission = a.answerable();
        let request = a.request.clone().unwrap_or_default();
        let busy = self.answering.as_deref() == Some(request.as_str());
        let note = self.prompt_note.as_ref().map(|(n, _, e)| (n.clone(), *e));
        let go_keys = hint(cx, "plume::GoToRequest");
        let mut go = QuietButton::new("prompt-go", t!("prompt-go"))
            .needs_you()
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(i) = this
                    .panes
                    .iter()
                    .position(|p| p.read(cx).session_id().0 == session)
                {
                    this.focus_pane(i, window, cx);
                }
            }));
        if let Some(k) = go_keys {
            go = go.keys(k);
        }
        Some(
            div()
                .id("prompt")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(14.0))
                .h(px(44.0))
                .px(px(14.0))
                .border_t_1()
                .border_color(color(c.voice_b).opacity(0.35))
                .bg(color(c.voice_b_wash))
                .text_size(px(13.0))
                .whitespace_nowrap()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(7.0))
                        .text_color(color(c.voice_b))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(plume_kit::status_mark(
                            t,
                            Mark::NeedsYou,
                            SharedString::from(format!("mark-prompt-{}", a.since)),
                        ))
                        .child(t!("state-needs-you")),
                )
                .child(div().flex_none().text_color(color(c.ink_muted)).child(who))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(color(c.ink_body))
                        .child(what),
                )
                .children(note.map(|(n, error)| {
                    div()
                        .flex_shrink(2.0)
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(note_color(error))
                        .child(n)
                }))
                .child(
                    div()
                        .flex_none()
                        .font_family(fonts::MONO)
                        .text_size(px(12.0))
                        .text_color(color(c.ink_soft))
                        .child(if waiting > 1 {
                            t!("prompt-more", request = &request, n = waiting - 1)
                        } else {
                            request.clone()
                        }),
                )
                .child(go)
                .children(permission.then(|| {
                    let deny_req = request.clone();
                    let allow_req = request.clone();
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(6.0))
                        .child(
                            QuietButton::new("prompt-deny", t!("prompt-deny"))
                                .ghost()
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.answer_request(deny_req.clone(), false, cx)
                                })),
                        )
                        .child(
                            QuietButton::new("prompt-allow", t!("prompt-allow"))
                                .ghost()
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.answer_request(allow_req.clone(), true, cx)
                                })),
                        )
                }))
                .into_any_element(),
        )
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
            Light::Morning => Light::Afternoon,
            Light::Afternoon => Light::Night,
            Light::Night => Light::Morning,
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

    /// 標題列（和工具列合在一起）：焦點終端的工作區、路徑與分支；右邊是佈局。
    fn render_app_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let selected = usize::from(!self.zoomed);
        let wb = cx.entity().downgrade();
        let focused = self.focused_session(cx);
        let branch = focused
            .and_then(|s| self.git_info.get(&s))
            .and_then(|g| g.branch.clone());
        let (name, path) = self.place_of(focused);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .h(px(46.0))
            // 左邊留給紅綠燈。
            .pl(px(88.0))
            .pr(px(14.0))
            .border_b_1()
            .border_color(hair(t))
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
            .child(plume_kit::title(t, name, 13.0).flex_none())
            .children(branch.map(|b| {
                div()
                    .flex_none()
                    .px(px(7.0))
                    .py(px(1.0))
                    .rounded(px(5.0))
                    .bg(color(t.color.surface_mist))
                    .font_family(fonts::MONO)
                    .text_size(px(11.0))
                    .text_color(color(t.color.ink_muted))
                    .child(b)
            }))
            .child(
                plume_kit::mono(t, path)
                    .text_size(px(11.0))
                    .min_w_0()
                    .flex_shrink(1.0),
            )
            .child(
                // 中間：搜尋或執行命令（點了打開命令面板）。
                div().flex_1().min_w_0().flex().justify_center().child(
                    div()
                        .id("command-bar")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|wb, _, window, cx| {
                            wb.open_palette(&OpenPalette, window, cx)
                        }))
                        .w(px(340.0))
                        .min_w(px(160.0))
                        .flex_shrink(1.0)
                        .h(px(28.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .rounded(px(7.0))
                        .bg(color(t.color.surface_glass))
                        .border_1()
                        .border_color(hair(t))
                        .cursor_pointer()
                        .hover(|d| d.border_color(color(t.color.line_strong)))
                        .text_size(px(12.0))
                        .text_color(color(t.color.ink_soft))
                        .child(plume_kit::form::icon(
                            plume_kit::form::icons::SEARCH,
                            13.0,
                            color(t.color.ink_soft),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(t!("command-bar")),
                        )
                        .children(
                            hint(cx, "plume::OpenPalette")
                                .map(|k| plume_kit::mono(t, k).text_size(px(11.0))),
                        ),
                ),
            )
            .children(self.render_waiting_pill(cx))
            .child(
                // 按在佈局切換上不要變成拖動視窗（拖動一開始，放開滑鼠的事件就被系統拿走，點不到）。
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Segmented::new("layout", [t!("layout-solo"), t!("layout-split")], selected)
                            .on_select(move |i, _, cx| {
                                wb.update(cx, |this, cx| {
                                    this.zoomed = i == 0;
                                    cx.notify();
                                })
                                .ok();
                            }),
                    ),
            )
    }

    /// 標題列上的「N 等你」：粉色膠囊，點了到最早的請求（和 ⌘↵ 一樣，不代為回答）。
    fn render_waiting_pill(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = plume_kit::tokens(cx);
        let pink = color(t.color.voice_b);
        let waiting = self
            .panes
            .iter()
            .filter(|p| {
                self.agents
                    .get(&p.read(cx).session_id().0)
                    .is_some_and(|a| a.state == AgentState::Blocked)
            })
            .count();
        let since = self.oldest_request(cx).map(|(_, _, a)| a.since)?;
        Some(
            div()
                .id("waiting-pill")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(7.0))
                .h(px(24.0))
                .pl(px(6.0))
                .pr(px(11.0))
                .rounded(px(12.0))
                .bg(color(t.color.voice_b_wash))
                .border_1()
                .border_color(pink.opacity(0.35))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pink)
                .cursor_pointer()
                .hover(move |s| s.border_color(pink))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(
                    cx.listener(|this, _, window, cx| this.go_to_request(&GoToRequest, window, cx)),
                )
                .child(plume_kit::status_mark(
                    t,
                    Mark::NeedsYou,
                    SharedString::from(format!("mark-pill-{since}")),
                ))
                .child(t!("needs-you-count", n = waiting))
                .into_any_element(),
        )
    }

    /// 一個終端在側欄的那一列。
    fn side_row(&self, i: usize, indent: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let v = self.panes[i].read(cx);
        let session = v.session_id().0;
        let name = pane_name(v, self.procs.get(&session));
        let s = pane_status(v, self.agents.get(&session), self.procs.get(&session), true);
        let name = match s.agent {
            Some(a) => format!("{a} · {name}").into(),
            None => name,
        };
        let mut row = Row::new(("pane-row", i), roman(i + 1), name)
            .mark(
                s.mark,
                SharedString::from(format!("mark-side-{}-{}", v.session_id().0, s.since)),
            )
            .status(s.word, s.tone)
            .trail(trail_ticks(self.agents.get(&v.session_id().0), now_ms()));
        if let Some(m) = s.meta {
            row = row.meta(m);
        }
        div()
            .when(indent, |d| d.pl(px(12.0)))
            .child(
                row.current(i == self.focused).on_click(
                    cx.listener(move |this, _, window, cx| this.focus_pane(i, window, cx)),
                ),
            )
            .into_any_element()
    }

    /// 收件匣：所有等你的請求，最急的在上面（等最久的先）。點一下前往；權限請求可以直接允許、拒絕。
    fn render_inbox(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let mut waiting: Vec<(usize, u64, AgentStatus)> = self
            .panes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let s = p.read(cx).session_id().0;
                self.agents
                    .get(&s)
                    .filter(|a| a.state == AgentState::Blocked)
                    .map(|a| (i, s, a.clone()))
            })
            .collect();
        if waiting.is_empty() {
            return None;
        }
        waiting.sort_by_key(|(_, _, a)| a.since);
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (i, session, a) in waiting {
            let who = a.agent.clone().unwrap_or_else(|| t!("terminal"));
            let what = request_text(&a);
            let place = self
                .workspace_of(session)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let request = a.answerable().then(|| a.request.clone()).flatten();
            let busy = request.is_some() && self.answering == request;
            list = list.child(
                div()
                    .id(("inbox", session))
                    .group("inbox-row")
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(SHAPE.radius_control))
                    .border_l_3()
                    .border_color(color(c.voice_b))
                    .bg(color(c.voice_b_wash))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.focus_pane(i, window, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(plume_kit::status_mark(
                                t,
                                Mark::NeedsYou,
                                SharedString::from(format!("mark-inbox-{session}-{}", a.since)),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(c.ink_body))
                                    .child(who),
                            )
                            .children(place.map(|p| {
                                div()
                                    .flex_none()
                                    .text_size(px(11.0))
                                    .text_color(color(c.ink_soft))
                                    .child(p)
                            })),
                    )
                    .child(
                        div()
                            .pl(px(20.0))
                            .text_size(px(12.0))
                            .text_color(color(c.ink_muted))
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(what),
                    )
                    .children(request.map(|req| {
                        let (allow, deny) = (req.clone(), req);
                        div()
                            .pl(px(20.0))
                            .flex()
                            .gap(px(6.0))
                            .child(
                                QuietButton::new(("inbox-allow", session), t!("prompt-allow"))
                                    .small()
                                    .needs_you()
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.answer_request(allow.clone(), true, cx)
                                    })),
                            )
                            .child(
                                QuietButton::new(("inbox-deny", session), t!("prompt-deny"))
                                    .small()
                                    .ghost()
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.answer_request(deny.clone(), false, cx)
                                    })),
                            )
                    })),
            );
        }
        let n = self
            .agents
            .values()
            .filter(|a| a.state == AgentState::Blocked)
            .count();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .px(px(8.0))
                .pb(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(8.0))
                        .child(plume_kit::eyebrow(t, t!("inbox")))
                        .child(plume_kit::badge(t, n, true)),
                )
                .child(list)
                .into_any_element(),
        )
    }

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

    fn render_side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        // 這台 Mac 那一行：有在跑的寫幾個在跑，否則寫幾個終端。
        let running = self
            .panes
            .iter()
            .filter(|p| {
                let v = p.read(cx);
                let s = v.session_id().0;
                pane_status(v, self.agents.get(&s), self.procs.get(&s), false).mark == Mark::Working
            })
            .count();
        let summary = if running > 0 {
            t!("running-count", n = running)
        } else {
            t!("terminals-count", n = self.panes.len())
        };

        // 工作區：照第一次出現的順序；找不到資料夾的放在最後的「其他」。
        let mut groups: Vec<(Option<std::path::PathBuf>, Vec<usize>)> = Vec::new();
        for i in 0..self.panes.len() {
            let s = self.panes[i].read(cx).session_id().0;
            let key = self.workspace_of(s).map(|p| p.to_path_buf());
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(i),
                None => groups.push((key, vec![i])),
            }
        }
        groups.sort_by_key(|(k, _)| k.is_none());

        let mut tree = div().flex().flex_col().gap(px(1.0));
        // 機器（遠端在 1.0；現在只有這台）。
        let all: Vec<usize> = (0..self.panes.len()).collect();
        tree = tree.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .pt(px(4.0))
                .pb(px(4.0))
                .child(plume_kit::status_mark(
                    t,
                    self.worst_mark(&all, cx),
                    "mark-machine",
                ))
                .child(plume_kit::eyebrow(t, t!("this-mac")))
                .child(
                    div()
                        .ml_auto()
                        .text_size(px(11.0))
                        .text_color(color(c.ink_soft))
                        .child(summary),
                ),
        );
        for (key, panes) in groups {
            let name = key
                .as_ref()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| t!("other"));
            let open = key.as_ref().is_none_or(|k| !self.collapsed.contains(k));
            let mark = self.worst_mark(&panes, cx);
            let id = SharedString::from(format!(
                "ws-{}",
                key.as_ref()
                    .map(|k| k.display().to_string())
                    .unwrap_or_default()
            ));
            let toggle = key.clone();
            tree = tree.child(
                div()
                    .id(id.clone())
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(SHAPE.radius_control))
                    .cursor_pointer()
                    .hover(|d| d.bg(color(c.surface_card)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(k) = &toggle
                            && !this.collapsed.remove(k)
                        {
                            this.collapsed.insert(k.clone());
                        }
                        cx.notify();
                    }))
                    .child(plume_kit::chevron(open, color(c.ink_soft)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(c.ink_body))
                            .child(name),
                    )
                    .when(!open, |d| {
                        d.child(plume_kit::status_mark(
                            t,
                            mark,
                            SharedString::from(format!("{id}-mark")),
                        ))
                    })
                    .child(plume_kit::badge(t, panes.len(), false)),
            );
            if open {
                for i in panes {
                    tree = tree.child(self.side_row(i, true, cx));
                }
            }
        }

        let list = div()
            .id("side-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pt(px(12.0))
            .children(self.render_inbox(cx))
            .child(div().px(px(0.0)).child(tree));
        let new_keys = hint(cx, "plume::NewPane");
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(248.0))
            .min_h_0()
            .border_r_1()
            .border_color(hair(t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(px(8.0))
                    .child(list),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(10.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(hair(t))
                    .child(
                        QuietButton::new("new-pane", t!("cmd-new-pane"))
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_pane(&NewPane, window, cx)
                            })),
                    )
                    .children(new_keys.map(|k| {
                        div()
                            .ml_auto()
                            .font_family(fonts::MONO)
                            .text_size(px(11.0))
                            .text_color(color(t.color.ink_soft))
                            .child(k)
                    })),
            )
    }

    fn render_pane(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let pane = self.panes[i].clone();
        let v = pane.read(cx);
        let focused = i == self.focused;
        let name = pane_name(v, self.procs.get(&v.session_id().0));
        // 標題列右邊的狀態：待續（粉）或已結束；daemon 的會話在焦點時提示 Enter 重新開始。
        let agent = self.agents.get(&v.session_id().0);
        let hint = match (v.resumable && focused, resumes(v, agent)) {
            (true, Some(name)) => t!("hint-resume", name = name),
            (true, None) => t!("hint-restart"),
            _ => String::new(),
        };
        let status = pane_status(v, agent, self.procs.get(&v.session_id().0), false);
        let needs_you = status.mark == Mark::NeedsYou;
        let mark = plume_kit::status_mark(
            t,
            status.mark,
            SharedString::from(format!("mark-pane-{}-{}", v.session_id().0, status.since)),
        );
        let state = match (v.pending, v.exit_code) {
            (true, _) => Some((t!("state-pending") + &hint, Tone::Pending)),
            (_, Some(0)) => Some((t!("state-exited") + &hint, Tone::Quiet)),
            (_, Some(c)) => Some((t!("state-exited-code", code = c) + &hint, Tone::Error)),
            // 有代理時：狀態詞與一行說明（等你時是請求的內容）。
            (_, None) => agent.filter(|a| a.state != AgentState::Unknown).map(|_| {
                // 計劃進度畫在底部的雙線，這裡不重複。
                match &status.meta {
                    Some(m) => (format!("{} · {m}", status.word), status.tone),
                    None => (status.word.clone(), status.tone),
                }
            }),
        };
        let term_bg = v.theme().background;
        let repo = self.git_info.get(&v.session_id().0).map(|g| {
            let name = g
                .root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            match &g.branch {
                Some(b) => format!("{name} · {b}"),
                None => name,
            }
        });
        // 有已知計劃時，底部畫雙線。
        let session = v.session_id().0;
        let plan = agent
            .filter(|_| v.exit_code.is_none() && !v.pending)
            .and_then(|a| Some((a.plan?, plan_ratio(a.plan)?)));
        let footer = plan.map(|(p, to)| {
            let from = self.plan_from.get(&session).copied().unwrap_or(to);
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.0))
                .px(px(14.0))
                .pt(px(7.0))
                .pb(px(9.0))
                .border_t_1()
                .border_color(hair(t))
                .child(
                    plume_kit::two_lines(
                        t,
                        SharedString::from(format!("two-{session}-{}-{}", p.done, p.total)),
                        from,
                        to,
                    )
                    .flex_1()
                    .min_w(px(110.0))
                    .max_w(px(300.0)),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(color(t.color.ink_muted))
                        .whitespace_nowrap()
                        .child(t!("plan-progress", done = p.done, total = p.total)),
                )
        });
        let group = SharedString::from(format!("pane-{session}"));
        let header_bg = color(t.color.surface_card);
        let ink = color(t.color.ink_muted);
        let tool = |id: &'static str, g: plume_kit::Glyph, tip: String| {
            div()
                .id((id, session as usize))
                .flex()
                .items_center()
                .justify_center()
                .size(px(22.0))
                .rounded(px(SHAPE.radius_control - 2.0))
                .cursor_pointer()
                .hover(|d| d.bg(color(t.color.surface_mist)))
                .tooltip(move |_, cx| plume_kit::tooltip(tip.clone(), cx))
                .child(plume_kit::glyph(g, ink))
        };
        let zoom_glyph = if self.zoomed {
            plume_kit::Glyph::Unzoom
        } else {
            plume_kit::Glyph::Zoom
        };
        let tools = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(6.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .pl(px(8.0))
            .bg(header_bg)
            .invisible()
            .group_hover(group.clone(), |s| s.visible())
            // 按在按鈕上不要先把焦點換過去再動作（動作自己會處理焦點）。
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                tool(
                    "pane-split-right",
                    plume_kit::Glyph::SplitRight,
                    t!("cmd-split-right"),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_pane(i, window, cx);
                    this.split_focused(Axis::Row, window, cx);
                })),
            )
            .child(
                tool(
                    "pane-split-down",
                    plume_kit::Glyph::SplitDown,
                    t!("cmd-split-down"),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_pane(i, window, cx);
                    this.split_focused(Axis::Column, window, cx);
                })),
            )
            .child(
                tool("pane-zoom", zoom_glyph, t!("cmd-zoom")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.focus_pane(i, window, cx);
                        this.zoomed = !this.zoomed;
                        cx.notify();
                    },
                )),
            )
            .child(
                tool("pane-close", plume_kit::Glyph::Close, t!("cmd-close-pane")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.focus_pane(i, window, cx);
                        this.close_pane(&ClosePane, window, cx);
                    }),
                ),
            );
        plume_kit::card_with(t, focused, needs_you)
            .group(group)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.focus_pane(i, window, cx)),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .pt(px(6.0))
                    .pb(px(5.0))
                    .border_b_1()
                    .border_color(hair(t))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(numeral(t, roman(i + 1), 13.0))
                    .child(mark)
                    .child(
                        div()
                            .font_weight(if needs_you || status.mark == Mark::Done {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_size(px(13.0))
                            .text_color(color(if focused {
                                t.color.ink_body
                            } else {
                                t.color.ink_muted
                            }))
                            .min_w(px(30.0))
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(name),
                    )
                    // 倉庫與分支（在 git 倉庫裡時）。
                    .children(repo.map(|r| {
                        div()
                            .flex_shrink(2.0)
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .font_family(fonts::MONO)
                            .text_size(px(11.0))
                            .text_color(color(t.color.ink_soft))
                            .child(r)
                    }))
                    // 狀態太長時（活動文字）和標題一起縮，結尾以刪節號收。
                    .children(state.map(|(text, tone)| {
                        div().ml_auto().min_w_0().flex_shrink(4.0).child(
                            plume_kit::status_text(t, text, tone)
                                .flex_shrink(1.0)
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis(),
                        )
                    }))
                    // 最後畫：蓋在標題文字上面。
                    .child(tools),
            )
            // 終端自己留邊距：全螢幕的程式（nvim）有自己的底色時，邊距延伸那個顏色，
            // 不會在終端外面留一圈主題的底色。
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(term_bg)
                    .child(pane.cached(StyleRefinement::default().size_full())),
            )
            .children(footer)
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
        let json = self.layout_json();
        if self.layout_sent.as_deref() != Some(json.as_str()) {
            r.set_layout(json.clone());
            self.layout_sent = Some(json);
        }
    }

    /// 分隔條：拖曳調整兩邊的比例，雙擊讓這一層平分。
    fn render_split(
        &self,
        axis: Axis,
        path: &[usize],
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let drag = SplitDrag {
            path: path.to_vec(),
            index,
        };
        let group = SharedString::from(format!("split-{path:?}-{index}"));
        let line = div()
            .absolute()
            .bg(color(t.color.line_control))
            .invisible()
            .group_hover(group.clone(), |s| s.visible());
        let at = path.to_vec();
        let bar = div()
            .id(group.clone())
            .group(group)
            .relative()
            .flex_none()
            .on_drag(drag, |_, _, _, cx| cx.new(|_| Empty))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    if ev.click_count == 2 {
                        if let Some(split::Node::Split { children, .. }) = this
                            .tabs
                            .get_mut(this.tab)
                            .and_then(|t| t.root.as_mut())
                            .and_then(|r| r.at_mut(&at))
                        {
                            children.iter_mut().for_each(|c| c.0 = 1.0);
                        }
                        cx.notify();
                    }
                }),
            );
        match axis {
            Axis::Column => bar.h(px(SPLIT)).w_full().cursor_row_resize().child(
                line.left_0()
                    .right_0()
                    .top(px(SPLIT / 2.0 - 0.5))
                    .h(px(1.0)),
            ),
            Axis::Row => bar.w(px(SPLIT)).h_full().cursor_col_resize().child(
                line.top_0()
                    .bottom_0()
                    .left(px(SPLIT / 2.0 - 0.5))
                    .w(px(1.0)),
            ),
        }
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

    /// 畫分割樹的一個節點：葉子是面板，分割是一列（或一欄）子節點，中間夾著分隔條。
    fn render_node(
        &self,
        node: &split::Node,
        path: &mut Vec<usize>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match node {
            split::Node::Leaf(s) => match self.index_of(*s) {
                Some(i) => div()
                    .flex()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .child(self.render_pane(i, cx))
                    .into_any_element(),
                None => div().into_any_element(),
            },
            split::Node::Split { axis, children } => {
                let here = path.clone();
                let mut d = div()
                    .id(SharedString::from(format!("node-{here:?}")))
                    .flex()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .on_drag_move(
                        cx.listener(move |this, ev, _, cx| this.on_split_drag(&here, ev, cx)),
                    );
                if *axis == Axis::Column {
                    d = d.flex_col();
                }
                for (k, (w, child)) in children.iter().enumerate() {
                    if k > 0 {
                        d = d.child(self.render_split(*axis, path, k - 1, cx));
                    }
                    path.push(k);
                    let cell = div()
                        .flex()
                        .flex_basis(px(0.0))
                        .flex_grow(*w)
                        .min_w_0()
                        .min_h_0()
                        .child(self.render_node(child, path, cx));
                    path.pop();
                    d = d.child(cell);
                }
                d.into_any_element()
            }
        }
    }

    fn render_stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let vis = self.visible();
        let body = match (
            self.zoomed,
            self.tabs.get(self.tab).and_then(|t| t.root.as_ref()),
        ) {
            (false, Some(root)) => self.render_node(root, &mut Vec::new(), cx),
            _ => match vis.first() {
                Some(&i) => div()
                    .flex()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .child(self.render_pane(i, cx))
                    .into_any_element(),
                None => div().into_any_element(),
            },
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p(px(10.0))
            .pt(px(4.0))
            .child(self.render_tabs(cx))
            .child(div().flex().flex_1().min_h_0().child(body))
    }

    /// 分頁列：名稱、終端數、有人等你時的粉點；「+」開新分頁。
    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let mut bar = div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .h(px(30.0))
            .mb(px(6.0));
        for (i, tab) in self.tabs.iter().enumerate() {
            let on = i == self.tab;
            let waiting = tab.sessions().iter().any(|s| {
                self.agents
                    .get(s)
                    .is_some_and(|a| a.state == AgentState::Blocked)
            });
            bar = bar.child(
                div()
                    .id(("tab", i))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .h(px(26.0))
                    .rounded(px(SHAPE.radius_control))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .when(on, |d| {
                        d.bg(color(c.surface_card))
                            .border_1()
                            .border_color(color(c.line_hair))
                            .text_color(color(c.ink_body))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!on, |d| {
                        d.text_color(color(c.ink_muted))
                            .hover(|d| d.text_color(color(c.ink_body)))
                    })
                    .when(waiting, |d| {
                        d.child(div().size(px(6.0)).rounded_full().bg(color(c.voice_b)))
                    })
                    .child(self.tab_name(i))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(color(c.ink_soft))
                            .font_weight(FontWeight::NORMAL)
                            .child(tab.sessions().len().to_string()),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_tab(i, window, cx)),
                    ),
            );
        }
        bar.child(
            div()
                .id("tab-new")
                .px(px(8.0))
                .h(px(26.0))
                .flex()
                .items_center()
                .rounded(px(SHAPE.radius_control))
                .cursor_pointer()
                .text_size(px(14.0))
                .text_color(color(c.ink_soft))
                .hover(|d| d.text_color(color(c.ink_body)))
                .child("+")
                .on_click(cx.listener(|this, _, window, cx| this.new_tab(&NewTab, window, cx))),
        )
    }

    // ---------- 變更（M4-02） ----------

    fn focused_session(&self, cx: &App) -> Option<u64> {
        self.panes
            .get(self.focused)
            .map(|p| p.read(cx).session_id().0)
    }

    /// 「變更」分頁開著、焦點換到別的終端時，換成它的清單。
    fn sync_changes(&mut self, cx: &mut Context<Self>) {
        if self.inspector_tab != 0 {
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

    fn render_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let wb = cx.entity().downgrade();
        let daemon = !matches!(self.spawner.backend, Backend::Local(_));
        let empty = match self.inspector_tab {
            0 => t!("inspector-changes-need-daemon"),
            1 => t!("inspector-handoffs-empty"),
            _ => t!("inspector-notes-empty"),
        };
        let diff_open = self.inspector_tab == 0 && self.changes.open.is_some();
        let count = self
            .focused_session(cx)
            .and_then(|s| self.git_stats.get(&s))
            .map(|st| st.files as usize)
            .filter(|n| *n > 0);
        let welcome = self.render_welcome(cx);
        let body = if let Some(w) = welcome {
            w
        } else if self.inspector_tab == 1 && daemon {
            let mut list: Vec<&plume_handoff::Handoff> = self.handoffs.values().collect();
            list.reverse();
            let runs: Vec<&plume_handoff::Run> = self.runs.values().rev().collect();
            let (wb_new, wb_act, wb_run) = (wb.clone(), wb.clone(), wb.clone());
            crate::handoffs::render_list(
                &list,
                &runs,
                self.confirm_clean,
                t,
                std::rc::Rc::new(move |window, cx| {
                    wb_new
                        .update(cx, |this, cx| {
                            this.open_sheet(crate::handoffs::Prefill::blank(), window, cx)
                        })
                        .ok();
                }),
                std::rc::Rc::new(move |id, action, window, cx| {
                    wb_act
                        .update(cx, |this, cx| this.handoff_action(id, action, window, cx))
                        .ok();
                }),
                std::rc::Rc::new(move |id, action, window, cx| {
                    wb_run
                        .update(cx, |this, cx| this.run_action(id, action, window, cx))
                        .ok();
                }),
            )
        } else if self.inspector_tab == 0 && daemon {
            let term = &self.spawner.theme;
            if let Some(o) = &self.changes.open {
                let wb = wb.clone();
                crate::changes::render_diff(
                    o,
                    t,
                    term,
                    std::rc::Rc::new(move |_, cx| {
                        wb.update(cx, |this, cx| {
                            this.changes.open = None;
                            cx.notify();
                        })
                        .ok();
                    }),
                )
            } else {
                let wb = wb.clone();
                crate::changes::render_list(
                    &self.changes,
                    t,
                    term,
                    std::rc::Rc::new(move |i, _, cx| {
                        wb.update(cx, |this, cx| this.open_change(i, cx)).ok();
                    }),
                )
            }
        } else {
            let (head, glyph) = match self.inspector_tab {
                0 => (t!("inspector-changes-none"), "±"),
                1 => (t!("inspector-handoffs-none"), "⇄"),
                _ => (t!("inspector-notes-none"), "¶"),
            };
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .px(px(28.0))
                .pt(px(56.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(36.0))
                        .rounded(px(10.0))
                        .bg(color(t.color.surface_mist))
                        .text_size(px(16.0))
                        .text_color(color(t.color.ink_soft))
                        .child(glyph),
                )
                .child(plume_kit::title(t, head, 13.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_center()
                        .text_color(color(t.color.ink_soft))
                        .child(empty),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(if diff_open {
                crate::changes::WIDE
            } else {
                312.0
            }))
            .min_h_0()
            .border_l_1()
            .border_color(hair(t))
            .child(
                Tabs::new("inspector", self.inspector_tab)
                    .tab(t!("tab-changes"), count)
                    .tab(
                        t!("tab-handoffs"),
                        // 進行中的交接與並行執行（lane 的交接算在它的並行執行裡）。
                        Some(
                            self.handoffs
                                .values()
                                .filter(|h| h.run.is_none() && h.state.active())
                                .count()
                                + self
                                    .runs
                                    .values()
                                    .filter(|r| r.lanes.iter().any(|l| l.state.active()))
                                    .count(),
                        )
                        .filter(|n| *n > 0),
                    )
                    .tab(t!("tab-notes"), None)
                    .when(self.has_welcome(), |tabs| tabs.tab(t!("tab-start"), None))
                    .on_select(move |i, _, cx| {
                        wb.update(cx, |this, cx| {
                            this.inspector_tab = i;
                            cx.notify();
                        })
                        .ok();
                    }),
            )
            .child(body)
    }

    /// 「開始」分頁的內容（引導開著、選了那一頁時）。
    #[cfg(unix)]
    fn render_welcome(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let g = self.welcome.as_ref()?;
        if self.inspector_tab != WELCOME_TAB {
            return None;
        }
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

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let light = plume_kit::light(cx);
        let term = self.spawner.theme.name;
        let agents = self.agents.len();
        let waiting = self
            .agents
            .values()
            .filter(|a| a.state == AgentState::Blocked)
            .count();
        let daemon = !matches!(self.spawner.backend, Backend::Local(_));
        let ok = daemon && !self.daemon_lost;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.0))
            .h(px(28.0))
            .px(px(14.0))
            .border_t_1()
            .border_color(hair(t))
            .text_size(px(12.0))
            .text_color(color(t.color.ink_soft))
            .whitespace_nowrap()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().size(px(6.0)).rounded_full().bg(color(if ok {
                        t.color.voice_a_sky
                    } else {
                        t.color.state_error
                    })))
                    .child(if daemon {
                        t!("status-this-mac")
                    } else {
                        t!("status-window-only")
                    }),
            )
            .child(t!(
                "status-counts",
                terminals = self.panes.len(),
                agents = agents,
                focus = roman(self.focused + 1)
            ))
            .when(waiting > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_color(color(t.color.voice_b))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t!("needs-you-count", n = waiting)),
                )
            })
            .children(self.daemon_lost.then(|| {
                let retry = cx.listener(|this, _, window, cx| {
                    #[cfg(unix)]
                    this.reconnect(window, cx);
                    #[cfg(not(unix))]
                    let _ = (this, window, cx);
                });
                div()
                    .id("daemon-lost")
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(color(t.color.state_error))
                    .map(|d| match &self.daemon_error {
                        Some(e) => d
                            .cursor_pointer()
                            .on_click(retry)
                            .child(t!("status-daemon-unreachable", e = e.to_string())),
                        None => d.child(t!("status-daemon-reconnecting")),
                    })
            }))
            .children(self.local_reason.clone().map(|why| {
                let old = self.old_daemon;
                let restart = cx.listener(move |this, _, window, cx| {
                    #[cfg(unix)]
                    if let Some(pid) = old {
                        this.restart_old_daemon(pid, window, cx);
                    }
                    #[cfg(not(unix))]
                    let _ = (this, window, cx, old);
                });
                div()
                    .id("local-mode")
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(color(t.color.state_error))
                    .map(|d| match old {
                        Some(_) => d
                            .cursor_pointer()
                            .on_click(restart)
                            .child(t!("status-daemon-old")),
                        None => d.child(t!("status-local-only", why = why.to_string())),
                    })
            }))
            .children(self.storage.clone().map(|problem| {
                div()
                    .id("storage")
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(color(t.color.state_error))
                    .child(problem)
            }))
            .children(self.config_note.clone().map(|note| {
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(color(t.color.state_error))
                    .child(note)
            }))
            .child(
                div()
                    .id("light")
                    .cursor_pointer()
                    .hover(move |s| s.text_color(color(t.color.voice_a)))
                    .child(t!(
                        "status-theme",
                        light = crate::light_name(light),
                        term = term.to_string()
                    ))
                    .on_click(
                        cx.listener(|this, _, window, cx| {
                            this.cycle_light(&CycleLight, window, cx)
                        }),
                    ),
            )
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .children(
                        [
                            ("plume::OpenPalette", "status-hint-palette"),
                            ("plume::NewPane", "status-hint-new"),
                            ("plume::NextPane", "status-hint-next"),
                        ]
                        .into_iter()
                        .filter_map(|(a, label)| {
                            hint(cx, a).map(|k| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .font_family(fonts::MONO)
                                            .text_size(px(11.0))
                                            .text_color(color(t.color.ink_muted))
                                            .child(k),
                                    )
                                    .child(tr(label, &[]))
                            })
                        }),
                    ),
            )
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
        self.tidy_tabs(cx);
        self.sync_menubar();
        self.tick(cx);
        self.sync_changes(cx);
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
            .on_action(cx.listener(Self::cycle_light))
            .on_action(
                cx.listener(|this, _: &LightMorning, _, cx| this.choose_light(Light::Morning, cx)),
            )
            .on_action(cx.listener(|this, _: &LightAfternoon, _, cx| {
                this.choose_light(Light::Afternoon, cx)
            }))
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
            .child(plume_kit::paper(t, window.viewport_size()))
            .child(self.render_app_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_side(cx))
                    .child(self.render_stage(cx))
                    .child(self.render_inspector(cx)),
            )
            .children(self.render_prompt(cx))
            .child(self.render_status(cx))
            .children(
                self.sheet
                    .as_ref()
                    .map(|(s, _)| overlay("overlay-sheet", s.clone())),
            )
            .children(
                self.tutti
                    .as_ref()
                    .map(|(s, _)| overlay("overlay-tutti", s.clone())),
            )
            .children(
                self.palette
                    .as_ref()
                    .map(|(p, _)| overlay("overlay-palette", p.clone())),
            )
            .children(self.onboarding_overlay())
    }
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
fn overlay(id: &'static str, child: impl IntoElement) -> impl IntoElement {
    div().absolute().inset_0().occlude().child(plume_kit::rise(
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

fn trail_ticks(agent: Option<&AgentStatus>, now: u64) -> Vec<plume_kit::Tick> {
    use plume_kit::{Tick, TickKind};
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
    agent: Option<String>,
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

/// 終端的名稱：程式自己設的標題；沒有就是前景在跑的程式，再沒有就是開的程式（zsh）。
fn pane_name(v: &TerminalView, proc: Option<&Proc>) -> SharedString {
    if !v.title.is_empty() {
        return v.title.clone();
    }
    match proc {
        Some(p) => p.busy().unwrap_or(&p.program).to_string().into(),
        None => t!("terminal").into(),
    }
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
        agent: None,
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
        // 沒有代理：前景有程式在跑是執行中，回到提示字元是空閒。
        return match proc.and_then(Proc::busy) {
            Some(_) => plain(t!("state-running"), Tone::Quiet, Mark::Working),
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
        agent: a.agent.clone(),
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

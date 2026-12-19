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
        MoveToNewTab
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
            "plume::LayoutSolo",
            "group-layout",
            "layout-solo",
            "solo single layout 單欄",
        ),
        c(
            "plume::LayoutDuet",
            "group-layout",
            "layout-duet",
            "duet split side divisi layout 並排",
        ),
        c(
            "plume::LayoutGrid",
            "group-layout",
            "layout-grid",
            "grid tutti layout 網格",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Solo,
    Duet,
    Grid,
}

impl Layout {
    const ALL: [Layout; 3] = [Layout::Solo, Layout::Duet, Layout::Grid];

    fn label(self) -> String {
        match self {
            Layout::Solo => t!("layout-solo"),
            Layout::Duet => t!("layout-duet"),
            Layout::Grid => t!("layout-grid"),
        }
    }

    /// 使用者沒選過時，依面板數決定。
    fn auto(n: usize) -> Layout {
        match n {
            0 | 1 => Layout::Solo,
            2 => Layout::Duet,
            _ => Layout::Grid,
        }
    }
}

/// 一個分頁：一組終端（會話 ID）。名稱沒取就用第一個終端的工作區。
#[derive(Clone, Debug, Default, PartialEq)]
struct Tab {
    name: Option<String>,
    sessions: Vec<u64>,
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
        Ok(self.view(handle, info.exit_code, info.pending, cx))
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

/// 拖曳中的分隔條：第 `index` 條（在第 index 與 index+1 欄／列之間）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SplitDrag {
    rows: bool,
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
    /// 並排時的另一個面板：上一個焦點。
    partner: usize,
    layout: Layout,
    /// 使用者選過佈局就不再自動切換。
    layout_chosen: bool,
    inspector_tab: usize,
    /// 欄寬、列高的權重；欄數或列數變了就回到平均。
    col_weights: Vec<f32>,
    row_weights: Vec<f32>,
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
        let layout = Layout::auto(panes.len());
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
            layout,
            layout_chosen: false,
            inspector_tab: 0,
            col_weights: Vec::new(),
            row_weights: Vec::new(),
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

    /// 第 i 個面板在不在目前的分頁裡（還沒分到分頁的新面板算在目前的分頁）。
    fn in_tab(&self, i: usize) -> bool {
        match self.pane_ids.get(i) {
            Some(s) => {
                self.tabs
                    .get(self.tab)
                    .is_some_and(|t| t.sessions.contains(s))
                    || !self.tabs.iter().any(|t| t.sessions.contains(s))
            }
            None => true,
        }
    }

    /// 目前分頁裡的面板（索引由小到大）。
    fn tab_panes(&self) -> Vec<usize> {
        (0..self.panes.len()).filter(|&i| self.in_tab(i)).collect()
    }

    /// 目前畫出來的面板（索引由小到大）：目前分頁裡，照佈局。
    fn visible(&self) -> Vec<usize> {
        let in_tab = self.tab_panes();
        let Some(&first) = in_tab.first() else {
            return Vec::new();
        };
        let focused = if in_tab.contains(&self.focused) {
            self.focused
        } else {
            first
        };
        match self.layout {
            Layout::Solo => vec![focused],
            Layout::Duet if in_tab.len() > 1 => {
                let other = if self.partner != focused && in_tab.contains(&self.partner) {
                    self.partner
                } else {
                    let at = in_tab.iter().position(|&i| i == focused).unwrap_or(0);
                    in_tab[(at + 1) % in_tab.len()]
                };
                let mut v = vec![focused, other];
                v.sort_unstable();
                v
            }
            Layout::Duet => vec![focused],
            Layout::Grid => in_tab,
        }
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
        self.tabs.iter().position(|t| t.sessions.contains(&session))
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
            t.sessions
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
        let target = tab
            .sessions
            .iter()
            .filter_map(|s| self.pane_ids.iter().position(|x| x == s))
            .find(|&j| j == self.partner)
            .or_else(|| {
                tab.sessions
                    .first()
                    .and_then(|s| self.pane_ids.iter().position(|x| x == s))
            });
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
            .is_some_and(|t| self.tabs[t].sessions.len() <= 1)
        {
            return;
        }
        for t in &mut self.tabs {
            t.sessions.retain(|x| *x != s);
        }
        self.tabs.push(Tab {
            name: None,
            sessions: vec![s],
        });
        self.tab = self.tabs.len() - 1;
        let i = self.focused;
        self.focus_pane(i, window, cx);
    }

    fn grid_cols(visible: usize) -> usize {
        (visible as f64).sqrt().ceil().max(1.0) as usize
    }

    /// 方向鍵移動焦點：在畫出來的面板之間按位置移動；單欄時等同上一個、下一個。
    fn move_focus(&mut self, dx: isize, dy: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout == Layout::Solo {
            self.step_pane(if dx + dy > 0 { 1 } else { -1 }, window, cx);
            return;
        }
        let vis = self.visible();
        let cols = if self.layout == Layout::Duet {
            vis.len()
        } else {
            Self::grid_cols(vis.len())
        } as isize;
        let Some(at) = vis.iter().position(|&i| i == self.focused) else {
            return;
        };
        let (r, c) = (at as isize / cols, at as isize % cols);
        let (r, c) = (r + dy, c + dx);
        if c < 0 || c >= cols || r < 0 {
            return;
        }
        if let Some(&target) = vis.get((r * cols + c) as usize) {
            self.focus_pane(target, window, cx);
        }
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

    /// 開一個登入 shell 的終端，放進目前的分頁。
    fn open_pane(
        &mut self,
        cwd: Option<std::path::PathBuf>,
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
                if let Some(t) = self.tabs.get_mut(self.tab) {
                    t.sessions.push(session);
                }
                self.panes.push(pane);
                if !self.layout_chosen {
                    self.layout = Layout::auto(self.tab_panes().len());
                }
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
                if !self.layout_chosen {
                    self.layout = Layout::auto(self.panes.len());
                }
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

    /// 關掉焦點面板（結束裡面的程式）。最後一個面板關掉就結束 Plume。
    fn close_pane(&mut self, _: &ClosePane, window: &mut Window, cx: &mut Context<Self>) {
        let i = self.focused;
        let session = self.panes[i].read(cx).session_id();
        self.spawner.close(session);
        self.remove_pane(i, window, cx);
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

    /// 拿掉第 i 個面板（不碰裡面的程式）。最後一個面板拿掉就結束 Plume。
    fn remove_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() <= 1 {
            cx.quit();
            return;
        }
        let gone = self.panes[i].read(cx).session_id().0;
        // 同一個分頁裡還有別的終端：焦點留在這個分頁。
        let same_tab: Vec<u64> = self
            .tab_of(gone)
            .map(|t| self.tabs[t].sessions.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| *s != gone)
            .collect();
        self.panes.remove(i);
        if i < self.pane_ids.len() {
            self.pane_ids.remove(i);
        }
        for t in &mut self.tabs {
            t.sessions.retain(|s| *s != gone);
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
        if !self.layout_chosen {
            self.layout = Layout::auto(n);
        }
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
        let bounds = gpui::Bounds::centered(None, gpui::size(px(860.0), px(600.0)), cx);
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
                self.layout = Layout::Duet;
                self.layout_chosen = true;
                // 並排的另一個是上一個焦點。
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
                                if !wb.layout_chosen {
                                    wb.layout = Layout::auto(wb.panes.len());
                                }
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
        if !self.layout_chosen {
            self.layout = Layout::auto(n);
        }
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
            cx.refresh_windows();
            loaded = plume_config::load();
        }
        let mut new = loaded.config;
        let (dark, hour) = crate::light_inputs(cx);
        new.ui.resolve(dark, hour);
        self.sounds.on = new.ui.sound;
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

    /// ⌘↵：把焦點移到最早的請求，不代為回答。
    fn go_to_request(&mut self, _: &GoToRequest, window: &mut Window, cx: &mut Context<Self>) {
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
        self.tutti = None;
        if !matches!(self.spawner.backend, Backend::Local(_))
            && let Some(from) = self.focused_session(cx)
        {
            let agent_of = |s: u64| self.agents.get(&s).and_then(|a| a.agent.clone());
            let from_agent = agent_of(from);
            let mut from_label = t!("pane-label", n = roman(self.focused + 1));
            if let Some(a) = &from_agent {
                from_label.push_str(&format!(" · {a}"));
            }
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
                    SheetEvent::Send(spec) => this.send_handoff(sheet.clone(), spec.clone(), cx),
                    SheetEvent::Parallel(spec) => {
                        this.start_parallel(sheet.clone(), spec.clone(), cx)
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
        if matches!(self.spawner.backend, Backend::Local(_)) {
            return;
        }
        self.sheet = None;
        let from = self.focused_session(cx);
        let mut from_label = t!("pane-label", n = roman(self.focused + 1));
        if let Some(a) = from
            .and_then(|s| self.agents.get(&s))
            .and_then(|a| a.agent.clone())
        {
            from_label.push_str(&format!(" · {a}"));
        }
        from_label.push_str(&t!("not-to-self"));
        let tutti = cx.new(|cx| Tutti::new(from, from_label, window, cx));
        let sub = cx.subscribe_in(
            &tutti,
            window,
            |this, tutti, ev: &TuttiEvent, window, cx| match ev {
                TuttiEvent::Dismiss => this.close_sheet(window, cx),
                TuttiEvent::Recipients(spec) => this.broadcast(tutti.clone(), spec.clone(), cx),
                TuttiEvent::Send(spec) => this.broadcast(tutti.clone(), spec.clone(), cx),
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
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let dry_run = spec.dry_run;
            let task = cx.background_spawn(async move { r.broadcast(spec) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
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
                            wb.tutti = None;
                            let h = wb.panes[wb.focused].read(cx).focus_handle(cx);
                            cx.defer(move |cx| {
                                if let Some(w) = cx.active_window() {
                                    let _ = w.update(cx, |_, window, cx| window.focus(&h, cx));
                                }
                            });
                        }
                        (false, Err(e)) => tutti.update(cx, |t, cx| t.failed(format!("{e:#}"), cx)),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (tutti, spec, cx);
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
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let task = cx.background_spawn(async move { r.handoff(spec) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| match result {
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
                        wb.sheet = None;
                        cx.notify();
                    }
                    Err(e) => sheet.update(cx, |s, cx| s.failed(format!("{e:#}"), cx)),
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (sheet, spec, cx);
    }

    /// 開始並行執行：成功就關上交接單、切到「交接」分頁；plumed 拒絕時留著它、寫出原因。
    fn start_parallel(
        &mut self,
        sheet: Entity<crate::handoffs::Sheet>,
        spec: plume_handoff::RunSpec,
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            let r = r.clone();
            let task = cx.background_spawn(async move { r.parallel(spec) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |wb: &mut Workbench, cx| match result {
                    Ok(run) => {
                        wb.runs.insert(run.id, run);
                        wb.inspector_tab = 1;
                        wb.sheet = None;
                        cx.notify();
                    }
                    Err(e) => sheet.update(cx, |s, cx| s.failed(format!("{e:#}"), cx)),
                });
            })
            .detach();
        }
        #[cfg(not(unix))]
        let _ = (sheet, spec, cx);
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
            RunCardAction::Clean => plume_ipc::RunAction::Clean { force: false },
            RunCardAction::ConfirmClean => plume_ipc::RunAction::Clean { force: true },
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
            Some(self.workspace.to_string()),
            a.branch.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let what = a.detail.clone().unwrap_or_else(|| match a.reason {
            Some(BlockReason::Question) => t!("reason-question"),
            Some(BlockReason::Login) => t!("reason-login"),
            _ => t!("reason-permission-long"),
        });
        let permission = a.reason == Some(BlockReason::Permission) && a.request.is_some();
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

    fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.layout = layout;
        self.layout_chosen = true;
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

    /// 標題列（和工具列合在一起）：工作區、路徑與焦點終端的分支；右邊是佈局。
    fn render_app_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let selected = Layout::ALL
            .iter()
            .position(|&l| l == self.layout)
            .unwrap_or(0);
        let wb = cx.entity().downgrade();
        let branch = self
            .focused_session(cx)
            .and_then(|s| self.git_info.get(&s))
            .and_then(|g| g.branch.clone());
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
            .child(plume_kit::title(t, self.workspace.clone(), 13.0).flex_none())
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
                plume_kit::mono(t, self.workspace_path.clone())
                    .text_size(px(11.0))
                    .min_w_0()
                    .flex_shrink(1.0),
            )
            .child(div().flex_1())
            .children(self.render_waiting_pill(cx))
            .child(
                // 按在佈局切換上不要變成拖動視窗（拖動一開始，放開滑鼠的事件就被系統拿走，點不到）。
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Segmented::new("layout", Layout::ALL.map(Layout::label), selected)
                            .on_select(move |i, _, cx| {
                                wb.update(cx, |this, cx| this.set_layout(Layout::ALL[i], cx))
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
        let name: SharedString = if v.title.is_empty() {
            t!("terminal").into()
        } else {
            v.title.clone()
        };
        let s = pane_status(v, self.agents.get(&v.session_id().0), true);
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
            let what = a.detail.clone().unwrap_or_else(|| match a.reason {
                Some(BlockReason::Question) => t!("reason-question"),
                Some(BlockReason::Login) => t!("reason-login"),
                _ => t!("reason-permission-long"),
            });
            let place = self
                .workspace_of(session)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let request = (a.reason == Some(BlockReason::Permission))
                .then(|| a.request.clone())
                .flatten();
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
                pane_status(v, self.agents.get(&v.session_id().0), false).mark
            })
            .max_by_key(|m| m.urgency())
            .unwrap_or(Mark::Idle)
    }

    fn render_side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let running = self
            .panes
            .iter()
            .filter(|p| {
                let v = p.read(cx);
                v.exit_code.is_none() && !v.pending
            })
            .count();
        let summary = t!("running-count", n = running);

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
                    .child(
                        div()
                            .w(px(10.0))
                            .text_size(px(9.0))
                            .text_color(color(c.ink_soft))
                            .child(if open { "▾" } else { "▸" }),
                    )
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
        let name: SharedString = if v.title.is_empty() {
            t!("terminal").into()
        } else {
            v.title.clone()
        };
        // 標題列右邊的狀態：待續（粉）或已結束；daemon 的會話在焦點時提示 Enter 重新開始。
        let agent = self.agents.get(&v.session_id().0);
        let hint = match (v.resumable && focused, resumes(v, agent)) {
            (true, Some(name)) => t!("hint-resume", name = name),
            (true, None) => t!("hint-restart"),
            _ => String::new(),
        };
        let status = pane_status(v, agent, false);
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
        plume_kit::card_with(t, focused, needs_you)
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
                    })),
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
        let mode = match self.layout {
            Layout::Solo => "solo",
            Layout::Duet => "duet",
            Layout::Grid => "grid",
        };
        let tabs: Vec<serde_json::Value> = self
            .tabs
            .iter()
            .map(|t| serde_json::json!({ "name": t.name, "sessions": t.sessions }))
            .collect();
        serde_json::json!({
            "layout": mode,
            "chosen": self.layout_chosen,
            "cols": self.col_weights,
            "rows": self.row_weights,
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
        let weights = |key: &str| -> Vec<f32> {
            v[key]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_f64())
                        .map(|x| x as f32)
                        .filter(|x| x.is_finite() && *x > 0.0)
                        .collect()
                })
                .unwrap_or_default()
        };
        if v["chosen"].as_bool() == Some(true) {
            let mode = match v["layout"].as_str() {
                Some("solo") => Some(Layout::Solo),
                Some("duet") => Some(Layout::Duet),
                Some("grid") => Some(Layout::Grid),
                _ => None,
            };
            if let Some(m) = mode {
                self.layout = m;
                self.layout_chosen = true;
            }
        }
        self.col_weights = weights("cols");
        self.row_weights = weights("rows");
        // 分頁（B6）：不在的會話由 tidy_tabs 拿掉。
        if let Some(tabs) = v["tabs"].as_array() {
            let tabs: Vec<Tab> = tabs
                .iter()
                .map(|t| Tab {
                    name: t["name"].as_str().map(String::from),
                    sessions: t["sessions"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x.as_u64()).collect())
                        .unwrap_or_default(),
                })
                .filter(|t| !t.sessions.is_empty())
                .collect();
            if !tabs.is_empty() {
                self.tab = (v["tab"].as_u64().unwrap_or(0) as usize).min(tabs.len() - 1);
                self.tabs = tabs;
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
        let json = self.layout_json();
        if self.layout_sent.as_deref() != Some(json.as_str()) {
            r.set_layout(json.clone());
            self.layout_sent = Some(json);
        }
    }

    /// 欄或列的權重；數量對不上（佈局或面板數變了）就是平均。
    fn weights(&self, rows: bool, n: usize) -> Vec<f32> {
        let w = if rows {
            &self.row_weights
        } else {
            &self.col_weights
        };
        if w.len() == n {
            w.clone()
        } else {
            vec![1.0; n]
        }
    }

    /// 面板之間的分隔條：拖曳調整比例，雙擊回到平均。
    fn render_split(&self, rows: bool, index: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let drag = SplitDrag { rows, index };
        let line = div()
            .absolute()
            .bg(color(t.color.line_control))
            .invisible()
            .group_hover("split", |s| s.visible());
        let bar = div()
            .id(("split", index + if rows { 1000 } else { 0 }))
            .group("split")
            .relative()
            .flex_none()
            .on_drag(drag, |_, _, _, cx| cx.new(|_| Empty))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    if ev.click_count == 2 {
                        if rows {
                            this.row_weights.clear();
                        } else {
                            this.col_weights.clear();
                        }
                        cx.notify();
                    }
                }),
            );
        if rows {
            bar.h(px(SPLIT)).w_full().cursor_row_resize().child(
                line.left_0()
                    .right_0()
                    .top(px(SPLIT / 2.0 - 0.5))
                    .h(px(1.0)),
            )
        } else {
            bar.w(px(SPLIT)).h_full().cursor_col_resize().child(
                line.top_0()
                    .bottom_0()
                    .left(px(SPLIT / 2.0 - 0.5))
                    .w(px(1.0)),
            )
        }
    }

    fn on_split_drag(
        &mut self,
        ev: &DragMoveEvent<SplitDrag>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drag = *ev.drag(cx);
        let vis = self.visible().len();
        let cols = match self.layout {
            Layout::Grid => Self::grid_cols(vis),
            _ => vis.max(1),
        };
        let n = if drag.rows {
            vis.div_ceil(cols).max(1)
        } else {
            cols
        };
        let mut w = self.weights(drag.rows, n);
        let b = ev.bounds;
        let f = |p: Pixels| f32::from(p);
        if drag.rows {
            drag_split(
                &mut w,
                drag.index,
                f(b.origin.y),
                f(b.size.height),
                f(ev.event.position.y),
                MIN_PANE_H,
            );
            self.row_weights = w;
        } else {
            drag_split(
                &mut w,
                drag.index,
                f(b.origin.x),
                f(b.size.width),
                f(ev.event.position.x),
                MIN_PANE_W,
            );
            self.col_weights = w;
        }
        cx.notify();
    }

    fn render_stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let vis = self.visible();
        let cols = match self.layout {
            Layout::Grid => Self::grid_cols(vis.len()),
            _ => vis.len().max(1),
        };
        let n_rows = vis.len().div_ceil(cols).max(1);
        let col_w = self.weights(false, cols);
        let row_w = self.weights(true, n_rows);
        let mut rows = div()
            .id("stage-grid")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .on_drag_move(cx.listener(Self::on_split_drag));
        for (r, chunk) in vis.chunks(cols).enumerate() {
            if r > 0 {
                rows = rows.child(self.render_split(true, r - 1, cx));
            }
            let mut row = div()
                .flex()
                .flex_basis(px(0.0))
                .flex_grow(row_w[r])
                .min_h_0();
            for (c, &weight) in col_w.iter().enumerate() {
                if c > 0 {
                    row = row.child(self.render_split(false, c - 1, cx));
                }
                // 最後一列不滿：補空位，面板寬度和上面一致。
                let cell = div()
                    .flex()
                    .flex_basis(px(0.0))
                    .flex_grow(weight)
                    .min_w_0()
                    .min_h_0();
                row = row.child(match chunk.get(c) {
                    Some(&i) => cell.child(self.render_pane(i, cx)),
                    None => cell,
                });
            }
            rows = rows.child(row);
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p(px(10.0))
            .pt(px(4.0))
            .child(self.render_tabs(cx))
            .child(rows)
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
            let waiting = tab.sessions.iter().any(|s| {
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
                            .child(tab.sessions.len().to_string()),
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
            .on_action(cx.listener(Self::next_pane))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::move_to_new_tab))
            .on_action(cx.listener(Self::prev_pane))
            .on_action(cx.listener(|this, _: &FocusLeft, w, cx| this.move_focus(-1, 0, w, cx)))
            .on_action(cx.listener(|this, _: &FocusRight, w, cx| this.move_focus(1, 0, w, cx)))
            .on_action(cx.listener(|this, _: &FocusUp, w, cx| this.move_focus(0, -1, w, cx)))
            .on_action(cx.listener(|this, _: &FocusDown, w, cx| this.move_focus(0, 1, w, cx)))
            .on_action(cx.listener(Self::new_pane))
            .on_action(cx.listener(Self::close_pane))
            .on_action(cx.listener(|this, _: &LayoutSolo, _, cx| this.set_layout(Layout::Solo, cx)))
            .on_action(cx.listener(|this, _: &LayoutDuet, _, cx| this.set_layout(Layout::Duet, cx)))
            .on_action(cx.listener(|this, _: &LayoutGrid, _, cx| this.set_layout(Layout::Grid, cx)))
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
            .on_action(cx.listener(Self::show_licenses))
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

/// 浮在上面的面板（命令面板、交接單、廣播確認、設定）：不取代下面，從下面 4px 淡入。
fn overlay(id: &'static str, child: impl IntoElement) -> impl IntoElement {
    plume_kit::rise(
        id,
        60.0,
        div()
            .absolute()
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            .child(child),
    )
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
/// 分頁與面板對齊：拿掉已經不在的會話、沒有分頁的會話放進目前的分頁、空的分頁拿掉（至少留一個）；
/// 焦點終端在別的分頁時切過去。
fn tidy_tabs(tabs: &mut Vec<Tab>, tab: &mut usize, live: &[u64], focused: Option<u64>) {
    for t in tabs.iter_mut() {
        t.sessions.retain(|s| live.contains(s));
    }
    if tabs.is_empty() {
        tabs.push(Tab::default());
    }
    *tab = (*tab).min(tabs.len() - 1);
    for &s in live {
        if !tabs.iter().any(|t| t.sessions.contains(&s)) {
            tabs[*tab].sessions.push(s);
        }
    }
    let mut i = 0;
    while i < tabs.len() && tabs.len() > 1 {
        if tabs[i].sessions.is_empty() {
            tabs.remove(i);
            if *tab > i || *tab == tabs.len() {
                *tab = tab.saturating_sub(1);
            }
        } else {
            i += 1;
        }
    }
    if let Some(s) = focused
        && !tabs[*tab].sessions.contains(&s)
        && let Some(t) = tabs.iter().position(|t| t.sessions.contains(&s))
    {
        *tab = t;
    }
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
fn pane_status(v: &TerminalView, agent: Option<&AgentStatus>, with_plan: bool) -> PaneStatus {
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
        return plain(t!("state-running"), Tone::Quiet, Mark::Idle);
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
        Tab {
            name: None,
            sessions: sessions.to_vec(),
        }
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

    #[test]
    fn auto_layout_follows_pane_count() {
        assert_eq!(Layout::auto(1), Layout::Solo);
        assert_eq!(Layout::auto(2), Layout::Duet);
        assert_eq!(Layout::auto(5), Layout::Grid);
        assert_eq!(Workbench::grid_cols(8), 3);
        assert_eq!(Workbench::grid_cols(4), 2);
        assert_eq!(Workbench::grid_cols(1), 1);
    }
}

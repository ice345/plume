//! Plume：多面板終端。
//!
//! ```text
//! plume                          # 一個面板，登入 shell
//! plume --panes 8                # 8 個面板
//! plume --dark                   # 終端用 Plume Dark
//! plume --cmd 'cat big.txt'      # 每個面板先跑這個指令（之後回到 shell）
//! plume --bench 10               # 跑 10 秒，每秒印出聚焦面板的幀數與繪製時間，結束時印摘要後退出
//! plume --bench 10 --daemon      # 同上，但會話經過 plumed
//! plume ls / spawn / send / capture / wait / kill   # 命令列（見 `plume help`）
//! ```
//!
//! 會話平常跑在 `plumed` 裡（找不到時自動啟動）：關掉 Plume，終端與代理繼續跑，下次打開接回來。
//! `--bench`、`PLUME_DAEMON=0`，或 `plumed` 不在 `plume` 旁邊時，會話跑在 GUI 程序裡。

mod changes;
mod cli;
mod handoffs;
mod highlight;
mod lang;
mod menu;
mod menubar;
#[cfg(unix)]
mod onboarding;
#[cfg(unix)]
mod settings;
#[cfg(unix)]
mod setup;
#[cfg(unix)]
mod setup_ui;
// 代理狀態只經 plumed 而來（Windows 的 daemon 在 M2-07）。
#[cfg(unix)]
mod notify;
#[cfg(unix)]
mod remote;
mod rename;
mod sound;
mod split;
mod tutti;
#[cfg(unix)]
mod welcome;
mod workbench;

use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, Focusable, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    point, px, size,
};
use gpui_platform::application;
use plume_pty::Spawn;
use plume_term_view::{TerminalStyle, TerminalTheme};
use workbench::{Backend, KeyHints, Quit, Spawner, Workbench};

#[derive(Debug, Clone)]
struct Args {
    panes: usize,
    dark: bool,
    cmd: Option<String>,
    bench: Option<u64>,
    /// 量測打字延遲：焦點面板跑 shell，每 50ms 自動輸入一個字元（其他面板跑 --cmd）。
    typing: bool,
    /// 量測時也經過 plumed（預設量測在 GUI 程序裡跑，和 M0、M1 的數字可比）。
    daemon: bool,
}

fn parse_args() -> Args {
    let mut a = Args {
        panes: 1,
        dark: false,
        cmd: None,
        bench: None,
        typing: false,
        daemon: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--panes" => {
                a.panes = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1)
                    .clamp(1, 16)
            }
            "--dark" => a.dark = true,
            "--cmd" => a.cmd = it.next(),
            "--bench" => a.bench = it.next().and_then(|v| v.parse().ok()),
            "--type" => a.typing = true,
            "--daemon" => a.daemon = true,
            "-h" | "--help" => {
                eprintln!(
                    "usage: plume [--panes N] [--dark] [--cmd CMD] [--bench SECONDS [--type] [--daemon]]"
                );
                std::process::exit(0);
            }
            other => eprintln!("plume: ignoring unknown argument {other}"),
        }
    }
    a
}

/// `plume` 旁邊的 `plumed`。
#[cfg(unix)]
pub(crate) fn plumed_path() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("plumed"))
}

/// 連上的 plumed 與它的事件。
#[cfg(unix)]
type Connected = (remote::Remote, async_channel::Receiver<plume_ipc::Event>);

/// 連上 plumed。連不上時回傳原因與（是更新前的舊版 plumed 時）它的 pid：終端改在 Plume 裡跑，
/// 視窗底部會說；量測或 `PLUME_DAEMON=0` 是刻意不用，沒有原因。
#[cfg(unix)]
fn connect_daemon(bench: bool) -> Result<Connected, Option<(String, Option<u32>)>> {
    if bench || std::env::var("PLUME_DAEMON").is_ok_and(|v| v == "0") {
        return Err(None);
    }
    let Some(plumed) = plumed_path() else {
        return Err(Some((plume_i18n::t!("err-own-path-short"), None)));
    };
    if !plumed.exists() {
        log::warn!(
            "找不到 {}：會話改在 Plume 裡跑，關掉就結束（`cargo build -p plume-daemon` 可以編出來）",
            plumed.display()
        );
        return Err(Some((
            plume_i18n::t!("err-not-found", path = plumed.display().to_string()),
            None,
        )));
    }
    remote::Remote::connect(&plume_ipc::socket_path(), &plumed).map_err(|e| {
        log::error!("連不上 plumed，會話改在 Plume 裡跑：{e:#}");
        let old = e
            .downcast_ref::<plume_ipc::ProtocolMismatch>()
            .and_then(|m| m.daemon_pid);
        Some((format!("{e:#}"), old))
    })
}

fn spawn_spec(cmd: &Option<String>) -> Spawn {
    let spec = match cmd {
        #[cfg(unix)]
        Some(c) => {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            Spawn::new(shell.clone())
                .arg("-c")
                .arg(format!("{c}; exec {shell} -l"))
        }
        #[cfg(windows)]
        Some(c) => Spawn::new("cmd.exe").arg("/k").arg(c),
        None => Spawn::login_shell(),
    };
    match std::env::current_dir() {
        Ok(dir) => spec.cwd(dir),
        Err(_) => spec,
    }
}

/// 主視窗最小的寬高：側欄加一個能用的終端。
const MIN_WINDOW: (f32, f32) = (820.0, 480.0);

/// 主視窗開在哪裡：上次的螢幕、上次的位置（那個螢幕不在了、或第一次打開時放在主螢幕中間）。
fn window_place(cx: &App) -> (Option<gpui::DisplayId>, Bounds<gpui::Pixels>) {
    #[cfg(unix)]
    if let Some(f) = setup::Frame::load()
        && let Some(d) = cx
            .displays()
            .into_iter()
            .find(|d| d.uuid().is_ok_and(|u| u.to_string() == f.display))
    {
        let screen = d.bounds().size;
        let (x, y, w, h) = f.fit((screen.width.into(), screen.height.into()), MIN_WINDOW);
        let at = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        return (Some(d.id()), at);
    }
    let middle = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
    (None, middle)
}

/// 使用者的登入 shell 開不起來時用的：系統一定有的那個，在家目錄。
fn fallback_shell() -> Spawn {
    #[cfg(unix)]
    let spec = Spawn::new("/bin/sh").arg("-l");
    #[cfg(windows)]
    let spec = Spawn::new("cmd.exe");
    match dirs::home_dir() {
        Some(home) => spec.cwd(home),
        None => spec,
    }
}

/// 沒有終端就沒有視窗可以說話：用系統的對話框說原因，然後結束（不要一聲不響地不見）。
fn fatal(why: &str) -> ! {
    eprintln!("plume: {why}");
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display alert \"Plume\" message (item 1 of argv) as critical",
            "-e",
            "end run",
            "--",
            why,
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    std::process::exit(1)
}

/// 視窗的 log：從 Finder 開的時候 stderr 沒有去處，接到這裡（見 [`plume_ipc::logfile`]）。
#[cfg(unix)]
pub(crate) fn log_path() -> std::path::PathBuf {
    plume_ipc::sibling(&plume_ipc::socket_path(), "plume.log")
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// 把 GPUI 的警告與錯誤印到 stderr（`PLUME_LOG=debug` 看更多）。
struct StderrLog(log::LevelFilter);

impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= self.0
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!(
                "{} [{} {}] {}",
                unix_secs(),
                r.level(),
                r.target(),
                r.args()
            );
        }
    }
    fn flush(&self) {}
}

pub fn init_log() {
    let level = std::env::var("PLUME_LOG")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(log::LevelFilter::Warn);
    if log::set_boxed_logger(Box::new(StderrLog(level))).is_ok() {
        log::set_max_level(level);
    }
}

/// 預設鍵位：(按鍵, 動作名稱)。`terminal::` 開頭的動作只在終端裡有效。
/// 設定檔的 `[keys]` 可以覆蓋（同一個按鍵）、新增，或用空字串取消。
const DEFAULT_KEYS: &[(&str, &str)] = &[
    ("cmd-q", "plume::Quit"),
    ("cmd-h", "plume::Hide"),
    ("cmd-alt-h", "plume::HideOthers"),
    ("cmd-]", "plume::NextPane"),
    ("cmd-[", "plume::PrevPane"),
    ("cmd-alt-left", "plume::FocusLeft"),
    ("cmd-alt-right", "plume::FocusRight"),
    ("cmd-alt-up", "plume::FocusUp"),
    ("cmd-alt-down", "plume::FocusDown"),
    ("cmd-k", "plume::OpenPalette"),
    ("cmd-shift-p", "plume::OpenPalette"),
    ("cmd-,", "plume::OpenSettings"),
    ("cmd-enter", "plume::GoToRequest"),
    ("cmd-shift-h", "plume::OpenHandoff"),
    ("cmd-enter", "handoff::Send"),
    ("escape", "handoff::Dismiss"),
    ("cmd-t", "plume::NewPane"),
    ("cmd-o", "plume::OpenProject"),
    ("cmd-d", "plume::SplitRight"),
    ("cmd-shift-d", "plume::SplitDown"),
    ("cmd-shift-enter", "plume::ToggleZoom"),
    ("cmd-shift-]", "plume::NextTab"),
    ("cmd-shift-[", "plume::PrevTab"),
    ("cmd-w", "plume::ClosePane"),
    ("cmd-shift-w", "plume::CloseTab"),
    ("cmd-1", "plume::SelectTab1"),
    ("cmd-2", "plume::SelectTab2"),
    ("cmd-3", "plume::SelectTab3"),
    ("cmd-4", "plume::SelectTab4"),
    ("cmd-5", "plume::SelectTab5"),
    ("cmd-6", "plume::SelectTab6"),
    ("cmd-7", "plume::SelectTab7"),
    ("cmd-8", "plume::SelectTab8"),
    ("cmd-9", "plume::SelectTab9"),
    ("cmd-\\", "plume::ToggleSidebar"),
    ("cmd-m", "plume::Minimize"),
    ("cmd-ctrl-f", "plume::ToggleFullScreen"),
    ("cmd-=", "plume::FontBigger"),
    ("cmd-+", "plume::FontBigger"),
    ("cmd--", "plume::FontSmaller"),
    ("cmd-0", "plume::FontReset"),
    ("cmd-c", "terminal::Copy"),
    ("cmd-v", "terminal::Paste"),
    ("cmd-a", "terminal::SelectAll"),
    ("cmd-f", "terminal::Find"),
    ("cmd-g", "terminal::FindNext"),
    ("cmd-shift-g", "terminal::FindPrevious"),
    ("shift-enter", "find::Newer"),
    ("cmd-alt-k", "terminal::ClearScrollback"),
    ("shift-pageup", "terminal::ScrollPageUp"),
    ("shift-pagedown", "terminal::ScrollPageDown"),
    ("cmd-home", "terminal::ScrollToTop"),
    ("cmd-end", "terminal::ScrollToBottom"),
    ("cmd-up", "terminal::PreviousPrompt"),
    ("cmd-down", "terminal::NextPrompt"),
];

/// 系統現在是不是深色（自動光線用）。
pub(crate) fn system_dark(cx: &App) -> bool {
    matches!(
        cx.window_appearance(),
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
    )
}

/// 系統設定了「減少動態效果」（輔助使用 → 顯示器）。
#[cfg(target_os = "macos")]
fn system_reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// 設定檔裡和終端外觀有關的部分。
pub(crate) fn style_of(config: &plume_config::Config) -> TerminalStyle {
    TerminalStyle {
        font_family: config.font.family.clone(),
        font_size: config.font.size,
        line_height: config.font.line_height,
        fallback: config.font.fallback.clone(),
        scrollback: config.terminal.scrollback,
        ligatures: config.font.ligatures,
        option_as_alt: config.terminal.option_as_alt,
        clipboard_write: config.terminal.clipboard_write,
    }
}

pub(crate) fn terminal_theme_of(config: &plume_config::Config) -> TerminalTheme {
    match config.terminal_theme() {
        plume_config::ThemeName::PlumeDark => TerminalTheme::plume_dark(),
        plume_config::ThemeName::PlumeAfternoon => TerminalTheme::plume_afternoon(),
        plume_config::ThemeName::PlumeLight => TerminalTheme::plume_light(),
        plume_config::ThemeName::Imported => imported_theme(config.colors.as_ref()),
    }
}

/// 匯入的配色：沒寫的顏色沿用 Plume Light 或 Plume Dark（看背景深淺）。
pub(crate) fn imported_theme(colors: Option<&plume_config::Colors>) -> TerminalTheme {
    let Some(c) = colors else {
        return TerminalTheme::plume_light();
    };
    let light = TerminalTheme::plume_light().with_colors(
        c.foreground,
        c.background,
        c.cursor,
        c.selection,
        c.palette,
    );
    if light.is_dark() {
        TerminalTheme::plume_dark().with_colors(
            c.foreground,
            c.background,
            c.cursor,
            c.selection,
            c.palette,
        )
    } else {
        light
    }
}

/// 跟著介面光線時的終端主題（見 [`plume_config::ThemeName::for_light`]）。
pub(crate) fn terminal_theme_for(light: plume_kit::plume_theme::Light) -> TerminalTheme {
    match plume_config::ThemeName::for_light(light) {
        plume_config::ThemeName::PlumeDark => TerminalTheme::plume_dark(),
        plume_config::ThemeName::PlumeAfternoon => TerminalTheme::plume_afternoon(),
        plume_config::ThemeName::PlumeLight | plume_config::ThemeName::Imported => {
            TerminalTheme::plume_light()
        }
    }
}

/// 動作的作用範圍：`terminal::` 只在終端裡、`field::` 只在輸入框裡，其他全域。
fn scope(action: &str) -> &'static str {
    if action.starts_with("terminal::") {
        plume_term_view::KEY_CONTEXT
    } else if action.starts_with("find::") {
        plume_term_view::FIND_CONTEXT
    } else if action.starts_with("field::") {
        plume_kit::field::KEY_CONTEXT
    } else if action.starts_with("handoff::") {
        crate::handoffs::KEY_CONTEXT
    } else {
        ""
    }
}

/// 合併預設與使用者的鍵位：(範圍, 按鍵, 動作名稱)，照範圍、按鍵排序。設定視窗的鍵盤分類也用它。
pub(crate) fn key_bindings(
    user: &std::collections::BTreeMap<String, String>,
) -> Vec<(&'static str, String, String)> {
    let mut map: std::collections::BTreeMap<(&'static str, String), String> = DEFAULT_KEYS
        .iter()
        .chain(plume_kit::field::KEYS)
        .map(|(k, a)| ((scope(a), k.to_string()), a.to_string()))
        .collect();
    for (keys, action) in user {
        if action.is_empty() {
            map.retain(|(_, k), _| k != keys);
        } else {
            map.insert((scope(action), keys.clone()), action.clone());
        }
    }
    map.into_iter().map(|((s, k), a)| (s, k, a)).collect()
}

/// macOS 的主選單（選單列左邊）：每一項是一個動作，快捷鍵照目前的鍵位自己顯示。
/// 換語言時重設一次。
pub(crate) fn app_menus() -> Vec<gpui::Menu> {
    use gpui::{Menu, MenuItem, OsAction};
    use plume_i18n::t;
    use workbench as w;
    vec![
        // 第一個選單的名稱系統會換成 App 的名稱。
        Menu::new("Plume").items([
            MenuItem::action(t!("cmd-about"), w::About),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-settings"), w::OpenSettings),
            MenuItem::action(t!("cmd-onboarding"), w::ShowOnboarding),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-hide"), w::Hide),
            MenuItem::action(t!("cmd-hide-others"), w::HideOthers),
            MenuItem::action(t!("cmd-show-all"), w::ShowAll),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-quit"), Quit),
        ]),
        Menu::new(t!("menu-shell")).items([
            MenuItem::action(t!("cmd-new-pane"), w::NewPane),
            MenuItem::action(t!("cmd-new-tab"), w::NewTab),
            MenuItem::action(t!("cmd-open-project"), w::OpenProject),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-split-right"), w::SplitRight),
            MenuItem::action(t!("cmd-split-down"), w::SplitDown),
            MenuItem::action(t!("cmd-move-to-new-tab"), w::MoveToNewTab),
            MenuItem::action(t!("cmd-rename-tab"), w::RenameTab),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-close-pane"), w::ClosePane),
            MenuItem::action(t!("cmd-close-tab"), w::CloseTab),
        ]),
        Menu::new(t!("menu-edit")).items([
            MenuItem::os_action(t!("cmd-copy"), plume_term_view::Copy, OsAction::Copy),
            MenuItem::os_action(t!("cmd-paste"), plume_term_view::Paste, OsAction::Paste),
            MenuItem::os_action(
                t!("cmd-select-all"),
                plume_term_view::SelectAll,
                OsAction::SelectAll,
            ),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-find"), plume_term_view::Find),
            MenuItem::action(t!("cmd-find-next"), plume_term_view::FindNext),
            MenuItem::action(t!("cmd-find-previous"), plume_term_view::FindPrevious),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-clear-scrollback"), plume_term_view::ClearScrollback),
        ]),
        Menu::new(t!("menu-view")).items([
            MenuItem::action(t!("keys-palette"), w::OpenPalette),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-zoom"), w::ToggleZoom),
            MenuItem::action(t!("cmd-arrange-row"), w::LayoutDuet),
            MenuItem::action(t!("cmd-arrange-grid"), w::LayoutGrid),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-sidebar"), w::ToggleSidebar),
            MenuItem::action(t!("cmd-show-changes"), w::ShowChanges),
            MenuItem::action(t!("cmd-show-handoffs"), w::ShowHandoffs),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-font-bigger"), w::FontBigger),
            MenuItem::action(t!("cmd-font-smaller"), w::FontSmaller),
            MenuItem::action(t!("cmd-font-reset"), w::FontReset),
            MenuItem::separator(),
            MenuItem::action(t!("light-day"), w::LightDay),
            MenuItem::action(t!("light-night"), w::LightNight),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-full-screen"), w::ToggleFullScreen),
        ]),
        Menu::new(t!("menu-agents")).items([
            MenuItem::action(t!("cmd-new-claude"), w::NewClaude),
            MenuItem::action(t!("cmd-new-codex"), w::NewCodex),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-go-to-request"), w::GoToRequest),
            MenuItem::action(t!("cmd-continue-last"), w::ContinueLast),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-handoff"), w::OpenHandoff),
            MenuItem::action(t!("cmd-review"), w::ReviewHandoff),
            MenuItem::action(t!("cmd-parallel"), w::StartParallel),
            MenuItem::action(t!("cmd-broadcast"), w::OpenBroadcast),
        ]),
        Menu::new(t!("menu-window")).items([
            MenuItem::action(t!("cmd-minimize"), w::Minimize),
            MenuItem::action(t!("cmd-zoom-window"), w::ZoomWindow),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-next-pane"), w::NextPane),
            MenuItem::action(t!("cmd-prev-pane"), w::PrevPane),
            MenuItem::separator(),
            MenuItem::action(t!("cmd-next-tab"), w::NextTab),
            MenuItem::action(t!("cmd-prev-tab"), w::PrevTab),
        ]),
        Menu::new(t!("menu-help")).items([
            MenuItem::action(t!("cmd-welcome"), w::ShowWelcome),
            MenuItem::action(t!("cmd-licenses"), w::ShowLicenses),
        ]),
    ]
}

/// 合併預設與使用者的鍵位並綁定；回傳寫錯的項目。
///
/// 同一個按鍵在不同範圍可以綁不同動作（終端的 ⌘C 與輸入框的 ⌘C）。使用者的鍵位覆蓋同範圍、
/// 同按鍵的預設；空字串取消這個按鍵在所有範圍的預設。
pub(crate) fn bind_keys(
    cx: &mut App,
    user: &std::collections::BTreeMap<String, String>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut bindings = Vec::new();
    let mut hints = std::collections::HashMap::new();
    for (context, keys, name) in key_bindings(user) {
        let Ok(action) = cx.build_action(&name, None) else {
            warnings.push(plume_i18n::t!(
                "keys-unknown-action",
                keys = &keys,
                action = &name
            ));
            continue;
        };
        let predicate = (!context.is_empty()).then(|| {
            std::rc::Rc::new(
                gpui::KeyBindingContextPredicate::parse(context).expect("valid key context"),
            )
        });
        match KeyBinding::load(&keys, action, predicate, false, None, cx) {
            Ok(b) => {
                bindings.push(b);
                hints.entry(name).or_insert(keys);
            }
            Err(e) => warnings.push(plume_i18n::t!(
                "keys-bad-keys",
                keys = &keys,
                e = e.to_string()
            )),
        }
    }
    cx.bind_keys(bindings);
    cx.set_global(KeyHints(hints));
    warnings
}

fn main() {
    // `plume ls`、`plume spawn` 等：命令列，不開視窗。
    let argv: Vec<String> = std::env::args().skip(1).collect();
    // 命令列的訊息：設定檔，沒設就跟著終端機的 LANG。
    let language = plume_config::load().config.ui.language;
    plume_i18n::set_language(plume_i18n::resolve_cli(language));
    if let Some(code) = cli::run(&argv) {
        std::process::exit(code);
    }
    // 視窗：設定檔，沒設就跟著 macOS 的偏好語言。
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
    let shown = lang::apply(language);
    #[cfg(target_os = "macos")]
    lang::prefer_glyphs(shown);
    #[cfg(unix)]
    if plume_ipc::logfile::stderr_to_file(&log_path()).unwrap_or(false) {
        eprintln!("{} plume {}", unix_secs(), env!("CARGO_PKG_VERSION"));
    }
    // 主執行緒在 macOS 的回呼裡 panic 時無法 unwind，程序直接中止，預設也不印 backtrace：
    // 一律印出來，才查得到是哪裡。
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        if std::env::var_os("RUST_BACKTRACE").is_none() {
            eprintln!("{}", std::backtrace::Backtrace::force_capture());
        }
    }));
    init_log();
    // 從 Finder 或 Dock 開的 App，工作目錄是 /：新終端改從家目錄開始。
    #[cfg(unix)]
    if std::env::current_dir().is_ok_and(|d| d == std::path::Path::new("/"))
        && let Some(home) = std::env::var_os("HOME")
    {
        let _ = std::env::set_current_dir(home);
    }
    let args = parse_args();
    let loaded = plume_config::load();
    application().run(move |cx: &mut App| {
        let mut config = loaded.config.clone();
        config.ui.resolve(system_dark(cx));
        let mut warnings = loaded.warnings.clone();
        warnings.extend(bind_keys(cx, &config.keys));
        for w in &warnings {
            log::warn!("設定：{w}");
        }
        cx.on_action(|_: &Quit, cx| workbench::quit(cx));
        cx.on_action(|_: &workbench::Hide, cx| cx.hide());
        // 設定視窗也能縮小。
        cx.on_action(|_: &workbench::Minimize, cx| {
            if let Some(w) = cx.active_window() {
                cx.defer(move |cx| {
                    w.update(cx, |_, window, _| window.minimize_window()).ok();
                });
            }
        });
        cx.on_action(|_: &workbench::HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &workbench::ShowAll, cx| cx.unhide_other_apps());
        cx.set_menus(app_menus());

        let light = config.ui.light;
        plume_kit::init(cx, light);
        #[cfg(target_os = "macos")]
        plume_kit::set_system_reduce_motion(cx, system_reduce_motion());
        let follows_light = config.terminal.theme.is_none() && !args.dark;

        let (display_id, bounds) = window_place(cx);
        let args2 = args.clone();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id,
                titlebar: Some(TitlebarOptions {
                    title: Some("Plume".into()),
                    appears_transparent: true,
                    // 標題列 50 高：紅綠燈（14 高）在中間，左邊和側欄對齊。
                    traffic_light_position: Some(point(px(20.0), px(18.0))),
                }),
                // 側欄加一個能用的終端。
                window_min_size: Some(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1))),
                ..Default::default()
            },
            move |window, cx| {
                let theme = if args2.dark {
                    TerminalTheme::plume_dark()
                } else {
                    terminal_theme_of(&config)
                };
                let style = style_of(&config);
                let local = Backend::Local(plume_session::Options {
                    scrollback_lines: config.terminal.scrollback,
                    ..Default::default()
                });
                #[cfg(unix)]
                let (backend, daemon_events, local_reason) = match connect_daemon(args2.bench.is_some() && !args2.daemon) {
                    Ok((r, ev)) => (Backend::Daemon(r), Some(ev), None),
                    Err(why) => (local, None, why),
                };
                #[cfg(not(unix))]
                let backend = local;
                let mut spawner = Spawner {
                    style,
                    backend,
                    theme_follows_light: follows_light,
                    theme,
                    next_id: 1,
                    cwds: Default::default(),
                };
                let typing = args2.typing && args2.bench.is_some();
                let bench = args2.bench;
                cx.new(|cx| {
                    let mut panes = Vec::new();
                    // 接回會話時一併恢復上次的佈局（plumed 存著）。
                    #[cfg(unix)]
                    let mut saved_layout: Option<String> = None;
                    // 上次關掉 Plume 時 daemon 裡留下的會話：先接回來。
                    #[cfg(unix)]
                    if let Backend::Daemon(r) = &spawner.backend
                        && bench.is_none()
                    {
                        let r = r.clone();
                        let existing = r.list().unwrap_or_else(|e| {
                            log::error!("無法列出會話：{e:#}");
                            Vec::new()
                        });
                        for info in &existing {
                            match spawner.reattach(info, cx) {
                                Ok(p) => panes.push(p),
                                Err(e) => log::error!("無法接回會話 {}：{e:#}", info.id),
                            }
                        }
                        if !panes.is_empty() {
                            log::info!("接回 {} 個會話（plumed pid {}）", panes.len(), r.daemon_pid());
                            saved_layout = r.layout();
                        }
                    }
                    let mut spawn_failed: Option<String> = None;
                    for i in 0..args2.panes {
                        if !panes.is_empty() && args2.cmd.is_none() && args2.panes == 1 {
                            break;
                        }
                        let spec = spawn_spec(if args2.typing && i == 0 {
                            &None
                        } else {
                            &args2.cmd
                        });
                        match spawner.spawn(spec, cx) {
                            Ok(p) => panes.push(p),
                            Err(e) => {
                                log::error!("無法開終端：{e:#}");
                                spawn_failed = Some(format!("{e:#}"));
                            }
                        }
                    }
                    // 一個都開不起來（`$SHELL` 不見了、資料夾刪掉了）：換最保險的 shell 再試一次。
                    if panes.is_empty() {
                        match spawner.spawn(fallback_shell(), cx) {
                            Ok(p) => panes.push(p),
                            Err(e) => fatal(&plume_i18n::t!("err-open-terminal", e = format!("{e:#}"))),
                        }
                    }
                    let first = panes[0].read(cx).focus_handle(cx);
                    window.focus(&first, cx);
                    if let Some(secs) = bench {
                        // 保險：螢幕鎖定時視窗不重繪、量測不會前進；到時一定結束。
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_secs(secs + 3))
                                .await;
                            eprintln!("BENCH aborted: no frames were drawn (screen locked or window hidden?)");
                            cx.update(|cx| cx.quit());
                        })
                        .detach();
                    }
                    if typing {
                        // 等 shell 起來，再交替輸入 x 與退格，量測回顯延遲。
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1500))
                                .await;
                            let mut n = 0u64;
                            loop {
                                cx.background_executor()
                                    .timer(Duration::from_millis(50))
                                    .await;
                                let key: &[u8] = if n.is_multiple_of(2) { b"x" } else { b"\x7f" };
                                n += 1;
                                let alive = this.update(cx, |wb: &mut Workbench, cx| {
                                    let pane = wb.panes[wb.focused].clone();
                                    pane.update(cx, |v, _| v.inject_input(key));
                                });
                                if alive.is_err() {
                                    break;
                                }
                            }
                        })
                        .detach();
                    }
                    let mut wb =
                        Workbench::new(panes, spawner, bench.map(Duration::from_secs), cx);
                    #[cfg(unix)]
                    if let Some(layout) = &saved_layout {
                        wb.apply_layout(layout);
                    }
                    wb.watch_config(config.clone(), &warnings, cx);
                    wb.watch_window(window, cx);
                    wb.watch_menubar(window, cx);
                    #[cfg(unix)]
                    if let Some(ev) = daemon_events {
                        wb.watch_daemon(ev, window, cx);
                    }
                    #[cfg(unix)]
                    wb.set_daemon_status(local_reason);
                    if let Some(e) = spawn_failed {
                        wb.note_error(plume_i18n::t!("err-open-terminal", e = e));
                    }
                    wb
                })
            },
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                eprintln!("plume: cannot open window: {e:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}

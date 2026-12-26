//! 設定檔。
//!
//! 位置：macOS 與 Linux 是 `~/.config/plume/config.toml`（有 `XDG_CONFIG_HOME` 就用它），
//! Windows 是 `%APPDATA%\Plume\config.toml`。檔案不存在就全用預設值。
//!
//! 每一項都可以省略。寫錯的項目（型別不對、超出範圍、不認得的鍵）只會產生警告並沿用預設值，
//! 不會讓程式起不來。
//!
//! ```toml
//! [font]
//! family = "Menlo"
//! size = 13
//! line_height = 1.2
//! fallback = ["Symbols Nerd Font Mono", "PingFang TC"]
//! ligatures = true        # 連字（例如 JetBrains Mono 的 ->、!=）
//!
//! [ui]
//! light = "day"           # 介面光線：day（白天）、night（夜）、auto（跟著系統的深淺色）
//! sound = false           # 聲音：等你輕叩、交接做完合上（每 10 秒最多兩聲）
//! menu_bar = true         # 選單列的羽毛：有人等你時加粉點，點開是等你的清單（macOS）
//! language = "auto"       # 介面語言：auto（跟著系統）、zh-TW、en
//!
//! [terminal]
//! theme = "auto"          # auto：跟著介面光線（白天 plume-light、夜 plume-dark）；
//!                         # 或指定其中一個
//! scrollback = 10000
//! option_as_alt = true    # Option 當 Alt；false：Option 打特殊字元（ø、é、@…）
//! clipboard_write = true  # 程式可以寫剪貼簿（OSC 52；讀剪貼簿一律不行）
//!
//! [keys]
//! "cmd-shift-c" = "terminal::Copy"
//! "cmd-a" = ""            # 空字串：取消這個預設鍵位
//! ```

mod edit;
pub mod import;
pub use edit::{Change, TEMPLATE, TEMPLATE_EN, Value, edit_text, ensure, template, write};

use std::collections::BTreeMap;
use std::path::PathBuf;

use plume_i18n::{Lang, t};
use plume_theme::Light;
use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub ui: UiConfig,
    pub font: FontConfig,
    pub terminal: TerminalConfig,
    /// 使用者的鍵位：按鍵 → 動作名稱（例如 `terminal::Copy`）；空字串表示取消預設鍵位。
    pub keys: BTreeMap<String, String>,
    /// `[colors]`：匯入的配色（`terminal.theme = "imported"` 時用）。
    pub colors: Option<Colors>,
}

/// 終端配色：前景、背景、游標、選取與 ANSI 0–15（0xrrggbb）。沒寫的沿用 Plume 的配色。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Colors {
    pub foreground: Option<u32>,
    pub background: Option<u32>,
    pub cursor: Option<u32>,
    pub selection: Option<u32>,
    pub palette: [Option<u32>; 16],
}

/// `[colors]` 裡 ANSI 0–15 的鍵。
const COLOR_KEYS: [&str; 16] = [
    "color0", "color1", "color2", "color3", "color4", "color5", "color6", "color7", "color8",
    "color9", "color10", "color11", "color12", "color13", "color14", "color15",
];

impl Colors {
    pub fn is_empty(&self) -> bool {
        self.foreground.is_none()
            && self.background.is_none()
            && self.cursor.is_none()
            && self.selection.is_none()
            && self.palette.iter().all(Option::is_none)
    }

    /// 沒有的從 `other` 補上。
    pub fn fill_from(&mut self, other: &Colors) {
        let fill = |a: &mut Option<u32>, b: Option<u32>| {
            if a.is_none() {
                *a = b;
            }
        };
        fill(&mut self.foreground, other.foreground);
        fill(&mut self.background, other.background);
        fill(&mut self.cursor, other.cursor);
        fill(&mut self.selection, other.selection);
        for (a, b) in self.palette.iter_mut().zip(other.palette) {
            fill(a, b);
        }
    }

    /// 寫進設定檔：整個 `[colors]` 換成這一套（沒有的項目拿掉）。
    pub fn changes(&self) -> Vec<Change> {
        let v = |c: Option<u32>| match c {
            Some(c) => Value::Str(format!("#{c:06x}")),
            None => Value::Remove,
        };
        let mut out = vec![
            Change::new("colors", "foreground", v(self.foreground)),
            Change::new("colors", "background", v(self.background)),
            Change::new("colors", "cursor", v(self.cursor)),
            Change::new("colors", "selection", v(self.selection)),
        ];
        for (key, c) in COLOR_KEYS.iter().zip(self.palette) {
            out.push(Change::new("colors", key, v(c)));
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiConfig {
    /// 介面光線。`auto` 時是現在算出來的（見 [`UiConfig::auto_light`]），載入時先當成白天。
    pub light: Light,
    /// `light = "auto"`：跟著系統的深淺色。
    pub auto_light: bool,
    /// 聲音（預設關）。
    pub sound: bool,
    /// 介面語言；`None` 是 `auto`：跟著系統的偏好語言（見 [`Lang::pick`]）。
    pub language: Option<Lang>,
    /// 選單列的羽毛（預設開；macOS）。
    pub menu_bar: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            light: Light::default(),
            auto_light: false,
            sound: false,
            language: None,
            menu_bar: true,
        }
    }
}

impl UiConfig {
    /// `auto` 時照系統現在是不是深色決定 `light`；回傳變了沒有。
    pub fn resolve(&mut self, dark: bool) -> bool {
        if !self.auto_light {
            return false;
        }
        let l = if dark { Light::Night } else { Light::Day };
        let changed = l != self.light;
        self.light = l;
        changed
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontConfig {
    pub family: String,
    /// 點數。
    pub size: f32,
    /// 行高是字級的幾倍。
    pub line_height: f32,
    /// 主字體缺字時依序找的字體：Nerd Font 的圖示，再來是中日文。
    pub fallback: Vec<String>,
    /// 連字（calt、liga）。
    pub ligatures: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeName {
    PlumeLight,
    PlumeAfternoon,
    PlumeDark,
    /// 匯入的配色（`[colors]`）。
    Imported,
}

impl ThemeName {
    /// 跟著介面光線時用哪一個：終端和介面是同一張紙。
    pub fn for_light(light: Light) -> Self {
        match light {
            Light::Day => ThemeName::PlumeLight,
            Light::Night => ThemeName::PlumeDark,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TerminalConfig {
    /// `None`：跟著介面光線（見 [`Config::terminal_theme`]）。
    pub theme: Option<ThemeName>,
    /// 每個終端保留的 scrollback 行數。
    pub scrollback: usize,
    /// Option 當 Alt 送給程式；false 時 Option 打出來的是特殊字元。
    pub option_as_alt: bool,
    /// 程式可以寫剪貼簿（OSC 52）。
    pub clipboard_write: bool,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            family: "Menlo".into(),
            size: 13.0,
            line_height: 1.2,
            fallback: [
                "Symbols Nerd Font Mono",
                "Hack Nerd Font Mono",
                "JetBrainsMono Nerd Font Mono",
                "MesloLGS NF",
                // 中日文：繁體中文優先；Windows 用微軟正黑體。
                "PingFang TC",
                "Hiragino Sans",
                "Microsoft JhengHei",
            ]
            .map(String::from)
            .to_vec(),
            ligatures: true,
        }
    }
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            theme: None,
            scrollback: 10_000,
            option_as_alt: true,
            clipboard_write: true,
        }
    }
}

impl Config {
    /// 實際使用的終端主題：設定檔指定的，否則跟著介面光線（白天 Light、夜 Dark）。
    pub fn terminal_theme(&self) -> ThemeName {
        self.terminal
            .theme
            .unwrap_or(ThemeName::for_light(self.ui.light))
    }
}

/// 讀進來的設定，加上給使用者看的警告。
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub config: Config,
    pub warnings: Vec<String>,
}

/// 設定檔的位置。
pub fn path() -> Option<PathBuf> {
    if cfg!(windows) {
        return dirs::config_dir().map(|d| d.join("Plume").join("config.toml"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
        .map(|d| d.join("plume").join("config.toml"))
}

/// 使用者自己寫的代理檢測清單放在哪裡（設定檔旁邊的 `manifests`）。
pub fn manifests_dir() -> Option<PathBuf> {
    path().map(|p| p.with_file_name("manifests"))
}

/// 照 `PLUME_LANG`、設定檔、系統決定介面語言並換上；回傳換上的語言。
pub fn apply_language() -> Lang {
    let l = plume_i18n::resolve(load().config.ui.language);
    plume_i18n::set_language(l);
    l
}

/// 設定檔改過（修改時間變了）就重新決定介面語言；給不看設定檔的程序（plumed）在每個呼叫前用。
pub fn refresh_language() {
    use std::sync::Mutex;
    use std::time::SystemTime;
    static SEEN: Mutex<Option<Option<SystemTime>>> = Mutex::new(None);
    let stamp = path().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if *seen != Some(stamp) {
        *seen = Some(stamp);
        apply_language();
    }
}

/// 讀設定檔；不存在就回傳預設值。
pub fn load() -> Loaded {
    let Some(path) = path() else {
        return Loaded {
            config: Config::default(),
            warnings: vec![t!("cfg-no-home")],
        };
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let mut loaded = parse(&text);
            for w in &mut loaded.warnings {
                *w = format!("{}：{w}", path.display());
            }
            loaded
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded {
            config: Config::default(),
            warnings: Vec::new(),
        },
        Err(e) => Loaded {
            config: Config::default(),
            warnings: vec![t!(
                "cfg-unreadable",
                path = path.display().to_string(),
                e = e.to_string()
            )],
        },
    }
}

/// 解析設定檔內容。
pub fn parse(text: &str) -> Loaded {
    let mut warnings = Vec::new();
    let mut config = Config::default();
    let root: toml::Table = match text.parse() {
        Ok(t) => t,
        Err(e) => {
            warnings.push(t!("cfg-bad-toml", e = e.message()));
            return Loaded { config, warnings };
        }
    };
    for (key, value) in root {
        match key.as_str() {
            "ui" => read_ui(&mut config.ui, value, &mut warnings),
            "font" => read_font(&mut config.font, value, &mut warnings),
            "terminal" => read_terminal(&mut config.terminal, value, &mut warnings),
            "keys" => read_keys(&mut config.keys, value, &mut warnings),
            "colors" => read_colors(&mut config.colors, value, &mut warnings),
            other => warnings.push(t!("cfg-unknown-section", section = other)),
        }
    }
    if config.terminal.theme == Some(ThemeName::Imported) && config.colors.is_none() {
        warnings.push(t!("cfg-imported-no-colors"));
        config.terminal.theme = None;
    }
    Loaded { config, warnings }
}

fn table(section: &str, value: toml::Value, warnings: &mut Vec<String>) -> toml::Table {
    match value {
        toml::Value::Table(t) => t,
        _ => {
            warnings.push(t!("cfg-not-a-section", section = section));
            toml::Table::new()
        }
    }
}

/// 讀一個值；型別不對就記警告、回傳 None（沿用預設值）。
fn get<T: for<'de> Deserialize<'de>>(
    section: &str,
    key: &str,
    value: toml::Value,
    warnings: &mut Vec<String>,
) -> Option<T> {
    match value.try_into() {
        Ok(v) => Some(v),
        Err(_) => {
            warnings.push(t!("cfg-wrong-type", key = format!("{section}.{key}")));
            None
        }
    }
}

fn in_range(
    section: &str,
    key: &str,
    v: f32,
    range: std::ops::RangeInclusive<f32>,
    warnings: &mut Vec<String>,
) -> Option<f32> {
    if range.contains(&v) {
        Some(v)
    } else {
        warnings.push(t!(
            "cfg-out-of-range",
            key = format!("{section}.{key}"),
            v = v.to_string(),
            min = range.start().to_string(),
            max = range.end().to_string()
        ));
        None
    }
}

fn read_ui(ui: &mut UiConfig, value: toml::Value, warnings: &mut Vec<String>) {
    for (key, value) in table("ui", value, warnings) {
        match key.as_str() {
            "light" => {
                if let Some(name) = get::<String>("ui", &key, value, warnings) {
                    match Light::from_name(&name) {
                        Some(l) => ui.light = l,
                        None if name == "auto" => ui.auto_light = true,
                        None => warnings.push(t!(
                            "cfg-no-such-value",
                            key = "ui.light",
                            v = name,
                            choices = "day, night, auto"
                        )),
                    }
                }
            }
            "sound" => {
                if let Some(v) = get::<bool>("ui", &key, value, warnings) {
                    ui.sound = v;
                }
            }
            "menu_bar" => {
                if let Some(v) = get::<bool>("ui", &key, value, warnings) {
                    ui.menu_bar = v;
                }
            }
            "language" => {
                if let Some(code) = get::<String>("ui", &key, value, warnings) {
                    match Lang::from_code(&code) {
                        Some(l) => ui.language = Some(l),
                        None if code == "auto" => ui.language = None,
                        None => warnings.push(t!(
                            "cfg-no-such-value",
                            key = "ui.language",
                            v = code,
                            choices = "auto, zh-TW, en"
                        )),
                    }
                }
            }
            other => warnings.push(t!("cfg-unknown-key", key = format!("ui.{other}"))),
        }
    }
}

fn read_font(font: &mut FontConfig, value: toml::Value, warnings: &mut Vec<String>) {
    for (key, value) in table("font", value, warnings) {
        match key.as_str() {
            "family" => {
                if let Some(v) =
                    get::<String>("font", &key, value, warnings).filter(|v| !v.trim().is_empty())
                {
                    font.family = v;
                }
            }
            "size" => {
                if let Some(v) = get::<f32>("font", &key, value, warnings)
                    .and_then(|v| in_range("font", "size", v, 6.0..=72.0, warnings))
                {
                    font.size = v;
                }
            }
            "line_height" => {
                if let Some(v) = get::<f32>("font", &key, value, warnings)
                    .and_then(|v| in_range("font", "line_height", v, 1.0..=2.5, warnings))
                {
                    font.line_height = v;
                }
            }
            "fallback" => {
                if let Some(v) = get::<Vec<String>>("font", &key, value, warnings) {
                    font.fallback = v;
                }
            }
            "ligatures" => {
                if let Some(v) = get::<bool>("font", &key, value, warnings) {
                    font.ligatures = v;
                }
            }
            other => warnings.push(t!("cfg-unknown-key", key = format!("font.{other}"))),
        }
    }
}

fn read_terminal(term: &mut TerminalConfig, value: toml::Value, warnings: &mut Vec<String>) {
    for (key, value) in table("terminal", value, warnings) {
        match key.as_str() {
            "theme" => match get::<String>("terminal", &key, value, warnings).as_deref() {
                Some("auto") => term.theme = None,
                Some("plume-light") => term.theme = Some(ThemeName::PlumeLight),
                Some("plume-dark") => term.theme = Some(ThemeName::PlumeDark),
                Some("plume-afternoon") => term.theme = Some(ThemeName::PlumeAfternoon),
                Some("imported") => term.theme = Some(ThemeName::Imported),
                Some(other) => warnings.push(t!(
                    "cfg-no-such-value",
                    key = "terminal.theme",
                    v = other,
                    choices = "auto, plume-light, plume-afternoon, plume-dark, imported"
                )),
                None => {}
            },
            "scrollback" => match get::<i64>("terminal", &key, value, warnings) {
                Some(v) if (0..=1_000_000).contains(&v) => term.scrollback = v as usize,
                Some(v) => warnings.push(t!(
                    "cfg-out-of-range",
                    key = "terminal.scrollback",
                    v = v.to_string(),
                    min = "0",
                    max = "1000000"
                )),
                None => {}
            },
            "option_as_alt" => {
                if let Some(v) = get::<bool>("terminal", &key, value, warnings) {
                    term.option_as_alt = v;
                }
            }
            "clipboard_write" => {
                if let Some(v) = get::<bool>("terminal", &key, value, warnings) {
                    term.clipboard_write = v;
                }
            }
            other => warnings.push(t!("cfg-unknown-key", key = format!("terminal.{other}"))),
        }
    }
}

fn read_colors(colors: &mut Option<Colors>, value: toml::Value, warnings: &mut Vec<String>) {
    let mut c = Colors::default();
    for (key, value) in table("colors", value, warnings) {
        let Some(text) = get::<String>("colors", &key, value, warnings) else {
            continue;
        };
        let Some(v) = import::parse_hex(&text) else {
            warnings.push(t!("cfg-bad-color", key = format!("colors.{key}"), v = text));
            continue;
        };
        match key.as_str() {
            "foreground" => c.foreground = Some(v),
            "background" => c.background = Some(v),
            "cursor" => c.cursor = Some(v),
            "selection" => c.selection = Some(v),
            k => match COLOR_KEYS.iter().position(|n| *n == k) {
                Some(i) => c.palette[i] = Some(v),
                None => warnings.push(t!("cfg-unknown-key", key = format!("colors.{k}"))),
            },
        }
    }
    if !c.is_empty() {
        *colors = Some(c);
    }
}

fn read_keys(keys: &mut BTreeMap<String, String>, value: toml::Value, warnings: &mut Vec<String>) {
    for (key, value) in table("keys", value, warnings) {
        if let Some(action) = get::<String>("keys", &key, value, warnings) {
            keys.insert(key, action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_all_defaults() {
        let l = parse("");
        assert_eq!(l.config, Config::default());
        assert!(l.warnings.is_empty());
    }

    #[test]
    fn auto_light_follows_the_system() {
        let mut c = parse("[ui]\nlight = \"auto\"\n").config;
        assert!(c.ui.auto_light && !c.ui.sound && c.ui.menu_bar);
        assert!(!c.ui.resolve(false) && c.ui.light == Light::Day);
        assert_eq!(c.terminal_theme(), ThemeName::PlumeLight);
        assert!(c.ui.resolve(true) && c.ui.light == Light::Night);
        assert_eq!(c.terminal_theme(), ThemeName::PlumeDark);
        // 指定了光線就不跟著變。
        let mut c = parse("[ui]\nlight = \"day\"\n").config;
        assert!(!c.ui.resolve(true) && c.ui.light == Light::Day);
    }

    #[test]
    fn reads_every_section() {
        let l = parse(
            r#"
            [ui]
            light = "night"
            sound = true
            menu_bar = false

            [font]
            family = "JetBrains Mono"
            size = 14
            line_height = 1.2
            fallback = ["PingFang TC"]
            ligatures = false

            [terminal]
            theme = "plume-dark"
            scrollback = 50000
            option_as_alt = false
            clipboard_write = false

            [keys]
            "cmd-shift-c" = "terminal::Copy"
            "cmd-a" = ""
            "#,
        );
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        let c = l.config;
        assert_eq!(c.font.family, "JetBrains Mono");
        assert_eq!(c.font.size, 14.0);
        assert_eq!(c.font.line_height, 1.2);
        assert_eq!(c.font.fallback, ["PingFang TC"]);
        assert!(!c.font.ligatures);
        assert_eq!(c.ui.light, Light::Night);
        assert!(c.ui.sound && !c.ui.auto_light && !c.ui.menu_bar);
        assert_eq!(c.terminal.theme, Some(ThemeName::PlumeDark));
        assert_eq!(c.terminal_theme(), ThemeName::PlumeDark, "explicit wins");
        assert_eq!(c.terminal.scrollback, 50_000);
        assert!(!c.terminal.option_as_alt && !c.terminal.clipboard_write);
        assert_eq!(c.keys["cmd-shift-c"], "terminal::Copy");
        assert_eq!(c.keys["cmd-a"], "");
    }

    #[test]
    fn mistakes_warn_and_keep_defaults() {
        let l = parse(
            r#"
            colour = "red"
            [font]
            size = 200
            line_height = "tall"
            weight = 500
            family = "Iosevka"
            [terminal]
            theme = "solarized"
            scrollback = -1
            "#,
        );
        let d = Config::default();
        assert_eq!(l.config.font.size, d.font.size);
        assert_eq!(l.config.font.line_height, d.font.line_height);
        assert_eq!(l.config.font.family, "Iosevka", "valid keys still apply");
        assert_eq!(l.config.terminal, d.terminal);
        assert_eq!(l.warnings.len(), 6, "{:#?}", l.warnings);
    }

    #[test]
    fn terminal_theme_follows_the_light() {
        let t = |text: &str| parse(text).config.terminal_theme();
        assert_eq!(t(""), ThemeName::PlumeLight);
        // 午後不再是一種光線：舊的設定當成白天，不警告。
        assert_eq!(t("[ui]\nlight = \"afternoon\""), ThemeName::PlumeLight);
        assert!(parse("[ui]\nlight = \"morning\"").warnings.is_empty());
        assert_eq!(
            t("[ui]\nlight = \"day\"\n[terminal]\ntheme = \"plume-afternoon\""),
            ThemeName::PlumeAfternoon
        );
        assert_eq!(t("[ui]\nlight = \"night\""), ThemeName::PlumeDark);
        assert_eq!(
            t("[ui]\nlight = \"night\"\n[terminal]\ntheme = \"plume-light\""),
            ThemeName::PlumeLight
        );
        assert_eq!(parse("[ui]\nlight = \"noon\"").warnings.len(), 1);
    }

    #[test]
    fn broken_toml_is_defaults_with_one_warning() {
        let l = parse("[font\nsize = 3");
        assert_eq!(l.config, Config::default());
        assert_eq!(l.warnings.len(), 1);
    }
}

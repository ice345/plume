//! 匯入現有終端的設定（B5，PRODUCT §8.1）：只讀，不改原來的檔案。
//!
//! 讀 Ghostty（含 `config-file` 與主題檔）、kitty（含 `include`）、Alacritty（含 `import`）、iTerm2 的預設描述檔、
//! WezTerm 的簡單賦值（`.wezterm.lua` 是程式，不執行），整理成 Plume 用得上的幾項：字體、字級、行高、回滾行數、
//! 配色。游標形狀與 Option 鍵也讀出來給人看（Plume 之後支援）。
//!
//! 行高：Plume 的 `line_height` 是字級的倍數（預設 1.2，大約是等寬字體自然的行高）；其他終端多半是在自然行高上
//! 加減，換算成 1.2 的倍數，四捨五入到 0.1。

use std::path::{Path, PathBuf};

use crate::{Change, Colors, Value};

/// 讀得到哪些終端。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Ghostty,
    Kitty,
    Alacritty,
    ITerm2,
    WezTerm,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Ghostty => "Ghostty",
            Source::Kitty => "kitty",
            Source::Alacritty => "Alacritty",
            Source::ITerm2 => "iTerm2",
            Source::WezTerm => "WezTerm",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Block,
    Bar,
    Underline,
}

/// 可以帶過來的一項。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    FontFamily,
    FontSize,
    LineHeight,
    Scrollback,
    Colors,
}

/// 從一個終端讀到的設定。
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub source: Source,
    /// 主設定檔。
    pub path: PathBuf,
    pub font_family: Option<String>,
    /// iTerm2 只記 PostScript 名稱（`JetBrainsMono-Regular`）：由 App 查出字體家族。
    pub font_postscript: Option<String>,
    pub font_size: Option<f32>,
    pub line_height: Option<f32>,
    pub scrollback: Option<usize>,
    pub colors: Colors,
    /// 配色的名稱（給人看；WezTerm 只有名稱，讀不到顏色）。
    pub theme: Option<String>,
    pub cursor: Option<Cursor>,
    pub option_as_alt: Option<bool>,
}

impl Found {
    fn new(source: Source, path: PathBuf) -> Self {
        Self {
            source,
            path,
            font_family: None,
            font_postscript: None,
            font_size: None,
            line_height: None,
            scrollback: None,
            colors: Colors::default(),
            theme: None,
            cursor: None,
            option_as_alt: None,
        }
    }

    /// 讀到、而且 Plume 用得上的項目。
    pub fn items(&self) -> Vec<Item> {
        let mut v = Vec::new();
        if self.font_family.is_some() {
            v.push(Item::FontFamily);
        }
        if self.font_size.is_some() {
            v.push(Item::FontSize);
        }
        if self.line_height.is_some() {
            v.push(Item::LineHeight);
        }
        if self.scrollback.is_some() {
            v.push(Item::Scrollback);
        }
        if !self.colors.is_empty() {
            v.push(Item::Colors);
        }
        v
    }

    /// 什麼都沒讀到（設定檔是空的、或只有 Plume 用不上的設定）。
    pub fn is_empty(&self) -> bool {
        self.items().is_empty()
            && self.cursor.is_none()
            && self.option_as_alt.is_none()
            && self.theme.is_none()
            && self.font_postscript.is_none()
    }

    /// 選了的項目要寫進設定檔的修改。配色寫進 `[colors]` 並把終端配色換成 `imported`。
    pub fn changes(&self, items: &[Item]) -> Vec<Change> {
        let mut out = Vec::new();
        for item in items {
            match item {
                Item::FontFamily => {
                    if let Some(f) = &self.font_family {
                        out.push(Change::new("font", "family", Value::Str(f.clone())));
                    }
                }
                Item::FontSize => {
                    if let Some(s) = self.font_size {
                        out.push(Change::new("font", "size", Value::Float(round1(s))));
                    }
                }
                Item::LineHeight => {
                    if let Some(h) = self.line_height {
                        out.push(Change::new("font", "line_height", Value::Float(round1(h))));
                    }
                }
                Item::Scrollback => {
                    if let Some(n) = self.scrollback {
                        out.push(Change::new(
                            "terminal",
                            "scrollback",
                            Value::Float(n as f64),
                        ));
                    }
                }
                Item::Colors => {
                    out.extend(self.colors.changes());
                    out.push(Change::new(
                        "terminal",
                        "theme",
                        Value::Str("imported".into()),
                    ));
                }
            }
        }
        out
    }
}

fn round1(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}

/// 在自然行高上加了 `extra`（字級的倍數）：換成 Plume 的行高。
fn line_height(extra: f32) -> Option<f32> {
    let v = ((1.2 + extra) * 10.0).round() / 10.0;
    (1.0..=2.5).contains(&v).then_some(v)
}

/// 讀檔案：測試時換成假的。
pub trait Files {
    fn read(&self, path: &Path) -> Option<String>;
    /// iTerm2 的偏好設定（二進位 plist）：預設描述檔的 GUID 與所有描述檔（XML plist）。
    fn iterm_profiles(&self, path: &Path) -> Option<(Option<String>, String)>;
}

/// 真的檔案系統。
pub struct Disk;

impl Files for Disk {
    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn iterm_profiles(&self, path: &Path) -> Option<(Option<String>, String)> {
        if !path.is_file() {
            return None;
        }
        let extract = |key: &str, format: &str| {
            std::process::Command::new("/usr/bin/plutil")
                .args(["-extract", key, format, "-o", "-"])
                .arg(path)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
        };
        let profiles = extract("New Bookmarks", "xml1")?;
        let default = extract("Default Bookmark Guid", "raw").map(|s| s.trim().to_string());
        Some((default, profiles))
    }
}

/// 找家目錄裡所有讀得到的終端設定。`config_home` 是 `$XDG_CONFIG_HOME`（沒有就是 `~/.config`）。
pub fn scan(home: &Path, config_home: &Path) -> Vec<Found> {
    scan_with(home, config_home, &Disk)
}

pub fn scan_with(home: &Path, config_home: &Path, files: &dyn Files) -> Vec<Found> {
    let mut out = Vec::new();
    for path in [
        config_home.join("ghostty/config"),
        home.join("Library/Application Support/com.mitchellh.ghostty/config"),
    ] {
        if let Some(text) = files.read(&path) {
            let theme_dirs = [
                config_home.join("ghostty/themes"),
                PathBuf::from("/Applications/Ghostty.app/Contents/Resources/ghostty/themes"),
            ];
            out.push(ghostty(&text, &path, &theme_dirs, files));
            break;
        }
    }
    let kitty_conf = config_home.join("kitty/kitty.conf");
    if let Some(text) = files.read(&kitty_conf) {
        out.push(kitty(&text, &kitty_conf, files));
    }
    for path in [
        config_home.join("alacritty/alacritty.toml"),
        home.join(".alacritty.toml"),
    ] {
        if let Some(text) = files.read(&path) {
            out.push(alacritty(&text, &path, files));
            break;
        }
    }
    let iterm = home.join("Library/Preferences/com.googlecode.iterm2.plist");
    if let Some((default, xml)) = files.iterm_profiles(&iterm) {
        out.push(iterm2(default.as_deref(), &xml, &iterm));
    }
    for path in [
        home.join(".wezterm.lua"),
        config_home.join("wezterm/wezterm.lua"),
    ] {
        if let Some(text) = files.read(&path) {
            out.push(wezterm(&text, &path));
            break;
        }
    }
    out.retain(|f| !f.is_empty());
    out
}

/// `#rrggbb`、`rrggbb`、`0xrrggbb`、`#rgb` → 0xrrggbb。
pub fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_matches(|c| c == '"' || c == '\'');
    let s = s
        .strip_prefix('#')
        .or_else(|| s.strip_prefix("0x"))
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match s.len() {
        6 => u32::from_str_radix(s, 16).ok(),
        3 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            Some((r * 0x11) << 16 | (g * 0x11) << 8 | (b * 0x11))
        }
        _ => None,
    }
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    for q in ['"', '\''] {
        if let Some(inner) = s.strip_prefix(q).and_then(|s| s.strip_suffix(q)) {
            return inner;
        }
    }
    s
}

/// 相對路徑接在 `dir` 後面；`~/` 換成家目錄。
fn resolve(dir: &Path, p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    let p = Path::new(p);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        dir.join(p)
    }
}

// ---------- Ghostty ----------

fn ghostty(text: &str, path: &Path, theme_dirs: &[PathBuf], files: &dyn Files) -> Found {
    let mut f = Found::new(Source::Ghostty, path.to_path_buf());
    let mut theme = None;
    ghostty_lines(text, path, files, &mut f, &mut theme, 0);
    if let Some(name) = theme {
        // 主題只補設定檔沒寫的顏色（設定檔的優先）。
        let file = if name.contains('/') {
            Some(PathBuf::from(&name))
        } else {
            theme_dirs
                .iter()
                .map(|d| d.join(&name))
                .find(|p| files.read(p).is_some())
        };
        if let Some(text) = file.and_then(|p| files.read(&p)) {
            let mut t = Found::new(Source::Ghostty, PathBuf::new());
            let mut none = None;
            ghostty_lines(&text, path, files, &mut t, &mut none, 4);
            f.colors.fill_from(&t.colors);
        }
        f.theme = Some(name);
    }
    f
}

fn ghostty_lines(
    text: &str,
    path: &Path,
    files: &dyn Files,
    f: &mut Found,
    theme: &mut Option<String>,
    depth: u8,
) {
    let dir = path.parent().unwrap_or(Path::new("/"));
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), unquote(value));
        match key {
            // 可以寫好幾次（後面的是備援字體）；空的表示清掉。
            "font-family" if value.is_empty() => f.font_family = None,
            "font-family" if f.font_family.is_none() => f.font_family = Some(value.to_string()),
            "font-size" => f.font_size = value.parse().ok().filter(|v| *v > 0.0),
            "adjust-cell-height" => {
                if let Some(p) = value
                    .strip_suffix('%')
                    .and_then(|p| p.trim().parse::<f32>().ok())
                {
                    f.line_height = line_height(1.2 * p / 100.0);
                }
            }
            "theme" => {
                // light:X,dark:Y：Plume 的終端配色是一套，取第一個。
                let first = value.split(',').next().unwrap_or(value);
                let name = first
                    .split_once(':')
                    .map_or(first, |(_, n)| n)
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    *theme = Some(name);
                }
            }
            "background" => f.colors.background = parse_hex(value),
            "foreground" => f.colors.foreground = parse_hex(value),
            "cursor-color" => f.colors.cursor = parse_hex(value),
            "selection-background" => f.colors.selection = parse_hex(value),
            "palette" => {
                if let Some((i, c)) = value.split_once('=')
                    && let Ok(i) = i.trim().parse::<usize>()
                    && i < 16
                {
                    f.colors.palette[i] = parse_hex(c);
                }
            }
            "cursor-style" => {
                f.cursor = match value {
                    "block" | "block_hollow" => Some(Cursor::Block),
                    "bar" => Some(Cursor::Bar),
                    "underline" => Some(Cursor::Underline),
                    _ => f.cursor,
                }
            }
            "macos-option-as-alt" => f.option_as_alt = Some(value != "false"),
            "config-file" if depth < 4 => {
                let p = resolve(dir, value.trim_start_matches('?'));
                if let Some(text) = files.read(&p) {
                    ghostty_lines(&text, &p, files, f, theme, depth + 1);
                }
            }
            _ => {}
        }
    }
}

// ---------- kitty ----------

fn kitty(text: &str, path: &Path, files: &dyn Files) -> Found {
    let mut f = Found::new(Source::Kitty, path.to_path_buf());
    kitty_lines(text, path, files, &mut f, 0);
    f
}

fn kitty_lines(text: &str, path: &Path, files: &dyn Files, f: &mut Found, depth: u8) {
    let dir = path.parent().unwrap_or(Path::new("/"));
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = match line.split_once(char::is_whitespace) {
            Some((k, v)) => (k, v.trim()),
            None => continue,
        };
        match key {
            "font_family" => {
                // 新寫法：family="JetBrains Mono" style=Regular
                let name = match value.find("family=") {
                    Some(i) => {
                        let rest = &value[i + 7..];
                        match rest.chars().next() {
                            Some(q @ ('"' | '\'')) => {
                                rest[1..].split(q).next().unwrap_or_default().to_string()
                            }
                            _ => rest
                                .split_whitespace()
                                .next()
                                .unwrap_or_default()
                                .to_string(),
                        }
                    }
                    None => value.to_string(),
                };
                if !name.is_empty() && name != "monospace" && name != "auto" {
                    f.font_family = Some(name);
                }
            }
            "font_size" => f.font_size = value.parse().ok().filter(|v| *v > 0.0),
            "adjust_line_height" => {
                if let Some(p) = value.strip_suffix('%').and_then(|p| p.parse::<f32>().ok()) {
                    f.line_height = line_height(1.2 * (p - 100.0) / 100.0);
                }
            }
            "modify_font" => {
                let mut parts = value.split_whitespace();
                if parts.next() == Some("cell_height")
                    && let Some(p) = parts
                        .next()
                        .and_then(|p| p.strip_suffix('%'))
                        .and_then(|p| p.parse::<f32>().ok())
                {
                    f.line_height = line_height(1.2 * (p - 100.0) / 100.0);
                }
            }
            "scrollback_lines" => {
                f.scrollback = value
                    .parse::<i64>()
                    .ok()
                    .filter(|v| (0..=1_000_000).contains(v))
                    .map(|v| v as usize)
            }
            "foreground" => f.colors.foreground = parse_hex(value),
            "background" => f.colors.background = parse_hex(value),
            "cursor" => f.colors.cursor = parse_hex(value),
            "selection_background" => f.colors.selection = parse_hex(value),
            "cursor_shape" => {
                f.cursor = match value {
                    "block" => Some(Cursor::Block),
                    "beam" => Some(Cursor::Bar),
                    "underline" => Some(Cursor::Underline),
                    _ => f.cursor,
                }
            }
            "macos_option_as_alt" => f.option_as_alt = Some(value != "no"),
            "include" if depth < 4 => {
                let p = resolve(dir, value);
                if let Some(text) = files.read(&p) {
                    kitty_lines(&text, &p, files, f, depth + 1);
                }
            }
            k => {
                if let Some(i) = k
                    .strip_prefix("color")
                    .and_then(|i| i.parse::<usize>().ok())
                    && i < 16
                {
                    f.colors.palette[i] = parse_hex(value);
                }
            }
        }
    }
}

// ---------- Alacritty ----------

fn alacritty(text: &str, path: &Path, files: &dyn Files) -> Found {
    let mut f = Found::new(Source::Alacritty, path.to_path_buf());
    alacritty_toml(text, path, files, &mut f, 0);
    f
}

fn alacritty_toml(text: &str, path: &Path, files: &dyn Files, f: &mut Found, depth: u8) {
    let Ok(root) = text.parse::<toml::Table>() else {
        return;
    };
    let dir = path.parent().unwrap_or(Path::new("/"));
    // import 的檔案先讀，這個檔案的設定蓋過它們。
    let imports = root
        .get("general")
        .and_then(|g| g.get("import"))
        .or_else(|| root.get("import"))
        .and_then(|v| v.as_array());
    if depth < 4 {
        for p in imports.into_iter().flatten().filter_map(|v| v.as_str()) {
            let p = resolve(dir, p);
            if let Some(text) = files.read(&p) {
                alacritty_toml(&text, &p, files, f, depth + 1);
            }
        }
    }
    let get = |path: &[&str]| {
        let mut v = root.get(path[0])?;
        for k in &path[1..] {
            v = v.get(k)?;
        }
        Some(v)
    };
    let num = |v: &toml::Value| {
        v.as_float()
            .map(|f| f as f32)
            .or_else(|| v.as_integer().map(|i| i as f32))
    };
    if let Some(s) = get(&["font", "size"]).and_then(num) {
        f.font_size = Some(s);
    }
    if let Some(s) = get(&["font", "normal", "family"]).and_then(|v| v.as_str()) {
        f.font_family = Some(s.to_string());
    }
    if let Some(y) = get(&["font", "offset", "y"]).and_then(num) {
        let size = f.font_size.unwrap_or(11.25);
        f.line_height = line_height(y / size);
    }
    if let Some(n) = get(&["scrolling", "history"]).and_then(|v| v.as_integer())
        && (0..=1_000_000).contains(&n)
    {
        f.scrollback = Some(n as usize);
    }
    let hex = |p: &[&str]| get(p).and_then(|v| v.as_str()).and_then(parse_hex);
    if let Some(c) = hex(&["colors", "primary", "foreground"]) {
        f.colors.foreground = Some(c);
    }
    if let Some(c) = hex(&["colors", "primary", "background"]) {
        f.colors.background = Some(c);
    }
    if let Some(c) = hex(&["colors", "cursor", "cursor"]) {
        f.colors.cursor = Some(c);
    }
    if let Some(c) = hex(&["colors", "selection", "background"]) {
        f.colors.selection = Some(c);
    }
    const NAMES: [&str; 8] = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    for (base, group) in [(0, "normal"), (8, "bright")] {
        for (i, name) in NAMES.iter().enumerate() {
            if let Some(c) = hex(&["colors", group, name]) {
                f.colors.palette[base + i] = Some(c);
            }
        }
    }
    let shape = get(&["cursor", "style", "shape"])
        .or_else(|| get(&["cursor", "style"]))
        .and_then(|v| v.as_str());
    f.cursor = match shape.map(str::to_ascii_lowercase).as_deref() {
        Some("block") => Some(Cursor::Block),
        Some("beam") => Some(Cursor::Bar),
        Some("underline") => Some(Cursor::Underline),
        _ => f.cursor,
    };
    if let Some(v) = get(&["window", "option_as_alt"]).and_then(|v| v.as_str()) {
        f.option_as_alt = Some(v != "None");
    }
}

// ---------- iTerm2 ----------

fn iterm2(default: Option<&str>, xml: &str, path: &Path) -> Found {
    let mut f = Found::new(Source::ITerm2, path.to_path_buf());
    let Some(Plist::Array(profiles)) = parse_plist(xml) else {
        return f;
    };
    let profile = profiles
        .iter()
        .find(|p| default.is_some() && p.get("Guid").and_then(Plist::as_str) == default)
        .or(profiles.first());
    let Some(p) = profile else {
        return f;
    };
    if let Some(font) = p.get("Normal Font").and_then(Plist::as_str)
        && let Some((name, size)) = font.rsplit_once(' ')
    {
        f.font_postscript = Some(name.to_string());
        f.font_size = size.parse().ok();
    }
    if let Some(v) = p.get("Vertical Spacing").and_then(Plist::as_f64) {
        f.line_height = line_height(1.2 * (v as f32 - 1.0));
    }
    let unlimited = p.get("Unlimited Scrollback").and_then(Plist::as_bool) == Some(true);
    if !unlimited
        && let Some(n) = p.get("Scrollback Lines").and_then(Plist::as_f64)
        && (0.0..=1_000_000.0).contains(&n)
    {
        f.scrollback = Some(n as usize);
    }
    let color = |key: &str| p.get(key).and_then(Plist::as_color);
    f.colors.foreground = color("Foreground Color");
    f.colors.background = color("Background Color");
    f.colors.cursor = color("Cursor Color");
    f.colors.selection = color("Selection Color");
    for (i, slot) in f.colors.palette.iter_mut().enumerate() {
        *slot = color(&format!("Ansi {i} Color"));
    }
    f.cursor = match p
        .get("Cursor Type")
        .and_then(Plist::as_f64)
        .map(|v| v as i64)
    {
        Some(0) => Some(Cursor::Underline),
        Some(1) => Some(Cursor::Bar),
        Some(2) => Some(Cursor::Block),
        _ => None,
    };
    if let Some(v) = p.get("Option Key Sends").and_then(Plist::as_f64) {
        f.option_as_alt = Some(v as i64 != 0);
    }
    f.theme = p.get("Name").and_then(Plist::as_str).map(String::from);
    f
}

/// XML plist 的值（只認 iTerm2 描述檔用到的型別；其他的略過）。
#[derive(Debug, Clone, PartialEq)]
enum Plist {
    Dict(Vec<(String, Plist)>),
    Array(Vec<Plist>),
    Str(String),
    Num(f64),
    Bool(bool),
    Other,
}

impl Plist {
    fn get(&self, key: &str) -> Option<&Plist> {
        match self {
            Plist::Dict(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Plist::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            Plist::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Plist::Bool(b) => Some(*b),
            _ => None,
        }
    }
    /// `{Red Component, Green Component, Blue Component}`（0–1）→ 0xrrggbb。
    fn as_color(&self) -> Option<u32> {
        let c = |k: &str| {
            let v = self.get(k)?.as_f64()?;
            Some((v.clamp(0.0, 1.0) * 255.0).round() as u32)
        };
        Some(c("Red Component")? << 16 | c("Green Component")? << 8 | c("Blue Component")?)
    }
}

fn parse_plist(xml: &str) -> Option<Plist> {
    let mut tokens = XmlTokens { s: xml };
    // 跳過 <?xml?>、<!DOCTYPE>、<plist>。
    loop {
        match tokens.next()? {
            Tok::Open(t) if t != "plist" => return plist_value(&t, &mut tokens),
            _ => continue,
        }
    }
}

fn plist_value(tag: &str, t: &mut XmlTokens) -> Option<Plist> {
    Some(match tag {
        "dict" => {
            let mut kv = Vec::new();
            let mut key = None;
            loop {
                match t.next()? {
                    Tok::Close(c) if c == "dict" => break Plist::Dict(kv),
                    Tok::Open(k) if k == "key" => key = Some(t.text_until("key")?),
                    Tok::Open(other) => {
                        let v = plist_value(&other, t)?;
                        if let Some(k) = key.take() {
                            kv.push((k, v));
                        }
                    }
                    Tok::Empty(e) => {
                        if let Some(k) = key.take() {
                            kv.push((k, empty_value(&e)));
                        }
                    }
                    _ => {}
                }
            }
        }
        "array" => {
            let mut items = Vec::new();
            loop {
                match t.next()? {
                    Tok::Close(c) if c == "array" => break Plist::Array(items),
                    Tok::Open(other) => items.push(plist_value(&other, t)?),
                    Tok::Empty(e) => items.push(empty_value(&e)),
                    _ => {}
                }
            }
        }
        "string" => Plist::Str(t.text_until("string")?),
        "real" | "integer" => Plist::Num(t.text_until(tag)?.trim().parse().ok()?),
        other => {
            t.text_until(other)?;
            Plist::Other
        }
    })
}

fn empty_value(tag: &str) -> Plist {
    match tag {
        "true" => Plist::Bool(true),
        "false" => Plist::Bool(false),
        "string" => Plist::Str(String::new()),
        "dict" => Plist::Dict(Vec::new()),
        "array" => Plist::Array(Vec::new()),
        _ => Plist::Other,
    }
}

enum Tok {
    Open(String),
    Close(String),
    Empty(String),
    Text,
}

struct XmlTokens<'a> {
    s: &'a str,
}

impl XmlTokens<'_> {
    fn next(&mut self) -> Option<Tok> {
        let i = self.s.find('<')?;
        if i > 0 {
            self.s = &self.s[i..];
            return Some(Tok::Text);
        }
        let end = self.s.find('>')?;
        let inner = &self.s[1..end];
        self.s = &self.s[end + 1..];
        let name = |s: &str| {
            s.split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_string()
        };
        Some(if let Some(c) = inner.strip_prefix('/') {
            Tok::Close(name(c))
        } else if inner.starts_with('?') || inner.starts_with('!') {
            Tok::Text
        } else if inner.ends_with('/') {
            Tok::Empty(name(inner))
        } else {
            Tok::Open(name(inner))
        })
    }

    /// 讀到 `</tag>` 為止的文字（解開實體）。
    fn text_until(&mut self, tag: &str) -> Option<String> {
        let close = format!("</{tag}>");
        let i = self.s.find(&close)?;
        let text = self.s[..i]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        self.s = &self.s[i + close.len()..];
        Some(text)
    }
}

// ---------- WezTerm ----------

fn wezterm(text: &str, path: &Path) -> Found {
    let mut f = Found::new(Source::WezTerm, path.to_path_buf());
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("--") {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim().rsplit('.').next().unwrap_or_default().trim();
        let rhs = rhs.trim().trim_end_matches(',').trim();
        match key {
            "font_size" => f.font_size = rhs.parse().ok().filter(|v| *v > 0.0),
            "line_height" => {
                if let Ok(v) = rhs.parse::<f32>() {
                    f.line_height = line_height(1.2 * (v - 1.0));
                }
            }
            "scrollback_lines" => {
                f.scrollback = rhs.parse::<usize>().ok().filter(|v| *v <= 1_000_000)
            }
            "color_scheme" => f.theme = Some(unquote(rhs).to_string()),
            "font" => {
                // wezterm.font 'X'、wezterm.font("X")、wezterm.font_with_fallback { 'X', ... }
                if let Some(i) = rhs.find(['\'', '"']) {
                    let q = rhs.as_bytes()[i] as char;
                    if let Some(name) = rhs[i + 1..].split(q).next()
                        && !name.is_empty()
                    {
                        f.font_family = Some(name.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    f
}

// ---------- 其他工具 ----------

/// 看得出來你用了的工具：Plume 有對應的提醒。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Powerline 與 Nerd Font 的符號 Plume 會自己畫。
    Starship,
    Neovim,
    /// 自動建議的淡灰字（8 號色）在 Plume 的配色裡看得清楚。
    Autosuggestions,
}

pub fn tools(home: &Path, config_home: &Path) -> Vec<Tool> {
    tools_with(home, config_home, &Disk, &|p| p.exists())
}

pub fn tools_with(
    home: &Path,
    config_home: &Path,
    files: &dyn Files,
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<Tool> {
    let rc: String = [
        home.join(".zshrc"),
        home.join(".bashrc"),
        home.join(".bash_profile"),
        config_home.join("fish/config.fish"),
    ]
    .iter()
    .filter_map(|p| files.read(p))
    .collect::<Vec<_>>()
    .join("\n");
    let mut out = Vec::new();
    if rc.contains("starship init") || exists(&config_home.join("starship.toml")) {
        out.push(Tool::Starship);
    }
    if exists(&config_home.join("nvim")) {
        out.push(Tool::Neovim);
    }
    if rc.contains("zsh-autosuggestions") {
        out.push(Tool::Autosuggestions);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake(HashMap<PathBuf, String>, Option<(Option<String>, String)>);

    impl Files for Fake {
        fn read(&self, path: &Path) -> Option<String> {
            self.0.get(path).cloned()
        }
        fn iterm_profiles(&self, _: &Path) -> Option<(Option<String>, String)> {
            self.1.clone()
        }
    }

    fn fake(files: &[(&str, &str)]) -> Fake {
        Fake(
            files
                .iter()
                .map(|(p, t)| (PathBuf::from(p), t.to_string()))
                .collect(),
            None,
        )
    }

    const HOME: &str = "/h";
    const XDG: &str = "/h/.config";

    fn scan_fake(f: &Fake) -> Vec<Found> {
        scan_with(Path::new(HOME), Path::new(XDG), f)
    }

    #[test]
    fn hex_colors() {
        assert_eq!(parse_hex("#1e1e2e"), Some(0x1e1e2e));
        assert_eq!(parse_hex("1E1E2E"), Some(0x1e1e2e));
        assert_eq!(parse_hex("0x1e1e2e"), Some(0x1e1e2e));
        assert_eq!(parse_hex("'#abc'"), Some(0xaabbcc));
        assert_eq!(parse_hex("red"), None);
        assert_eq!(parse_hex("#12345"), None);
    }

    #[test]
    fn nothing_found() {
        assert!(scan_fake(&fake(&[])).is_empty());
        // 只有註解的設定檔不算。
        assert!(scan_fake(&fake(&[("/h/.config/ghostty/config", "# hi\n")])).is_empty());
    }

    #[test]
    fn ghostty_with_theme_and_included_file() {
        let f = fake(&[
            (
                "/h/.config/ghostty/config",
                "font-family = \"JetBrains Mono\"\nfont-family = Symbols Nerd Font\nfont-size = 14\n\
                 adjust-cell-height = 10%\ntheme = light:Plume Test,dark:Other\nbackground = 101010\n\
                 cursor-style = bar\nmacos-option-as-alt = left\nconfig-file = ?extra.conf\n",
            ),
            ("/h/.config/ghostty/extra.conf", "palette = 1=#ff0000\n"),
            (
                "/h/.config/ghostty/themes/Plume Test",
                "background = #202020\nforeground = #eeeeee\npalette = 1=#00ff00\npalette = 2=#00aa00\n",
            ),
        ]);
        let found = scan_fake(&f);
        assert_eq!(found.len(), 1);
        let g = &found[0];
        assert_eq!(g.source, Source::Ghostty);
        assert_eq!(g.font_family.as_deref(), Some("JetBrains Mono"));
        assert_eq!(g.font_size, Some(14.0));
        assert_eq!(g.line_height, Some(1.3));
        assert_eq!(g.theme.as_deref(), Some("Plume Test"));
        // 設定檔的顏色優先，主題補沒寫的。
        assert_eq!(g.colors.background, Some(0x101010));
        assert_eq!(g.colors.foreground, Some(0xeeeeee));
        assert_eq!(g.colors.palette[1], Some(0xff0000));
        assert_eq!(g.colors.palette[2], Some(0x00aa00));
        assert_eq!(g.cursor, Some(Cursor::Bar));
        assert_eq!(g.option_as_alt, Some(true));
        assert_eq!(
            g.items(),
            vec![
                Item::FontFamily,
                Item::FontSize,
                Item::LineHeight,
                Item::Colors
            ]
        );
    }

    #[test]
    fn kitty_with_include() {
        let f = fake(&[
            (
                "/h/.config/kitty/kitty.conf",
                "font_family      family=\"Fira Code\" style=Retina\nfont_size 13.5\n\
                 modify_font cell_height 125%\nscrollback_lines 5000\ncursor_shape beam\n\
                 include current-theme.conf\nmacos_option_as_alt no\n",
            ),
            (
                "/h/.config/kitty/current-theme.conf",
                "foreground #cdd6f4\nbackground #1e1e2e\ncursor #f5e0dc\nselection_background #585b70\ncolor0 #45475a\ncolor15 #a6adc8\n",
            ),
        ]);
        let k = &scan_fake(&f)[0];
        assert_eq!(k.source, Source::Kitty);
        assert_eq!(k.font_family.as_deref(), Some("Fira Code"));
        assert_eq!(k.font_size, Some(13.5));
        assert_eq!(k.line_height, Some(1.5));
        assert_eq!(k.scrollback, Some(5000));
        assert_eq!(k.colors.foreground, Some(0xcdd6f4));
        assert_eq!(k.colors.selection, Some(0x585b70));
        assert_eq!(k.colors.palette[0], Some(0x45475a));
        assert_eq!(k.colors.palette[15], Some(0xa6adc8));
        assert_eq!(k.cursor, Some(Cursor::Bar));
        assert_eq!(k.option_as_alt, Some(false));
    }

    #[test]
    fn alacritty_with_import() {
        let f = fake(&[
            (
                "/h/.config/alacritty/alacritty.toml",
                "[general]\nimport = [\"theme.toml\"]\n[font]\nsize = 12.0\n[font.normal]\nfamily = \"Hack\"\n\
                 [scrolling]\nhistory = 20000\n[colors.primary]\nbackground = \"0x000000\"\n\
                 [cursor.style]\nshape = \"Underline\"\n[window]\noption_as_alt = \"Both\"\n",
            ),
            (
                "/h/.config/alacritty/theme.toml",
                "[colors.primary]\nbackground = \"#111111\"\nforeground = \"#dddddd\"\n[colors.normal]\nred = \"#cc0000\"\n[colors.bright]\nwhite = \"#ffffff\"\n",
            ),
        ]);
        let a = &scan_fake(&f)[0];
        assert_eq!(a.source, Source::Alacritty);
        assert_eq!(a.font_family.as_deref(), Some("Hack"));
        assert_eq!(a.font_size, Some(12.0));
        assert_eq!(a.scrollback, Some(20000));
        assert_eq!(a.colors.background, Some(0x000000));
        assert_eq!(a.colors.foreground, Some(0xdddddd));
        assert_eq!(a.colors.palette[1], Some(0xcc0000));
        assert_eq!(a.colors.palette[15], Some(0xffffff));
        assert_eq!(a.cursor, Some(Cursor::Underline));
        assert_eq!(a.option_as_alt, Some(true));
    }

    #[test]
    fn iterm2_default_profile() {
        let color = |r: f64, g: f64, b: f64| {
            format!(
                "<dict><key>Color Space</key><string>sRGB</string><key>Red Component</key><real>{r}</real>\
                 <key>Green Component</key><real>{g}</real><key>Blue Component</key><real>{b}</real></dict>"
            )
        };
        let xml = format!(
            "<?xml version=\"1.0\"?><!DOCTYPE plist><plist version=\"1.0\"><array>\
             <dict><key>Guid</key><string>A</string><key>Name</key><string>Other</string>\
             <key>Normal Font</key><string>Menlo-Regular 11</string></dict>\
             <dict><key>Guid</key><string>B</string><key>Name</key><string>Work &amp; Play</string>\
             <key>Normal Font</key><string>JetBrainsMono-Regular 15</string>\
             <key>Vertical Spacing</key><real>1.25</real><key>Scrollback Lines</key><integer>3000</integer>\
             <key>Unlimited Scrollback</key><false/><key>Cursor Type</key><integer>2</integer>\
             <key>Option Key Sends</key><integer>2</integer><key>Background Image</key><data>AAAA</data>\
             <key>Foreground Color</key>{}<key>Ansi 1 Color</key>{}<key>Tags</key><array/></dict>\
             </array></plist>",
            color(1.0, 1.0, 1.0),
            color(0.8, 0.0, 0.0)
        );
        let f = Fake(HashMap::new(), Some((Some("B".into()), xml)));
        let i = &scan_fake(&f)[0];
        assert_eq!(i.source, Source::ITerm2);
        assert_eq!(i.theme.as_deref(), Some("Work & Play"));
        assert_eq!(i.font_postscript.as_deref(), Some("JetBrainsMono-Regular"));
        assert_eq!(i.font_family, None);
        assert_eq!(i.font_size, Some(15.0));
        assert_eq!(i.line_height, Some(1.5));
        assert_eq!(i.scrollback, Some(3000));
        assert_eq!(i.colors.foreground, Some(0xffffff));
        assert_eq!(i.colors.palette[1], Some(0xcc0000));
        assert_eq!(i.cursor, Some(Cursor::Block));
        assert_eq!(i.option_as_alt, Some(true));
    }

    #[test]
    fn wezterm_simple_assignments() {
        let f = fake(&[(
            "/h/.wezterm.lua",
            "local wezterm = require 'wezterm'\nlocal config = wezterm.config_builder()\n\
             -- config.font_size = 99\nconfig.font = wezterm.font('Iosevka Term')\nconfig.font_size = 16.0\n\
             config.line_height = 1.1\nconfig.color_scheme = 'Tokyo Night'\nreturn config\n",
        )]);
        let w = &scan_fake(&f)[0];
        assert_eq!(w.source, Source::WezTerm);
        assert_eq!(w.font_family.as_deref(), Some("Iosevka Term"));
        assert_eq!(w.font_size, Some(16.0));
        assert_eq!(w.line_height, Some(1.3));
        assert_eq!(w.theme.as_deref(), Some("Tokyo Night"));
        assert!(w.colors.is_empty());
    }

    /// 選了的項目寫成設定檔的修改；寫完再讀回來是一樣的值。
    #[test]
    fn changes_round_trip_through_the_config_file() {
        let f = fake(&[(
            "/h/.config/kitty/kitty.conf",
            "font_family Fira Code\nfont_size 14\nforeground #cdd6f4\nbackground #1e1e2e\ncolor1 #f38ba8\n",
        )]);
        let k = &scan_fake(&f)[0];
        let all = k.items();
        let text = crate::edit_text("", &k.changes(&all)).unwrap();
        let loaded = crate::parse(&text);
        assert!(loaded.warnings.is_empty(), "{:?}\n{text}", loaded.warnings);
        let c = loaded.config;
        assert_eq!(c.font.family, "Fira Code");
        assert_eq!(c.font.size, 14.0);
        assert_eq!(c.terminal.theme, Some(crate::ThemeName::Imported));
        let colors = c.colors.expect("colors");
        assert_eq!(colors.foreground, Some(0xcdd6f4));
        assert_eq!(colors.palette[1], Some(0xf38ba8));
        assert_eq!(colors.palette[2], None);
        // 只選字級：不動配色。
        let text = crate::edit_text("", &k.changes(&[Item::FontSize])).unwrap();
        assert_eq!(crate::parse(&text).config.colors, None);
    }

    #[test]
    fn tools_from_rc_files() {
        let f = fake(&[(
            "/h/.zshrc",
            "eval \"$(starship init zsh)\"\nsource ~/.zsh/zsh-autosuggestions/zsh-autosuggestions.zsh\n",
        )]);
        let t = tools_with(Path::new(HOME), Path::new(XDG), &f, &|p| {
            p == Path::new("/h/.config/nvim")
        });
        assert_eq!(t, vec![Tool::Starship, Tool::Neovim, Tool::Autosuggestions]);
    }
}

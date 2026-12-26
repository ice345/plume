//! 從設定介面改設定檔：只動改到的那幾項，使用者的註解、排版與其他設定原封不動。
//!
//! 設定檔不是合法的 TOML 時不寫（不能把使用者寫到一半的東西蓋掉）。寫到暫存檔再改名。

use plume_i18n::t;
use std::path::Path;

use toml_edit::{DocumentMut, Item, Table, value};

/// 要寫進去的值。
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Float(f64),
    Bool(bool),
    /// 拿掉這一項（回到預設值）。
    Remove,
}

/// 一項修改：`[section] key = value`。
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub section: &'static str,
    pub key: &'static str,
    pub value: Value,
}

impl Change {
    pub fn new(section: &'static str, key: &'static str, value: Value) -> Self {
        Self {
            section,
            key,
            value,
        }
    }
}

/// 把修改套到設定檔的內容上。
pub fn edit_text(text: &str, changes: &[Change]) -> Result<String, String> {
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| t!("cfg-edit-bad-toml", e = e.message()))?;
    // 只有註解的檔案（例如範本）：toml_edit 把註解當成文件的結尾，新的區段會插到它前面。
    // 先拿出來，改完放回最前面。
    let lead = if doc.as_table().is_empty() {
        let t = doc.trailing().as_str().unwrap_or_default().to_owned();
        doc.set_trailing("");
        t
    } else {
        String::new()
    };
    for c in changes {
        let section = doc
            .entry(c.section)
            .or_insert_with(|| Item::Table(Table::new()));
        let Some(table) = section.as_table_like_mut() else {
            return Err(t!("cfg-edit-not-section", section = c.section.to_string()));
        };
        match &c.value {
            Value::Remove => {
                table.remove(c.key);
            }
            v => {
                let item = match v {
                    Value::Str(s) => value(s.as_str()),
                    // 整數就寫成整數（13 而不是 13.0）。
                    Value::Float(f) if f.fract() == 0.0 && f.abs() < 1e9 => value(*f as i64),
                    Value::Float(f) => value(*f),
                    Value::Bool(b) => value(*b),
                    Value::Remove => unreachable!(),
                };
                match table.get_mut(c.key) {
                    // 保留原本那一行的行尾註解。
                    Some(Item::Value(old)) => {
                        let decor = old.decor().clone();
                        let Item::Value(mut new) = item else {
                            unreachable!()
                        };
                        *new.decor_mut() = decor;
                        *old = new;
                    }
                    _ => {
                        table.insert(c.key, item);
                    }
                }
            }
        }
    }
    let body = doc.to_string();
    if lead.is_empty() || body.is_empty() {
        return Ok(lead + &body);
    }
    let gap = if lead.ends_with("\n\n") {
        ""
    } else if lead.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    Ok(format!("{lead}{gap}{body}"))
}

/// 新的設定檔：每一項都是註解，寫出可以改什麼。
pub const TEMPLATE: &str = "\
# Plume 的設定：存檔後一秒內套用；每一項都可以省略（拿掉就回到預設值）。
# 寫錯的項目會顯示在視窗底部。
#
# [ui]
# light = \"day\"           # 介面光線：day（白天）、night（夜）、auto（跟著系統的深淺色）
# sound = false           # 聲音：等你輕叩、交接做完合上（每 10 秒最多兩聲）
# menu_bar = true         # 選單列的羽毛：有人等你時加粉點，點開是等你的清單（macOS）
# language = \"auto\"       # 介面語言：auto（跟著系統）、zh-TW、en
#
# [font]
# family = \"Menlo\"
# size = 13
# line_height = 1.2
# fallback = [\"Symbols Nerd Font Mono\", \"PingFang TC\"]
# ligatures = true        # 連字（例如 JetBrains Mono 的 ->、!=）
#
# [terminal]
# theme = \"auto\"          # 跟著介面光線；或 \"plume-light\"、\"plume-afternoon\"、\"plume-dark\"
# scrollback = 10000
# option_as_alt = true    # Option 當 Alt；false：Option 打特殊字元（ø、é、@…）
# clipboard_write = true  # 程式可以寫剪貼簿（OSC 52）
#
# [keys]
# \"cmd-shift-c\" = \"terminal::Copy\"
# \"cmd-a\" = \"\"            # 空字串：取消這個預設鍵位

";

/// 英文介面時寫的範本（同樣的項目）。
pub const TEMPLATE_EN: &str = "\
# Plume settings: applied within a second of saving. Every item is optional
# (remove it to go back to the default). Mistakes are shown at the bottom of the window.
#
# [ui]
# light = \"day\"           # interface light: day, night, or auto (follow the system appearance)
# sound = false           # sounds: a soft tap when an agent needs you, a close when a handoff is done (at most two per 10 s)
# menu_bar = true         # the feather in the menu bar: a pink dot when an agent needs you; click for the inbox (macOS)
# language = \"auto\"       # interface language: auto (follow the system), zh-TW, en
#
# [font]
# family = \"Menlo\"
# size = 13
# line_height = 1.2
# fallback = [\"Symbols Nerd Font Mono\", \"PingFang TC\"]
# ligatures = true        # ligatures (for example -> and != in JetBrains Mono)
#
# [terminal]
# theme = \"auto\"          # follow the interface light; or \"plume-light\", \"plume-afternoon\", \"plume-dark\"
# scrollback = 10000
# option_as_alt = true    # Option acts as Alt; false: Option types characters (ø, é, @…)
# clipboard_write = true  # programs may write the clipboard (OSC 52)
#
# [keys]
# \"cmd-shift-c\" = \"terminal::Copy\"
# \"cmd-a\" = \"\"            # empty string: remove this default binding
";

/// 新設定檔的範本：照目前的介面語言。
pub fn template() -> &'static str {
    match plume_i18n::language() {
        plume_i18n::Lang::En => TEMPLATE_EN,
        _ => TEMPLATE,
    }
}

/// 設定檔不存在就寫一份範本；回傳它的內容。
pub fn ensure(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| {
                    t!(
                        "cfg-cant-create",
                        path = dir.display().to_string(),
                        e = e.to_string()
                    )
                })?;
            }
            std::fs::write(path, template()).map_err(|e| {
                t!(
                    "cfg-cant-write",
                    path = path.display().to_string(),
                    e = e.to_string()
                )
            })?;
            Ok(template().into())
        }
        Err(e) => Err(t!(
            "cfg-cant-read",
            path = path.display().to_string(),
            e = e.to_string()
        )),
    }
}

/// 改設定檔（不存在就從範本開始）。
pub fn write(path: &Path, changes: &[Change]) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => template().into(),
        Err(e) => {
            return Err(t!(
                "cfg-cant-read",
                path = path.display().to_string(),
                e = e.to_string()
            ));
        }
    };
    let new = edit_text(&text, changes)?;
    if new == text {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| {
            t!(
                "cfg-cant-create",
                path = dir.display().to_string(),
                e = e.to_string()
            )
        })?;
    }
    let tmp = path.with_extension("toml.plume-tmp");
    std::fs::write(&tmp, new).map_err(|e| {
        t!(
            "cfg-cant-write",
            path = tmp.display().to_string(),
            e = e.to_string()
        )
    })?;
    std::fs::rename(&tmp, path).map_err(|e| {
        t!(
            "cfg-cant-write",
            path = path.display().to_string(),
            e = e.to_string()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_comments_and_other_settings() {
        let text = "\
# 我的設定
[ui]
light = \"morning\"   # 早上用

[font]
family = \"JetBrains Mono\"
size = 13

[keys]
\"cmd-a\" = \"\"
";
        let out = edit_text(
            text,
            &[
                Change::new("ui", "light", Value::Str("night".into())),
                Change::new("font", "size", Value::Float(15.0)),
                Change::new("terminal", "theme", Value::Str("plume-dark".into())),
            ],
        )
        .unwrap();
        assert!(
            out.starts_with("# 我的設定\n[ui]\nlight = \"night\"   # 早上用\n"),
            "{out}"
        );
        assert!(
            out.contains("family = \"JetBrains Mono\"\nsize = 15\n"),
            "{out}"
        );
        assert!(out.contains("\"cmd-a\" = \"\""), "{out}");
        assert!(out.contains("[terminal]\ntheme = \"plume-dark\""), "{out}");
        // 讀回來就是改過的值。
        let loaded = crate::parse(&out);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.config.font.size, 15.0);
        assert_eq!(loaded.config.ui.light, plume_theme::Light::Night);
    }

    #[test]
    fn removes_and_creates() {
        let out = edit_text(
            "",
            &[Change::new("ui", "light", Value::Str("night".into()))],
        )
        .unwrap();
        assert_eq!(out, "[ui]\nlight = \"night\"\n");
        let out = edit_text(&out, &[Change::new("ui", "light", Value::Remove)]).unwrap();
        assert_eq!(crate::parse(&out).config, crate::Config::default());
        let out = edit_text(
            "[font]\nsize = 13\n",
            &[Change::new("font", "size", Value::Float(13.5))],
        )
        .unwrap();
        assert_eq!(out, "[font]\nsize = 13.5\n");
    }

    #[test]
    fn refuses_broken_files() {
        let e = edit_text(
            "[ui\nlight = 1",
            &[Change::new("ui", "light", Value::Str("night".into()))],
        )
        .unwrap_err();
        assert!(e.contains("沒有改動"), "{e}");
        let e = edit_text(
            "ui = 3\n",
            &[Change::new("ui", "light", Value::Str("night".into()))],
        )
        .unwrap_err();
        assert!(e.contains("不是一個區段"), "{e}");
    }

    #[test]
    fn writes_files() {
        let dir = std::env::temp_dir().join(format!("plume-config-edit-{}", std::process::id()));
        let path = dir.join("sub/config.toml");
        write(&path, &[Change::new("font", "size", Value::Float(14.0))]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with(TEMPLATE) && text.ends_with("[font]\nsize = 14\n"),
            "{text}"
        );
        // 範本本身就是合法、全部預設的設定。
        let loaded = crate::parse(TEMPLATE);
        assert!(loaded.warnings.is_empty() && loaded.config == crate::Config::default());
        assert_eq!(ensure(&path).unwrap(), text);
        std::fs::write(&path, "[font\n").unwrap();
        assert!(write(&path, &[Change::new("font", "size", Value::Float(15.0))]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[font\n");
        let _ = std::fs::remove_dir_all(dir);
    }
}

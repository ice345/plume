//! 介面文字的多語（Fluent，<https://projectfluent.org>）。
//!
//! 每種語言一個 `locales/<語言>/plume.ftl`，編譯時嵌進執行檔。程式裡用 [`t!`]：
//!
//! ```
//! use plume_i18n::t;
//! plume_i18n::set_language(plume_i18n::Lang::En);
//! assert_eq!(t!("state-needs-you"), "Needs you");
//! assert_eq!(t!("running-count", n = 3), "3 working");
//! assert_eq!(t!("files-count", n = 1), "1 file");
//! ```
//!
//! 語言是整個程序共用的（[`set_language`]）；介面在換語言後重畫一次就好。
//! 找不到的鍵退回英文，再找不到就直接顯示鍵名（測試會抓到）。
//!
//! 加一種語言：加一個 `.ftl`、在 [`Lang`] 加一項。英文的複數用 Fluent 的選擇式
//! （`{ $n -> [one] … *[other] … }`），中文不分單複數。

use std::sync::{OnceLock, RwLock};

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use unic_langid::LanguageIdentifier;

/// 介面語言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Lang {
    /// 繁體中文（台灣）。
    #[default]
    ZhTw,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::ZhTw, Lang::En];

    /// 設定檔與 BCP 47 的寫法：`zh-TW`、`en`。
    pub fn code(self) -> &'static str {
        match self {
            Lang::ZhTw => "zh-TW",
            Lang::En => "en",
        }
    }

    /// 用那個語言自己的寫法顯示的名稱（選單裡不跟著介面語言變）。
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::ZhTw => "繁體中文",
            Lang::En => "English",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Lang::ZhTw => include_str!("../locales/zh-TW/plume.ftl"),
            Lang::En => include_str!("../locales/en/plume.ftl"),
        }
    }

    /// 設定檔裡的值：`zh-TW`、`en`（大小寫、底線都可以）。
    pub fn from_code(code: &str) -> Option<Lang> {
        let c = code.trim().replace('_', "-").to_ascii_lowercase();
        match c.as_str() {
            "zh-tw" | "zh-hant" | "zh-hk" | "zh-mo" | "zh" => Some(Lang::ZhTw),
            "en" | "en-us" | "en-gb" => Some(Lang::En),
            _ => None,
        }
    }

    /// 從系統偏好的語言（依序，例如 macOS 的 `["zh-Hant-TW", "en-US"]`）選一個 Plume 有的。
    /// 中文（不分簡繁，Beta 還沒有簡體）用繁體中文；有英文就用英文；都沒有時用英文。
    pub fn pick(preferred: &[String]) -> Lang {
        for p in preferred {
            let p = p.to_ascii_lowercase().replace('_', "-");
            if p == "zh" || p.starts_with("zh-") {
                return Lang::ZhTw;
            }
            if p == "en" || p.starts_with("en-") {
                return Lang::En;
            }
        }
        Lang::En
    }
}

type Bundle = FluentBundle<FluentResource>;

fn bundle(lang: Lang) -> &'static Bundle {
    static BUNDLES: OnceLock<Vec<Bundle>> = OnceLock::new();
    let all = BUNDLES.get_or_init(|| {
        Lang::ALL
            .iter()
            .map(|&l| {
                let id: LanguageIdentifier = l.code().parse().expect("語言代碼");
                let mut b = FluentBundle::new_concurrent(vec![id]);
                // Fluent 預設在插入的值前後加上 Unicode 的方向隔離字元；介面只有左到右的文字，不要。
                b.set_use_isolating(false);
                let res = FluentResource::try_new(l.source().to_string())
                    .unwrap_or_else(|(_, e)| panic!("{} 的 plume.ftl 有語法錯誤：{e:?}", l.code()));
                b.add_resource(res).expect("plume.ftl 有重複的鍵");
                b
            })
            .collect()
    });
    &all[Lang::ALL.iter().position(|&l| l == lang).unwrap_or(0)]
}

static CURRENT: RwLock<Lang> = RwLock::new(Lang::ZhTw);

/// 要用的語言：`PLUME_LANG`（測試、截圖用）＞設定檔的 `ui.language`（`config`）＞系統偏好的語言。
pub fn resolve(config: Option<Lang>) -> Lang {
    if let Some(l) = std::env::var("PLUME_LANG")
        .ok()
        .and_then(|v| Lang::from_code(&v))
    {
        return l;
    }
    config.unwrap_or_else(|| Lang::pick(&system_languages()))
}

/// 命令列用的語言：`PLUME_LANG`＞設定檔＞終端機的 `LC_ALL`、`LC_MESSAGES`、`LANG`＞系統偏好的語言。
pub fn resolve_cli(config: Option<Lang>) -> Lang {
    if let Some(l) = std::env::var("PLUME_LANG")
        .ok()
        .and_then(|v| Lang::from_code(&v))
    {
        return l;
    }
    if let Some(l) = config {
        return l;
    }
    let env = env_languages();
    if env.is_empty() {
        Lang::pick(&system_languages())
    } else {
        Lang::pick(&env)
    }
}

/// 環境變數裡的語言（`zh_TW.UTF-8` → `zh_TW`）；`C`、`POSIX` 不算。
fn env_languages() -> Vec<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| !v.is_empty() && v != "C" && v != "POSIX" && !v.starts_with("C."))
        .map(|v| v.split('.').next().unwrap_or_default().to_string())
        .collect()
}

/// 系統偏好的語言，依序（macOS：系統設定 → 一般 → 語言與地區）。只讀一次：
/// Plume 之後會為了標點的字形改自己程序裡的清單（plume-app 的 `lang::prefer_glyphs`），再讀就不是使用者的了。
#[cfg(target_os = "macos")]
pub fn system_languages() -> Vec<String> {
    static LIST: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        objc2_foundation::NSLocale::preferredLanguages()
            .iter()
            .map(|s| s.to_string())
            .collect()
    })
    .clone()
}

/// 系統偏好的語言：`LC_ALL`、`LC_MESSAGES`、`LANG`。
#[cfg(not(target_os = "macos"))]
pub fn system_languages() -> Vec<String> {
    env_languages()
}

/// 換介面語言（整個程序）。
pub fn set_language(lang: Lang) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = lang;
}

pub fn language() -> Lang {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// [`t!`] 的參數值。
#[derive(Debug, Clone)]
pub enum Arg {
    Str(String),
    Num(f64),
}

macro_rules! num_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Arg {
            fn from(v: $t) -> Self {
                Arg::Num(v as f64)
            }
        }
    )*};
}
num_from!(u8, u16, u32, u64, usize, i32, i64, f32, f64);

impl From<&str> for Arg {
    fn from(v: &str) -> Self {
        Arg::Str(v.to_string())
    }
}

impl From<String> for Arg {
    fn from(v: String) -> Self {
        Arg::Str(v)
    }
}

impl From<&String> for Arg {
    fn from(v: &String) -> Self {
        Arg::Str(v.clone())
    }
}

/// 照目前的語言取一段文字。用 [`t!`] 比較方便。
pub fn tr(key: &str, args: &[(&str, Arg)]) -> String {
    tr_in(language(), key, args)
}

/// 照指定的語言取一段文字（測試、或要固定語言的地方）。
pub fn tr_in(lang: Lang, key: &str, args: &[(&str, Arg)]) -> String {
    let mut fargs = FluentArgs::new();
    for (name, v) in args {
        match v {
            Arg::Str(s) => fargs.set(*name, FluentValue::from(s.as_str())),
            Arg::Num(n) => fargs.set(*name, FluentValue::from(*n)),
        }
    }
    let fargs = (!args.is_empty()).then_some(&fargs);
    for l in [lang, Lang::En] {
        let b = bundle(l);
        if let Some(pattern) = b.get_message(key).and_then(|m| m.value()) {
            let mut errors = Vec::new();
            return b.format_pattern(pattern, fargs, &mut errors).into_owned();
        }
    }
    key.to_string()
}

/// 介面文字：`t!("鍵")`、`t!("鍵", 名稱 = 值, …)`。
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::tr($key, &[])
    };
    ($key:literal, $($name:ident = $val:expr),+ $(,)?) => {
        $crate::tr($key, &[$((stringify!($name), $crate::Arg::from($val))),+])
    };
}

/// 每種語言有哪些鍵（給測試檢查兩邊一致）。
pub fn keys(lang: Lang) -> Vec<String> {
    let res = FluentResource::try_new(lang.source().to_string()).unwrap_or_else(|(r, _)| r);
    res.entries()
        .filter_map(|e| match e {
            fluent_syntax::ast::Entry::Message(m) => Some(m.id.name.to_string()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 兩種語言的鍵一樣（缺了就會退回英文，或顯示鍵名）。
    #[test]
    fn every_language_has_every_key() {
        let zh = keys(Lang::ZhTw);
        let en = keys(Lang::En);
        let missing: Vec<_> = zh.iter().filter(|k| !en.contains(k)).collect();
        let extra: Vec<_> = en.iter().filter(|k| !zh.contains(k)).collect();
        assert!(missing.is_empty(), "英文缺：{missing:?}");
        assert!(extra.is_empty(), "英文多：{extra:?}");
        let mut sorted = zh.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), zh.len(), "有重複的鍵");
    }

    /// 每一句都排得出來（語法錯誤在建立時就 panic）。
    #[test]
    fn every_message_formats() {
        for lang in Lang::ALL {
            for k in keys(lang) {
                let s = tr_in(lang, &k, &[]);
                assert!(
                    !s.is_empty() || k == "never",
                    "{} 的 {k} 是空的",
                    lang.code()
                );
            }
        }
    }

    /// 程式裡用到的鍵都在，`.ftl` 裡的鍵都有人用（找 crates 底下所有 .rs 的字串）。
    #[test]
    fn keys_in_code_exist_and_every_key_is_used() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut sources = String::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name()
                        .is_some_and(|n| n != "target" && n != "locales")
                    {
                        stack.push(p);
                    }
                } else if p.extension().is_some_and(|x| x == "rs") {
                    sources.push_str(&std::fs::read_to_string(&p).unwrap());
                }
            }
        }
        let have = keys(Lang::ZhTw);
        // t!("鍵"…)
        let mut used = Vec::new();
        let is_key = |k: &str| {
            !k.is_empty()
                && k.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        for (i, _) in sources.match_indices("t!(") {
            // format!(、print! 之類不算：t! 前面不是識別字的一部分。
            let before = sources[..i].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let rest = sources[i + 3..].trim_start();
            if let Some(rest) = rest.strip_prefix('"')
                && let Some(end) = rest.find('"')
                && is_key(&rest[..end])
            {
                used.push(rest[..end].to_string());
            }
        }
        let missing: Vec<_> = used.iter().filter(|k| !have.contains(k)).collect();
        assert!(missing.is_empty(), "程式用到、.ftl 沒有：{missing:?}");
        let unused: Vec<_> = have
            .iter()
            .filter(|k| !sources.contains(&format!("\"{k}\"")))
            .collect();
        assert!(unused.is_empty(), ".ftl 有、程式沒用到：{unused:?}");
    }

    /// plume-ipc 靠這兩個字樣認出協議版本不符（`MISMATCH`）。
    #[test]
    fn protocol_mismatch_keeps_its_marker() {
        assert!(tr_in(Lang::ZhTw, "d-protocol", &[]).contains("協議版本不符"));
        assert!(tr_in(Lang::En, "d-protocol", &[]).contains("Protocol mismatch"));
    }

    #[test]
    fn plurals_and_fallbacks() {
        let n = |k: &str, v: usize| tr_in(Lang::En, k, &[("n", Arg::from(v))]);
        assert_eq!(n("files-count", 1), "1 file");
        assert_eq!(n("files-count", 3), "3 files");
        assert_eq!(
            tr_in(Lang::ZhTw, "files-count", &[("n", Arg::from(3))]),
            "3 個檔案"
        );
        assert_eq!(tr_in(Lang::En, "no-such-key", &[]), "no-such-key");
        assert_eq!(
            tr_in(Lang::En, "hint-resume", &[("name", Arg::from("codex"))]),
            " · Enter resumes codex"
        );
    }

    #[test]
    fn picks_from_system_languages() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Lang::pick(&v(&["zh-Hant-TW", "en-US"])), Lang::ZhTw);
        assert_eq!(Lang::pick(&v(&["en-US", "zh-Hans-US"])), Lang::En);
        assert_eq!(Lang::pick(&v(&["ja-JP", "zh-Hant"])), Lang::ZhTw);
        assert_eq!(Lang::pick(&v(&["fr-FR"])), Lang::En);
        assert_eq!(Lang::from_code("zh_TW"), Some(Lang::ZhTw));
        assert_eq!(Lang::from_code("EN"), Some(Lang::En));
        assert_eq!(Lang::from_code("klingon"), None);
    }
}

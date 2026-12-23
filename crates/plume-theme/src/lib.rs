//! 介面主題：白天、夜。
//!
//! 色票、間距、圓角與動效都在 `tokens.rs`，由 `cargo xtask tokens`
//! 從 bluebird 設計 skill（`resolve.mjs --json`）生成。**不要手改**：要調整就改 xtask 裡的
//! state，再重新生成；`cargo xtask tokens --check` 檢查有沒有漂移。
//!
//! 字體不在生成範圍：skill 給的是網頁字體堆疊（含 macOS 沒內建的字型），
//! 原生 app 用 [`fonts`] 手動對應到系統字型。
//!
//! 這裡不依賴 GPUI：顏色是 `0xRRGGBB` 與透明度，轉換交給 `plume-kit`。
//! 終端主題（Plume Light / Dark）與介面主題分開：介面光線不影響終端，只有「夜」配 Plume Dark。

mod tokens;

pub use tokens::{DAY, MOTION, NIGHT, SHAPE, SOURCE, SPACING};

/// `0xRRGGBB`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

impl Rgb {
    pub const fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }
    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }
    pub const fn b(self) -> u8 {
        self.0 as u8
    }
    pub const fn alpha(self, alpha: f32) -> Tint {
        Tint { rgb: self, alpha }
    }
}

/// 帶透明度的顏色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub rgb: Rgb,
    pub alpha: f32,
}

/// 介面的語義色（bluebird roles）。文字角色對各自的底色都通過 4.5:1，`line_control` 通過 3:1；
/// 標成裝飾的顏色不承載文字或意義。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// 底：白紙。
    pub surface_paper: Rgb,
    /// 浮在紙上的面板（白天和紙一樣白）。
    pub surface_card: Rgb,
    /// 玻璃後面：只看、不動手的東西（沒有焦點的終端、過去的紀錄、引用的程式碼）。能打字、能按的地方不用。
    pub surface_glass: Rgb,
    pub surface_mist: Rgb,
    /// 髮絲分隔線（裝飾）。
    pub line_hair: Rgb,
    /// 譜線、鉛筆線（裝飾）。
    pub line_strong: Rgb,
    /// 控制項邊框：非文字元素 ≥ 3:1。
    pub line_control: Rgb,
    pub ink_body: Rgb,
    pub ink_muted: Rgb,
    pub ink_soft: Rgb,
    /// 主聲部（藍）：重點、焦點、「此刻」。
    pub voice_a: Rgb,
    /// 天空藍（裝飾）。
    pub voice_a_sky: Rgb,
    /// 主聲部的淡底。
    pub voice_a_wash: Rgb,
    /// 第二聲部（粉）：少量點綴。
    pub voice_b: Rgb,
    pub voice_b_wash: Rgb,
    /// 花（裝飾）。
    pub voice_b_blossom: Rgb,
    pub data_1: Rgb,
    pub data_2: Rgb,
    pub state_error: Rgb,
}

/// 一組光線的 tokens。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiTokens {
    pub name: &'static str,
    /// 給人看的名字：白天、夜。
    pub label: &'static str,
    /// 生成時用的 bluebird state。
    pub state: &'static str,
    pub dark: bool,
    pub color: Palette,
}

/// 間距（px）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    pub s1: f32,
    pub s2: f32,
    pub s3: f32,
    pub s4: f32,
    pub section: f32,
    pub line_gap: f32,
}

/// 圓角與線寬（px）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub radius_mark: f32,
    pub radius_control: f32,
    pub radius_card: f32,
    pub radius_panel: f32,
    pub radius_pill: f32,
    pub stroke_1: f32,
    pub stroke_2: f32,
}

/// 動效時長（毫秒）與緩動曲線（cubic-bezier 的四個控制值）。
/// 系統開了「減少動態效果」時一律用 0。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub fast_ms: u32,
    pub base_ms: u32,
    pub slow_ms: u32,
    pub ease: [f32; 4],
}

/// 介面光線。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Light {
    #[default]
    Day,
    Night,
}

impl Light {
    pub const ALL: [Light; 2] = [Light::Day, Light::Night];

    pub fn tokens(self) -> &'static UiTokens {
        match self {
            Light::Day => &DAY,
            Light::Night => &NIGHT,
        }
    }

    /// 設定檔裡的名字：day、night。
    pub fn name(self) -> &'static str {
        self.tokens().name
    }

    /// 舊的設定檔寫 morning、afternoon：都是白天。
    pub fn from_name(name: &str) -> Option<Light> {
        match name {
            "morning" | "afternoon" => Some(Light::Day),
            _ => Light::ALL.into_iter().find(|l| l.name() == name),
        }
    }

    /// 這個光線預設搭配的終端主題是不是深色：只有「夜」是。
    pub fn dark_terminal(self) -> bool {
        self.tokens().dark
    }
}

/// 字體：bluebird 字體組 D（只用系統字型）——標題用宋體（明朝），內文用系統的黑體。
pub mod fonts {
    /// 介面文字：系統 UI 字體；中文是蘋方。
    pub const SANS: &str = ".SystemUIFont";
    pub const SANS_FALLBACK: &[&str] = &[
        "PingFang TC",
        "Hiragino Sans",
        "Microsoft JhengHei UI",
        "Segoe UI",
    ];
    /// 標題、按鈕上的字、欄位名稱、數字：宋體，放寬字距（`plume_kit::tracked`）。
    /// macOS 內建，繁體字齊全（Big5 一、二級都有）；冬青明朝缺「值、啟、查」。
    pub const DISPLAY: &str = if cfg!(windows) {
        "PMingLiU"
    } else {
        "Songti TC"
    };
    /// 路徑、命令、程式碼。
    pub const MONO: &str = "Menlo";
    pub const MONO_FALLBACK: &[&str] = &["SF Mono", "Consolas", "PingFang TC"];
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG 相對亮度與對比度：生成時 resolve.mjs 已檢查過，這裡再驗一次生成檔沒有寫壞。
    fn luminance(c: Rgb) -> f64 {
        let lin = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_roles_are_readable_on_every_surface() {
        for light in Light::ALL {
            let c = light.tokens().color;
            for ink in [
                c.ink_body,
                c.ink_muted,
                c.ink_soft,
                c.voice_a,
                c.voice_b,
                c.state_error,
            ] {
                for bg in [c.surface_paper, c.surface_card, c.surface_glass] {
                    let r = contrast(ink, bg);
                    assert!(r >= 4.5, "{}: {ink:?} on {bg:?} = {r:.2}", light.name());
                }
            }
            for bg in [c.surface_paper, c.surface_card] {
                let r = contrast(c.line_control, bg);
                assert!(
                    r >= 3.0,
                    "{}: line_control on {bg:?} = {r:.2}",
                    light.name()
                );
            }
        }
    }

    #[test]
    fn names_round_trip() {
        for l in Light::ALL {
            assert_eq!(Light::from_name(l.name()), Some(l));
        }
        for old in ["morning", "afternoon"] {
            assert_eq!(Light::from_name(old), Some(Light::Day), "old config files");
        }
        assert_eq!(Light::from_name("noon"), None);
        assert!(Light::Night.dark_terminal());
        assert!(!Light::Day.dark_terminal());
    }
}

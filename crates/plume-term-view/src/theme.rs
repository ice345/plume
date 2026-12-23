//! 終端主題：與介面主題（白天／夜）獨立，預設跟著介面。數值見 PROPOSAL §3.9。

use gpui::{Hsla, Rgba};

#[derive(Debug, Clone, PartialEq)]
pub struct TerminalTheme {
    pub name: &'static str,
    pub background: Hsla,
    /// 沒有焦點、只是看著的終端用的底：隔著玻璃的紙。字色在兩種底上都讀得清楚。
    pub glass: Hsla,
    pub foreground: Hsla,
    pub secondary: Hsla,
    /// 游標與「此刻」：沿用介面的 voice.a 藍。
    pub cursor: Hsla,
    pub selection: Hsla,
    /// ANSI 0–15。
    pub ansi: [Hsla; 16],
    /// Diff 檢視的新增與刪除底色（字用 ANSI 綠與紅；對比度見 PROPOSAL §3.9）。
    pub diff_add: Hsla,
    pub diff_del: Hsla,
}

const fn hex(v: u32) -> Rgba {
    Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.0,
        g: ((v >> 8) & 0xff) as f32 / 255.0,
        b: (v & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

fn h(v: u32) -> Hsla {
    hex(v).into()
}

/// Hsla → 8 位元 RGB。
fn rgb8(c: Hsla) -> [u8; 3] {
    let c = Rgba::from(c);
    [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// a 往 b 走 t（0–1），在 RGB 裡混。
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
    .into()
}

impl TerminalTheme {
    /// 匯入的配色（設定檔的 `[colors]`）：有寫的換掉，沒寫的沿用這一套。次要文字與 diff 底色照新的前景、
    /// 背景重算。
    pub fn with_colors(
        mut self,
        foreground: Option<u32>,
        background: Option<u32>,
        cursor: Option<u32>,
        selection: Option<u32>,
        palette: [Option<u32>; 16],
    ) -> Self {
        self.name = "Imported";
        if let Some(c) = foreground {
            self.foreground = h(c);
        }
        if let Some(c) = background {
            self.background = h(c);
        }
        if let Some(c) = cursor {
            self.cursor = h(c);
        }
        if let Some(c) = selection {
            self.selection = h(c);
        }
        for (slot, c) in self.ansi.iter_mut().zip(palette) {
            if let Some(c) = c {
                *slot = h(c);
            }
        }
        self.glass = mix(self.background, self.foreground, 0.05);
        self.secondary = mix(self.foreground, self.background, 0.35);
        self.diff_add = mix(self.background, self.ansi[2], 0.18);
        self.diff_del = mix(self.background, self.ansi[1], 0.18);
        self
    }

    /// 背景是深色（相對亮度低於 0.18）。
    pub fn is_dark(&self) -> bool {
        let c = Rgba::from(self.background);
        0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b < 0.18
    }

    /// 交給引擎的配色（plumed 用它回答程式的查詢）。
    pub fn term_colors(&self) -> plume_proto::TermColors {
        plume_proto::TermColors {
            foreground: rgb8(self.foreground),
            background: rgb8(self.background),
            cursor: rgb8(self.cursor),
            ansi: self.ansi.map(rgb8),
        }
    }

    /// 淺色：底色就是介面的白紙。字是帶藍的墨；十四個顏色在白紙與玻璃上都至少 4.5:1，
    /// 8 號（自動建議、註解常用的淡灰）至少 3:1。
    pub fn plume_light() -> Self {
        let (ink, sub, faint) = (0x1d2c33, 0x4f5f6b, 0x7a899d);
        Self {
            name: "Plume Light",
            background: h(0xffffff),
            glass: h(0xe9efeb),
            foreground: h(ink),
            secondary: h(sub),
            cursor: h(0x006bca),
            selection: h(0xcfe9f7),
            diff_add: h(0xdcf3e6),
            diff_del: h(0xfbe4e8),
            ansi: [
                h(ink),
                h(0xa11a38),
                h(0x075f42),
                h(0x855000),
                h(0x165dad),
                h(0x824095),
                h(0x006573),
                h(sub),
                h(faint),
                h(0xc2304f),
                h(0x167a55),
                h(0x975f00),
                h(0x2c6cb7),
                h(0x954dac),
                h(0x0a7685),
                h(0x101b29),
            ],
        }
    }

    /// 午後：象牙色的紙，墨帶一點棕，顏色沉一點、暖一點。介面不再有午後，這套配色留著給人選。
    pub fn plume_afternoon() -> Self {
        let (ink, sub, faint) = (0x3a332d, 0x6e6256, 0x968672);
        Self {
            name: "Plume Afternoon",
            background: h(0xfffdf8),
            glass: h(0xf5eee1),
            foreground: h(ink),
            secondary: h(sub),
            cursor: h(0x2b6a93),
            selection: h(0xdde7ec),
            diff_add: h(0xe3efd8),
            diff_del: h(0xf8e2df),
            ansi: [
                h(ink),
                h(0xa3333a),
                h(0x3f6b2a),
                h(0x8a5a00),
                h(0x2b5f8f),
                h(0x8a4a86),
                h(0x1f6f6f),
                h(sub),
                h(faint),
                h(0xbc4148),
                h(0x487731),
                h(0x936200),
                h(0x396fa4),
                h(0x955591),
                h(0x237775),
                h(0x1f1a16),
            ],
        }
    }

    /// 深色：底色是夜裡的紙。亮色是最亮的那一組，一般色稍暗，兩組分得出來。
    pub fn plume_dark() -> Self {
        let (ink, sub, faint) = (0xe3ebf6, 0xa0b2c9, 0x687b93);
        Self {
            name: "Plume Dark",
            background: h(0x10161f),
            glass: h(0x1b2635),
            foreground: h(ink),
            secondary: h(sub),
            cursor: h(0x8fcff0),
            selection: h(0x2a4664),
            diff_add: h(0x16402f),
            diff_del: h(0x4a2531),
            ansi: [
                h(0x2c3c52),
                h(0xf2899a),
                h(0x6fdca5),
                h(0xf0c070),
                h(0x79aaf2),
                h(0xc79cf0),
                h(0x55c6d9),
                h(sub),
                h(faint),
                h(0xffa3b1),
                h(0x82f4b9),
                h(0xffd385),
                h(0x89baff),
                h(0xd8adff),
                h(0x61d9ec),
                h(0xf6f9fd),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 匯入的配色：寫了的換掉、沒寫的沿用，次要文字與 diff 底色跟著新的背景重算。
    #[test]
    fn imported_colors_override_only_what_is_given() {
        let mut palette = [None; 16];
        palette[1] = Some(0xf38ba8);
        let t = TerminalTheme::plume_dark().with_colors(
            Some(0xcdd6f4),
            Some(0x1e1e2e),
            None,
            None,
            palette,
        );
        assert_eq!(t.name, "Imported");
        assert_eq!(rgb8(t.background), [0x1e, 0x1e, 0x2e]);
        assert_eq!(rgb8(t.ansi[1]), [0xf3, 0x8b, 0xa8]);
        assert_eq!(t.ansi[2], TerminalTheme::plume_dark().ansi[2]);
        assert_eq!(t.cursor, TerminalTheme::plume_dark().cursor);
        assert!(t.is_dark());
        assert!(!TerminalTheme::plume_light().is_dark());
        // 次要文字在前景與背景之間。
        let l = |c: Hsla| luminance(c);
        assert!(l(t.secondary) < l(t.foreground) && l(t.secondary) > l(t.background));
    }

    fn luminance(c: Hsla) -> f64 {
        let lin = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let [r, g, b] = rgb8(c);
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// 一般色與亮色在紙上、玻璃後面都看得清楚（4.5:1），8 號淡灰至少 3:1，前景至少 7:1。
    #[test]
    fn every_theme_is_readable() {
        for t in [
            TerminalTheme::plume_light(),
            TerminalTheme::plume_afternoon(),
            TerminalTheme::plume_dark(),
        ] {
            for bg in [t.background, t.glass] {
                assert!(contrast(t.foreground, bg) >= 7.0, "{} 前景", t.name);
                for i in (1..=6).chain(9..=14) {
                    let r = contrast(t.ansi[i], bg);
                    assert!(r >= 4.5, "{} 的 {i} 號只有 {r:.2}", t.name);
                }
                let faint = contrast(t.ansi[8], bg);
                assert!(faint >= 3.0, "{} 的 8 號只有 {faint:.2}", t.name);
            }
        }
    }
}

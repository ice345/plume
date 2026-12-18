//! 終端主題：與介面主題（晨 / 午後 / 夜）獨立。數值見 PROPOSAL §3.9。

use gpui::{Hsla, Rgba};

#[derive(Debug, Clone)]
pub struct TerminalTheme {
    pub name: &'static str,
    pub background: Hsla,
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

impl TerminalTheme {
    /// 交給引擎的配色（plumed 用它回答程式的查詢）。
    pub fn term_colors(&self) -> plume_proto::TermColors {
        plume_proto::TermColors {
            foreground: rgb8(self.foreground),
            background: rgb8(self.background),
            cursor: rgb8(self.cursor),
            ansi: self.ansi.map(rgb8),
        }
    }

    pub fn plume_light() -> Self {
        let (ink, sub) = (0x223349, 0x536378);
        let (red, green, yellow, blue, magenta, cyan) =
            (0xa11a38, 0x075f42, 0x855000, 0x165dad, 0x824095, 0x006573);
        Self {
            name: "Plume Light",
            background: h(0xfafcff),
            foreground: h(ink),
            secondary: h(sub),
            cursor: h(blue),
            selection: h(0xd6e6fa),
            diff_add: h(0xddf6e9),
            diff_del: h(0xffe5e9),
            ansi: [
                h(ink),
                h(red),
                h(green),
                h(yellow),
                h(blue),
                h(magenta),
                h(cyan),
                h(sub),
                h(sub),
                h(red),
                h(green),
                h(yellow),
                h(blue),
                h(magenta),
                h(cyan),
                h(ink),
            ],
        }
    }

    pub fn plume_dark() -> Self {
        let (ink, sub) = (0xe3ebf6, 0xa0b2c9);
        let (red, green, yellow, blue, magenta, cyan) =
            (0xffa3b1, 0x82f4b9, 0xffd385, 0x89baff, 0xd8adff, 0x61d9ec);
        Self {
            name: "Plume Dark",
            background: h(0x101925),
            foreground: h(ink),
            secondary: h(sub),
            cursor: h(blue),
            selection: h(0x24405f),
            diff_add: h(0x123b32),
            diff_del: h(0x49222f),
            ansi: [
                h(0x2a3a50),
                h(red),
                h(green),
                h(yellow),
                h(blue),
                h(magenta),
                h(cyan),
                h(sub),
                h(sub),
                h(red),
                h(green),
                h(yellow),
                h(blue),
                h(magenta),
                h(cyan),
                h(ink),
            ],
        }
    }
}

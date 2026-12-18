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

    /// 淺色：底色就是介面卡片的顏色（面板和終端是同一張紙）。一般色在底色上
    /// 對比至少 4.5:1；亮色稍淺、稍艷，仍然看得清楚（3:1 以上）。8 號是自動建議、
    /// 註解常用的淡灰。
    pub fn plume_light() -> Self {
        let (ink, sub, faint) = (0x223349, 0x536378, 0x8593a5);
        Self {
            name: "Plume Light",
            background: h(0xfdfefd),
            foreground: h(ink),
            secondary: h(sub),
            cursor: h(0x2a6fa8),
            selection: h(0xd3e5f3),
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
                h(0xa56800),
                h(0x2f74c4),
                h(0x9d58b4),
                h(0x0b8090),
                h(0x101b29),
            ],
        }
    }

    /// 深色：底色是夜裡的卡片色。亮色是最亮的那一組，一般色稍暗，兩組分得出來。
    pub fn plume_dark() -> Self {
        let (ink, sub, faint) = (0xe3ebf6, 0xa0b2c9, 0x687b93);
        Self {
            name: "Plume Dark",
            background: h(0x161f2b),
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

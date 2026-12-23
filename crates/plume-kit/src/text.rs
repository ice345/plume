//! 標題的字：宋體，字距放寬。GPUI 沒有字距，這裡把排好的一行字逐個往右挪。
//! 還有直書（一張畫面最多一行）。

use std::sync::Arc;

use gpui::{
    App, Bounds, Div, Element, ElementId, FontFeatures, GlobalElementId, InspectorElementId,
    LayoutId, LineLayout, Pixels, ShapedGlyphs, ShapedLine, ShapedRun, SharedString, Style,
    TextAlign, Window, div, prelude::*, px, relative,
};

use crate::color;
use plume_theme::{Rgb, UiTokens, fonts};

/// 一行放寬字距的字；放不下時結尾是「…」。`em` 是每個字後面多留的寬度（字級的幾倍）。
pub struct Tracked {
    text: SharedString,
    em: f32,
}

pub fn tracked(text: impl Into<SharedString>, em: f32) -> Tracked {
    Tracked {
        text: text.into(),
        em,
    }
}

impl Tracked {
    /// 排好、加上字距的一行（照現在的文字樣式）。最後一個字後面不留空。
    fn shape(&self, text: SharedString, window: &mut Window) -> ShapedLine {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let mut run = style.to_run(text.len());
        // 連字（fi）會把兩個字黏成一個，字距就不勻了。
        run.font.features = FontFeatures(Arc::new(vec![
            ("liga".into(), 0),
            ("clig".into(), 0),
            ("calt".into(), 0),
        ]));
        let mut line = window.text_system().shape_line(text, size, &[run], None);
        spread(&mut line, size * self.em);
        line
    }

    /// 縮到 `width` 以內：從後面去掉幾個字，接上「…」。
    fn fit(&self, width: Pixels, window: &mut Window) -> ShapedLine {
        let line = self.shape(self.text.clone(), window);
        if line.width() <= width + px(0.5) {
            return line;
        }
        let ends: Vec<usize> = self.text.char_indices().map(|(i, _)| i).collect();
        let (mut lo, mut hi) = (0, ends.len());
        let cut = |n: usize| -> SharedString {
            let head = ends.get(n).map_or(&self.text[..], |&i| &self.text[..i]);
            format!("{}…", head.trim_end()).into()
        };
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self.shape(cut(mid), window).width() <= width {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        self.shape(cut(lo), window)
    }
}

/// 每個字（同一個來源位置算一個）後面加上 `add`。
fn spread(line: &mut ShapedLine, add: Pixels) {
    let src: &LineLayout = line;
    let mut at: Vec<usize> = src
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| g.index))
        .collect();
    at.sort_unstable();
    at.dedup();
    let runs = src
        .runs
        .iter()
        .map(|r| ShapedRun {
            font_id: r.font_id,
            glyphs: ShapedGlyphs::from_vec(
                r.glyphs
                    .iter()
                    .map(|g| {
                        let n = at.partition_point(|i| *i < g.index);
                        let mut g = g.clone();
                        g.position.x += add * n as f32;
                        g
                    })
                    .collect(),
            ),
        })
        .collect();
    let layout = LineLayout {
        font_size: src.font_size,
        width: src.width + add * at.len().saturating_sub(1) as f32,
        ascent: src.ascent,
        descent: src.descent,
        runs,
        len: src.len,
    };
    **line = Arc::new(layout);
}

impl Element for Tracked {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let line = self.shape(self.text.clone(), window);
        let mut s = Style {
            flex_shrink: 1.0,
            ..Default::default()
        };
        s.size.width = line.width().ceil().into();
        s.size.height = window.line_height().into();
        s.min_size.width = px(0.0).into();
        s.max_size.width = relative(1.0).into();
        (window.request_layout(s, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let line = self.fit(bounds.size.width, window);
        let _ = line.paint(
            bounds.origin,
            window.line_height(),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

/// 宋體的一行字。
pub fn mincho(text: impl Into<SharedString>, size: f32, em: f32, ink: Rgb) -> Div {
    div()
        .min_w_0()
        .font_family(fonts::DISPLAY)
        .text_size(px(size))
        .line_height(px((size * 1.5).round()))
        .text_color(color(ink))
        .child(tracked(text, em))
}

/// 頁面的標題（設定、歡迎的每一頁）：一頁一個。
pub fn page_title(t: &UiTokens, text: impl Into<SharedString>) -> Div {
    mincho(text, 24.0, 0.16, t.color.voice_a)
}

/// 區段的標題：工作區、等你、一組設定。
pub fn heading(t: &UiTokens, text: impl Into<SharedString>) -> Div {
    mincho(text, 17.0, 0.14, t.color.voice_a)
}

/// 欄位、欄的名稱：小一號。
pub fn label(t: &UiTokens, text: impl Into<SharedString>) -> Div {
    mincho(text, 14.0, 0.12, t.color.voice_a)
}

/// 數字：宋體，不斜（計數、時間、行數）。
pub fn numeral(t: &UiTokens, text: impl Into<SharedString>, size: f32) -> Div {
    mincho(text, size, 0.04, t.color.ink_muted).whitespace_nowrap()
}

/// 直書的一行：一個字一格，標點換成直排的字形。只用在自己寫的句子（拉丁字母疊起來不好讀）。
pub fn vertical(t: &UiTokens, text: &str, size: f32) -> Div {
    let step = px((size * 1.32).round());
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .font_family(fonts::DISPLAY)
        .text_size(px(size))
        .line_height(step)
        .text_color(color(t.color.voice_a))
        .children(text.chars().map(move |c| {
            div()
                .h(step)
                .w(px(size * 1.2))
                .flex()
                .items_center()
                .justify_center()
                .child(SharedString::from(upright(c).to_string()))
        }))
}

/// 直排時的標點。
fn upright(c: char) -> char {
    match c {
        '，' => '︐',
        '、' => '︑',
        '。' => '︒',
        '：' => '︓',
        '；' => '︔',
        '！' => '︕',
        '？' => '︖',
        '「' => '﹁',
        '」' => '﹂',
        '（' => '︵',
        '）' => '︶',
        '—' => '︱',
        '…' => '︙',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_punctuation_has_its_own_forms() {
        assert_eq!(
            "接著，做完。「好」"
                .chars()
                .map(upright)
                .collect::<String>(),
            "接著︐做完︒﹁好﹂"
        );
    }
}

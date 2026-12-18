//! 自己畫的字元：框線（U+2500–257F）、方塊（U+2580–259F）、點字（U+2800–28FF）與
//! Powerline 的分隔符號（U+E0B0–E0BF）。
//!
//! 這些字元要和格子嚴絲合縫：上下相鄰的直線要接起來，Powerline 的三角形與半圓要和
//! 旁邊一段的底色同高。用字型畫時，字形的高度是字型決定的，行高大於字型時就會斷開、
//! 或比底色矮一截（starship、lualine 的頭尾）。kitty、Ghostty、WezTerm 都自己畫。

use gpui::{Bounds, Path, PathBuilder, Pixels, Point, point, px, size};

/// 一個要畫的形狀：矩形（快）或路徑（斜線、曲線）。`alpha` 乘在顏色上（陰影方塊）。
pub(crate) enum Shape {
    Rect(Bounds<Pixels>, f32),
    Path(Path),
}

/// 這個字元由 Plume 自己畫。
pub(crate) fn is_sprite(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259f | 0x2800..=0x28ff | 0xe0b0..=0xe0bf)
}

/// Powerline 的分隔符號（決定面板邊距要不要延伸底色時看）。
pub(crate) fn is_powerline(c: char) -> bool {
    matches!(c as u32, 0xe0b0..=0xe0d7)
}

/// 線的粗細（邏輯像素），對齊裝置像素。
#[derive(Clone, Copy)]
pub(crate) struct Metrics {
    /// 細線。
    pub light: f32,
    /// 粗線。
    pub heavy: f32,
    /// 一個裝置像素。
    pub px: f32,
}

impl Metrics {
    pub(crate) fn new(font_size: f32, scale: f32) -> Self {
        let device = |v: f32| (v * scale).round().max(1.0) / scale;
        let light = device(font_size / 14.0);
        Self {
            light,
            heavy: device(light * 2.0),
            px: 1.0 / scale,
        }
    }
}

/// 畫一個字元。`cell` 是格子（已對齊裝置像素）。回傳 false 表示不認得、交給字型。
pub(crate) fn draw(c: char, cell: Bounds<Pixels>, m: Metrics, out: &mut Vec<Shape>) -> bool {
    let cp = c as u32;
    match cp {
        0x2500..=0x257f => box_drawing(cp, cell, m, out),
        0x2580..=0x259f => block(cp, cell, out),
        0x2800..=0x28ff => braille(cp - 0x2800, cell, m, out),
        0xe0b0..=0xe0bf => powerline(cp, cell, m, out),
        _ => false,
    }
}

// ---------- 小工具 ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum W {
    None,
    Light,
    Heavy,
    Double,
}

fn rect(out: &mut Vec<Shape>, x0: f32, y0: f32, x1: f32, y1: f32) {
    let (x0, x1) = (x0.min(x1), x0.max(x1));
    let (y0, y1) = (y0.min(y1), y0.max(y1));
    if x1 > x0 && y1 > y0 {
        out.push(Shape::Rect(
            Bounds::new(point(px(x0), px(y0)), size(px(x1 - x0), px(y1 - y0))),
            1.0,
        ));
    }
}

fn snap(v: f32, m: Metrics) -> f32 {
    (v / m.px).round() * m.px
}

fn p(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn fill_polygon(out: &mut Vec<Shape>, pts: &[(f32, f32)]) {
    let mut b = PathBuilder::fill();
    b.move_to(p(pts[0].0, pts[0].1));
    for &(x, y) in &pts[1..] {
        b.line_to(p(x, y));
    }
    b.close();
    if let Ok(path) = b.build() {
        out.push(Shape::Path(path));
    }
}

fn stroke(out: &mut Vec<Shape>, width: f32, build: impl FnOnce(&mut PathBuilder)) {
    let mut b = PathBuilder::stroke(px(width));
    build(&mut b);
    if let Ok(path) = b.build() {
        out.push(Shape::Path(path));
    }
}

// ---------- 框線 ----------

/// 上、右、下、左四個方向的線。
fn arms(cp: u32) -> Option<[W; 4]> {
    use W::{Double as D, Heavy as H, Light as L, None as N};
    Some(match cp {
        0x2500 => [N, L, N, L],
        0x2501 => [N, H, N, H],
        0x2502 => [L, N, L, N],
        0x2503 => [H, N, H, N],
        0x250c => [N, L, L, N],
        0x250d => [N, H, L, N],
        0x250e => [N, L, H, N],
        0x250f => [N, H, H, N],
        0x2510 => [N, N, L, L],
        0x2511 => [N, N, L, H],
        0x2512 => [N, N, H, L],
        0x2513 => [N, N, H, H],
        0x2514 => [L, L, N, N],
        0x2515 => [L, H, N, N],
        0x2516 => [H, L, N, N],
        0x2517 => [H, H, N, N],
        0x2518 => [L, N, N, L],
        0x2519 => [L, N, N, H],
        0x251a => [H, N, N, L],
        0x251b => [H, N, N, H],
        0x251c => [L, L, L, N],
        0x251d => [L, H, L, N],
        0x251e => [H, L, L, N],
        0x251f => [L, L, H, N],
        0x2520 => [H, L, H, N],
        0x2521 => [H, H, L, N],
        0x2522 => [L, H, H, N],
        0x2523 => [H, H, H, N],
        0x2524 => [L, N, L, L],
        0x2525 => [L, N, L, H],
        0x2526 => [H, N, L, L],
        0x2527 => [L, N, H, L],
        0x2528 => [H, N, H, L],
        0x2529 => [H, N, L, H],
        0x252a => [L, N, H, H],
        0x252b => [H, N, H, H],
        0x252c => [N, L, L, L],
        0x252d => [N, L, L, H],
        0x252e => [N, H, L, L],
        0x252f => [N, H, L, H],
        0x2530 => [N, L, H, L],
        0x2531 => [N, L, H, H],
        0x2532 => [N, H, H, L],
        0x2533 => [N, H, H, H],
        0x2534 => [L, L, N, L],
        0x2535 => [L, L, N, H],
        0x2536 => [L, H, N, L],
        0x2537 => [L, H, N, H],
        0x2538 => [H, L, N, L],
        0x2539 => [H, L, N, H],
        0x253a => [H, H, N, L],
        0x253b => [H, H, N, H],
        0x253c => [L, L, L, L],
        0x253d => [L, L, L, H],
        0x253e => [L, H, L, L],
        0x253f => [L, H, L, H],
        0x2540 => [H, L, L, L],
        0x2541 => [L, L, H, L],
        0x2542 => [H, L, H, L],
        0x2543 => [H, L, L, H],
        0x2544 => [H, H, L, L],
        0x2545 => [L, L, H, H],
        0x2546 => [L, H, H, L],
        0x2547 => [H, H, L, H],
        0x2548 => [L, H, H, H],
        0x2549 => [H, L, H, H],
        0x254a => [H, H, H, L],
        0x254b => [H, H, H, H],
        0x2550 => [N, D, N, D],
        0x2551 => [D, N, D, N],
        0x2552 => [N, D, L, N],
        0x2553 => [N, L, D, N],
        0x2554 => [N, D, D, N],
        0x2555 => [N, N, L, D],
        0x2556 => [N, N, D, L],
        0x2557 => [N, N, D, D],
        0x2558 => [L, D, N, N],
        0x2559 => [D, L, N, N],
        0x255a => [D, D, N, N],
        0x255b => [L, N, N, D],
        0x255c => [D, N, N, L],
        0x255d => [D, N, N, D],
        0x255e => [L, D, L, N],
        0x255f => [D, L, D, N],
        0x2560 => [D, D, D, N],
        0x2561 => [L, N, L, D],
        0x2562 => [D, N, D, L],
        0x2563 => [D, N, D, D],
        0x2564 => [N, D, L, D],
        0x2565 => [N, L, D, L],
        0x2566 => [N, D, D, D],
        0x2567 => [L, D, N, D],
        0x2568 => [D, L, N, L],
        0x2569 => [D, D, N, D],
        0x256a => [L, D, L, D],
        0x256b => [D, L, D, L],
        0x256c => [D, D, D, D],
        0x2574 => [N, N, N, L],
        0x2575 => [L, N, N, N],
        0x2576 => [N, L, N, N],
        0x2577 => [N, N, L, N],
        0x2578 => [N, N, N, H],
        0x2579 => [H, N, N, N],
        0x257a => [N, H, N, N],
        0x257b => [N, N, H, N],
        0x257c => [N, H, N, L],
        0x257d => [L, N, H, N],
        0x257e => [N, L, N, H],
        0x257f => [H, N, L, N],
        _ => return None,
    })
}

fn box_drawing(cp: u32, cell: Bounds<Pixels>, m: Metrics, out: &mut Vec<Shape>) -> bool {
    let (x, y) = (cell.origin.x.as_f32(), cell.origin.y.as_f32());
    let (w, h) = (cell.size.width.as_f32(), cell.size.height.as_f32());
    let t = m.light;
    // 線的中心對齊裝置像素，細線才不會糊成兩個半透明的像素。
    let cx = snap(x + (w - t) / 2.0, m) + t / 2.0;
    let cy = snap(y + (h - t) / 2.0, m) + t / 2.0;
    match cp {
        // 虛線：三段、四段、兩段。
        0x2504..=0x250b | 0x254c..=0x254f => {
            let (n, heavy, vertical) = match cp {
                0x2504 => (3, false, false),
                0x2505 => (3, true, false),
                0x2506 => (3, false, true),
                0x2507 => (3, true, true),
                0x2508 => (4, false, false),
                0x2509 => (4, true, false),
                0x250a => (4, false, true),
                0x250b => (4, true, true),
                0x254c => (2, false, false),
                0x254d => (2, true, false),
                0x254e => (2, false, true),
                _ => (2, true, true),
            };
            let th = if heavy { m.heavy } else { t };
            let len = if vertical { h } else { w };
            let seg = len / n as f32;
            let gap = (seg / 3.0).max(m.px);
            for i in 0..n {
                let a = snap(seg * i as f32 + gap / 2.0, m);
                let b = snap(seg * (i + 1) as f32 - gap / 2.0, m);
                if vertical {
                    rect(out, cx - th / 2.0, y + a, cx + th / 2.0, y + b);
                } else {
                    rect(out, x + a, cy - th / 2.0, x + b, cy + th / 2.0);
                }
            }
            true
        }
        // 圓角：直線接一段四分之一圓。
        0x256d..=0x2570 => {
            let r = (w.min(h) / 2.0).max(t);
            let (hx, vy) = match cp {
                0x256d => (x + w, y + h), // ╭ 右、下
                0x256e => (x, y + h),     // ╮ 左、下
                0x256f => (x, y),         // ╯ 左、上
                _ => (x + w, y),          // ╰ 右、上
            };
            let sx = if hx > cx { 1.0 } else { -1.0 };
            let sy = if vy > cy { 1.0 } else { -1.0 };
            stroke(out, t, |b| {
                b.move_to(p(hx, cy));
                b.line_to(p(cx + sx * r, cy));
                b.curve_to(p(cx, cy + sy * r), p(cx, cy));
                b.line_to(p(cx, vy));
            });
            true
        }
        // 斜線。
        0x2571..=0x2573 => {
            if cp != 0x2572 {
                stroke(out, t, |b| {
                    b.move_to(p(x + w, y));
                    b.line_to(p(x, y + h));
                });
            }
            if cp != 0x2571 {
                stroke(out, t, |b| {
                    b.move_to(p(x, y));
                    b.line_to(p(x + w, y + h));
                });
            }
            true
        }
        _ => {
            let Some(a) = arms(cp) else { return false };
            lines(a, x, y, w, h, cx, cy, m, out);
            true
        }
    }
}

/// 四個方向的線（細、粗、雙），接頭處補滿。
#[allow(clippy::too_many_arguments)]
fn lines(
    a: [W; 4],
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cx: f32,
    cy: f32,
    m: Metrics,
    out: &mut Vec<Shape>,
) {
    let [up, right, down, left] = a;
    let t = m.light;
    // 雙線：兩條細線，中心在 ±g。
    let g = t;
    let thick = |v: W| match v {
        W::None => 0.0,
        W::Light => t,
        W::Heavy => m.heavy,
        W::Double => 2.0 * g + t,
    };
    // 單線伸過中心多少，才蓋得住垂直方向最粗的那條。
    let ext_h = thick(up).max(thick(down)) / 2.0;
    let ext_v = thick(left).max(thick(right)) / 2.0;
    // 單線（細、粗）。
    for (dir, wt) in [(0, up), (1, right), (2, down), (3, left)] {
        if !matches!(wt, W::Light | W::Heavy) {
            continue;
        }
        let th = thick(wt) / 2.0;
        match dir {
            0 => rect(out, cx - th, y, cx + th, cy + ext_v),
            1 => rect(out, cx - ext_h, cy - th, x + w, cy + th),
            2 => rect(out, cx - th, cy - ext_v, cx + th, y + h),
            _ => rect(out, x, cy - th, cx + ext_h, cy + th),
        }
    }
    // 雙線：每條線靠向某個垂直方向的那一側；那一側有線就停在它的近線（內角），
    // 沒有、另一側有就伸到另一側的遠線（外角），兩側都沒有就到中心。
    let stop = |near: W, far: W| -> f32 {
        match (near, far) {
            (W::Double, _) => g - t / 2.0,
            (W::Light | W::Heavy, _) => -thick(near) / 2.0,
            (W::None, W::Double) => -(g + t / 2.0),
            (W::None, W::Light | W::Heavy) => -thick(far) / 2.0,
            (W::None, W::None) => 0.0,
        }
    };
    let ht = t / 2.0;
    if right == W::Double {
        rect(out, cx + stop(up, down), cy - g - ht, x + w, cy - g + ht);
        rect(out, cx + stop(down, up), cy + g - ht, x + w, cy + g + ht);
    }
    if left == W::Double {
        rect(out, x, cy - g - ht, cx - stop(up, down), cy - g + ht);
        rect(out, x, cy + g - ht, cx - stop(down, up), cy + g + ht);
    }
    if down == W::Double {
        rect(out, cx - g - ht, cy + stop(left, right), cx - g + ht, y + h);
        rect(out, cx + g - ht, cy + stop(right, left), cx + g + ht, y + h);
    }
    if up == W::Double {
        rect(out, cx - g - ht, y, cx - g + ht, cy - stop(left, right));
        rect(out, cx + g - ht, y, cx + g + ht, cy - stop(right, left));
    }
}

// ---------- 方塊 ----------

fn block(cp: u32, cell: Bounds<Pixels>, out: &mut Vec<Shape>) -> bool {
    let (x, y) = (cell.origin.x.as_f32(), cell.origin.y.as_f32());
    let (w, h) = (cell.size.width.as_f32(), cell.size.height.as_f32());
    let eighth = |n: u32| n as f32 / 8.0;
    let mut r = |x0: f32, y0: f32, x1: f32, y1: f32| {
        rect(out, x + x0 * w, y + y0 * h, x + x1 * w, y + y1 * h)
    };
    match cp {
        0x2580 => r(0.0, 0.0, 1.0, 0.5),
        0x2581..=0x2588 => r(0.0, 1.0 - eighth(cp - 0x2580), 1.0, 1.0),
        0x2589..=0x258f => r(0.0, 0.0, eighth(0x2590 - cp), 1.0),
        0x2590 => r(0.5, 0.0, 1.0, 1.0),
        0x2591..=0x2593 => {
            let alpha = (cp - 0x2590) as f32 / 4.0;
            out.push(Shape::Rect(cell, alpha));
        }
        0x2594 => r(0.0, 0.0, 1.0, eighth(1)),
        0x2595 => r(1.0 - eighth(1), 0.0, 1.0, 1.0),
        _ => {
            // 象限：左上、右上、左下、右下。
            let q: [bool; 4] = match cp {
                0x2596 => [false, false, true, false],
                0x2597 => [false, false, false, true],
                0x2598 => [true, false, false, false],
                0x2599 => [true, false, true, true],
                0x259a => [true, false, false, true],
                0x259b => [true, true, true, false],
                0x259c => [true, true, false, true],
                0x259d => [false, true, false, false],
                0x259e => [false, true, true, false],
                _ => [false, true, true, true],
            };
            for (i, on) in q.into_iter().enumerate() {
                if on {
                    let (qx, qy) = ((i % 2) as f32 * 0.5, (i / 2) as f32 * 0.5);
                    r(qx, qy, qx + 0.5, qy + 0.5);
                }
            }
        }
    }
    true
}

// ---------- 點字 ----------

fn braille(bits: u32, cell: Bounds<Pixels>, m: Metrics, out: &mut Vec<Shape>) -> bool {
    let (x, y) = (cell.origin.x.as_f32(), cell.origin.y.as_f32());
    let (w, h) = (cell.size.width.as_f32(), cell.size.height.as_f32());
    // 點的位置：bit 0–2 左欄上到下、3–5 右欄、6 左下、7 右下。
    const AT: [(u32, u32); 8] = [
        (0, 0),
        (0, 1),
        (0, 2),
        (1, 0),
        (1, 1),
        (1, 2),
        (0, 3),
        (1, 3),
    ];
    let d = snap((w / 4.0).max(m.px), m);
    let col = |c: u32| snap(x + w * (0.25 + 0.5 * c as f32) - d / 2.0, m);
    let row = |r: u32| snap(y + h * (0.125 + 0.25 * r as f32) - d / 2.0, m);
    for (i, &(c, r)) in AT.iter().enumerate() {
        if bits & (1 << i) != 0 {
            rect(out, col(c), row(r), col(c) + d, row(r) + d);
        }
    }
    true
}

// ---------- Powerline ----------

fn powerline(cp: u32, cell: Bounds<Pixels>, m: Metrics, out: &mut Vec<Shape>) -> bool {
    let (x, y) = (cell.origin.x.as_f32(), cell.origin.y.as_f32());
    let (w, h) = (cell.size.width.as_f32(), cell.size.height.as_f32());
    let (r, b, cy) = (x + w, y + h, y + h / 2.0);
    let t = m.light;
    // 實心的形狀往外多畫一點點，和隔壁的底色之間不留縫。
    let o = m.px * 0.5;
    match cp {
        0xe0b0 => fill_polygon(out, &[(x - o, y), (r, cy), (x - o, b)]),
        0xe0b2 => fill_polygon(out, &[(r + o, y), (x, cy), (r + o, b)]),
        0xe0b1 => stroke(out, t, |pb| {
            pb.move_to(p(x, y));
            pb.line_to(p(r - t / 2.0, cy));
            pb.line_to(p(x, b));
        }),
        0xe0b3 => stroke(out, t, |pb| {
            pb.move_to(p(r, y));
            pb.line_to(p(x + t / 2.0, cy));
            pb.line_to(p(r, b));
        }),
        // 半圓（其實是半個橢圓：寬一格、高一格）。
        0xe0b4..=0xe0b7 => {
            let right = matches!(cp, 0xe0b4 | 0xe0b5);
            let solid = matches!(cp, 0xe0b4 | 0xe0b6);
            // 四分之一橢圓用三次貝茲曲線近似（控制點 0.5523）。
            let k = 0.552_284_8;
            let (base, tip) = if right { (x - o, r) } else { (r + o, x) };
            let span = tip - base;
            let half = |pb: &mut PathBuilder| {
                pb.move_to(p(base, y));
                pb.cubic_bezier_to(p(tip, cy), p(base + span * k, y), p(tip, cy - h / 2.0 * k));
                pb.cubic_bezier_to(p(base, b), p(tip, cy + h / 2.0 * k), p(base + span * k, b));
            };
            if solid {
                let mut pb = PathBuilder::fill();
                half(&mut pb);
                pb.close();
                if let Ok(path) = pb.build() {
                    out.push(Shape::Path(path));
                }
            } else {
                stroke(out, t, half);
            }
        }
        0xe0b8 => fill_polygon(out, &[(x - o, y), (r + o, b), (x - o, b)]),
        0xe0ba => fill_polygon(out, &[(r + o, y), (r + o, b), (x - o, b)]),
        0xe0bc => fill_polygon(out, &[(x - o, y), (r + o, y), (x - o, b)]),
        0xe0be => fill_polygon(out, &[(x - o, y), (r + o, y), (r + o, b)]),
        0xe0b9 | 0xe0bf => stroke(out, t, |pb| {
            pb.move_to(p(x, y));
            pb.line_to(p(r, b));
        }),
        0xe0bb | 0xe0bd => stroke(out, t, |pb| {
            pb.move_to(p(r, y));
            pb.line_to(p(x, b));
        }),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell() -> Bounds<Pixels> {
        Bounds::new(point(px(10.0), px(20.0)), size(px(8.0), px(18.0)))
    }

    fn metrics() -> Metrics {
        Metrics::new(13.0, 2.0)
    }

    fn rects(c: char) -> Vec<Bounds<Pixels>> {
        let mut out = Vec::new();
        assert!(draw(c, cell(), metrics(), &mut out), "{c:?}");
        out.into_iter()
            .filter_map(|s| match s {
                Shape::Rect(b, _) => Some(b),
                Shape::Path(_) => None,
            })
            .collect()
    }

    /// 直線從格子的一邊畫到另一邊：上下相鄰的兩格接得起來。
    #[test]
    fn lines_reach_the_cell_edges() {
        let v = rects('│');
        let top = v
            .iter()
            .map(|b| b.origin.y.as_f32())
            .fold(f32::MAX, f32::min);
        let bottom = v
            .iter()
            .map(|b| (b.origin.y + b.size.height).as_f32())
            .fold(0.0, f32::max);
        assert_eq!((top, bottom), (20.0, 38.0));
        let h = rects('─');
        let left = h
            .iter()
            .map(|b| b.origin.x.as_f32())
            .fold(f32::MAX, f32::min);
        let right = h
            .iter()
            .map(|b| (b.origin.x + b.size.width).as_f32())
            .fold(0.0, f32::max);
        assert_eq!((left, right), (10.0, 18.0));
    }

    /// 線的邊緣落在裝置像素上（2x 螢幕上是 0.5 的倍數）。
    #[test]
    fn lines_are_pixel_aligned() {
        for c in ['│', '─', '┼', '╋', '═', '║', '╬', '╔', '╝', '┄'] {
            for b in rects(c) {
                for v in [
                    b.origin.x.as_f32(),
                    b.origin.y.as_f32(),
                    b.size.width.as_f32(),
                    b.size.height.as_f32(),
                ] {
                    assert_eq!((v * 2.0).fract(), 0.0, "{c:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn every_char_in_the_ranges_is_drawn() {
        let mut out = Vec::new();
        for cp in (0x2500..=0x259f)
            .chain(0x2800..=0x28ff)
            .chain(0xe0b0..=0xe0bf)
        {
            let c = char::from_u32(cp).unwrap();
            assert!(is_sprite(c));
            out.clear();
            assert!(draw(c, cell(), metrics(), &mut out), "U+{cp:04X}");
            if cp != 0x2800 {
                assert!(!out.is_empty(), "U+{cp:04X} 什麼都沒畫");
            }
        }
    }

    #[test]
    fn blocks_fill_their_fraction() {
        let full = rects('█');
        assert_eq!(full, vec![cell()]);
        let lower = rects('▄');
        assert_eq!(lower[0].origin.y.as_f32(), 29.0);
        assert_eq!(lower[0].size.height.as_f32(), 9.0);
    }
}

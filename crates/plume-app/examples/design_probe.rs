//! M0-11 設計可行性探針：在 GPUI 上做出 Bluebird 的紙面。
//!
//! - 玻璃紙底 + 三處暈染光（GPUI 沒有放射漸層 → 程序生成的柔和橢圓紋理，縮放疊加）
//! - 160px 紙紋平鋪，3% 不透明度
//! - 1px 髮絲線、近白紙條卡片
//! - 襯線標題（拉丁 Iowan Old Style / 中文 Songti TC）
//! - 雙線：計劃線（粉、虛線）與實際線（墨、實線），間距 = (1 − 完成 / 計劃) × 24px
//! - 只用不透明度的 0.4s 淡入
//!
//! cargo run -p plume-app --example design_probe

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, Bounds, Context, Corners, ImageSource, ObjectFit,
    RenderImage, SharedString, Window, WindowBounds, WindowOptions, canvas, div, img, point,
    prelude::*, px, rgb, size,
};
use gpui_platform::application;

/// 柔和橢圓：中心 alpha = `alpha`，到半徑的 `fade` 處降為 0（對應 CSS 的 `transparent 72%`）。
fn glow(w: u32, h: u32, (r, g, b): (u8, u8, u8), alpha: f32, fade: f32) -> Arc<RenderImage> {
    let mut buf = image::RgbaImage::new(w, h);
    for (x, y, px) in buf.enumerate_pixels_mut() {
        let dx = (x as f32 + 0.5) / w as f32 * 2.0 - 1.0;
        let dy = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0;
        let d = (dx * dx + dy * dy).sqrt() / fade;
        let t = (1.0 - d).clamp(0.0, 1.0);
        let a = alpha * t * t * (3.0 - 2.0 * t); // smoothstep
        // GPUI 的 RenderImage 是 BGRA、直通 alpha（不預乘）。
        *px = image::Rgba([b, g, r, (a * 255.0).round() as u8]);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}

/// 160×160 的紙紋：值噪聲，灰階；以 3% 不透明度疊在紙上。
fn grain() -> Arc<RenderImage> {
    let n = 160u32;
    let mut seed = 0x9e3779b9u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed & 0xff) as u8
    };
    let mut buf = image::RgbaImage::new(n, n);
    for px in buf.pixels_mut() {
        // 灰階雜訊，3% 不透明度：亮點提亮、暗點壓暗，平均不改變紙色。
        let v = rnd();
        *px = image::Rgba([v, v, v, (0.03f32 * 255.0).round() as u8]);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}

struct Probe {
    sky: Arc<RenderImage>,
    wash: Arc<RenderImage>,
    warm: Arc<RenderImage>,
    grain: Arc<RenderImage>,
}

fn two_line(done: u32, total: u32) -> impl IntoElement {
    let gap = (1.0 - done as f32 / total as f32) * 24.0;
    let ink = rgb(0x26394a);
    let pink = rgb(0xb04576);
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .relative()
                .h(px(30.0))
                .child(
                    div()
                        .absolute()
                        .top(px(2.0))
                        .left_0()
                        .right_0()
                        .border_t_1()
                        .border_dashed()
                        .border_color(pink),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(2.0 + gap))
                        .left_0()
                        .right(px(((total - done) * 30) as f32))
                        .h(px(1.5))
                        .bg(ink),
                ),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(13.0))
                .text_color(rgb(0x4f6573))
                .child(SharedString::from(format!("{done} / {total} 計劃步驟")))
                .child(
                    div()
                        .font_family("Iowan Old Style")
                        .italic()
                        .child(SharedString::from(format!("{done}/{total}"))),
                ),
        )
}

impl Render for Probe {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let vw = window.viewport_size().width;
        let vh = window.viewport_size().height;
        let paper = rgb(0xf7fafa);
        let hair = rgb(0xdde8ea);
        let ink = rgb(0x26394a);
        let muted = rgb(0x4f6573);

        // 對應 --bd-paper-bg 的三個橢圓（大小為視窗的百分比，中心位置同 CSS）。
        let glow_el = |src: &Arc<RenderImage>, w: f32, h: f32, cx: f32, cy: f32| {
            let gw = vw * w * 2.0;
            let gh = vh * h * 2.0;
            img(ImageSource::Render(src.clone()))
                .absolute()
                .left(vw * cx - gw / 2.0)
                .top(vh * cy - gh / 2.0)
                .w(gw)
                .h(gh)
                .object_fit(ObjectFit::Fill)
        };
        // 紙紋：160px 平鋪，直接按網格畫圖片（不經過版面配置）。
        let grain = self.grain.clone();
        let grain_tiles = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let tile = px(160.0);
                let mut y = bounds.origin.y;
                while y < bounds.bottom() {
                    let mut x = bounds.origin.x;
                    while x < bounds.right() {
                        let b = Bounds::new(point(x, y), size(tile, tile));
                        let _ =
                            window.paint_image(b, b, Corners::default(), grain.clone(), 0, false);
                        x += tile;
                    }
                    y += tile;
                }
            },
        )
        .absolute()
        .size_full();

        let card = |title: &'static str, body: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .p(px(20.0))
                .bg(rgb(0xfdfefd))
                .border_1()
                .border_color(hair)
                .rounded(px(10.0))
                .child(div().text_size(px(13.0)).text_color(muted).child(title))
                .child(body)
        };

        div()
            .size_full()
            .relative()
            .bg(paper)
            .overflow_hidden()
            .child(glow_el(&self.sky, 0.46, 0.26, 0.86, 0.02))
            .child(glow_el(&self.wash, 0.34, 0.22, 0.0, 0.34))
            .child(glow_el(&self.warm, 0.46, 0.26, 0.74, 0.98))
            .child(grain_tiles)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .p(px(48.0))
                    .gap(px(28.0))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(14.0))
                            .pb(px(18.0))
                            .border_b_1()
                            .border_color(hair)
                            .child(div().font_family("Iowan Old Style").text_size(px(40.0)).text_color(ink).child("Plume"))
                            .child(div().font_family("Songti TC").text_size(px(16.0)).text_color(muted).pb(px(6.0)).child("多代理工作臺 · 設計可行性")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(24.0))
                            .child(div().flex_1().child(card("Claude Code · feat/auth", two_line(4, 7).into_any_element())))
                            .child(div().flex_1().child(card("Codex · ci/matrix", two_line(7, 7).into_any_element()))),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .text_color(rgb(0x2a6fa8))
                            .child("等你：Claude Code（plume-app · feat/auth）想編輯 src/auth/session.ts")
                            .with_animation(
                                "fade-in",
                                Animation::new(Duration::from_millis(400)),
                                |el, t| el.opacity(t),
                            ),
                    )
                    .child(
                        div()
                            .font_family("Menlo")
                            .text_size(px(13.0))
                            .p(px(14.0))
                            .rounded(px(8.0))
                            .bg(rgb(0xfdfefd))
                            .border_1()
                            .border_color(hair)
                            .text_color(rgb(0x223349))
                            .flex()
                            .flex_col()
                            .child("$ plume ls")
                            .child(div().flex().gap(px(16.0)).child(div().text_color(rgb(0x165dad)).child("plume-app")).child("Claude Code  等你  feat/auth  4/7"))
                            .child(div().flex().gap(px(16.0)).child(div().text_color(rgb(0xa11a38)).child("docs-site")).child("Codex        出錯  docs/i18n  429"))
                            .child(div().bg(rgb(0xddf6e9)).text_color(rgb(0x075f42)).child("+   if (s.expiresAt - now < REFRESH_WINDOW) {"))
                            .child(div().bg(rgb(0xffe5e9)).text_color(rgb(0xa11a38)).child("-   if (s.expiresAt < Date.now()) throw new SessionExpired();")),
                    ),
            )
    }
}

fn main() {
    // 和 plume 相同：GPUI 的警告印到 stderr。
    struct StderrLog;
    impl log::Log for StderrLog {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::Level::Warn
        }
        fn log(&self, r: &log::Record) {
            if self.enabled(r.metadata()) {
                eprintln!("[{} {}] {}", r.level(), r.target(), r.args());
            }
        }
        fn flush(&self) {}
    }
    let _ = log::set_boxed_logger(Box::new(StderrLog));
    log::set_max_level(log::LevelFilter::Warn);
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1100.0), px(680.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| Probe {
                    sky: glow(256, 160, (108, 196, 236), 0.16, 0.72),
                    wash: glow(256, 160, (195, 228, 233), 0.36, 0.72),
                    warm: glow(256, 160, (248, 231, 189), 0.34, 0.74),
                    grain: grain(),
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

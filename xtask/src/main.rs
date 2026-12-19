//! 開發用工具。
//!
//! `cargo xtask tokens`：用 bluebird 設計 skill 的 `resolve.mjs --json` 生成
//! `crates/plume-theme/src/tokens.rs`（晨、午後、夜三組介面 tokens）。
//! `cargo xtask tokens --check`：只檢查生成檔有沒有漂移（skill 更新或有人手改）。
//!
//! skill 在 `.agents/skills/bluebird-design-skill`（不進 git：裡面有電影劇照），
//! 也可以用 `BLUEBIRD_SKILL` 指到別的位置。需要 Node ≥ 18 與 rustfmt。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

/// (常數名, 設定名, 標籤, bluebird state, `--override`)。原型 `design/prototype/index.html` 用的也是這三組。
///
/// 午後（2026-12-19，`docs/PRODUCT.md` §5.2）：bluebird 的 afternoon 只多一層暖光，色票和晨一樣；
/// 這裡把紙、墨、藍、粉都換成暖色——象牙色的紙、帶棕的墨、沉一點的藍與粉。對比仍由 resolve.mjs 檢查。
const LIGHTS: [(&str, &str, &str, &str, &str); 3] = [
    (
        "MORNING",
        "morning",
        "晨",
        "world=reality light=glass distance=0.15 density=phrase framed=false bridge=false dusk_edge=false images=none paper=glass",
        "",
    ),
    (
        "AFTERNOON",
        "afternoon",
        "午後",
        "world=reality light=afternoon distance=0.15 density=phrase framed=false bridge=false dusk_edge=false images=none paper=glass",
        "surface.paper=#faf5ec,surface.card=#fffdf8,surface.glass=#f3ebdd,surface.mist=#ede3d2,\
         line.hair=#e6d9c4,line.strong=#d6c4a6,line.control=#8c7a66,\
         ink.body=#3a332d,ink.muted=#5f544a,ink.soft=#6e6256,\
         voice.a=#2b6a93,voice.a.sky=#5aafd6,voice.a.wash=#e4edf0,\
         voice.b=#a23c63,voice.b.wash=#f8e8eb,voice.b.blossom=#e48aa8,\
         data.1=#d6e6ec,data.2=#9cc8dd,state.error=#a8443c,\
         glow.wash=0.2,glow.warm=0.42",
    ),
    (
        "NIGHT",
        "night",
        "夜",
        "world=reality light=dusk distance=0.15 density=phrase framed=false bridge=false dusk_edge=false images=none paper=glass",
        "",
    ),
];

/// `Palette` 的欄位，依宣告順序。午後多出的 `light.warm` 進窗光層，不在這裡。
const ROLES: [&str; 19] = [
    "surface.paper",
    "surface.card",
    "surface.glass",
    "surface.mist",
    "line.hair",
    "line.strong",
    "line.control",
    "ink.body",
    "ink.muted",
    "ink.soft",
    "voice.a",
    "voice.a.sky",
    "voice.a.wash",
    "voice.b",
    "voice.b.wash",
    "voice.b.blossom",
    "data.1",
    "data.2",
    "state.error",
];

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["tokens"] => tokens(false),
        ["tokens", "--check"] => tokens(true),
        _ => {
            eprintln!("usage: cargo xtask tokens [--check]");
            std::process::exit(2);
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf()
}

fn tokens(check: bool) -> Result<()> {
    let root = root();
    let skill = std::env::var_os("BLUEBIRD_SKILL")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(".agents/skills/bluebird-design-skill"));
    let resolve = skill.join("scripts/resolve.mjs");
    ensure!(
        resolve.exists(),
        "找不到 {}：bluebird 設計 skill 不在 git 裡，要先放到 .agents/skills/，或用 BLUEBIRD_SKILL 指定位置",
        resolve.display()
    );

    let mut resolved = Vec::new();
    for (_, _, _, state, overrides) in LIGHTS {
        let mut cmd = Command::new("node");
        cmd.arg(&resolve).args(["--line", state, "--json"]);
        if !overrides.is_empty() {
            cmd.args(["--override", overrides]);
        }
        let out = cmd.output().context("執行 node（需要 Node ≥ 18）")?;
        let json: Value = serde_json::from_slice(&out.stdout)
            .with_context(|| format!("resolve.mjs 的輸出不是 JSON：{state}"))?;
        ensure!(
            json["ok"] == true,
            "resolve.mjs 檢查不通過（{state}）：{}",
            json["errors"]
        );
        // 自己給的 override 會被報成警告（「override:role 舊 -> 新」），那是預期的；其他警告不行。
        ensure!(
            json["warnings"].as_array().is_some_and(|w| w
                .iter()
                .all(|w| w.as_str().is_some_and(|w| w.starts_with("override:")))),
            "resolve.mjs 有警告（{state}）：{}",
            json["warnings"]
        );
        resolved.push(json);
    }

    let code = rustfmt(&generate(&resolved)?)?;
    let path = root.join("crates/plume-theme/src/tokens.rs");
    if check {
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if current != code {
            bail!(
                "{} 和 skill 生成的結果不同：跑 `cargo xtask tokens` 重新生成（不要手改）",
                path.display()
            );
        }
        println!("tokens: ok");
    } else {
        std::fs::write(&path, code)?;
        println!("tokens: 寫入 {}", path.display());
    }
    Ok(())
}

fn generate(resolved: &[Value]) -> Result<String> {
    let version = resolved[0]["version"].as_str().unwrap_or("?");
    let mut s = String::new();
    s.push_str(&format!(
        "// @generated by `cargo xtask tokens` from bluebird-design-skill resolve.mjs {version}.\n\
         // 不要手改：調整 xtask 裡的 state 後重新生成。\n\n\
         use crate::*;\n\n\
         pub const SOURCE: &str = \"bluebird-design-skill resolve.mjs {version}\";\n\n"
    ));

    // 間距、圓角、動效三組光線都一樣：生成一份，並確認真的一樣。
    let first = &resolved[0];
    for (i, r) in resolved.iter().enumerate().skip(1) {
        ensure!(
            r["spacing"] == first["spacing"],
            "spacing 在 {} 不同",
            LIGHTS[i].1
        );
        ensure!(
            r["motion"] == first["motion"],
            "motion 在 {} 不同",
            LIGHTS[i].1
        );
        for k in [
            "radius-mark",
            "radius-control",
            "radius-card",
            "radius-panel",
            "radius-pill",
            "stroke-1",
            "stroke-2",
        ] {
            ensure!(
                r["shape"][k] == first["shape"][k],
                "{k} 在 {} 不同",
                LIGHTS[i].1
            );
        }
    }
    let sp = &first["spacing"];
    s.push_str(&format!(
        "pub const SPACING: Spacing = Spacing {{ s1: {}, s2: {}, s3: {}, s4: {}, section: {}, line_gap: {} }};\n\n",
        f(num(&sp["space-1"])?),
        f(num(&sp["space-2"])?),
        f(num(&sp["space-3"])?),
        f(num(&sp["space-4"])?),
        f(num(&sp["space-section"])?),
        f(num(&sp["line-gap"])?),
    ));
    let sh = &first["shape"];
    s.push_str(&format!(
        "pub const SHAPE: Shape = Shape {{ radius_mark: {}, radius_control: {}, radius_card: {}, radius_panel: {}, radius_pill: {}, stroke_1: {}, stroke_2: {} }};\n\n",
        f(px(&sh["radius-mark"])?),
        f(px(&sh["radius-control"])?),
        f(px(&sh["radius-card"])?),
        f(px(&sh["radius-panel"])?),
        f(px(&sh["radius-pill"])?),
        f(px(&sh["stroke-1"])?),
        f(px(&sh["stroke-2"])?),
    ));
    let mo = &first["motion"];
    let ease = text(&mo["ease"])?
        .strip_prefix("cubic-bezier(")
        .and_then(|e| e.strip_suffix(')'))
        .context("motion.ease 不是 cubic-bezier")?
        .split(',')
        .map(|v| v.trim().parse::<f64>().map(f))
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(ease.len() == 4, "motion.ease 要有四個值");
    s.push_str(&format!(
        "pub const MOTION: Motion = Motion {{ fast_ms: {}, base_ms: {}, slow_ms: {}, ease: [{}] }};\n\n",
        ms(&mo["motion-fast"])?,
        ms(&mo["motion-base"])?,
        ms(&mo["motion-slow"])?,
        ease.join(", "),
    ));

    for ((konst, name, label, state, _), r) in LIGHTS.iter().zip(resolved) {
        s.push_str(&light(konst, name, label, state, r)?);
    }
    Ok(s)
}

fn light(konst: &str, name: &str, label: &str, state: &str, r: &Value) -> Result<String> {
    let roles = r["roles"].as_object().context("roles")?;
    let role = |n: &str| -> Result<u32> {
        let hex = roles
            .get(n)
            .and_then(|v| v["hex"].as_str())
            .with_context(|| format!("{name}：缺少 role {n}"))?;
        hex_rgb(hex)
    };
    for n in roles.keys() {
        ensure!(
            ROLES.contains(&n.as_str()) || n == "light.warm",
            "{name}：skill 多了新的 role {n}，要先加進 plume-theme 的 Palette 與 xtask 的 ROLES"
        );
    }

    let mut s = format!(
        "/// {label}：`{state}`\npub const {konst}: UiTokens = UiTokens {{\n\
         name: \"{name}\", label: \"{label}\", state: \"{state}\", dark: {},\n\
         color: Palette {{\n",
        r["colorScheme"] == "dark"
    );
    for n in ROLES {
        s.push_str(&format!(
            "{}: Rgb(0x{:06x}),\n",
            n.replace('.', "_"),
            role(n)?
        ));
    }
    s.push_str("},\n");

    let paper = &r["paper"];
    match paper.get("lightLayer") {
        Some(l) if !l.is_null() => {
            ensure!(l["from"] == "top", "{name}：只支援從上緣來的窗光");
            let rgb = role(text(&l["role"])?)?;
            s.push_str(&format!(
                "light_layer: Some(LightLayer {{ tint: Tint {{ rgb: Rgb(0x{rgb:06x}), alpha: {} }}, stop: {} }}),\n",
                f(num(&l["alpha"])?),
                f(pct(&l["stop"])?),
            ));
        }
        _ => s.push_str("light_layer: None,\n"),
    }

    s.push_str("glows: &[\n");
    for g in paper["glows"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let rgb = g["rgb"].as_array().context("glow.rgb")?;
        let c = rgb
            .iter()
            .map(|v| v.as_u64().context("glow.rgb"))
            .collect::<Result<Vec<_>>>()?;
        let (cx, cy) = pair(&g["at"])?;
        let (rx, ry) = pair(&g["size"])?;
        s.push_str(&format!(
            "Glow {{ name: \"{}\", tint: Tint {{ rgb: Rgb(0x{:02x}{:02x}{:02x}), alpha: {} }}, center: ({}, {}), radius: ({}, {}), fade: {} }},\n",
            text(&g["name"])?,
            c[0],
            c[1],
            c[2],
            f(num(&g["a"])?),
            f(cx),
            f(cy),
            f(rx),
            f(ry),
            f(num(&g["fade"])? / 100.0),
        ));
    }
    s.push_str("],\n");
    let grain = paper["grain"]["opacity"].as_f64().unwrap_or(0.0);
    s.push_str(&format!("grain: {},\n", f(grain)));

    let shape = &r["shape"];
    for (field, key) in [
        ("shadow_float", "shadow-float"),
        ("shadow_panel", "shadow-panel"),
        ("shadow_lift", "shadow-lift"),
    ] {
        let css = text(&shape[key])?;
        // shadow-panel 後面接 `, var(--panel-highlight)`：高光另外生成。
        let first = css.split(", var(").next().unwrap_or(css);
        let (lengths, color) = shadow_parts(first)?;
        ensure!(
            lengths.len() == 3 && lengths[0] == 0.0,
            "{name}.{key}：只支援 `0 Ypx Bpx 顏色`：{css}"
        );
        let (rgb, alpha) = oklch_from(color, &role)?;
        s.push_str(&format!(
            "{field}: Shadow {{ y: {}, blur: {}, color: Tint {{ rgb: Rgb(0x{rgb:06x}), alpha: {} }} }},\n",
            f(lengths[1]),
            f(lengths[2]),
            f(alpha),
        ));
    }
    let hl = text(&shape["panel-highlight"])?;
    let (lengths, color) = shadow_parts(
        hl.strip_prefix("inset ")
            .with_context(|| format!("{name}.panel-highlight 不是 inset：{hl}"))?,
    )?;
    ensure!(
        lengths == [0.0, 1.0, 0.0],
        "{name}.panel-highlight 只支援 `inset 0 1px 0 顏色`：{hl}"
    );
    let (rgb, alpha) = oklch_from(color, &role)?;
    s.push_str(&format!(
        "panel_highlight: Tint {{ rgb: Rgb(0x{rgb:06x}), alpha: {} }},\n}};\n\n",
        f(alpha)
    ));
    Ok(s)
}

// ---------- 解析 ----------

fn text(v: &Value) -> Result<&str> {
    v.as_str().with_context(|| format!("應該是字串：{v}"))
}

fn num(v: &Value) -> Result<f64> {
    v.as_f64().with_context(|| format!("應該是數字：{v}"))
}

fn px(v: &Value) -> Result<f64> {
    let t = text(v)?;
    Ok(t.strip_suffix("px")
        .with_context(|| format!("應該是 px：{t}"))?
        .parse()?)
}

fn pct(v: &Value) -> Result<f64> {
    let t = text(v)?;
    Ok(t.trim()
        .strip_suffix('%')
        .with_context(|| format!("應該是百分比：{t}"))?
        .parse::<f64>()?
        / 100.0)
}

/// `"86% 2%"` → (0.86, 0.02)。
fn pair(v: &Value) -> Result<(f64, f64)> {
    let t = text(v)?;
    let mut it = t.split_whitespace().map(|p| pct(&Value::from(p)));
    match (it.next(), it.next(), it.next()) {
        (Some(a), Some(b), None) => Ok((a?, b?)),
        _ => bail!("應該是兩個百分比：{t}"),
    }
}

/// `".15s"` → 150。
fn ms(v: &Value) -> Result<u32> {
    let t = text(v)?;
    let secs: f64 = t
        .strip_suffix('s')
        .with_context(|| format!("應該是秒：{t}"))?
        .parse()?;
    Ok((secs * 1000.0).round() as u32)
}

fn hex_rgb(hex: &str) -> Result<u32> {
    let h = hex.strip_prefix('#').context("顏色要以 # 開頭")?;
    ensure!(h.len() == 6, "顏色要是 #rrggbb：{hex}");
    Ok(u32::from_str_radix(h, 16)?)
}

/// `"0 10px 34px oklch(…)"` → ([0, 10, 34], "oklch(…)")。
fn shadow_parts(css: &str) -> Result<(Vec<f64>, &str)> {
    let at = css
        .find("oklch(")
        .with_context(|| format!("陰影顏色要是 oklch(from var(--role) …)：{css}"))?;
    let lengths = css[..at]
        .split_whitespace()
        .map(|l| l.trim_end_matches("px").parse::<f64>())
        .collect::<Result<Vec<_>, _>>()?;
    Ok((lengths, css[at..].trim()))
}

/// `oklch(from var(--ink-body) l c h / 0.06)` 或 `oklch(from var(--surface-paper) calc(l * 0.4) c h / 0.2)`
/// → (sRGB, 透明度)。只支援改亮度的相對色。
fn oklch_from(css: &str, role: &dyn Fn(&str) -> Result<u32>) -> Result<(u32, f64)> {
    let inner = css
        .strip_prefix("oklch(from var(--")
        .and_then(|s| s.strip_suffix(')'))
        .with_context(|| format!("只支援 oklch(from var(--role) …)：{css}"))?;
    let (name, rest) = inner
        .split_once(')')
        .with_context(|| format!("缺少 var() 的右括號：{css}"))?;
    let (channels, alpha) = rest
        .split_once('/')
        .with_context(|| format!("缺少透明度：{css}"))?;
    let alpha: f64 = alpha.trim().parse()?;
    let channels = channels.trim();
    let scale = if channels == "l c h" {
        1.0
    } else if let Some(k) = channels
        .strip_prefix("calc(l * ")
        .and_then(|c| c.strip_suffix(") c h"))
    {
        k.trim().parse()?
    } else {
        bail!("只支援 `l c h` 或 `calc(l * k) c h`：{css}");
    };
    // CSS 變數名 --ink-body → role ink.body（voice-a-sky → voice.a.sky）。
    let role_name = ROLES
        .iter()
        .find(|r| r.replace('.', "-") == name)
        .with_context(|| format!("不認得的 role --{name}"))?;
    Ok((scale_oklab_lightness(role(role_name)?, scale), alpha))
}

// ---------- 顏色 ----------

fn scale_oklab_lightness(rgb: u32, k: f64) -> u32 {
    if k == 1.0 {
        return rgb;
    }
    let to_lin = |c: u32| {
        let v = c as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (
        to_lin((rgb >> 16) & 0xff),
        to_lin((rgb >> 8) & 0xff),
        to_lin(rgb & 0xff),
    );
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let ll = (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s) * k;
    let aa = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    let l = (ll + 0.3963377774 * aa + 0.2158037573 * bb).powi(3);
    let m = (ll - 0.1055613458 * aa - 0.0638541728 * bb).powi(3);
    let s = (ll - 0.0894841775 * aa - 1.2914855480 * bb).powi(3);
    let r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let b = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    let to_srgb = |v: f64| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u32
    };
    (to_srgb(r) << 16) | (to_srgb(g) << 8) | to_srgb(b)
}

/// 浮點數寫成 Rust 字面值：去掉多餘的位數，整數也帶小數點。
fn f(v: f64) -> String {
    let v = (v * 10_000.0).round() / 10_000.0;
    let s = format!("{v}");
    if s.contains('.') { s } else { format!("{s}.0") }
}

fn rustfmt(code: &str) -> Result<String> {
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("執行 rustfmt")?;
    child
        .stdin
        .take()
        .context("rustfmt stdin")?
        .write_all(code.as_bytes())?;
    let out = child.wait_with_output()?;
    ensure!(out.status.success(), "rustfmt 失敗：生成的程式碼有語法錯誤");
    Ok(String::from_utf8(out.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklab_round_trips_and_darkens() {
        assert_eq!(scale_oklab_lightness(0x26394a, 1.0), 0x26394a);
        // 乘 0.999999 應該幾乎不變（驗證正反轉換）。
        let same = scale_oklab_lightness(0x10161f, 0.999_999);
        assert!((same as i64 - 0x10161f).abs() <= 0x010101, "{same:06x}");
        let dark = scale_oklab_lightness(0xf7fafa, 0.4);
        assert!((dark & 0xff) < 0x50, "{dark:06x}");
    }

    #[test]
    fn parses_relative_oklch() {
        let role = |n: &str| -> Result<u32> {
            Ok(match n {
                "ink.body" => 0x26394a,
                _ => 0x10161f,
            })
        };
        let (rgb, a) = oklch_from("oklch(from var(--ink-body) l c h / 0.06)", &role).unwrap();
        assert_eq!((rgb, a), (0x26394a, 0.06));
        let (_, a) = oklch_from(
            "oklch(from var(--surface-paper) calc(l * 0.4) c h / 0.2)",
            &role,
        )
        .unwrap();
        assert_eq!(a, 0.2);
    }
}

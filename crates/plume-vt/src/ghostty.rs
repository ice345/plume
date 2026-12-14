//! libghostty-vt 1.x 實作。
//!
//! libghostty-vt 的型別都是 `!Send`：每個引擎只在建立它的執行緒上使用。

use std::hash::{Hash, Hasher};

use anyhow::{Context, Result, anyhow, bail};
use libghostty_vt::Terminal;
use libghostty_vt::effect::{self, ClipboardMime};
use libghostty_vt::fmt::{Format, Formatter};
use libghostty_vt::paste;
use libghostty_vt::point::{Coordinate, Point};
use libghostty_vt::render::{CellIterator, RenderState, RowIterator, Snapshot};
use libghostty_vt::screen::CellWide;
use libghostty_vt::snapshot::Decoder;
use plume_proto::GridSize;

use crate::VtEngine;

/// 快照時能重建的未完成轉義序列上限。PTY 的一次讀取可能在序列中間切斷。
const CONTINUATION_MAX_BYTES: usize = 64 * 1024;

pub struct GhosttyEngine {
    term: Terminal<'static>,
    render: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    size: GridSize,
}

impl std::fmt::Debug for GhosttyEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GhosttyEngine")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// 選取的單位：拖曳按格，雙擊按字，三擊按行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectUnit {
    Cell,
    Word,
    Line,
}

/// 貼上的結果。
#[derive(Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    /// 要送進 PTY 的位元組：已依 bracketed paste 模式編碼，危險的控制字元換成空白。
    Bytes(Vec<u8>),
    /// 內容可能直接執行命令（沒開 bracketed paste 卻含換行，或含 bracketed paste 的結束序列），
    /// 要先問使用者，確認後以 `allow_unsafe` 再貼一次。
    NeedsConfirmation,
}

#[derive(Default)]
struct Effects {
    responses: Vec<u8>,
}

impl effect::OnPtyWrite for Effects {
    fn on_pty_write(&mut self, _terminal: &Terminal<'_>, data: &[u8]) {
        self.responses.extend_from_slice(data);
    }
}

fn gh<T, E: std::fmt::Debug>(r: std::result::Result<T, E>) -> Result<T> {
    r.map_err(|e| anyhow!("libghostty: {e:?}"))
}

impl GhosttyEngine {
    fn wrap(mut term: Terminal<'static>, scrollback_lines: usize) -> Result<Self> {
        gh(term.set_continuation_max_bytes(CONTINUATION_MAX_BYTES))?;
        // 預設的位元組上限只有 10KB（以約 400KB 的 page 取整），會把行數上限架空；只用行數控制。
        gh(term.set_scrollback_max_bytes(Some(usize::MAX)))?;
        gh(term.set_scrollback_max_lines(Some(scrollback_lines)))?;
        gh(gh(term.register_effects(Effects::default()))?.with_on_pty_write())?;
        let size = GridSize::new(gh(term.cols())?, gh(term.rows())?);
        Ok(Self {
            term,
            render: gh(RenderState::new())?,
            rows: gh(RowIterator::new())?,
            cells: gh(CellIterator::new())?,
            size,
        })
    }

    /// 給渲染器用的底層終端。
    pub fn terminal(&self) -> &Terminal<'static> {
        &self.term
    }

    pub fn terminal_mut(&mut self) -> &mut Terminal<'static> {
        &mut self.term
    }

    /// 更新並取得渲染狀態，以及走訪列與格用的迭代器。
    ///
    /// 一個終端只能有**一份** RenderState：它按終端的髒行增量更新、並清掉髒標記；
    /// 兩份 RenderState 共用一個終端會互相吃掉更新（M0 在 GUI 上實測到：繪製用的那份
    /// 把髒行吃掉，雜湊用的那份就停在舊內容）。所以 GUI 繪製也走這裡。
    pub fn render(
        &mut self,
    ) -> Result<(
        Snapshot<'static, '_>,
        &mut RowIterator<'static>,
        &mut CellIterator<'static>,
    )> {
        let snapshot = gh(self.render.update(&self.term))?;
        Ok((snapshot, &mut self.rows, &mut self.cells))
    }

    /// 從 `anchor` 選到 `head`，兩端都含在內。座標是視口的（欄, 列），呼叫端負責夾在範圍內。
    ///
    /// 選取只存在 GUI 端的引擎裡。它是 tracked pin，會影響 resize 時的 reflow
    /// （見 docs/upstream/libghostty-patches.md §6），所以 GUI 在 resize 時清掉選取。
    pub fn select(&mut self, anchor: (u16, u16), head: (u16, u16), unit: SelectUnit) -> Result<()> {
        let t = &self.term;
        let at =
            |(x, y): (u16, u16)| gh(t.grid_ref(Point::Viewport(Coordinate { x, y: y as u32 })));
        let forward = (anchor.1, anchor.0) <= (head.1, head.0);
        let selection = match unit {
            SelectUnit::Cell => Some(t.select(at(anchor)?, at(head)?, false)),
            SelectUnit::Word => {
                // 雙擊後拖曳：兩端各自找「朝對方方向最近的字」，再取外側邊界。
                let near_anchor = gh(t.select_word_between(at(anchor)?, at(head)?).finish())?;
                let near_head = gh(t.select_word_between(at(head)?, at(anchor)?).finish())?;
                match (near_anchor, near_head) {
                    (Some(a), Some(h)) if forward => Some(t.select(a.start(), h.end(), false)),
                    (Some(a), Some(h)) => Some(t.select(h.start(), a.end(), false)),
                    (a, h) => a.or(h),
                }
            }
            SelectUnit::Line => {
                let (first, last) = if forward {
                    (anchor, head)
                } else {
                    (head, anchor)
                };
                let a = gh(t.select_line(at(first)?).finish())?;
                let b = gh(t.select_line(at(last)?).finish())?;
                match (a, b) {
                    (Some(a), Some(b)) => Some(t.select(a.start(), b.end(), false)),
                    (a, b) => a.or(b),
                }
            }
        };
        gh(t.set_selection(selection))?;
        Ok(())
    }

    pub fn select_all(&mut self) -> Result<()> {
        let t = &self.term;
        let all = gh(t.select_all())?;
        gh(t.set_selection(all))?;
        Ok(())
    }

    pub fn clear_selection(&mut self) -> Result<()> {
        gh(self.term.set_selection(None))?;
        Ok(())
    }

    pub fn has_selection(&self) -> bool {
        matches!(self.term.selection(), Ok(Some(_)))
    }

    /// 選取內容的純文字：軟換行接回同一行，去掉行尾空白。沒有選取時回傳 `None`。
    pub fn selection_text(&self) -> Result<Option<String>> {
        let t = &self.term;
        let Some(selection) = gh(t.selection())? else {
            return Ok(None);
        };
        let mut f = gh(Formatter::new(t))?;
        gh(f.set_format(Format::Plain))?;
        gh(f.set_unwrap(true))?;
        gh(f.set_trim(true))?;
        gh(f.set_selection(Some(selection)))?;
        let bytes = gh(f.format_alloc(None))?;
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// 把剪貼簿的文字編碼成要送進 PTY 的位元組。終端目前的模式（bracketed paste）
    /// 由 GUI 端的引擎決定：它和 daemon 端解析同一串輸出，模式一致。
    pub fn paste(&mut self, text: &str, allow_unsafe: bool) -> Result<PasteOutcome> {
        let _ = self.take_responses();
        let mimes = [ClipboardMime::new(b"text/plain")];
        let options = paste::Options::new()
            .with_source(paste::Source::Clipboard)
            .with_allow_unsafe(allow_unsafe);
        match self
            .term
            .paste(options, &mimes, |_, out| out.write_all(text.as_bytes()))
        {
            Ok(_) => Ok(PasteOutcome::Bytes(self.take_responses())),
            Err(libghostty_vt::Error::Rejected) => Ok(PasteOutcome::NeedsConfirmation),
            Err(e) => Err(anyhow!("libghostty paste: {e:?}")),
        }
    }

    /// 視口 (欄, 列) 上的連結：先看 OSC 8 超連結，再找輸出文字裡的網址（軟換行接起來找）。
    /// 只回傳 [`LINK_SCHEMES`] 裡的協定，其他（例如 `vscode://`）一律不開。
    pub fn link_at(&self, at: (u16, u16)) -> Result<Option<String>> {
        let t = &self.term;
        let cell = |x: u16, y: u32| gh(t.grid_ref(Point::Viewport(Coordinate { x, y })));
        let here = cell(at.0, at.1 as u32)?;
        let mut buf = vec![0u8; 4096];
        if let Ok(n) = here.hyperlink_uri(&mut buf)
            && n > 0
        {
            let uri = String::from_utf8_lossy(&buf[..n]).into_owned();
            return Ok(allowed_link(&uri).then_some(uri));
        }

        // 收集這個邏輯行（往上找到行首、往下找到行尾），記下每個字對應的格子。
        let rows = self.size.rows as u32;
        let mut top = at.1 as u32;
        while top > 0 && gh(gh(cell(0, top)?.row())?.is_wrap_continuation())? {
            top -= 1;
        }
        let mut bottom = at.1 as u32;
        while bottom + 1 < rows && gh(gh(cell(0, bottom)?.row())?.is_wrapped())? {
            bottom += 1;
        }
        let mut chars: Vec<char> = Vec::new();
        let mut owner: Vec<(u16, u32)> = Vec::new();
        for y in top..=bottom {
            for x in 0..self.size.cols {
                let r = cell(x, y)?;
                let c = gh(r.cell())?;
                if matches!(gh(c.wide())?, CellWide::SpacerTail | CellWide::SpacerHead) {
                    continue;
                }
                let mut g = ['\0'; 16];
                let n = gh(r.graphemes(&mut g)).unwrap_or(0);
                if n == 0 {
                    chars.push(' ');
                    owner.push((x, y));
                }
                for &ch in &g[..n] {
                    chars.push(ch);
                    owner.push((x, y));
                }
            }
        }
        let Some(i) = owner
            .iter()
            .position(|&(x, y)| (x, y) == (at.0, at.1 as u32))
        else {
            return Ok(None);
        };
        Ok(url_around(&chars, i))
    }

    /// 診斷用：列出作用區裡「有內容或有背景」的格子與游標，一行一格。兩端分歧時拿來 diff。
    pub fn grid_dump(&mut self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        self.walk_active(|y, x, g, look| {
            if g.is_empty() && look.bg == "None" && !look.inverse {
                return;
            }
            let text: String = g.iter().collect();
            out.push(format!(
                "{y:>3},{x:>3} {text:?} fg={} bg={} b={} i={} f={} inv={} hid={} s={} u={} w={}",
                look.fg,
                look.bg,
                look.bold as u8,
                look.italic as u8,
                look.faint as u8,
                look.inverse as u8,
                look.invisible as u8,
                look.strikethrough as u8,
                look.underline,
                look.wide
            ));
        })?;
        out.push(format!(
            "cursor {},{} visible={}",
            gh(self.term.cursor_y())?,
            gh(self.term.cursor_x())?,
            gh(self.term.is_cursor_visible())?
        ));
        Ok(out)
    }

    /// 逐格走訪作用區：回呼收到 (列, 欄, 字素, 外觀)。
    fn walk_active(&mut self, mut visit: impl FnMut(u16, u16, &[char], &CellLook)) -> Result<()> {
        if !gh(self.term.viewport_active())? {
            bail!("grid walk needs the viewport at the active area");
        }
        let snapshot = gh(self.render.update(&self.term))?;
        let mut row_iter = gh(self.rows.update(&snapshot))?;
        let mut y: u16 = 0;
        while let Some(row) = row_iter.next() {
            let mut cell_iter = gh(self.cells.update(row))?;
            let mut x: u16 = 0;
            while let Some(cell) = cell_iter.next() {
                let graphemes = gh(cell.graphemes())?;
                let style = gh(cell.style())?;
                let wide = match gh(gh(cell.raw_cell())?.wide())? {
                    CellWide::Narrow => 0,
                    CellWide::Wide => 1,
                    CellWide::SpacerTail => 2,
                    CellWide::SpacerHead => 3,
                };
                // 雜湊樣式本身的顏色規格（預設 / 色盤索引 / RGB），不用解析後的 RGB：
                // GUI 會套用 Plume 的終端主題，daemon 不會，兩端解析後的顏色本來就不同。
                let look = CellLook {
                    fg: format!("{:?}", style.fg_color),
                    bg: format!("{:?}", style.bg_color),
                    bold: style.bold,
                    italic: style.italic,
                    faint: style.faint,
                    inverse: style.inverse,
                    invisible: style.invisible,
                    strikethrough: style.strikethrough,
                    underline: format!("{:?}", style.underline),
                    wide,
                };
                visit(y, x, &graphemes, &look);
                x += 1;
            }
            y += 1;
        }
        Ok(())
    }
}

/// ⌘ 點擊可以開啟的協定。
pub const LINK_SCHEMES: &[&str] = &["http://", "https://", "file://", "mailto:"];

fn allowed_link(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    LINK_SCHEMES.iter().any(|s| lower.starts_with(s)) && uri.len() > 8
}

/// 在 `chars[i]` 所在的詞裡找網址：詞以空白與引號、角括號為界，去掉結尾的標點與不成對的右括號。
fn url_around(chars: &[char], i: usize) -> Option<String> {
    let stop = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`');
    if stop(chars[i]) {
        return None;
    }
    let mut start = i;
    while start > 0 && !stop(chars[start - 1]) {
        start -= 1;
    }
    let mut end = i + 1;
    while end < chars.len() && !stop(chars[end]) {
        end += 1;
    }
    let word: String = chars[start..end].iter().collect();
    // 網址可能前面黏著別的字（例如 `(https://…`）：從協定開始的地方切。
    let lower = word.to_ascii_lowercase();
    let offset = LINK_SCHEMES.iter().filter_map(|s| lower.find(s)).min()?;
    if start + word[..offset].chars().count() > i {
        return None; // 點的是協定前面的字
    }
    let mut url = word[offset..].to_owned();
    while let Some(last) = url.chars().last() {
        let unbalanced = |open: char, close: char| {
            last == close && url.matches(open).count() < url.matches(close).count()
        };
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
            || unbalanced('(', ')')
            || unbalanced('[', ']')
            || unbalanced('{', '}')
        {
            url.pop();
        } else {
            break;
        }
    }
    allowed_link(&url).then_some(url)
}

#[derive(Hash)]
struct CellLook {
    fg: String,
    bg: String,
    bold: bool,
    italic: bool,
    faint: bool,
    inverse: bool,
    invisible: bool,
    strikethrough: bool,
    underline: String,
    /// 0 窄、1 寬、2 寬字元的尾格、3 行尾換行的寬字元佔位
    wide: u8,
}

impl VtEngine for GhosttyEngine {
    fn new(size: GridSize, scrollback_lines: usize) -> Result<Self> {
        let term = gh(Terminal::new(size.cols, size.rows)).context("create terminal")?;
        Self::wrap(term, scrollback_lines)
    }

    fn restore(snapshot: &[u8], scrollback_lines: usize) -> Result<Self> {
        let decoder = gh(Decoder::new_buf(snapshot))?;
        let term = gh(decoder.decode()).context("decode snapshot")?;
        Self::wrap(term, scrollback_lines)
    }

    fn size(&self) -> GridSize {
        self.size
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.term.vt_write(bytes);
    }

    fn resize(&mut self, size: GridSize) -> Result<()> {
        gh(self.term.resize(size.cols, size.rows, 0, 0))?;
        self.size = size;
        Ok(())
    }

    fn snapshot(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        gh(self.term.encode_snapshot(&mut out)).context("encode snapshot")?;
        Ok(out)
    }

    fn grid_hash(&mut self) -> Result<u64> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.size.cols.hash(&mut h);
        self.size.rows.hash(&mut h);
        self.walk_active(|y, x, g, look| {
            if g.is_empty() && look.bg == "None" && !look.inverse {
                return;
            }
            (y, x).hash(&mut h);
            g.hash(&mut h);
            look.hash(&mut h);
        })?;
        let cursor = (
            gh(self.term.cursor_x())?,
            gh(self.term.cursor_y())?,
            gh(self.term.is_cursor_visible())?,
        );
        cursor.hash(&mut h);
        Ok(h.finish())
    }

    fn plain_text(&mut self) -> Result<String> {
        let mut lines = vec![String::new(); self.size.rows as usize];
        self.walk_active(|y, _x, g, look| {
            if let Some(line) = lines.get_mut(y as usize) {
                if look.wide >= 2 {
                    // 寬字元的佔位格：文字已在前一格輸出。
                } else if g.is_empty() {
                    line.push(' ');
                } else {
                    line.extend(g.iter());
                }
            }
        })?;
        let mut out = String::new();
        for l in lines {
            out.push_str(l.trim_end());
            out.push('\n');
        }
        Ok(out)
    }

    fn take_responses(&mut self) -> Vec<u8> {
        self.term
            .effect_handler_mut::<Effects>()
            .map(|e| std::mem::take(&mut e.responses))
            .unwrap_or_default()
    }
}

//! libghostty-vt 1.x 實作。
//!
//! libghostty-vt 的型別都是 `!Send`：每個引擎只在建立它的執行緒上使用。

use std::hash::{Hash, Hasher};

use anyhow::{Context, Result, anyhow, bail};
use libghostty_vt::Terminal;
use libghostty_vt::effect;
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

//! GUI 互動要用到的引擎功能：選取、複製的文字、貼上的編碼。

use plume_vt::{GhosttyEngine, GridSize, PasteOutcome, SelectUnit, VtEngine};

fn term(cols: u16, rows: u16, content: &[u8]) -> GhosttyEngine {
    let mut e = GhosttyEngine::new(GridSize::new(cols, rows), 100).unwrap();
    e.feed(content);
    e
}

#[test]
fn copies_cells_words_and_lines() {
    let mut e = term(40, 5, b"hello world\r\nsecond line here");
    e.select((0, 0), (4, 0), SelectUnit::Cell).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("hello"));
    e.select((7, 0), (7, 0), SelectUnit::Word).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("world"));
    e.select((2, 0), (8, 0), SelectUnit::Word).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("hello world"));
    e.select((3, 1), (3, 1), SelectUnit::Line).unwrap();
    assert_eq!(
        e.selection_text().unwrap().as_deref(),
        Some("second line here")
    );
    e.select((3, 1), (0, 0), SelectUnit::Line).unwrap();
    assert_eq!(
        e.selection_text().unwrap().as_deref(),
        Some("hello world\nsecond line here")
    );
    e.clear_selection().unwrap();
    assert!(!e.has_selection());
    assert_eq!(e.selection_text().unwrap(), None);
}

#[test]
fn copy_joins_soft_wrapped_lines_and_keeps_cjk() {
    // 10 欄：第一行自動換行成兩列；寬字元佔兩格。
    let mut e = term(10, 4, "0123456789abc\r\n羽毛終端".as_bytes());
    e.select((0, 0), (2, 1), SelectUnit::Cell).unwrap();
    assert_eq!(
        e.selection_text().unwrap().as_deref(),
        Some("0123456789abc")
    );
    e.select((0, 2), (7, 2), SelectUnit::Cell).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("羽毛終端"));
}

#[test]
fn paste_follows_bracketed_paste_mode() {
    let mut e = term(40, 5, b"");
    assert_eq!(
        e.paste("ls -la", false).unwrap(),
        PasteOutcome::Bytes(b"ls -la".to_vec())
    );
    // 沒開 bracketed paste：換行會直接執行，要先確認；確認後換行變成 CR。
    assert_eq!(
        e.paste("ls\nrm -rf x", false).unwrap(),
        PasteOutcome::NeedsConfirmation
    );
    assert_eq!(
        e.paste("ls\nrm -rf x", true).unwrap(),
        PasteOutcome::Bytes(b"ls\rrm -rf x".to_vec())
    );
    // shell 開了 bracketed paste：整段包起來，多行也安全。
    e.feed(b"\x1b[?2004h");
    let PasteOutcome::Bytes(b) = e.paste("echo a\necho b", false).unwrap() else {
        panic!("bracketed multi-line paste should not need confirmation");
    };
    assert!(
        b.starts_with(b"\x1b[200~") && b.ends_with(b"\x1b[201~"),
        "{b:?}"
    );
    // 內容裡夾帶結束序列：可能跳出 bracketed paste，要確認。
    assert_eq!(
        e.paste("a\x1b[201~\nrm -rf x\n", false).unwrap(),
        PasteOutcome::NeedsConfirmation
    );
}

#[test]
fn selection_does_not_change_the_grid_hash() {
    let mut e = term(40, 5, b"hello world");
    let before = e.grid_hash().unwrap();
    e.select((0, 0), (4, 0), SelectUnit::Cell).unwrap();
    assert_eq!(e.grid_hash().unwrap(), before);
}

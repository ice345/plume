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

#[test]
fn finds_links_under_the_pointer() {
    let e = term(
        40,
        6,
        b"see https://example.com/a_(b). ok\r\n\x1b]8;;https://plume.test/x\x1b\\here\x1b]8;;\x1b\\ vscode://x\r\nmailto:me@example.com",
    );
    assert_eq!(
        e.link_at((10, 0)).unwrap().as_deref(),
        Some("https://example.com/a_(b)")
    );
    assert_eq!(e.link_at((1, 0)).unwrap(), None, "plain word");
    assert_eq!(e.link_at((31, 0)).unwrap(), None, "after the URL");
    assert_eq!(
        e.link_at((2, 1)).unwrap().as_deref(),
        Some("https://plume.test/x"),
        "OSC 8"
    );
    assert_eq!(e.link_at((8, 1)).unwrap(), None, "scheme not allowed");
    assert_eq!(
        e.link_at((3, 2)).unwrap().as_deref(),
        Some("mailto:me@example.com")
    );
}

#[test]
fn finds_links_across_soft_wraps() {
    // 20 欄：網址被自動換行切成兩列，點哪一段都要拿到完整網址。
    let e = term(20, 4, b"go https://example.com/long/path end");
    let url = Some("https://example.com/long/path");
    assert_eq!(e.link_at((5, 0)).unwrap().as_deref(), url);
    assert_eq!(e.link_at((3, 1)).unwrap().as_deref(), url);
    assert_eq!(e.link_at((15, 1)).unwrap(), None);
}

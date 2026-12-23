//! Small files made to use up memory or time. Each must be refused or kept small.
use sheetlog_core::{preview_workbook, read_meta, read_workbook, ReadError};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/limits/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn long_text_repeated_in_many_cells_is_shortened_on_screen() {
    // 5.6 KB on disk, 1 GB when every cell's text is written out in full.
    let wb = read_workbook(&file("repeated-text.xlsx")).unwrap();
    let json = serde_json::to_string(&preview_workbook(&wb)).unwrap();
    assert!(json.len() < 64 << 20, "{} bytes", json.len());
}

#[test]
fn formulas_copied_to_many_cells_are_limited() {
    assert_eq!(read_workbook(&file("copied-formulas.xlsx")).err(), Some(ReadError::TooLarge));
}

#[test]
fn thousands_of_sheets_are_refused() {
    assert_eq!(read_workbook(&file("many-sheets.xlsx")).err(), Some(ReadError::TooLarge));
}

#[test]
fn a_huge_author_field_is_not_unpacked() {
    // Checked on every save, so it must stay cheap: only the start of the part is read.
    assert!(read_meta(&file("large-author.xlsx")).unwrap().author.is_none_or(|a| a.chars().count() <= 200));
}

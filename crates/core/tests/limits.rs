//! Small files made to use up memory or time. Each must be refused or kept small.
use sheetlog_core::{compare_documents, read, Kind, preview_workbook, read_meta, read_workbook, ReadError};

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
    assert!(read_meta(&file("large-author.xlsx"), Kind::Excel).unwrap().author.is_none_or(|a| a.chars().count() <= 200));
}

#[test]
fn millions_of_parts_are_refused() {
    assert_eq!(read_meta(&many_parts(200_000), Kind::Excel).err(), Some(ReadError::TooLarge));
    assert!(read_meta(&many_parts(5_000), Kind::Excel).is_ok());
}

/// Each part listed takes 47 bytes in the file, but several hundred in memory.
fn many_parts(n: u64) -> Vec<u8> {
    let mut b = Vec::new();
    let put = |b: &mut Vec<u8>, sizes: &[(u64, usize)]| sizes.iter().for_each(|(v, n)| b.extend(&v.to_le_bytes()[..*n]));
    let name = b"xl/workbook.xml";
    put(&mut b, &[(0x0403_4b50, 4), (20, 2), (0, 2), (0, 2), (0, 2), (33, 2), (0, 4), (0, 4), (0, 4), (name.len() as u64, 2), (0, 2)]);
    b.extend(name);
    let start = b.len() as u64;
    for i in 0..n {
        let name = if i == 0 { name.to_vec() } else { format!("{i:x}").into_bytes() };
        put(&mut b, &[(0x0201_4b50, 4), (20, 2), (20, 2), (0, 2), (0, 2), (0, 2), (33, 2), (0, 4), (0, 4), (0, 4), (name.len() as u64, 2), (0, 8), (0, 4), (0, 4)]);
        b.extend(&name);
    }
    let end = b.len() as u64;
    put(&mut b, &[(0x0606_4b50, 4), (44, 8), (45, 2), (45, 2), (0, 4), (0, 4), (n, 8), (n, 8), (end - start, 8), (start, 8)]);
    put(&mut b, &[(0x0706_4b50, 4), (0, 4), (end, 8), (1, 4)]);
    put(&mut b, &[(0x0605_4b50, 4), (0, 4), (0xffff, 2), (0xffff, 2), (0xffff_ffff, 4), (0xffff_ffff, 4), (0, 2)]);
    b
}

/// A document with this inside its body.
fn docx(body: impl Iterator<Item = String>) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"<w:document><w:body>").unwrap();
    body.for_each(|s| z.write_all(s.as_bytes()).unwrap());
    z.write_all(b"</w:body></w:document>").unwrap();
    z.finish().unwrap().into_inner()
}

fn p(text: impl std::fmt::Display) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

#[test]
fn a_document_that_unpacks_to_gigabytes_is_refused() {
    let block = p("a".repeat(1 << 20));
    let bomb = docx((0..300).map(|_| block.clone()));
    assert!(bomb.len() < 2 << 20);
    assert_eq!(read(&bomb, Kind::Word).err(), Some(ReadError::TooLarge));
}

#[test]
fn a_document_with_too_many_paragraphs_is_refused() {
    let many = docx((0..600_000).map(|_| p("a")));
    assert_eq!(read(&many, Kind::Word).err(), Some(ReadError::TooLarge));
}

/// Nothing in common, repeated text and one endless paragraph are the slowest to compare.
#[test]
fn hard_documents_are_compared_in_reasonable_time() {
    let start = std::time::Instant::now();
    let docs = |a: Vec<u8>, b: Vec<u8>| {
        let c = compare_documents(Some(&read(&a, Kind::Word).unwrap()), &read(&b, Kind::Word).unwrap(), &|| false);
        let json = serde_json::to_string(&c.unwrap_or_else(|_| panic!("cancelled"))).unwrap();
        assert!(json.len() < 32 << 20, "{} bytes", json.len());
    };
    docs(docx((0..60_000).map(|i| p(format!("old {i}")))), docx((0..60_000).map(|i| p(format!("new {}", i * 7)))));
    docs(docx((0..60_000).map(|i| p(i % 3))), docx((0..60_000).map(|i| p(i % 5))));
    let words = |k: u64| (0..200_000u64).map(|i| format!("w{} ", i * k % 997)).collect::<String>();
    docs(docx([p(words(3))].into_iter()), docx([p(words(5))].into_iter()));
    assert!(start.elapsed().as_secs() < 40, "{:?}", start.elapsed());
}

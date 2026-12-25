//! The Rust engine must agree with the reference results in /fixtures.
use sheetlog_core::*;
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::PathBuf,
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn cases() -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(root()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

#[test]
fn matches_reference() {
    let mut bad = Vec::new();
    for dir in cases() {
        let read = |n: &str| read_workbook(&fs::read(dir.join(n)).unwrap()).unwrap();
        let (a, b) = (read("a.xlsx"), read("b.xlsx"));
        let want: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("expected.json")).unwrap()).unwrap();
        let got = serde_json::json!({ "diff": diff_workbooks(&a, &b), "preview": preview_workbook(&b) });
        if got != want {
            let out = std::env::temp_dir().join(format!("sheetlog-{}.json", dir.file_name().unwrap().to_string_lossy()));
            fs::write(&out, serde_json::to_string_pretty(&got).unwrap()).unwrap();
            bad.push(out);
        }
    }
    assert!(cases().len() >= 15);
    assert!(bad.is_empty(), "different results, see {bad:#?}");
}

#[test]
fn cancelling_stops() {
    let wb = read_workbook(&fs::read(root().join("sorted/a.xlsx")).unwrap()).unwrap();
    assert!(diff_workbooks_with(&wb, &wb, &|| true).is_err());
}

#[test]
fn meta_and_partial_files() {
    let buf = fs::read(root().join("sorted/a.xlsx")).unwrap();
    assert_eq!(read_meta(&buf, Kind::Excel).unwrap().author.as_deref(), Some("Tester"));
    for cut in [0, 10, buf.len() / 2, buf.len() - 40] {
        assert!(read_meta(&buf[..cut], Kind::Excel).is_err());
    }
    let locked = [0xd0, 0xcf, 0x11, 0xe0, 0, 0];
    assert!(read_meta(&locked, Kind::Word).unwrap().encrypted);
    assert_eq!(read_workbook(&locked).err(), Some(ReadError::Encrypted));
}

/// Unpacks a workbook, lets `f` alter each part, and packs it again with valid checksums.
fn repack(buf: &[u8], mut f: impl FnMut(&mut Vec<u8>)) -> Vec<u8> {
    let mut src = zip::ZipArchive::new(Cursor::new(buf)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let mut part = src.by_index(i).unwrap();
        let name = part.name().unwrap().to_string();
        let mut data = Vec::new();
        part.read_to_end(&mut data).unwrap();
        f(&mut data);
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        out.start_file(name, stored).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// Damaged files may be refused, but must never panic or hang.
#[test]
fn damaged_files_never_panic() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let bits: [&[u8]; 9] = [b"<", b">", b"&", b"\"", b"9999999999", b"$A$1:XFD1048576", b"-", b"<c r=\"XFD1048576\"><v>1</v></c>", b"'"];
    let (mut read, mut total) = (0, 0);
    for dir in cases() {
        let good = fs::read(dir.join("a.xlsx")).unwrap();
        let wb = read_workbook(&good).unwrap();
        for _ in 0..200 {
            let buf = repack(&good, |part| {
                if rnd(3) > 0 {
                    return;
                }
                let i = rnd(part.len());
                match rnd(3) {
                    0 => part[i] = rnd(256) as u8,
                    1 => drop(part.splice(i..i, bits[rnd(bits.len())].iter().copied())),
                    _ => drop(part.drain(i..(i + 1 + rnd(12)).min(part.len()))),
                }
            });
            let _ = read_meta(&buf, Kind::Excel);
            total += 1;
            if let Ok(w) = read_workbook(&buf) {
                read += 1;
                diff_workbooks(&wb, &w);
                diff_workbooks(&w, &wb);
            }
        }
    }
    // Otherwise the damage never got as far as the code this is meant to test.
    assert!(read > total / 5, "only {read} of {total} files were readable");
}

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
    all_cases().into_iter().filter(|p| p.join("a.xlsx").exists()).collect()
}

fn all_cases() -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(root()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// One side of a case, whatever kind of file it is.
fn side(dir: &std::path::Path, stem: &str) -> (Vec<u8>, Kind) {
    let file = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_stem().is_some_and(|s| s == stem)).unwrap();
    (fs::read(&file).unwrap(), Kind::of(file.to_str().unwrap()).unwrap())
}

/// Set UPDATE_FIXTURES=1 to accept new results, then read them before committing.
#[test]
fn word_and_powerpoint_match_reference() {
    let mut seen = 0;
    for dir in all_cases().into_iter().filter(|d| !d.join("a.xlsx").exists()) {
        let load = |s: &str| {
            let (buf, kind) = side(&dir, s);
            read(&buf, kind).unwrap()
        };
        let (a, b) = (load("a"), load("b"));
        let show = |old| serde_json::to_value(compare_documents(old, &b, &|| false).unwrap_or_else(|_| panic!("cancelled"))).unwrap();
        let got = serde_json::json!({ "diff": show(Some(&a)), "preview": show(None) });
        let file = dir.join("expected.json");
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            fs::write(&file, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
        }
        let want: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert!(got == want, "{} gives a different result", dir.display());
        // Comparing a file with itself finds nothing.
        let same = serde_json::to_value(compare_documents(Some(&b), &b, &|| false).unwrap_or_else(|_| panic!("cancelled"))).unwrap();
        assert!(same["counts"].as_object().unwrap().values().all(|n| n == 0), "{}: {}", dir.display(), same["counts"]);
        seen += 1;
    }
    assert!(seen >= 3);
}

/// The combined entry point must give the interface exactly what it got before.
#[test]
fn excel_results_are_unchanged() {
    for dir in cases() {
        let (a, b) = (side(&dir, "a").0, side(&dir, "b").0);
        let load = |buf: &[u8]| read(buf, Kind::Excel).unwrap();
        let got = compare_documents(Some(&load(&a)), &load(&b), &|| false).unwrap_or_else(|_| panic!("cancelled"));
        let want = diff_workbooks(&read_workbook(&a).unwrap(), &read_workbook(&b).unwrap());
        assert_eq!(serde_json::to_string(&got).unwrap(), serde_json::to_string(&want).unwrap());
    }
}

#[test]
fn different_kinds_are_not_compared() {
    let load = |c: &str| {
        let (buf, kind) = side(&root().join(c), "a");
        read(&buf, kind).unwrap()
    };
    assert!(compare_documents(Some(&load("sorted")), &load("word-contract"), &|| false).is_err());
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
    let bits: [&[u8]; 14] = [b"<w:p>", b"</w:p>", b"<w:tbl><w:tr><w:tc>", b"<mc:Fallback>", b"\t", b"<", b">", b"&", b"\"", b"9999999999", b"$A$1:XFD1048576", b"-", b"<c r=\"XFD1048576\"><v>1</v></c>", b"'"];
    let (mut readable, mut total) = (0, 0);
    for dir in all_cases() {
        let (good, kind) = side(&dir, "a");
        let wb = read(&good, kind).unwrap();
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
            let _ = read_meta(&buf, kind);
            total += 1;
            if let Ok(w) = read(&buf, kind) {
                readable += 1;
                let _ = compare_documents(Some(&wb), &w, &|| false);
                let _ = compare_documents(Some(&w), &wb, &|| false);
                let _ = compare_documents(None, &w, &|| false);
            }
        }
    }
    // Otherwise the damage never got as far as the code this is meant to test.
    assert!(readable > total / 5, "only {readable} of {total} files were readable");
}

/// Office finds macros by how they are referred to, not by the name of the part.
#[test]
fn macros_are_found_whatever_they_are_called() {
    let pack = |parts: &[(&str, &str)]| {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [("word/document.xml", "<w:document/>")].iter().chain(parts) {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(data.as_bytes()).unwrap();
        }
        read(&z.finish().unwrap().into_inner(), Kind::Word).unwrap()
    };
    let rel = |kind: &str, target: &str| format!("<Relationships><Relationship Id=\"r\" Type=\"http://schemas.microsoft.com/office/2006/relationships/{kind}\" Target=\"{target}\"/></Relationships>");
    let warned = |a: &Document, b: &Document| {
        let c = compare_documents(Some(a), b, &|| false).unwrap_or_else(|_| panic!("cancelled"));
        serde_json::to_value(c).unwrap()["warnings"][0]["type"].as_str().unwrap_or("nothing").to_string()
    };
    let (vba, sheet) = (rel("vbaProject", "data.bin"), rel("xlMacrosheet", "/xl/macrosheets/sheet1.xml"));
    let none = pack(&[]);
    let one = pack(&[("word/data.bin", "one"), ("word/_rels/document.xml.rels", &vba)]);
    assert_eq!(warned(&none, &one), "macrosAdded", "another name");
    assert_eq!(warned(&none, &pack(&[("word/DATA.bin", "one"), ("word/_RELS/document.xml.RELS", &vba)])), "macrosAdded", "other capitals");
    assert_eq!(warned(&none, &pack(&[("word/_rels/document.xml.rels", &rel("vbaProject", "missing.bin"))])), "macrosAdded", "not where it should be");
    assert_eq!(warned(&none, &pack(&[("xl/macrosheets/sheet1.xml", "x"), ("word/_rels/document.xml.rels", &sheet)])), "macrosAdded", "macro sheet");
    let types = "<Types><Override PartName=\"/word/x.bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/></Types>";
    assert_eq!(warned(&none, &pack(&[("[Content_Types].xml", types), ("word/x.bin", "one")])), "macrosAdded", "by its type");
    let decoy = pack(&[("a/vbaProject.bin", "same"), ("word/data.bin", "one"), ("word/_rels/document.xml.rels", &vba)]);
    let swapped = pack(&[("a/vbaProject.bin", "same"), ("word/data.bin", "two"), ("word/_rels/document.xml.rels", &vba)]);
    assert_eq!(warned(&decoy, &swapped), "macrosChanged");
    assert_eq!(warned(&one, &one), "nothing");
}

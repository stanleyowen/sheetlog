//! `compare a.docx b.docx` prints what changed as JSON; `compare a.docx` prints what it says.
//! Timings go to the error output.
use sheetlog_core::*;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    let start = Instant::now();
    let read = |p: &String| Ok::<_, Box<dyn std::error::Error>>(read(&std::fs::read(p)?, Kind::of(p).ok_or("not a supported file")?)?);
    let files = paths.iter().map(read).collect::<Result<Vec<_>, _>>()?;
    let (old, new) = match &files[..] {
        [a, b] => (Some(a), b),
        [b] => (None, b),
        _ => return Err("give one or two files".into()),
    };
    eprintln!("read in {:?}", start.elapsed());
    let start = Instant::now();
    let c = compare_documents(old, new, &|| false).map_err(|_| "these are different kinds of files")?;
    eprintln!("compared in {:?}", start.elapsed());
    println!("{}", serde_json::to_string_pretty(&c)?);
    Ok(())
}

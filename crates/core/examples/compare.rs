//! `compare a.xlsx b.xlsx` prints timings and counts; `compare a.xlsx` prints its cells as JSON.
use sheetlog_core::*;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    let start = Instant::now();
    let books = paths.iter().map(|p| Ok(read_workbook(&std::fs::read(p)?)?)).collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let read = start.elapsed();
    if let [a, b] = &books[..] {
        let start = Instant::now();
        let d = diff_workbooks(a, b);
        println!("read {read:?}, compare {:?}", start.elapsed());
        for s in d.sheets {
            println!("{}: {} {:?}", s.name, s.status, s.counts);
        }
    } else {
        println!("{}", serde_json::to_string(&preview_workbook(&books[0]))?);
    }
    Ok(())
}

//! A small read-only .xlsx/.xlsm reader: values, formulas and date formats.
//! Never runs macros or formulas and never follows external links.
use crate::kind::Kind;
use crate::refs::{col_to_num, shift_formula};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::rc::Rc;

/// Limits are on what is actually unpacked, not on what the file claims.
const MAX_UNPACKED: u64 = 1 << 30;
const MAX_CELLS: usize = 8_000_000;
/// A shared formula is written once but copied into every cell that uses it.
const MAX_COPIED: u64 = 256 << 20;
const MAX_PARTS: usize = 100_000;
const MAX_SHEETS: usize = 1000;
/// Excel allows 31 characters.
const MAX_SHEET_NAME: usize = 255;
const MAX_ROW: u32 = 1_048_576;
const MAX_COL: u32 = 16_384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// Not an Office file, or not completely written yet.
    Invalid(String),
    Encrypted,
    TooLarge,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(why) => write!(f, "This file can’t be read ({why})"),
            Self::Encrypted => write!(f, "This version is password-protected, so its contents can’t be shown. You can still restore it."),
            Self::TooLarge => write!(f, "This file is too large to compare. You can still restore it."),
        }
    }
}
impl std::error::Error for ReadError {}

type Result<T> = std::result::Result<T, ReadError>;
fn invalid(e: impl std::fmt::Display) -> ReadError {
    ReadError::Invalid(e.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Empty,
    Num(f64),
    Text(Rc<str>),
    Bool(bool),
    Error(Rc<str>),
}

#[derive(Debug, Clone)]
pub(crate) struct Cell {
    pub value: Value,
    /// As shown to the user.
    pub shown: Rc<str>,
    pub formula: Option<Box<str>>,
}

pub(crate) struct Row {
    pub num: u32,
    /// Sorted by column.
    pub cells: Vec<(u32, Cell)>,
}

impl Row {
    pub fn get(&self, col: u32) -> Option<&Cell> {
        self.cells.binary_search_by_key(&col, |c| c.0).ok().map(|i| &self.cells[i].1)
    }
}

pub(crate) struct Sheet {
    pub name: String,
    /// Sorted by row number. Blank rows are left out.
    pub rows: Vec<Row>,
}

pub struct Workbook {
    pub(crate) sheets: Vec<Sheet>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    /// The name Office stored in the file. It can be missing or wrong.
    pub author: Option<String>,
    pub encrypted: bool,
}

/// Password-protected files are stored in an OLE container instead of a zip.
pub fn is_encrypted(buf: &[u8]) -> bool {
    buf.starts_with(&[0xd0, 0xcf, 0x11, 0xe0])
}

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

struct Package<'a> {
    zip: Zip<'a>,
    left: u64,
}

struct Limited<'l, R> {
    inner: R,
    left: &'l mut u64,
    hit: &'l mut bool,
}

impl<R: Read> Read for Limited<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n as u64 > *self.left {
            *self.hit = true;
            return Err(std::io::Error::other("too large"));
        }
        *self.left -= n as u64;
        Ok(n)
    }
}

enum Ev<'e> {
    Open(&'e str, &'e BytesStart<'e>),
    Text(&'e str),
    Close(&'e str),
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attr(tag: &BytesStart, name: &str) -> Option<String> {
    tag.attributes().flatten().find_map(|a| {
        let key: &str = a.key.as_ref();
        (key == name).then(|| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))?
    })
}

/// Streams XML as open/text/close events, without namespace prefixes.
fn walk(src: impl BufRead, mut f: impl FnMut(Ev) -> Result<()>) -> Result<()> {
    let mut xml = Reader::from_reader(src);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf).map_err(invalid)? {
            Event::Start(t) => f(Ev::Open(local(t.name().as_ref()), &t))?,
            Event::Empty(t) => {
                f(Ev::Open(local(t.name().as_ref()), &t))?;
                f(Ev::Close(local(t.name().as_ref())))?;
            }
            Event::End(t) => f(Ev::Close(local(t.name().as_ref())))?,
            Event::Text(t) => f(Ev::Text(&t.xml10_content()))?,
            Event::CData(t) => f(Ev::Text(&t.xml10_content()))?,
            Event::GeneralRef(r) => {
                if let Some(c) = r.resolve_char_ref().map_err(invalid)? {
                    f(Ev::Text(c.encode_utf8(&mut [0; 4])))?;
                } else {
                    // Only XML's own five entities: custom ones are never expanded.
                    let s = match &*r.xml10_content() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    };
                    f(Ev::Text(s))?;
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

impl<'a> Package<'a> {
    fn open(buf: &'a [u8]) -> Result<Self> {
        if is_encrypted(buf) {
            return Err(ReadError::Encrypted);
        }
        // Every listed part takes memory, even an empty one. Real files have a few thousand at most.
        // Counting where the records start can't be fooled by what the file says about itself.
        if memchr::memmem::find_iter(buf, b"PK\x01\x02").take(MAX_PARTS + 1).count() > MAX_PARTS {
            return Err(ReadError::TooLarge);
        }
        let zip = zip::ZipArchive::new(Cursor::new(buf)).map_err(invalid)?;
        Ok(Self { zip, left: MAX_UNPACKED })
    }

    /// Returns false if the part doesn't exist.
    fn walk(&mut self, name: &str, f: impl FnMut(Ev) -> Result<()>) -> Result<bool> {
        let Some(i) = self.zip.index_for_name(name) else { return Ok(false) };
        let inner = self.zip.by_index(i).map_err(invalid)?;
        let mut hit = false;
        let r = walk(BufReader::with_capacity(1 << 16, Limited { inner, left: &mut self.left, hit: &mut hit }), f);
        if hit {
            return Err(ReadError::TooLarge);
        }
        r.map(|()| true)
    }

    fn rels(&mut self, name: &str) -> Result<HashMap<String, (String, String)>> {
        let mut out = HashMap::new();
        self.walk(name, |e| {
            if let Ev::Open("Relationship", t) = e {
                if let (Some(id), Some(kind), Some(target)) = (attr(t, "Id"), attr(t, "Type"), attr(t, "Target")) {
                    out.insert(id, (kind, target));
                }
            }
            Ok(())
        })?;
        Ok(out)
    }
}

fn resolve(dir: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    let mut bits: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for b in target.split('/') {
        match b {
            ".." => {
                bits.pop();
            }
            "." => {}
            _ => bits.push(b),
        }
    }
    bits.join("/")
}

/// Cheap check that a file was completely written, plus who saved it.
pub fn read_meta(buf: &[u8], kind: Kind) -> Result<Meta> {
    if is_encrypted(buf) {
        return Ok(Meta { author: None, encrypted: true });
    }
    let mut p = Package::open(buf)?;
    if !p.zip.file_names().flatten().any(|n| kind.is_main_part(&n)) {
        return Err(invalid(format!("it isn’t a complete {} file", kind.app())));
    }
    let (mut author, mut inside) = (String::new(), false);
    // This runs on every save, so only a small part is ever unpacked.
    p.left = 64 << 10;
    // A damaged author field shouldn't stop a version from being kept.
    let _ = p.walk("docProps/core.xml", |e| {
        match e {
            Ev::Open(n, _) => inside = n == "lastModifiedBy",
            Ev::Text(s) if inside && author.len() < 1000 => author.push_str(s),
            Ev::Close(_) => inside = false,
            _ => {}
        }
        Ok(())
    });
    let author: String = author.trim().chars().take(200).collect();
    Ok(Meta { author: (!author.is_empty()).then_some(author), encrypted: false })
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Plain,
    Percent,
    Date,
}

fn classify(code: &str) -> Format {
    let first = code.split(';').next().unwrap_or("");
    let mut bare = String::new();
    let mut it = first.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => while it.next().is_some_and(|c| c != '"') {},
            '\\' | '_' | '*' => {
                it.next();
            }
            '[' => {
                let inner: String = it.by_ref().take_while(|c| *c != ']').collect();
                // [h] is elapsed time; [Red] and [$-409] are not.
                if !inner.is_empty() && inner.chars().all(|c| "hmsHMS".contains(c)) {
                    bare.push_str(&inner);
                }
            }
            _ => bare.push(c.to_ascii_lowercase()),
        }
    }
    if !bare.contains("general") && bare.contains(['y', 'm', 'd', 'h', 's']) {
        Format::Date
    } else if bare.contains('%') {
        Format::Percent
    } else {
        Format::Plain
    }
}

fn read_styles(p: &mut Package, name: &str) -> Result<Vec<Format>> {
    let (mut custom, mut ids, mut in_xfs) = (HashMap::new(), Vec::new(), false);
    p.walk(name, |e| {
        match e {
            Ev::Open("numFmt", t) => {
                if let (Some(id), Some(code)) = (attr(t, "numFmtId"), attr(t, "formatCode")) {
                    custom.insert(id, classify(&code));
                }
            }
            Ev::Open("cellXfs", _) => in_xfs = true,
            Ev::Close("cellXfs") => in_xfs = false,
            Ev::Open("xf", t) if in_xfs => ids.push(attr(t, "numFmtId").unwrap_or_default()),
            _ => {}
        }
        Ok(())
    })?;
    Ok(ids
        .iter()
        .map(|id| {
            custom.get(id).copied().unwrap_or(match id.parse().unwrap_or(0u32) {
                14..=22 | 27..=36 | 45..=47 | 50..=58 => Format::Date,
                9 | 10 => Format::Percent,
                _ => Format::Plain,
            })
        })
        .collect())
}

/// Rounds to `digits` significant digits and prints without float noise.
pub(crate) fn number(n: f64, digits: usize) -> String {
    let n: f64 = format!("{:.*e}", digits - 1, n).parse().unwrap_or(n);
    if n == 0.0 {
        return "0".into();
    }
    if (1e-6..1e21).contains(&n.abs()) {
        return n.to_string();
    }
    let s = format!("{n:e}");
    if s.contains("e-") { s } else { s.replace('e', "e+") }
}

fn date(v: f64, d1904: bool) -> String {
    let secs = (v * 86400.0).round() as i64;
    let (days, s) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let mut time = format!("{:02}:{:02}", s / 3600, s / 60 % 60);
    if s % 60 != 0 {
        time.push_str(&format!(":{:02}", s % 60));
    }
    if v < 1.0 {
        return time;
    }
    // Days since 1970. Excel counts a 29 Feb 1900 that never existed.
    let z = days + if d1904 { -24107 } else if v < 60.0 { -25568 } else { -25569 } + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let day = format!("{y:04}-{m:02}-{d:02}");
    if s == 0 { day } else { format!("{day} {time}") }
}

fn show_number(v: f64, format: Format, d1904: bool) -> String {
    match format {
        Format::Percent => format!("{}%", number(v * 100.0, 12)),
        Format::Date if (0.0..2_958_466.0).contains(&v) => date(v, d1904),
        _ => number(v, 15),
    }
}

/// Excel writes control characters as `_x000D_`.
fn unescape(s: String) -> String {
    if !s.contains("_x") {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let c = tail
            .get(2..6)
            .filter(|h| tail.as_bytes().get(6) == Some(&b'_') && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32);
        if let Some(c) = c {
            out.push(c);
            rest = &tail[7..];
        } else {
            out.push_str("_x");
            rest = &tail[2..];
        }
    }
    out.push_str(rest);
    out
}

fn split_ref(s: &str) -> Option<(u32, u32)> {
    let i = s.find(|c: char| c.is_ascii_digit())?;
    if i == 0 || !s[..i].bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some((col_to_num(&s[..i]), s[i..].parse().ok()?))
}

fn read_strings(p: &mut Package, name: &str) -> Result<Vec<Rc<str>>> {
    let (mut out, mut cur, mut in_t, mut phonetic) = (Vec::new(), String::new(), false, 0u32);
    p.walk(name, |e| {
        match e {
            Ev::Open("si", _) => cur.clear(),
            Ev::Open("rPh", _) => phonetic += 1,
            Ev::Open("t", _) => in_t = true,
            Ev::Text(s) if in_t && phonetic == 0 => cur.push_str(s),
            Ev::Close("si") => out.push(unescape(std::mem::take(&mut cur)).into()),
            Ev::Close("rPh") => phonetic = phonetic.saturating_sub(1),
            Ev::Close("t") => in_t = false,
            _ => {}
        }
        Ok(())
    })?;
    Ok(out)
}

struct Styles {
    formats: Vec<Format>,
    d1904: bool,
}

#[derive(Default)]
struct Pending {
    kind: String,
    style: usize,
    v: String,
    inline: String,
    formula: Option<String>,
    shared: Option<String>,
}

#[derive(PartialEq)]
enum In {
    Other,
    V,
    F,
    T,
}

/// What all sheets together have used up.
#[derive(Default)]
struct Tally {
    cells: usize,
    copied: u64,
}

fn read_sheet(p: &mut Package, path: &str, strings: &[Rc<str>], styles: &Styles, used: &mut Tally) -> Result<Vec<Row>> {
    let mut rows: Vec<Row> = Vec::new();
    let mut masters: HashMap<String, (String, u32, u32)> = HashMap::new();
    let (mut row, mut col) = (0u32, 0u32);
    let (mut cur, mut place, mut phonetic) = (None::<Pending>, In::Other, 0u32);
    p.walk(path, |e| {
        match e {
            Ev::Open("row", t) => {
                row = attr(t, "r").and_then(|r| r.parse().ok()).unwrap_or(row.saturating_add(1));
                col = 0;
            }
            Ev::Open("c", t) => {
                let mut c = Pending::default();
                let mut at = None;
                for a in t.attributes().flatten() {
                    let key: &str = a.key.as_ref();
                    let Ok(v) = a.normalized_value(XmlVersion::Implicit1_0) else { continue };
                    match key {
                        "r" => at = split_ref(&v),
                        "t" => c.kind = v.into_owned(),
                        "s" => c.style = v.parse().unwrap_or(0),
                        _ => {}
                    }
                }
                match at {
                    Some((x, y)) => (col, row) = (x, y),
                    None => col = col.saturating_add(1),
                }
                if !(1..=MAX_COL).contains(&col) || !(1..=MAX_ROW).contains(&row) {
                    return Err(invalid("cell outside the sheet"));
                }
                (cur, place) = (Some(c), In::Other);
            }
            Ev::Open(name, t) => {
                if let Some(c) = &mut cur {
                    place = match name {
                        "v" => In::V,
                        "t" => In::T,
                        "f" => {
                            c.formula = Some(String::new());
                            if attr(t, "t").as_deref() == Some("shared") {
                                c.shared = attr(t, "si");
                            }
                            In::F
                        }
                        _ => In::Other,
                    };
                    phonetic += u32::from(name == "rPh");
                }
            }
            Ev::Text(s) => {
                if let Some(c) = &mut cur {
                    match place {
                        In::V => c.v.push_str(s),
                        In::T if phonetic == 0 => c.inline.push_str(s),
                        In::F => c.formula.get_or_insert_default().push_str(s),
                        _ => {}
                    }
                }
            }
            Ev::Close("c") => {
                let Some(mut c) = cur.take() else { return Ok(()) };
                if let (Some(id), Some(f)) = (c.shared.take(), &mut c.formula) {
                    if !f.is_empty() {
                        masters.insert(id, (f.clone(), row, col));
                    } else if let Some((m, r0, c0)) = masters.get(&id) {
                        *f = shift_formula(m, i64::from(row) - i64::from(*r0), i64::from(col) - i64::from(*c0));
                        used.copied += f.len() as u64;
                        if used.copied > MAX_COPIED {
                            return Err(ReadError::TooLarge);
                        }
                    }
                }
                let formula = c.formula.filter(|f| !f.is_empty()).map(String::into_boxed_str);
                let (value, shown): (Value, Rc<str>) = match c.kind.as_str() {
                    "s" => {
                        let s = c.v.trim().parse::<usize>().ok().and_then(|i| strings.get(i)).cloned().unwrap_or_else(|| "".into());
                        (Value::Text(s.clone()), s)
                    }
                    "inlineStr" | "str" | "d" => {
                        let s: Rc<str> = unescape(if c.kind == "inlineStr" { c.inline } else { c.v }).into();
                        (Value::Text(s.clone()), s)
                    }
                    "e" => {
                        let s: Rc<str> = c.v.into();
                        (Value::Error(s.clone()), s)
                    }
                    "b" => {
                        let b = matches!(c.v.trim(), "1" | "true");
                        (Value::Bool(b), if b { "TRUE" } else { "FALSE" }.into())
                    }
                    _ => match c.v.trim().parse::<f64>() {
                        Ok(n) if n.is_finite() => {
                            let format = styles.formats.get(c.style).copied().unwrap_or(Format::Plain);
                            (Value::Num(n), show_number(n, format, styles.d1904).into())
                        }
                        _ => (Value::Empty, "".into()),
                    },
                };
                if formula.is_none() && shown.is_empty() {
                    return Ok(());
                }
                used.cells += 1;
                if used.cells > MAX_CELLS {
                    return Err(ReadError::TooLarge);
                }
                if rows.last().is_none_or(|r| r.num != row) {
                    rows.push(Row { num: row, cells: Vec::new() });
                }
                if let Some(r) = rows.last_mut() {
                    r.cells.push((col, Cell { value, shown, formula }));
                }
            }
            Ev::Close(name) => {
                if name == "rPh" {
                    phonetic = phonetic.saturating_sub(1);
                }
                place = In::Other;
            }
        }
        Ok(())
    })?;
    // Excel writes cells in order; other programs might not.
    if !rows.windows(2).all(|w| w[0].num < w[1].num) {
        rows.sort_by_key(|r| r.num);
        rows.dedup_by(|b, a| {
            let same = a.num == b.num;
            if same {
                a.cells.append(&mut b.cells);
            }
            same
        });
    }
    for r in &mut rows {
        if !r.cells.windows(2).all(|w| w[0].0 < w[1].0) {
            r.cells.sort_by_key(|c| c.0);
            r.cells.dedup_by_key(|c| c.0);
        }
    }
    Ok(rows)
}

pub fn read_workbook(buf: &[u8]) -> Result<Workbook> {
    let mut p = Package::open(buf)?;
    let book = p
        .rels("_rels/.rels")?
        .into_values()
        .find(|(kind, _)| kind.ends_with("/officeDocument"))
        .map_or_else(|| "xl/workbook.xml".into(), |(_, target)| resolve("", &target));
    let (dir, file) = book.rsplit_once('/').unwrap_or(("", &book));
    let rels_path = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
    let rels = p.rels(&rels_path)?;

    let (mut list, mut d1904) = (Vec::new(), false);
    let found = p.walk(&book, |e| {
        match e {
            Ev::Open("workbookPr", t) => d1904 = matches!(attr(t, "date1904").as_deref(), Some("1" | "true")),
            Ev::Open("sheet", t) => {
                let id = t.attributes().flatten().find_map(|a| {
                    let key: &str = a.key.as_ref();
                    key.ends_with(":id").then(|| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))?
                });
                list.push((attr(t, "name").unwrap_or_default().chars().take(MAX_SHEET_NAME).collect::<String>(), id.unwrap_or_default()));
            }
            _ => {}
        }
        Ok(())
    })?;
    if !found {
        return Err(invalid("no workbook inside"));
    }
    if list.len() > MAX_SHEETS {
        return Err(ReadError::TooLarge);
    }
    let part = |suffix: &str| rels.values().find(|(kind, _)| kind.ends_with(suffix)).map(|(_, t)| resolve(dir, t));
    let strings = match part("/sharedStrings") {
        Some(path) => read_strings(&mut p, &path)?,
        None => Vec::new(),
    };
    let formats = match part("/styles") {
        Some(path) => read_styles(&mut p, &path)?,
        None => Vec::new(),
    };
    let styles = Styles { formats, d1904 };
    let (mut sheets, mut used) = (Vec::new(), Tally::default());
    for (name, id) in list {
        // Chart sheets have no cells.
        let Some((_, target)) = rels.get(&id).filter(|(kind, _)| kind.ends_with("/worksheet")) else { continue };
        let rows = read_sheet(&mut p, &resolve(dir, target), &strings, &styles, &mut used)?;
        sheets.push(Sheet { name, rows });
    }
    Ok(Workbook { sheets })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_dates_look_like_excel() {
        assert_eq!(number(0.1 + 0.2, 15), "0.3");
        assert_eq!(number(-1234567.5, 15), "-1234567.5");
        assert_eq!(number(1e21, 15), "1e+21");
        assert_eq!(number(1.5e-9, 15), "1.5e-9");
        assert_eq!(show_number(0.125, Format::Percent, false), "12.5%");
        assert_eq!(date(1.0, false), "1900-01-01");
        assert_eq!(date(61.0, false), "1900-03-01");
        assert_eq!(date(45351.5, false), "2024-02-29 12:00");
        assert_eq!(date(0.75, false), "18:00");
        assert_eq!(date(1.0, true), "1904-01-02");
    }

    #[test]
    fn formats() {
        assert!(classify("[$-409]d-mmm-yy;@") == Format::Date);
        assert!(classify("[h]:mm") == Format::Date);
        assert!(classify("[Red]0.00%") == Format::Percent);
        assert!(classify("\"days\" 0") == Format::Plain);
        assert!(classify("General") == Format::Plain);
    }

    #[test]
    fn control_characters() {
        assert_eq!(unescape("a_x000D_b_xZZ_é_x".into()), "a\rb_xZZ_é_x");
    }
}

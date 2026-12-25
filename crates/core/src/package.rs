//! Opens Office files, which are zip packages of XML parts, within strict limits.
use crate::kind::Kind;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor, Read};

const MAX_PARTS: usize = 100_000;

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

pub(crate) type Result<T> = std::result::Result<T, ReadError>;
pub(crate) fn invalid(e: impl std::fmt::Display) -> ReadError {
    ReadError::Invalid(e.to_string())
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

/// An open file. `left` is how much may still be unpacked: limits are on what is actually
/// unpacked, not on what the file claims.
pub(crate) struct Package<'a> {
    zip: Zip<'a>,
    /// Office ignores capitals in part names, so a file could use them to hide something.
    places: HashMap<String, usize>,
    left: u64,
}

pub(crate) struct Rel {
    pub kind: String,
    pub target: String,
    /// Points out of the file, to a web page or another file.
    pub outside: bool,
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

pub(crate) enum Ev<'e> {
    Open(&'e str, &'e BytesStart<'e>),
    Text(&'e str),
    Close(&'e str),
}

pub(crate) fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// By its full name, such as `r:id`.
pub(crate) fn attr(tag: &BytesStart, name: &str) -> Option<String> {
    tag.attributes().flatten().find_map(|a| {
        let key: &str = a.key.as_ref();
        (key == name).then(|| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))?
    })
}

/// By its name without a namespace prefix.
pub(crate) fn attr_any(tag: &BytesStart, name: &str) -> Option<String> {
    tag.attributes().flatten().find_map(|a| {
        let key: &str = a.key.as_ref();
        (local(key) == name).then(|| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))?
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
    pub fn open(buf: &'a [u8], limit: u64) -> Result<Self> {
        if is_encrypted(buf) {
            return Err(ReadError::Encrypted);
        }
        // Every listed part takes memory, even an empty one. Real files have a few thousand at most.
        // Counting where the records start can't be fooled by what the file says about itself.
        if memchr::memmem::find_iter(buf, b"PK\x01\x02").take(MAX_PARTS + 1).count() > MAX_PARTS {
            return Err(ReadError::TooLarge);
        }
        let zip = zip::ZipArchive::new(Cursor::new(buf)).map_err(invalid)?;
        let mut places = HashMap::new();
        for i in 0..zip.len() {
            if let Some(name) = zip.name_for_index(i).and_then(|n| n.ok()) {
                places.entry(name.to_lowercase()).or_insert(i);
            }
        }
        Ok(Self { zip, places, left: limit })
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.zip.index_for_name(name).or_else(|| self.places.get(&name.to_lowercase()).copied())
    }

    /// Returns false if the part doesn't exist.
    pub fn walk(&mut self, name: &str, f: impl FnMut(Ev) -> Result<()>) -> Result<bool> {
        let Some(i) = self.find(name) else { return Ok(false) };
        let inner = self.zip.by_index(i).map_err(invalid)?;
        let mut hit = false;
        let r = walk(BufReader::with_capacity(1 << 16, Limited { inner, left: &mut self.left, hit: &mut hit }), f);
        if hit {
            return Err(ReadError::TooLarge);
        }
        r.map(|()| true)
    }

    fn rels(&mut self, name: &str) -> Result<HashMap<String, Rel>> {
        let mut out = HashMap::new();
        self.walk(name, |e| {
            if let Ev::Open("Relationship", t) = e {
                if let (Some(id), Some(kind), Some(target)) = (attr(t, "Id"), attr(t, "Type"), attr(t, "Target")) {
                    let outside = attr(t, "TargetMode").as_deref() == Some("External");
                    out.insert(id, Rel { kind, target, outside });
                }
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// What a part refers to, by the id it uses for it.
    pub fn rels_of(&mut self, part: &str) -> Result<HashMap<String, Rel>> {
        self.rels(&match part.rsplit_once('/') {
            Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
            None => format!("_rels/{part}.rels"),
        })
    }

    /// The part everything else hangs from.
    pub fn main_part(&mut self, usual: &str) -> Result<String> {
        let rels = self.rels("_rels/.rels")?;
        Ok(rels.into_values().find(|r| r.kind.ends_with("/officeDocument")).map_or_else(|| usual.into(), |r| resolve("", &r.target)))
    }

    /// Tells two pictures or videos apart without unpacking them.
    pub fn fingerprint(&mut self, part: &str) -> Option<(u32, u64)> {
        let i = self.find(part)?;
        let f = self.zip.by_index_raw(i).ok()?;
        Some((f.crc32(), f.size()))
    }

    /// A whole part, or nothing if it doesn't exist.
    pub fn read(&mut self, part: &str) -> Result<Option<Vec<u8>>> {
        let Some(i) = self.find(part) else { return Ok(None) };
        let inner = self.zip.by_index(i).map_err(invalid)?;
        let (mut hit, mut out) = (false, Vec::new());
        let r = Limited { inner, left: &mut self.left, hit: &mut hit }.read_to_end(&mut out);
        if hit {
            return Err(ReadError::TooLarge);
        }
        r.map(|_| Some(out)).map_err(invalid)
    }

    /// Names of the parts that end in this, in small letters.
    pub fn parts(&self, ending: &str) -> Vec<String> {
        self.places.keys().filter(|n| n.ends_with(ending)).cloned().collect()
    }
}

pub(crate) fn resolve(dir: &str, target: &str) -> String {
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
    // This runs on every save, so only a small part is ever unpacked.
    let mut p = Package::open(buf, 64 << 10)?;
    if !p.zip.file_names().flatten().any(|n| kind.is_main_part(&n)) {
        return Err(invalid(format!("it isn’t a complete {} file", kind.app())));
    }
    let (mut author, mut inside) = (String::new(), false);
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


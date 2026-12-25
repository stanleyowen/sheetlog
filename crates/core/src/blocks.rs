//! Turns the text of a Word document or a slide into a flat list of blocks: paragraphs, table
//! rows and pictures. Both formats use almost the same names for these.
use crate::package::{attr, attr_any, resolve, Ev, Package, ReadError, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::rc::Rc;

/// For Word and PowerPoint. Pictures and videos don't count, as they are never unpacked.
pub(crate) const MAX_UNPACKED: u64 = 256 << 20;
const MAX_BLOCKS: usize = 500_000;
/// Separates the cells of a table row.
pub(crate) const CELL: char = '\t';

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Text,
    Row,
    Picture,
    Chart,
    Media,
    Object,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub look: Look,
    /// For pictures, their description.
    pub text: String,
    /// 1 for the largest headings, 0 for ordinary text.
    pub level: u8,
    pub list: bool,
    /// Who wrote it, for comments.
    pub by: Option<Rc<str>>,
    /// What a picture shows: equal if the file inside is the same.
    pub shows: (u32, u64),
}

pub(crate) type Media = HashMap<String, (Look, (u32, u64))>;

/// The pictures, charts and videos a part may show.
pub(crate) fn media(p: &mut Package, part: &str) -> Result<Media> {
    let dir = part.rsplit_once('/').map_or("", |x| x.0).to_string();
    let mut out = Media::new();
    for (id, r) in p.rels_of(part)?.into_iter().filter(|(_, r)| !r.outside) {
        let look = match r.kind.rsplit('/').next().unwrap_or("") {
            "image" => Look::Picture,
            "chart" | "chartEx" | "diagramData" => Look::Chart,
            "media" | "video" | "audio" => Look::Media,
            "oleObject" | "package" => Look::Object,
            _ => continue,
        };
        if let Some(shows) = p.fingerprint(&resolve(&dir, &r.target)) {
            out.insert(id, (look, shows));
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    Word,
    Slide,
    /// Only what the presenter wrote: a notes page also repeats the slide and its number.
    Notes,
}

/// How many blocks a whole file has used up.
#[derive(Default)]
pub(crate) struct Tally(usize);

#[derive(Default, Clone, Copy)]
pub(crate) struct Style {
    pub level: u8,
    pub list: bool,
}

#[derive(Default)]
struct Para {
    text: String,
    level: u8,
    list: bool,
}

/// Reads one part. Feed it every event.
pub(crate) struct Flow<'a> {
    pub out: Vec<Block>,
    pub tracked: usize,
    pub comments: usize,
    mode: Mode,
    media: &'a Media,
    styles: &'a HashMap<String, Style>,
    tally: &'a mut Tally,
    /// Paragraphs can hold text boxes, which hold paragraphs.
    open: Vec<Para>,
    /// Inside something that isn't shown, and how deep.
    skip: usize,
    in_text: bool,
    in_props: usize,
    tables: usize,
    cells: Vec<String>,
    by: Option<Rc<str>>,
    /// The description of the shape being read.
    named: String,
    placeholder: Option<String>,
}

impl<'a> Flow<'a> {
    pub fn new(mode: Mode, media: &'a Media, styles: &'a HashMap<String, Style>, tally: &'a mut Tally) -> Self {
        Self {
            out: Vec::new(),
            tracked: 0,
            comments: 0,
            mode,
            media,
            styles,
            tally,
            open: Vec::new(),
            skip: 0,
            in_text: false,
            in_props: 0,
            tables: 0,
            cells: Vec::new(),
            by: None,
            named: String::new(),
            placeholder: None,
        }
    }

    fn push(&mut self, look: Look, text: String, shows: (u32, u64), level: u8, list: bool) -> Result<()> {
        self.tally.0 += 1;
        if self.tally.0 > MAX_BLOCKS {
            return Err(ReadError::TooLarge);
        }
        self.out.push(Block { look, text, level, list, by: self.by.clone(), shows });
        Ok(())
    }

    fn wanted(&self) -> bool {
        match (self.mode, self.placeholder.as_deref()) {
            (Mode::Notes, p) => p == Some("body"),
            (Mode::Slide, Some("sldNum" | "dt")) => false,
            _ => true,
        }
    }

    pub fn event(&mut self, e: Ev) -> Result<()> {
        if self.skip > 0 {
            match e {
                Ev::Open(..) => self.skip += 1,
                Ev::Close(_) => self.skip -= 1,
                Ev::Text(_) => {}
            }
            return Ok(());
        }
        match e {
            Ev::Text(s) => {
                if self.in_text {
                    if let Some(p) = self.open.last_mut() {
                        // Tabs separate cells, so none may come from the text.
                        p.text.extend(s.chars().map(|c| if c == CELL { ' ' } else { c }));
                    }
                }
            }
            Ev::Open(name, t) => match name {
                // A second copy of the same thing for older versions of Office.
                "Fallback" => self.skip = 1,
                // How something was before a tracked change.
                "pPrChange" | "rPrChange" => self.skip = 1,
                "del" | "moveFrom" if self.mode == Mode::Word => (self.tracked, self.skip) = (self.tracked + 1, 1),
                "ins" | "moveTo" if self.mode == Mode::Word => self.tracked += 1,
                // Slide numbers and dates change by themselves.
                "fld" if self.mode != Mode::Word && attr(t, "type").is_some_and(|k| k == "slidenum" || k.starts_with("datetime")) => self.skip = 1,
                "p" => self.open.push(Para::default()),
                "t" => self.in_text = true,
                "pPr" => self.in_props += 1,
                "tab" | "br" | "cr" | "noBreakHyphen" if self.in_props == 0 => {
                    if let Some(p) = self.open.last_mut() {
                        p.text.push(match name {
                            "tab" => ' ',
                            "noBreakHyphen" => '-',
                            _ => '\n',
                        });
                    }
                }
                "pStyle" => {
                    if let (Some(p), Some(s)) = (self.open.last_mut(), attr_any(t, "val").and_then(|v| self.styles.get(&v))) {
                        (p.level, p.list) = (s.level, p.list || s.list);
                    }
                }
                "outlineLvl" => {
                    if let (Some(p), Some(n)) = (self.open.last_mut(), attr_any(t, "val").and_then(|v| v.parse::<u8>().ok())) {
                        p.level = if n < 9 { n + 1 } else { 0 };
                    }
                }
                "numPr" => {
                    if let Some(p) = self.open.last_mut() {
                        p.list = true;
                    }
                }
                "tbl" => self.tables += 1,
                "tr" if self.tables == 1 => self.cells.clear(),
                "tc" if self.tables == 1 => self.cells.push(String::new()),
                "comment" if self.mode == Mode::Word => {
                    self.comments += 1;
                    self.by = attr_any(t, "author").map(|a| a.chars().take(200).collect::<String>().into());
                }
                // In Word the picture's own name comes second, and is often just a file name.
                "docPr" | "cNvPr" if name == "docPr" || self.mode != Mode::Word || self.named.is_empty() => {
                    let said = |n| attr(t, n).filter(|s| !s.trim().is_empty());
                    self.named = said("descr").or_else(|| said("title")).or_else(|| said("name")).unwrap_or_default();
                }
                "sp" | "graphicFrame" | "pic" => self.placeholder = None,
                "ph" => self.placeholder = Some(attr(t, "type").unwrap_or_default()),
                "blip" | "imagedata" | "chart" | "relIds" | "media" | "oleObj" | "OLEObject" if self.wanted() => {
                    let shown = ["r:embed", "r:id", "r:dm"].iter().find_map(|a| self.media.get(&attr(t, a)?));
                    if let Some((look, shows)) = shown.copied() {
                        let named = std::mem::take(&mut self.named).replace(CELL, " ");
                        self.push(look, named, shows, 0, false)?;
                    }
                }
                _ => {}
            },
            Ev::Close(name) => match name {
                "t" => self.in_text = false,
                "pPr" => self.in_props = self.in_props.saturating_sub(1),
                "p" => {
                    let Some(p) = self.open.pop().filter(|p| !p.text.trim().is_empty() && self.wanted()) else { return Ok(()) };
                    if self.tables > 0 {
                        if let Some(c) = self.cells.last_mut() {
                            if !c.is_empty() {
                                c.push('\n');
                            }
                            c.push_str(p.text.trim());
                        }
                        return Ok(());
                    }
                    let title = self.mode == Mode::Slide && matches!(self.placeholder.as_deref(), Some("title" | "ctrTitle"));
                    self.push(Look::Text, p.text.trim_end().into(), (0, 0), if title { 1 } else { p.level }, p.list)?;
                }
                "tr" if self.tables == 1 => {
                    let cells = std::mem::take(&mut self.cells);
                    if cells.iter().any(|c| !c.is_empty()) {
                        self.push(Look::Row, cells.join("\t"), (0, 0), 0, false)?;
                    }
                }
                "tbl" => self.tables = self.tables.saturating_sub(1),
                "comment" => self.by = None,
                _ => {}
            },
        }
        Ok(())
    }
}

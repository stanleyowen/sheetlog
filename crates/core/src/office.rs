//! Reads and compares any supported file, and points out what deserves a second look.
use crate::blocks::MAX_UNPACKED;
use crate::diff::{diff_workbooks_with, preview_workbook, Cancelled, SheetDiff};
use crate::kind::Kind;
use crate::package::{attr, resolve, Ev, Package, Result};
use crate::reader::Workbook;
use crate::slides::{Deck, Slide};
use crate::textdiff::{alike, compare, plain, Interner, Limits, Line, Tally};
use crate::word::Text;
use crate::{reader, slides, word};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

const MAX_WARNINGS: usize = 20;
/// Matching slides by their words compares each with each.
const MAX_SLIDE_PAIRS: usize = 250_000;

enum Content {
    Excel(Workbook),
    Word(Text),
    PowerPoint(Deck),
}

/// A file that has been read and is ready to be compared.
pub struct Document {
    content: Content,
    /// What each macro part contains.
    macros: BTreeSet<Vec<u8>>,
    /// What the file loads from elsewhere when it is opened, as (kind, address).
    outside: BTreeSet<(String, String)>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Warning {
    MacrosAdded,
    MacrosChanged,
    /// Now loads a template, picture or object from somewhere else.
    Outside { value: String },
    /// Edits still marked with Track Changes, which the reader can see.
    Tracked { n: usize },
    Comments { n: usize },
}

#[derive(Serialize)]
pub struct Place {
    pub place: &'static str,
    pub rows: Vec<Line>,
}

#[derive(Serialize, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TextCounts {
    pub edited: usize,
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
    pub rows: usize,
    pub pictures: usize,
    /// Changed lines in comments, not the number of comments.
    pub comments: usize,
}

#[derive(Serialize)]
pub struct SlideOut {
    pub t: &'static str,
    pub old: Option<usize>,
    pub new: Option<usize>,
    /// PowerPoint's own number for the slide, to jump to it.
    pub id: u32,
    pub title: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub rows: Vec<Line>,
    pub notes: Vec<Line>,
}

#[derive(Serialize, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SlideCounts {
    pub edited: usize,
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
    pub pictures: usize,
    pub notes: usize,
    pub hidden: usize,
    pub shown: usize,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Changes {
    Excel { sheets: Vec<SheetDiff> },
    Word { blocks: Vec<Place>, counts: TextCounts, truncated: bool },
    PowerPoint { slides: Vec<SlideOut>, counts: SlideCounts, truncated: bool },
}

#[derive(Serialize)]
pub struct Comparison {
    #[serde(flatten)]
    pub changes: Changes,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Warning>,
}

/// The file's macros, including the sheets that hold Excel's oldest kind. Like Office, this goes by
/// how a part is referred to and by its declared type: its name could be anything.
fn macros(p: &mut Package) -> Result<BTreeSet<Vec<u8>>> {
    let mut found: BTreeSet<String> = p.parts("vbaproject.bin").into_iter().collect();
    let is_macro = |kind: &str| kind.to_lowercase().contains("vbaproject") || kind.to_lowercase().contains("macrosheet");
    for part in p.parts(".rels") {
        // `word/_rels/document.xml.rels` speaks for `word/document.xml`.
        let dir = part.rsplit_once("_rels/").map_or("", |x| x.0).to_string();
        p.walk(&part, |e| {
            if let Ev::Open("Relationship", t) = e {
                if attr(t, "Type").is_some_and(|k| is_macro(&k)) {
                    found.insert(resolve(&dir, &attr(t, "Target").unwrap_or_default()).to_lowercase());
                }
            }
            Ok(())
        })?;
    }
    p.walk("[Content_Types].xml", |e| {
        if let Ev::Open("Override", t) = e {
            if attr(t, "ContentType").is_some_and(|k| is_macro(&k)) {
                found.insert(resolve("", &attr(t, "PartName").unwrap_or_default()).to_lowercase());
            }
        }
        Ok(())
    })?;
    let mut out = BTreeSet::new();
    for part in found {
        // If it can't be found, that it was meant to be there is still worth a warning.
        out.insert(match p.read(&part)? {
            Some(data) => data,
            None => part.into_bytes(),
        });
    }
    Ok(out)
}

/// Everything the file loads from outside itself. Ordinary links that someone has to click don't count.
fn outside(p: &mut Package) -> Result<BTreeSet<(String, String)>> {
    let mut out = BTreeSet::new();
    for part in p.parts(".rels") {
        p.walk(&part, |e| {
            if let Ev::Open("Relationship", t) = e {
                if attr(t, "TargetMode").as_deref() == Some("External") {
                    let kind = attr(t, "Type").unwrap_or_default().rsplit('/').next().unwrap_or("").to_string();
                    if kind != "hyperlink" && out.len() < 1000 {
                        out.insert((kind, attr(t, "Target").unwrap_or_default().chars().take(300).collect()));
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(out)
}

pub fn read(buf: &[u8], kind: Kind) -> Result<Document> {
    let limit = if kind == Kind::Excel { reader::MAX_UNPACKED } else { MAX_UNPACKED };
    let mut p = Package::open(buf, limit)?;
    let content = match kind {
        Kind::Excel => Content::Excel(reader::read_from(&mut p)?),
        Kind::Word => Content::Word(word::read_from(&mut p)?),
        Kind::PowerPoint => Content::PowerPoint(slides::read_from(&mut p)?),
    };
    Ok(Document { content, macros: macros(&mut p)?, outside: outside(&mut p)? })
}

fn warnings(old: Option<&Document>, new: &Document) -> Vec<Warning> {
    let mut out = Vec::new();
    if let Some(old) = old {
        match (&old.macros, &new.macros) {
            (a, b) if a.is_empty() && !b.is_empty() => out.push(Warning::MacrosAdded),
            (a, b) if a != b && !b.is_empty() => out.push(Warning::MacrosChanged),
            _ => {}
        }
        let fresh: BTreeSet<&String> = new.outside.difference(&old.outside).map(|x| &x.1).collect();
        out.extend(fresh.into_iter().take(MAX_WARNINGS).map(|value| Warning::Outside { value: value.clone() }));
    }
    if let Content::Word(w) = &new.content {
        if w.tracked > 0 {
            out.push(Warning::Tracked { n: w.tracked });
        }
        if w.comments > 0 {
            out.push(Warning::Comments { n: w.comments });
        }
    }
    out
}

fn compare_text(old: Option<&Text>, new: &Text, limits: &mut Limits) -> std::result::Result<Changes, Cancelled> {
    let (mut blocks, mut counts) = (Vec::new(), TextCounts::default());
    let Some(old) = old else {
        for (place, b) in new.places.iter().filter(|p| !p.1.is_empty()) {
            blocks.push(Place { place, rows: plain(b, "same", limits) });
        }
        return Ok(Changes::Word { blocks, counts, truncated: limits.truncated });
    };
    let mut keys = Interner::default();
    for place in ["body", "header", "footer", "footnotes", "endnotes", "comments"] {
        let find = |t: &'_ Text| t.places.iter().position(|p| p.0 == place);
        let a = find(old).map_or(&[][..], |i| &old.places[i].1);
        let b = find(new).map_or(&[][..], |i| &new.places[i].1);
        let (rows, t) = compare(a, b, &mut keys, limits, false)?;
        if !t.any() {
            continue;
        }
        blocks.push(Place { place, rows });
        if place == "comments" {
            counts.comments = t.edited + t.added + t.removed + t.rows + t.pictures;
            continue;
        }
        counts.edited += t.edited;
        counts.added += t.added;
        counts.removed += t.removed;
        counts.moved += t.moved;
        counts.rows += t.rows;
        counts.pictures += t.pictures;
    }
    Ok(Changes::Word { blocks, counts, truncated: limits.truncated })
}

/// For each old slide, the new slide it became.
fn match_slides<'a>(old: &'a [Slide], new: &'a [Slide], keys: &mut Interner<'a>, limits: &Limits) -> std::result::Result<Vec<Option<usize>>, Cancelled> {
    let words = |keys: &mut Interner<'a>, all: &'a [Slide]| all.iter().map(|s| keys.all_words(&s.blocks)).collect::<Vec<_>>();
    let (a, b) = (words(keys, old), words(keys, new));
    let mut to = vec![None; old.len()];
    let mut taken = vec![false; new.len()];
    let mut by_id: HashMap<u32, usize> = HashMap::new();
    for (j, s) in new.iter().enumerate() {
        by_id.entry(s.id).or_insert(j);
    }
    // The same number and much the same words, or no words to tell by.
    for (i, s) in old.iter().enumerate() {
        if let Some(&j) = by_id.get(&s.id).filter(|j| !taken[**j]) {
            if a[i].is_empty() || b[j].is_empty() || alike(&a[i], &b[j]) >= 0.3 {
                to[i] = Some(j);
                taken[j] = true;
            }
        }
    }
    // Another file numbers its slides differently, so then only the words can tell.
    let (x, y): (Vec<usize>, Vec<usize>) = ((0..old.len()).filter(|i| to[*i].is_none()).collect(), (0..new.len()).filter(|j| !taken[*j]).collect());
    if x.len() * y.len() <= MAX_SLIDE_PAIRS {
        let mut scored = Vec::new();
        for &i in &x {
            limits.check()?;
            scored.extend(y.iter().map(|&j| (alike(&a[i], &b[j]), i, j)).filter(|s| s.0 >= 0.5));
        }
        scored.sort_by(|p, q| q.0.total_cmp(&p.0).then(p.1.abs_diff(p.2).cmp(&q.1.abs_diff(q.2))).then((p.1, p.2).cmp(&(q.1, q.2))));
        for (_, i, j) in scored {
            if to[i].is_none() && !taken[j] {
                to[i] = Some(j);
                taken[j] = true;
            }
        }
    }
    // A slide that was mostly rewritten still has its number. But PowerPoint also gives the number
    // of a deleted slide to a new one, so something must have stayed the same.
    for i in x {
        let kept = |j: usize| old[i].blocks.iter().any(|b| new[j].blocks.contains(b));
        if let Some(&j) = by_id.get(&old[i].id).filter(|j| to[i].is_none() && !taken[**j] && kept(**j)) {
            to[i] = Some(j);
            taken[j] = true;
        }
    }
    Ok(to)
}

fn compare_slides(old: Option<&Deck>, new: &Deck, limits: &mut Limits) -> std::result::Result<Changes, Cancelled> {
    let whole = |s: &Slide, t: &'static str, old: Option<usize>, new: Option<usize>, limits: &mut Limits| SlideOut {
        t,
        old,
        new,
        id: s.id,
        title: s.title(),
        moved: false,
        hidden: s.hidden,
        rows: plain(&s.blocks, "same", limits),
        notes: plain(&s.notes, "same", limits),
    };
    let mut counts = SlideCounts::default();
    let Some(old) = old else {
        let slides = new.slides.iter().enumerate().map(|(j, s)| whole(s, "same", Some(j + 1), Some(j + 1), limits)).collect();
        return Ok(Changes::PowerPoint { slides, counts, truncated: limits.truncated });
    };
    let mut keys = Interner::default();
    let to = match_slides(&old.slides, &new.slides, &mut keys, limits)?;
    let keep = crate::diff::in_order(&to);
    let mut from = vec![None; new.slides.len()];
    let mut gone: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    let mut anchor = None;
    for (i, j) in to.iter().enumerate() {
        match j {
            Some(j) => {
                from[*j] = Some(i);
                if keep[i] {
                    anchor = Some(*j);
                }
            }
            None => gone.entry(anchor).or_default().push(i),
        }
    }
    let mut out = Vec::new();
    let removed = |out: &mut Vec<SlideOut>, at: Option<Vec<usize>>, limits: &mut Limits| {
        out.extend(at.into_iter().flatten().map(|i| whole(&old.slides[i], "removed", Some(i + 1), None, limits)));
    };
    counts.removed = gone.values().map(Vec::len).sum();
    removed(&mut out, gone.remove(&None), limits);
    for (j, s) in new.slides.iter().enumerate() {
        limits.check()?;
        if let Some(i) = from[j] {
            let was = &old.slides[i];
            let (rows, a) = compare(&was.blocks, &s.blocks, &mut keys, limits, true)?;
            let (notes, b) = compare(&was.notes, &s.notes, &mut keys, limits, true)?;
            let moved = !keep[i];
            let text = Tally { pictures: 0, ..a };
            counts.edited += usize::from(text.any());
            counts.pictures += a.pictures;
            counts.notes += usize::from(b.any());
            counts.moved += usize::from(moved);
            counts.hidden += usize::from(s.hidden && !was.hidden);
            counts.shown += usize::from(!s.hidden && was.hidden);
            let changed = a.any() || b.any() || s.hidden != was.hidden;
            out.push(SlideOut {
                t: if changed { "changed" } else { "same" },
                old: Some(i + 1),
                new: Some(j + 1),
                id: s.id,
                title: s.title(),
                moved,
                hidden: s.hidden,
                // Unchanged slides are only named.
                rows: if a.any() { rows } else { Vec::new() },
                notes: if b.any() { notes } else { Vec::new() },
            });
        } else {
            counts.added += 1;
            out.push(whole(s, "added", None, Some(j + 1), limits));
        }
        removed(&mut out, gone.remove(&Some(j)), limits);
    }
    Ok(Changes::PowerPoint { slides: out, counts, truncated: limits.truncated })
}

/// Compares two files of the same kind, or shows one if there is nothing to compare it with.
/// Gives up soon after `stop` returns true.
pub fn compare_documents(old: Option<&Document>, new: &Document, stop: &dyn Fn() -> bool) -> std::result::Result<Comparison, Cancelled> {
    let mut limits = Limits::new(stop);
    let changes = match (old.map(|o| &o.content), &new.content) {
        (None, Content::Excel(b)) => Changes::Excel { sheets: preview_workbook(b).sheets },
        (Some(Content::Excel(a)), Content::Excel(b)) => Changes::Excel { sheets: diff_workbooks_with(a, b, stop)?.sheets },
        (None, Content::Word(b)) => compare_text(None, b, &mut limits)?,
        (Some(Content::Word(a)), Content::Word(b)) => compare_text(Some(a), b, &mut limits)?,
        (None, Content::PowerPoint(b)) => compare_slides(None, b, &mut limits)?,
        (Some(Content::PowerPoint(a)), Content::PowerPoint(b)) => compare_slides(Some(a), b, &mut limits)?,
        // Callers check this first, as they can say it in plain words.
        _ => return Err(Cancelled),
    };
    Ok(Comparison { changes, warnings: warnings(old, new) })
}

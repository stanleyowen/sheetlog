//! Reads the words of a .docx or .docm: body, headers, footers, notes and comments.
use crate::blocks::{media, Block, Flow, Mode, Style, Tally};
use crate::package::{attr, attr_any, resolve, Ev, Package, ReadError, Result};
use std::collections::HashMap;

const MAX_SECTIONS: usize = 1000;

pub struct Text {
    /// Where each part belongs, and what it says. The body comes first.
    pub(crate) places: Vec<(&'static str, Vec<Block>)>,
    /// Changes still marked with Track Changes.
    pub(crate) tracked: usize,
    pub(crate) comments: usize,
}

/// Which styles are headings or lists. Style ids are translated, but built-in names are always in English.
fn styles(p: &mut Package, part: &str) -> Result<HashMap<String, Style>> {
    let (mut out, mut id) = (HashMap::<String, Style>::new(), String::new());
    p.walk(part, |e| {
        match e {
            Ev::Open("style", t) => id = attr_any(t, "styleId").unwrap_or_default(),
            Ev::Open("name", t) => {
                let name = attr_any(t, "val").unwrap_or_default().to_lowercase();
                let level = if name == "title" { Some(1) } else { name.strip_prefix("heading ").and_then(|n| n.parse().ok()).filter(|n| (1..=9).contains(n)) };
                if let Some(level) = level {
                    out.entry(id.clone()).or_default().level = level;
                }
            }
            Ev::Open("numPr", _) if !id.is_empty() => out.entry(id.clone()).or_default().list = true,
            Ev::Close("style") => id.clear(),
            _ => {}
        }
        Ok(())
    })?;
    Ok(out)
}

pub(crate) fn read_from(p: &mut Package) -> Result<Text> {
    let main = p.main_part("word/document.xml")?;
    let dir = main.rsplit_once('/').map_or("", |x| x.0).to_string();
    let rels = p.rels_of(&main)?;
    let part = |kind: &str| rels.values().find(|r| !r.outside && r.kind.ends_with(kind)).map(|r| resolve(&dir, &r.target));
    let styles = match part("/styles") {
        Some(s) => styles(p, &s)?,
        None => HashMap::new(),
    };

    // Headers and footers in the order the document uses them, as ids are in no useful order.
    let mut edges: Vec<(&'static str, String)> = Vec::new();
    let mut tally = Tally::default();
    let shown = media(p, &main)?;
    let mut body = Flow::new(Mode::Word, &shown, &styles, &mut tally);
    let found = p.walk(&main, |e| {
        if let Ev::Open(name @ ("headerReference" | "footerReference"), t) = &e {
            if let Some(r) = attr(t, "r:id").and_then(|id| rels.get(&id)).filter(|r| !r.outside) {
                let at = (if *name == "headerReference" { "header" } else { "footer" }, resolve(&dir, &r.target));
                if edges.len() >= MAX_SECTIONS {
                    return Err(ReadError::TooLarge);
                }
                if !edges.contains(&at) {
                    edges.push(at);
                }
            }
        }
        body.event(e)
    })?;
    if !found {
        return Err(crate::package::invalid("no document inside"));
    }
    let mut out = Text { tracked: body.tracked, comments: 0, places: vec![("body", body.out)] };
    edges.sort_by_key(|e| e.0 == "footer");
    for (place, kind) in [("footnotes", "/footnotes"), ("endnotes", "/endnotes"), ("comments", "/comments")] {
        edges.extend(part(kind).map(|p| (place, p)));
    }
    for (place, part) in edges {
        let shown = media(p, &part)?;
        let mut flow = Flow::new(Mode::Word, &shown, &styles, &mut tally);
        p.walk(&part, |e| flow.event(e))?;
        out.tracked += flow.tracked;
        out.comments += flow.comments;
        // A document can have a header for each section. They are shown together.
        match out.places.iter_mut().find(|x| x.0 == place) {
            Some(x) => x.1.extend(flow.out),
            None => out.places.push((place, flow.out)),
        }
    }
    Ok(out)
}

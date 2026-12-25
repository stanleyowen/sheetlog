//! Reads the slides of a .pptx or .pptm: their text, tables, pictures and speaker notes.
use crate::blocks::{media, Block, Flow, Look, Mode, Tally};
use crate::package::{attr, invalid, resolve, Ev, Package, ReadError, Result};
use std::collections::HashMap;

const MAX_SLIDES: usize = 5000;

pub(crate) struct Slide {
    /// Given by PowerPoint and kept when the slide is moved or edited.
    pub id: u32,
    pub hidden: bool,
    pub blocks: Vec<Block>,
    pub notes: Vec<Block>,
}

impl Slide {
    pub fn title(&self) -> String {
        let text = |b: &&Block| b.look == Look::Text;
        let b = self.blocks.iter().filter(text).find(|b| b.level == 1).or_else(|| self.blocks.iter().find(text));
        b.map(|b| b.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()).unwrap_or_default()
    }
}

pub struct Deck {
    pub(crate) slides: Vec<Slide>,
}

pub(crate) fn read_from(p: &mut Package) -> Result<Deck> {
    let main = p.main_part("ppt/presentation.xml")?;
    let dir = main.rsplit_once('/').map_or("", |x| x.0).to_string();
    let rels = p.rels_of(&main)?;
    let mut list = Vec::new();
    let found = p.walk(&main, |e| {
        if let Ev::Open("sldId", t) = e {
            if let Some(r) = attr(t, "r:id").and_then(|r| rels.get(&r)).filter(|r| !r.outside) {
                list.push((attr(t, "id").and_then(|i| i.parse().ok()).unwrap_or(0), resolve(&dir, &r.target)));
            }
        }
        if list.len() > MAX_SLIDES { Err(ReadError::TooLarge) } else { Ok(()) }
    })?;
    if !found {
        return Err(invalid("no presentation inside"));
    }
    let (mut slides, mut tally, styles) = (Vec::new(), Tally::default(), HashMap::new());
    for (id, part) in list {
        let shown = media(p, &part)?;
        let mut hidden = false;
        let mut flow = Flow::new(Mode::Slide, &shown, &styles, &mut tally);
        p.walk(&part, |e| {
            if let Ev::Open("sld", t) = &e {
                hidden = matches!(attr(t, "show").as_deref(), Some("0" | "false"));
            }
            flow.event(e)
        })?;
        let blocks = flow.out;
        let here = part.rsplit_once('/').map_or("", |x| x.0).to_string();
        let mut notes = Vec::new();
        let page = p.rels_of(&part)?.into_values().find(|r| !r.outside && r.kind.ends_with("/notesSlide"));
        if let Some(r) = page {
            let none = HashMap::new();
            let mut flow = Flow::new(Mode::Notes, &none, &styles, &mut tally);
            p.walk(&resolve(&here, &r.target), |e| flow.event(e))?;
            notes = flow.out;
        }
        slides.push(Slide { id, hidden, blocks, notes });
    }
    Ok(Deck { slides })
}

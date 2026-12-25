//! Compares lists of blocks: which were added, deleted, moved or edited, and which words changed.
use crate::blocks::{Block, Look};
use crate::diff::{in_order, Cancelled};
use serde::Serialize;
use similar::{capture_diff_slices_deadline, Algorithm, DiffOp};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

const CONTEXT: usize = 2;
const MAX_LINES: usize = 2000;
/// Roughly how much is sent to the screen in all.
const MAX_OUTPUT: usize = 16 << 20;
/// Longest text shown for one block.
const MAX_TEXT: usize = 20_000;
const MAX_WORDS: usize = 20_000;
/// After this, the comparison is finished with less care instead of more time.
const PATIENCE: Duration = Duration::from_secs(8);
/// Finding edited blocks compares each with each, but only where that is quick.
const MAX_PAIRS: usize = 20_000;
/// How much of two blocks must be the same for one to be an edit of the other.
const ALIKE: f64 = 0.4;
/// Shorter text, such as "Yes", may be repeated by chance rather than moved.
const MOVED: usize = 8;

/// 0: unchanged, 1: added, -1: deleted.
type Part = (i8, String);

#[derive(Serialize)]
#[serde(untagged)]
pub enum Line {
    Gap {
        t: &'static str,
        n: usize,
    },
    Block {
        t: &'static str,
        look: Look,
        #[serde(skip_serializing_if = "is_false")]
        moved: bool,
        #[serde(skip_serializing_if = "is_zero")]
        level: u8,
        #[serde(skip_serializing_if = "is_false")]
        list: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        by: Option<Rc<str>>,
        parts: Vec<Part>,
    },
}

fn is_false(b: &bool) -> bool {
    !b
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tally {
    pub edited: usize,
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
    pub rows: usize,
    pub pictures: usize,
}

impl Tally {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// What a whole comparison may use.
pub struct Limits<'a> {
    deadline: Instant,
    stop: &'a dyn Fn() -> bool,
    left: usize,
    lines: usize,
    pub truncated: bool,
}

impl<'a> Limits<'a> {
    pub fn new(stop: &'a dyn Fn() -> bool) -> Self {
        Self { deadline: Instant::now() + PATIENCE, stop, left: MAX_OUTPUT, lines: MAX_LINES, truncated: false }
    }

    pub fn check(&self) -> Result<(), Cancelled> {
        if (self.stop)() { Err(Cancelled) } else { Ok(()) }
    }

    fn fits(&mut self, parts: &[Part]) -> bool {
        let cost = 80 + parts.iter().map(|p| p.1.len() + 8).sum::<usize>();
        if self.lines == 0 || cost > self.left {
            self.truncated = true;
            return false;
        }
        (self.lines, self.left) = (self.lines - 1, self.left - cost);
        true
    }
}

/// Written without spaces between words, so each character is compared on its own.
fn stands_alone(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}' | '\u{20000}'..='\u{3ffff}')
}

/// Splits text into words, numbers such as 1,234.50, spaces and single signs.
fn words(s: &str) -> Vec<&str> {
    #[derive(PartialEq, Clone, Copy)]
    enum Is {
        Word,
        Space,
        Alone,
    }
    let mut out = Vec::new();
    let (mut start, mut last) = (0, None);
    let mut it = s.char_indices().peekable();
    let mut before = ' ';
    while let Some((i, c)) = it.next() {
        let next = it.peek().map(|x| x.1);
        let joins = matches!(c, '\u{300}'..='\u{36f}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}');
        let inside_number = matches!(c, '.' | ',') && before.is_ascii_digit() && next.is_some_and(|n| n.is_ascii_digit());
        let inside_word = matches!(c, '\'' | '’') && before.is_alphabetic() && next.is_some_and(char::is_alphabetic);
        let is = match c {
            _ if joins => last.unwrap_or(Is::Alone),
            '\t' => Is::Alone,
            _ if stands_alone(c) => Is::Alone,
            _ if c.is_alphanumeric() || inside_number || inside_word => Is::Word,
            _ if c.is_whitespace() => Is::Space,
            _ => Is::Alone,
        };
        if i > 0 && !joins && (is == Is::Alone || last != Some(is)) {
            out.push(&s[start..i]);
            start = i;
        }
        (last, before) = (Some(is), c);
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

fn is_blank(s: &str) -> bool {
    // A change of cell is not blank: it must stay where it is.
    s.chars().all(|c| c.is_whitespace() && c != '\t')
}

fn add(parts: &mut Vec<Part>, op: i8, s: &str) {
    match parts.last_mut() {
        _ if s.is_empty() => {}
        Some(p) if p.0 == op => p.1.push_str(s),
        _ => parts.push((op, s.into())),
    }
}

/// Which words were deleted and added.
fn edits(old: &str, new: &str, deadline: Instant) -> Vec<Part> {
    let (a, b) = (words(old), words(new));
    let mut parts = Vec::new();
    if a.len() > MAX_WORDS || b.len() > MAX_WORDS {
        add(&mut parts, -1, old);
        add(&mut parts, 1, new);
        return parts;
    }
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &a, &b, Some(deadline));
    // Neighbouring changes with only a space between them read better as one.
    let (mut gone, mut fresh) = (String::new(), String::new());
    for (i, op) in ops.iter().enumerate() {
        let (from, to) = (a[op.old_range()].concat(), b[op.new_range()].concat());
        if !matches!(op, DiffOp::Equal { .. }) {
            gone.push_str(&from);
            fresh.push_str(&to);
        } else if !gone.is_empty() && !fresh.is_empty() && is_blank(&from) && i + 1 < ops.len() {
            gone.push_str(&from);
            fresh.push_str(&from);
        } else {
            add(&mut parts, -1, &std::mem::take(&mut gone));
            add(&mut parts, 1, &std::mem::take(&mut fresh));
            add(&mut parts, 0, &from);
        }
    }
    add(&mut parts, -1, &gone);
    add(&mut parts, 1, &fresh);
    parts
}

fn clip(mut parts: Vec<Part>) -> Vec<Part> {
    let mut left = MAX_TEXT;
    for (i, p) in parts.iter_mut().enumerate() {
        if p.1.len() > left {
            let end = (0..=left).rev().find(|e| p.1.is_char_boundary(*e)).unwrap_or(0);
            p.1.truncate(end);
            p.1.push('…');
            parts.truncate(i + 1);
            break;
        }
        left -= p.1.len();
    }
    parts
}

/// Turns blocks and words into small numbers, so that comparing them is cheap.
#[derive(Default)]
pub struct Interner<'a> {
    blocks: HashMap<(Look, &'a str, (u32, u64), Option<&'a str>), u32>,
    words: HashMap<&'a str, u32>,
}

impl<'a> Interner<'a> {
    fn block(&mut self, b: &'a Block) -> u32 {
        // Two pictures are the same if they show the same, whatever they are called.
        let text = if matches!(b.look, Look::Text | Look::Row) { b.text.as_str() } else { "" };
        let next = self.blocks.len() as u32;
        *self.blocks.entry((b.look, text, b.shows, b.by.as_deref())).or_insert(next)
    }

    fn bag(&mut self, s: &'a str) -> Vec<u32> {
        let mut out: Vec<u32> = words(s)
            .into_iter()
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .take(MAX_WORDS)
            .map(|w| {
                let next = self.words.len() as u32;
                *self.words.entry(w).or_insert(next)
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// Every word of a list of blocks, for finding which slide became which.
    pub fn all_words(&mut self, blocks: &'a [Block]) -> Vec<u32> {
        let mut out: Vec<u32> = blocks.iter().flat_map(|b| self.bag(&b.text)).take(2000).collect();
        out.sort_unstable();
        out
    }
}

/// How much two sorted bags share, from 0 to 1.
pub fn alike(a: &[u32], b: &[u32]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut hit) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => (i, j, hit) = (i + 1, j + 1, hit + 1),
        }
    }
    2.0 * f64::from(hit) / (a.len() + b.len()) as f64
}

/// Pairs up blocks that were edited, keeping their order. Both lists lie between two matches.
fn pair_edited<'a>(old: &'a [Block], new: &'a [Block], i: &[usize], j: &[usize], keys: &mut Interner<'a>, to: &mut [Option<usize>]) {
    let (n, m) = (i.len(), j.len());
    if n == 0 || m == 0 || n * m > MAX_PAIRS {
        return;
    }
    let bags = |keys: &mut Interner<'a>, all: &'a [Block], at: &[usize]| at.iter().map(|x| keys.bag(&all[*x].text)).collect::<Vec<_>>();
    let (a, b) = (bags(keys, old, i), bags(keys, new, j));
    let score = |x: usize, y: usize| {
        let (p, q) = (&old[i[x]], &new[j[y]]);
        if p.look != q.look || p.by != q.by {
            return 0.0;
        }
        match p.look {
            Look::Text | Look::Row => Some(alike(&a[x], &b[y])).filter(|s| *s >= ALIKE).unwrap_or(0.0),
            // A different picture in the same place was replaced.
            _ => 0.5 + if p.text == q.text { 0.3 } else { 0.0 },
        }
    };
    let mut best = vec![vec![0f64; m + 1]; n + 1];
    let mut scores = vec![vec![0f64; m]; n];
    for x in (0..n).rev() {
        for y in (0..m).rev() {
            let s = score(x, y);
            scores[x][y] = s;
            let take = if s > 0.0 { s + best[x + 1][y + 1] } else { 0.0 };
            best[x][y] = best[x + 1][y].max(best[x][y + 1]).max(take);
        }
    }
    let (mut x, mut y) = (0, 0);
    while x < n && y < m {
        if scores[x][y] > 0.0 && best[x][y] == scores[x][y] + best[x + 1][y + 1] {
            to[i[x]] = Some(j[y]);
            (x, y) = (x + 1, y + 1);
        } else if best[x][y] == best[x + 1][y] {
            x += 1;
        } else {
            y += 1;
        }
    }
}

/// For each old block, the new block it became.
fn align<'a>(old: &'a [Block], new: &'a [Block], keys: &mut Interner<'a>, limits: &Limits) -> Result<Vec<Option<usize>>, Cancelled> {
    let a: Vec<u32> = old.iter().map(|b| keys.block(b)).collect();
    let b: Vec<u32> = new.iter().map(|b| keys.block(b)).collect();
    limits.check()?;
    let ops = capture_diff_slices_deadline(Algorithm::Patience, &a, &b, Some(limits.deadline));
    limits.check()?;
    let mut to = vec![None; old.len()];
    let mut taken = vec![false; new.len()];
    for op in &ops {
        if let DiffOp::Equal { old_index, new_index, len } = op {
            for k in 0..*len {
                to[old_index + k] = Some(new_index + k);
                taken[new_index + k] = true;
            }
        }
    }
    // The same block somewhere else was moved.
    let mut loose: HashMap<u32, Vec<usize>> = HashMap::new();
    for i in (0..old.len()).rev().filter(|i| to[*i].is_none()) {
        loose.entry(a[i]).or_default().push(i);
    }
    for j in 0..new.len() {
        let distinct = new[j].look != Look::Text || new[j].text.chars().nth(MOVED - 1).is_some();
        if !taken[j] && distinct {
            if let Some(i) = loose.get_mut(&b[j]).and_then(Vec::pop) {
                to[i] = Some(j);
                taken[j] = true;
            }
        }
    }
    // Whatever is left between two matches may have been edited.
    let (mut left, mut right) = (0, 0);
    let ends = ops.iter().filter_map(|op| match op {
        DiffOp::Equal { old_index, new_index, len } => Some((*old_index, *new_index, *len)),
        _ => None,
    });
    for (i, j, len) in ends.chain([(old.len(), new.len(), 0)]) {
        limits.check()?;
        let x: Vec<usize> = (left..i).filter(|i| to[*i].is_none()).collect();
        let y: Vec<usize> = (right..j).filter(|j| !taken[*j]).collect();
        pair_edited(old, new, &x, &y, keys, &mut to);
        (left, right) = (i + len, j + len);
    }
    Ok(to)
}

fn line(b: &Block, t: &'static str, moved: bool, parts: Vec<Part>) -> Line {
    Line::Block { t, look: b.look, moved, level: b.level, list: b.list, by: b.by.clone(), parts: clip(parts) }
}

/// Blocks with nothing marked in them. `t` says what happened to all of them, if anything.
pub fn plain(blocks: &[Block], t: &'static str, limits: &mut Limits) -> Vec<Line> {
    let op = match t {
        "added" => 1,
        "removed" => -1,
        _ => 0,
    };
    let mut out = Vec::new();
    for b in blocks {
        let parts = clip(vec![(op, b.text.clone())]);
        if !limits.fits(&parts) {
            break;
        }
        out.push(line(b, t, false, parts));
    }
    out
}

enum Row {
    Removed(usize),
    Added(usize),
    Pair { i: usize, j: usize, moved: bool, same: bool },
}

/// Compares two lists. With `all`, unchanged blocks are shown too instead of only a few around
/// each change.
pub fn compare<'a>(old: &'a [Block], new: &'a [Block], keys: &mut Interner<'a>, limits: &mut Limits, all: bool) -> Result<(Vec<Line>, Tally), Cancelled> {
    let to = align(old, new, keys, limits)?;
    let keep = in_order(&to);
    let mut from = vec![None; new.len()];
    // Deleted blocks are shown after the block they used to follow.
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
    let mut rows: Vec<Row> = gone.remove(&None).unwrap_or_default().into_iter().map(Row::Removed).collect();
    for j in 0..new.len() {
        rows.push(match from[j] {
            Some(i) => Row::Pair { i, j, moved: !keep[i], same: keys.block(&old[i]) == keys.block(&new[j]) },
            None => Row::Added(j),
        });
        rows.extend(gone.remove(&Some(j)).unwrap_or_default().into_iter().map(Row::Removed));
    }

    let mut tally = Tally::default();
    for r in &rows {
        let (look, slot): (Look, fn(&mut Tally) -> &mut usize) = match r {
            Row::Removed(i) => (old[*i].look, |t| &mut t.removed),
            Row::Added(j) => (new[*j].look, |t| &mut t.added),
            Row::Pair { j, same: false, .. } => (new[*j].look, |t| &mut t.edited),
            Row::Pair { j, moved: true, .. } => (new[*j].look, |t| &mut t.moved),
            Row::Pair { .. } => continue,
        };
        *match look {
            Look::Text => slot(&mut tally),
            Look::Row => &mut tally.rows,
            _ => &mut tally.pictures,
        } += 1;
    }

    let news = |r: &Row| !matches!(r, Row::Pair { moved: false, same: true, .. });
    let mut wanted = vec![all; rows.len()];
    for i in (0..rows.len()).filter(|i| news(&rows[*i])) {
        let end = (i + CONTEXT + 1).min(rows.len());
        wanted[i.saturating_sub(CONTEXT)..end].fill(true);
    }
    let (mut out, mut skipped) = (Vec::new(), 0);
    for (n, (r, wanted)) in rows.iter().zip(wanted).enumerate() {
        if n % 256 == 0 {
            limits.check()?;
        }
        if !wanted {
            skipped += 1;
            continue;
        }
        let (b, t, moved, parts) = match r {
            Row::Removed(i) => (&old[*i], "removed", false, vec![(-1, old[*i].text.clone())]),
            Row::Added(j) => (&new[*j], "added", false, vec![(1, new[*j].text.clone())]),
            Row::Pair { j, moved, same: true, .. } => (&new[*j], "same", *moved, vec![(0, new[*j].text.clone())]),
            Row::Pair { i, j, moved, .. } => (&new[*j], "changed", *moved, edits(&old[*i].text, &new[*j].text, limits.deadline)),
        };
        let parts = clip(parts);
        if !limits.fits(&parts) {
            return Ok((out, tally));
        }
        if skipped > 0 {
            out.push(Line::Gap { t: "gap", n: std::mem::take(&mut skipped) });
        }
        out.push(line(b, t, moved, parts));
    }
    if skipped > 0 && !out.is_empty() {
        out.push(Line::Gap { t: "gap", n: skipped });
    }
    Ok((out, tally))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_words() {
        for s in ["Pay Rp1,250.50 by 5 May, please.", "don’t stop", "本公司同意付款 100 元", "e\u{301}te\u{301}", "👩\u{200d}💻 ok", "a\tb", "", "\u{301}x"] {
            assert_eq!(words(s).concat(), s);
        }
        assert_eq!(words("Pay 1,250.50, don’t"), ["Pay", " ", "1,250.50", ",", " ", "don’t"]);
        assert_eq!(words("同意A1"), ["同", "意", "A1"]);
        assert_eq!(words("a\t\tb"), ["a", "\t", "\t", "b"]);
    }

    #[test]
    fn marks_words() {
        let soon = Instant::now() + Duration::from_secs(5);
        let e = |a: &str, b: &str| edits(a, b, soon);
        let p = |x: &[(i8, &str)]| x.iter().map(|(o, s)| (*o, s.to_string())).collect::<Vec<_>>();
        assert_eq!(e("due in 30 days", "due in 14 days"), p(&[(0, "due in "), (-1, "30"), (1, "14"), (0, " days")]));
        assert_eq!(e("the red car", "the blue bus"), p(&[(0, "the "), (-1, "red car"), (1, "blue bus")]));
        assert_eq!(e("甲方應付款", "乙方應付款"), p(&[(-1, "甲"), (1, "乙"), (0, "方應付款")]));
        assert_eq!(e("a\tb", "x\ty"), p(&[(-1, "a"), (1, "x"), (0, "\t"), (-1, "b"), (1, "y")]));
    }
}

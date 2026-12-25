//! Compares two workbooks the way a person would: rows and columns are matched by
//! content first, so inserting or sorting rows doesn't mark everything as changed.
use crate::reader::{Cell, Row, Sheet, Value, Workbook};
use crate::refs::{num_to_col, rewrite_refs};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;

const CONTEXT: usize = 2;
const MAX_ROWS: usize = 1000;
const MAX_PREVIEW: usize = 500;
const MAX_HIGHLIGHTS: usize = 50;
/// Longest text shown for one cell. Excel allows 32,767 characters.
const MAX_TEXT: usize = 2000;
/// Roughly how much is sent to the screen in all, however large the workbooks are.
const MAX_OUTPUT: usize = 48 << 20;
/// Renamed sheets are found by comparing contents, which gets slow with many.
const MAX_RENAME_PAIRS: usize = 2500;
/// Matching edited rows compares them cell by cell. Past this, the rest show as added and removed.
const MAX_ROW_WORK: usize = 300_000_000;
/// Key shared by all formula cells: their results are effects, not content.
const FORMULA: u32 = 0;

#[derive(Debug, PartialEq, Eq)]
pub struct Cancelled;

#[derive(Serialize)]
pub struct Diff {
    pub sheets: Vec<SheetDiff>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SheetDiff {
    pub name: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    pub columns: Vec<Column>,
    pub rows: Vec<RowOut>,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_rows: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_rows: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts: Option<Counts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlights: Option<Vec<Highlight>>,
}

#[derive(Serialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub edited: usize,
    pub formulas: usize,
    pub hardcoded: usize,
    pub recalculated: usize,
    pub renumbered: usize,
    pub rows_added: usize,
    pub rows_removed: usize,
    pub rows_moved: usize,
    pub cols_added: usize,
    pub cols_removed: usize,
    pub new_errors: usize,
}

#[derive(Serialize)]
pub struct Column {
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub label: String,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum RowOut {
    Gap {
        t: &'static str,
        n: usize,
    },
    Row {
        t: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        moved: Option<bool>,
        old: Option<u32>,
        new: Option<u32>,
        cells: Vec<Option<CellOut>>,
    },
}

#[derive(Serialize, Clone)]
pub struct CellOut {
    /// What happened to the cell, if anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub k: Option<&'static str>,
    pub d: Rc<str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub f: Option<Box<str>>,
    /// Display text and formula before the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub o: Option<Rc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<Box<str>>,
}

#[derive(Serialize)]
pub struct Highlight {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub cell: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<Box<str>>,
    pub value: Rc<str>,
}

/// Turns cell contents into small numbers, so that comparing them is cheap.
struct Interner(HashMap<(u8, Rc<str>), u32>);

impl Interner {
    fn key(&mut self, c: &Cell) -> u32 {
        if c.formula.is_some() {
            return FORMULA;
        }
        let kind = match c.value {
            Value::Num(_) => 1,
            Value::Bool(_) => 2,
            _ => 0,
        };
        let next = self.0.len() as u32 + 1;
        *self.0.entry((kind, c.shown.clone())).or_insert(next)
    }
}

type Keys = Vec<(u32, u32)>; // (column, key), sorted by column

#[derive(Default)]
struct Bag {
    n: u32,
    counts: HashMap<u32, u32>,
    head: Option<u32>,
}

struct Keyed<'a> {
    sheet: &'a Sheet,
    rows: Vec<Keys>,
    cols: BTreeMap<u32, Bag>,
}

impl<'a> Keyed<'a> {
    fn new(sheet: &'a Sheet, keys: &mut Interner) -> Self {
        let mut cols: BTreeMap<u32, Bag> = BTreeMap::new();
        let rows = sheet
            .rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|(c, cell)| {
                        let k = keys.key(cell);
                        let bag = cols.entry(*c).or_default();
                        bag.n += 1;
                        *bag.counts.entry(k).or_default() += 1;
                        if bag.head.is_none() && k != FORMULA && matches!(cell.value, Value::Text(_)) {
                            bag.head = Some(k);
                        }
                        (*c, k)
                    })
                    .collect()
            })
            .collect();
        Self { sheet, rows, cols }
    }
}

fn column_sim(a: &Bag, b: &Bag) -> f64 {
    let hit: u32 = a.counts.iter().map(|(k, n)| (*n).min(b.counts.get(k).copied().unwrap_or(0))).sum();
    let same_head = a.head.is_some() && a.head == b.head;
    2.0 * f64::from(hit) / f64::from(a.n + b.n) + if same_head { 0.5 } else { 0.0 }
}

/// Pairs of (old column, new column), sorted.
fn align_columns(a: &Keyed, b: &Keyed) -> Vec<(u32, u32)> {
    let identity = || a.cols.keys().filter(|c| b.cols.contains_key(c)).map(|c| (*c, *c)).collect();
    let (n, m) = (a.cols.len(), b.cols.len());
    if n > 120 || m > 120 {
        return identity();
    }
    if n == m && a.cols.iter().all(|(c, x)| b.cols.get(c).is_some_and(|y| column_sim(x, y) >= 0.5)) {
        return identity();
    }
    let sim: Vec<Vec<f64>> = a
        .cols
        .iter()
        .map(|(ca, x)| {
            b.cols
                .iter()
                .map(|(cb, y)| {
                    let s = column_sim(x, y);
                    if s < 0.3 { 0.0 } else { s + if ca == cb { 0.01 } else { 0.0 } }
                })
                .collect()
        })
        .collect();
    let mut best = vec![vec![0f64; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let take = if sim[i][j] > 0.0 { sim[i][j] + best[i + 1][j + 1] } else { 0.0 };
            best[i][j] = best[i + 1][j].max(best[i][j + 1]).max(take);
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < n && j < m {
        if sim[i][j] > 0.0 && best[i][j] == sim[i][j] + best[i + 1][j + 1] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if best[i][j] == best[i + 1][j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    // Columns whose contents were rewritten: pair them up when the gap has the same size.
    pairs.push((n, m));
    let (oa, ob): (Vec<u32>, Vec<u32>) = (a.cols.keys().copied().collect(), b.cols.keys().copied().collect());
    let (mut i0, mut j0, mut map) = (0, 0, Vec::new());
    for (i, j) in pairs {
        if i - i0 == j - j0 {
            map.extend((0..i - i0).map(|k| (oa[i0 + k], ob[j0 + k])));
        }
        if i < n {
            map.push((oa[i], ob[j]));
        }
        (i0, j0) = (i + 1, j + 1);
    }
    map
}

fn shared_cells(a: &Keys, b: &Keys) -> usize {
    let (mut i, mut j, mut hit) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                hit += usize::from(a[i].1 == b[j].1);
                i += 1;
                j += 1;
            }
        }
    }
    hit
}

struct Matching<'k> {
    a: &'k [Keys],
    b: &'k [Keys],
    to: Vec<Option<usize>>,
    from: Vec<Option<usize>>,
}

impl Matching<'_> {
    fn pair(&mut self, i: usize, j: usize) {
        self.to[i] = Some(j);
        self.from[j] = Some(i);
    }

    fn pair_if_equal(&mut self, i: usize, j: usize) {
        if self.to[i].is_none() && self.from[j].is_none() && self.a[i] == self.b[j] {
            self.pair(i, j);
        }
    }

    /// Extends matches to identical neighbours, including from the top and bottom.
    fn grow(&mut self) {
        let (n, m) = (self.a.len(), self.b.len());
        for i in 0..n {
            let j = if i == 0 { Some(0) } else { self.to[i - 1].map(|j| j + 1) };
            if let Some(j) = j.filter(|j| *j < m) {
                self.pair_if_equal(i, j);
            }
        }
        for i in (0..n).rev() {
            let j = if i + 1 == n { Some(m) } else { self.to[i + 1] };
            if let Some(j) = j.and_then(|j| j.checked_sub(1)) {
                self.pair_if_equal(i, j);
            }
        }
    }
}

/// For each old row, the index of the new row it became.
fn align_rows(a: &[Keys], b: &[Keys], stop: &dyn Fn() -> bool) -> Result<Vec<Option<usize>>, Cancelled> {
    let (n, m) = (a.len(), b.len());
    let mut mt = Matching { a, b, to: vec![None; n], from: vec![None; m] };

    // 1. Rows that are identical and unique on both sides.
    let index = |rows: &[Keys]| {
        let mut at: HashMap<Keys, (usize, usize)> = HashMap::with_capacity(rows.len());
        for (i, r) in rows.iter().enumerate() {
            at.entry(r.clone()).or_insert((i, 0)).1 += 1;
        }
        at
    };
    let ib = index(b);
    for (k, (i, count)) in index(a) {
        if let (1, Some((j, 1))) = (count, ib.get(&k)) {
            mt.pair(i, *j);
        }
    }
    // 2. Repeated rows next to a match.
    mt.grow();

    // 3. Rows that were edited: score candidates by the cells they still share.
    let mut postings: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (j, r) in b.iter().enumerate().filter(|(j, _)| mt.from[*j].is_none()) {
        for k in r.iter().filter(|k| k.1 != FORMULA) {
            postings.entry(*k).or_default().push(j);
        }
    }
    let mut scored = Vec::new();
    let mut seen = vec![usize::MAX; m];
    let mut work = 0;
    for (n, (i, r)) in a.iter().enumerate().filter(|(i, _)| mt.to[*i].is_none()).enumerate() {
        if n % 256 == 0 && stop() {
            return Err(Cancelled);
        }
        if work > MAX_ROW_WORK {
            break;
        }
        for k in r {
            // Values shared by many rows say little about which row is which.
            for &j in postings.get(k).filter(|l| l.len() <= 60).into_iter().flatten() {
                if std::mem::replace(&mut seen[j], i) == i {
                    continue;
                }
                work += r.len() + b[j].len();
                let score = shared_cells(r, &b[j]) as f64 / r.len().max(b[j].len()) as f64;
                if score >= 0.5 {
                    scored.push((score, i.abs_diff(j), i, j));
                }
            }
        }
    }
    scored.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    for (_, _, i, j) in scored {
        if mt.to[i].is_none() && mt.from[j].is_none() {
            mt.pair(i, j);
        }
    }
    mt.grow();

    // 4. Rows between two matches, same count and same filled columns: edited in place.
    let mut i = 0;
    while i < n {
        if mt.to[i].is_some() {
            i += 1;
            continue;
        }
        let end = (i..n).find(|e| mt.to[*e].is_some()).unwrap_or(n);
        let from = if i == 0 { 0 } else { mt.to[i - 1].map_or(0, |j| j + 1) };
        let to = if end == n { m } else { mt.to[end].unwrap_or(m) };
        if to.checked_sub(from) == Some(end - i) {
            for k in 0..end - i {
                let (x, y) = (i + k, from + k);
                let same_shape = a[x].iter().map(|c| c.0).eq(b[y].iter().map(|c| c.0));
                if mt.from[y].is_none() && same_shape {
                    mt.pair(x, y);
                }
            }
        }
        i = end;
    }

    // 5. Whatever is identical but still unmatched is a repeated row that moved.
    let mut rest: HashMap<&Keys, Vec<usize>> = HashMap::new();
    for j in (0..m).rev().filter(|j| mt.from[*j].is_none()) {
        rest.entry(&b[j]).or_default().push(j);
    }
    for (i, row) in a.iter().enumerate() {
        if mt.to[i].is_none() {
            if let Some(j) = rest.get_mut(row).and_then(Vec::pop) {
                mt.pair(i, j);
            }
        }
    }
    Ok(mt.to)
}

/// Old rows that kept their relative order (longest increasing subsequence).
pub(crate) fn in_order(to: &[Option<usize>]) -> Vec<bool> {
    let mut tails: Vec<(usize, usize)> = Vec::new(); // (new index, old index)
    let mut prev = vec![None; to.len()];
    for (i, j) in to.iter().enumerate().filter_map(|(i, j)| j.map(|j| (i, j))) {
        let at = tails.partition_point(|t| t.0 < j);
        prev[i] = at.checked_sub(1).map(|p| tails[p].1);
        if at == tails.len() {
            tails.push((j, i));
        } else {
            tails[at] = (j, i);
        }
    }
    let mut keep = vec![false; to.len()];
    let mut i = tails.last().map(|t| t.1);
    while let Some(x) = i {
        keep[x] = true;
        i = prev[x];
    }
    keep
}

/// Where an old row or column number ended up. Blank ones move with the content before them.
struct Mapper {
    used: Vec<u32>,
    map: Vec<(u32, u32)>,
    /// Runs of deleted numbers, first and last.
    gone: Vec<(u32, u32)>,
}

impl Mapper {
    /// `used` and `map` are sorted.
    fn new(used: Vec<u32>, map: Vec<(u32, u32)>) -> Self {
        let mut gone: Vec<(u32, u32)> = Vec::new();
        for &x in used.iter().filter(|x| map.binary_search_by_key(*x, |p| p.0).is_err()) {
            match gone.last_mut() {
                Some(run) if run.1 + 1 == x => run.1 = x,
                _ => gone.push((x, x)),
            }
        }
        Self { used, map, gone }
    }

    fn run(&self, x: u32) -> Option<(u32, u32)> {
        let i = self.gone.partition_point(|r| r.0 <= x).checked_sub(1)?;
        Some(self.gone[i]).filter(|r| r.1 >= x)
    }

    fn at(&self, x: u32) -> Option<u32> {
        let i = match self.map.binary_search_by_key(&x, |p| p.0) {
            Ok(i) => return Some(self.map[i].1),
            Err(i) => i,
        };
        if self.used.binary_search(&x).is_ok() {
            return None; // deleted
        }
        Some(match i.checked_sub(1).map(|i| self.map[i]) {
            Some((old, new)) => x - old + new,
            None => x,
        })
    }

    /// Range ends shrink inwards over deleted rows, as they do in Excel.
    fn range(&self, from: u32, to: u32) -> Option<(u32, u32)> {
        let last = self.used.last().copied().unwrap_or(0);
        let start = self.run(from).map_or(from, |r| r.1 + 1);
        let end = self.run(to).map_or(Some(to), |r| r.0.checked_sub(1))?;
        if start > to.min(last.saturating_add(1)).max(from) || end < from {
            return None;
        }
        Some((self.at(start)?, self.at(end)?))
    }
}

struct Alignment {
    cols: Vec<(u32, u32)>,
    to: Vec<Option<usize>>,
    rows: Mapper,
    columns: Mapper,
    new_name: String,
    renamed: bool,
}

fn align_sheet(a: &Keyed, b: &Keyed, stop: &dyn Fn() -> bool) -> Result<Alignment, Cancelled> {
    let cols = align_columns(a, b);
    let to_new: HashMap<u32, u32> = cols.iter().copied().collect();
    let kept: HashSet<u32> = cols.iter().map(|c| c.1).collect();
    let old: Vec<Keys> = a.rows.iter().map(|r| r.iter().filter_map(|(c, k)| to_new.get(c).map(|c| (*c, *k))).collect()).collect();
    let new: Vec<Keys> = b.rows.iter().map(|r| r.iter().filter(|(c, _)| kept.contains(c)).copied().collect()).collect();
    let to = align_rows(&old, &new, stop)?;
    let map = to.iter().enumerate().filter_map(|(i, j)| j.map(|j| (a.sheet.rows[i].num, b.sheet.rows[j].num))).collect();
    Ok(Alignment {
        rows: Mapper::new(a.sheet.rows.iter().map(|r| r.num).collect(), map),
        columns: Mapper::new(a.cols.keys().copied().collect(), cols.clone()),
        cols,
        to,
        new_name: b.sheet.name.clone(),
        renamed: a.sheet.name != b.sheet.name,
    })
}

type ByName<'a> = HashMap<String, &'a Alignment>;

/// What Excel would have made of an old formula after rows, columns and sheets moved.
fn carry_formula(f: &str, own: &Alignment, sheets: &ByName) -> String {
    rewrite_refs(f, |r| {
        let al = match &r.sheet {
            None => own,
            Some(name) => match sheets.get(&name.to_lowercase()) {
                Some(al) => al,
                None => return true,
            },
        };
        if r.sheet.is_some() && al.renamed {
            r.sheet = Some(al.new_name.clone());
        }
        let carry = |m: &Mapper, p: &mut Option<u32>, q: Option<&mut Option<u32>>| match (*p, q) {
            (Some(x), Some(Some(y))) => m.range(x, *y).map(|(s, e)| (*p, *y) = (Some(s), e)).is_some(),
            (Some(x), _) => m.at(x).map(|s| *p = Some(s)).is_some(),
            _ => true,
        };
        carry(&al.rows, &mut r.from.row, r.to.as_mut().map(|t| &mut t.row))
            && carry(&al.columns, &mut r.from.col, r.to.as_mut().map(|t| &mut t.col))
    })
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => x == y || (x - y).abs() <= 1e-9 * x.abs().max(y.abs()),
        _ => a == b,
    }
}

/// Where to cut text that is too long to show, if it is.
fn cut(s: &str) -> Option<usize> {
    if s.len() <= MAX_TEXT {
        return None;
    }
    s.char_indices().nth(MAX_TEXT).map(|(i, _)| i)
}

fn clip(s: &Rc<str>) -> Rc<str> {
    cut(s).map_or_else(|| s.clone(), |i| format!("{}…", &s[..i]).into())
}

fn clip_formula(f: Option<&str>) -> Option<Box<str>> {
    f.map(|f| cut(f).map_or_else(|| f.into(), |i| format!("{}…", &f[..i]).into()))
}

fn plain(c: &Cell) -> CellOut {
    CellOut { k: None, d: clip(&c.shown), f: clip_formula(c.formula.as_deref()), o: None, of: None }
}

/// Caps what is sent to the screen.
struct Budget(usize);

impl Budget {
    fn fits(&mut self, cells: &[Option<CellOut>]) -> bool {
        let text = |c: &CellOut| c.d.len() + c.f.as_ref().map_or(0, |f| f.len()) + c.o.as_ref().map_or(0, |o| o.len()) + c.of.as_ref().map_or(0, |f| f.len());
        let cost = 24 * cells.len() + cells.iter().flatten().map(text).sum::<usize>();
        let fits = cost <= self.0;
        self.0 = self.0.saturating_sub(cost);
        fits
    }
}

enum Line {
    Removed(usize),
    Added(usize),
    /// `marks` are the changed cells as (output column, kind). Cells are only made for rows that are shown.
    Pair { i: usize, j: usize, moved: bool, changed: bool, marks: Option<Vec<(usize, &'static str)>> },
}

fn is_news(kind: &str) -> bool {
    matches!(kind, "edit" | "formula" | "hardcoded")
}

struct Comparison<'a> {
    columns: Vec<Column>,
    al: &'a Alignment,
    sheets: &'a ByName<'a>,
    counts: Counts,
    highlights: Vec<Highlight>,
    /// Numeric edits per column as (line, cell, old value, difference), to spot renumbering.
    steps: BTreeMap<u32, Vec<(usize, usize, f64, f64)>>,
}

impl Comparison<'_> {
    fn highlight(&mut self, kind: &'static str, row: u32, col: u32, formula: Option<&str>, value: &Rc<str>) {
        if self.highlights.len() < MAX_HIGHLIGHTS {
            self.highlights.push(Highlight { kind, cell: format!("{}{row}", num_to_col(col)), formula: clip_formula(formula), value: clip(value) });
        }
    }

    fn pair(&mut self, ra: &Row, rb: &Row, line: usize) -> (Option<Vec<(usize, &'static str)>>, bool) {
        let mut found: Vec<(usize, &'static str)> = Vec::new();
        let mut changed = false;
        for ci in 0..self.columns.len() {
            let (Some(oc), Some(nc)) = (self.columns[ci].old, self.columns[ci].new) else { continue };
            let (a, b) = (ra.get(oc), rb.get(nc));
            if a.is_none() && b.is_none() {
                continue;
            }
            if let Some(b) = b {
                if matches!(b.value, Value::Error(_)) && !a.is_some_and(|a| matches!(a.value, Value::Error(_))) {
                    self.counts.new_errors += 1;
                    self.highlight("error", rb.num, nc, None, &b.shown);
                }
            }
            let (af, bf) = (a.and_then(|a| a.formula.as_deref()), b.and_then(|b| b.formula.as_deref()));
            let k = match (a, b, af, bf) {
                (Some(a), Some(b), Some(x), Some(y)) => {
                    if x != y && carry_formula(x, self.al, self.sheets) != y {
                        "formula"
                    } else if !same_value(&a.value, &b.value) {
                        "recalc"
                    } else {
                        continue;
                    }
                }
                (_, Some(b), Some(x), None) => {
                    self.highlight("hardcoded", rb.num, nc, Some(x), &b.shown);
                    "hardcoded"
                }
                (_, _, None, Some(_)) => "formula",
                (Some(a), Some(b), None, None) if same_value(&a.value, &b.value) && a.shown == b.shown => continue,
                _ => {
                    if let (Some(Value::Num(x)), Some(Value::Num(y))) = (a.map(|a| &a.value), b.map(|b| &b.value)) {
                        self.steps.entry(nc).or_default().push((line, ci, *x, y - x));
                    }
                    "edit"
                }
            };
            match k {
                "formula" => self.counts.formulas += 1,
                "recalc" => self.counts.recalculated += 1,
                "hardcoded" => self.counts.hardcoded += 1,
                _ => self.counts.edited += 1,
            }
            changed |= k != "recalc";
            found.push((ci, k));
        }
        if found.is_empty() {
            return (None, false);
        }
        (Some(found), changed)
    }

    /// A changed row's cells, with the changes marked.
    fn marked(&self, ra: &Row, rb: &Row, marks: &[(usize, &'static str)]) -> Vec<Option<CellOut>> {
        let mut cells = self.cells(Some(ra), Some(rb));
        for &(ci, k) in marks {
            let (a, b) = (self.columns[ci].old.and_then(|c| ra.get(c)), self.columns[ci].new.and_then(|c| rb.get(c)));
            cells[ci] = Some(CellOut {
                k: Some(k),
                d: b.map_or_else(|| "".into(), |b| clip(&b.shown)),
                f: b.and_then(|b| clip_formula(b.formula.as_deref())),
                o: Some(a.map_or_else(|| "".into(), |a| clip(&a.shown))),
                of: a.and_then(|a| clip_formula(a.formula.as_deref())),
            });
        }
        cells
    }

    /// A row's cells with no changes marked, other than added and deleted columns.
    fn cells(&self, ra: Option<&Row>, rb: Option<&Row>) -> Vec<Option<CellOut>> {
        let paired = ra.is_some() && rb.is_some();
        self.columns
            .iter()
            .map(|c| {
                let a = c.old.and_then(|c| ra?.get(c));
                let b = c.new.and_then(|c| rb?.get(c));
                let k = match (c.old, c.new) {
                    (None, _) if paired => Some("new"),
                    (_, None) if paired => Some("gone"),
                    _ => None,
                };
                b.or(a).map(|x| CellOut { k, ..plain(x) })
            })
            .collect()
    }
}

fn diff_sheet(ka: &Keyed, kb: &Keyed, al: &Alignment, sheets: &ByName, budget: &mut Budget, stop: &dyn Fn() -> bool) -> Result<SheetDiff, Cancelled> {
    let (a, b) = (ka.sheet, kb.sheet);
    // Output columns in the new order, with deleted ones slotted in where they used to be.
    let back: HashMap<u32, u32> = al.cols.iter().map(|(o, n)| (*n, *o)).collect();
    let mut columns: Vec<Column> = kb.cols.keys().map(|n| Column { old: back.get(n).copied(), new: Some(*n), label: num_to_col(*n) }).collect();
    for o in ka.cols.keys().filter(|o| al.cols.binary_search_by_key(*o, |c| c.0).is_err()) {
        let at = columns.iter().rposition(|c| c.old.is_some_and(|x| x < *o)).map_or(0, |i| i + 1);
        columns.insert(at, Column { old: Some(*o), new: None, label: num_to_col(*o) });
    }
    let mut cmp = Comparison { al, sheets, counts: Counts::default(), highlights: Vec::new(), steps: BTreeMap::new(), columns };
    cmp.counts.cols_added = cmp.columns.iter().filter(|c| c.old.is_none()).count();
    cmp.counts.cols_removed = cmp.columns.iter().filter(|c| c.new.is_none()).count();

    // Every row in display order. Deleted rows follow the row they used to follow.
    let keep = in_order(&al.to);
    let mut from = vec![None; b.rows.len()];
    let mut deleted: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    let mut anchor = None;
    for (i, j) in al.to.iter().enumerate() {
        match j {
            Some(j) => {
                from[*j] = Some(i);
                if keep[i] {
                    anchor = Some(*j);
                }
            }
            None => deleted.entry(anchor).or_default().push(i),
        }
    }
    cmp.counts.rows_removed = deleted.values().map(Vec::len).sum();
    let mut lines: Vec<Line> = Vec::with_capacity(b.rows.len() + cmp.counts.rows_removed);
    lines.extend(deleted.remove(&None).unwrap_or_default().into_iter().map(Line::Removed));
    for (j, rb) in b.rows.iter().enumerate() {
        if j % 256 == 0 && stop() {
            return Err(Cancelled);
        }
        if let Some(i) = from[j] {
            let moved = !keep[i];
            cmp.counts.rows_moved += usize::from(moved);
            let (marks, changed) = cmp.pair(&a.rows[i], rb, lines.len());
            lines.push(Line::Pair { i, j, moved, changed, marks });
        } else {
            cmp.counts.rows_added += 1;
            for (c, x) in rb.cells.iter().filter(|(_, x)| matches!(x.value, Value::Error(_))) {
                cmp.counts.new_errors += 1;
                cmp.highlight("error", rb.num, *c, None, &x.shown);
            }
            lines.push(Line::Added(j));
        }
        lines.extend(deleted.remove(&Some(j)).unwrap_or_default().into_iter().map(Line::Removed));
    }

    // "No. 5, 6, 7…" becoming "6, 7, 8…" is a side effect of an inserted row, not news.
    if cmp.counts.rows_added + cmp.counts.rows_removed > 0 {
        for list in cmp.steps.values() {
            let by = list[0].3;
            let steady = list.len() >= 3
                && by.fract() == 0.0
                && list.iter().all(|x| x.3 == by)
                && list.windows(2).all(|w| w[1].2 == w[0].2 + 1.0);
            if !steady {
                continue;
            }
            cmp.counts.edited -= list.len();
            cmp.counts.renumbered += list.len();
            for (line, ci, ..) in list {
                if let Line::Pair { marks: Some(marks), changed, .. } = &mut lines[*line] {
                    if let Some(m) = marks.iter_mut().find(|m| m.0 == *ci) {
                        m.1 = "renumber";
                    }
                    *changed = marks.iter().any(|m| is_news(m.1));
                }
            }
        }
    }

    // Keep changed rows plus a little context.
    let is_change = |l: &Line| !matches!(l, Line::Pair { changed: false, .. });
    let mut wanted = vec![false; lines.len()];
    if let Some(first) = wanted.first_mut() {
        *first = true;
    }
    for (i, _) in lines.iter().enumerate().filter(|(_, l)| is_change(l)) {
        let end = (i + CONTEXT + 1).min(wanted.len());
        wanted[i.saturating_sub(CONTEXT)..end].fill(true);
    }
    let changed_rows = lines.iter().filter(|l| is_change(l)).count();
    let (mut rows, mut skipped, mut truncated) = (Vec::new(), 0, false);
    for (line, wanted) in lines.into_iter().zip(wanted) {
        if !wanted {
            skipped += 1;
            continue;
        }
        if rows.len() >= MAX_ROWS {
            truncated = true;
            break;
        }
        let row = match line {
            Line::Removed(i) => {
                RowOut::Row { t: "removed", moved: None, old: Some(a.rows[i].num), new: None, cells: cmp.cells(Some(&a.rows[i]), None) }
            }
            Line::Added(j) => RowOut::Row { t: "added", moved: None, old: None, new: Some(b.rows[j].num), cells: cmp.cells(None, Some(&b.rows[j])) },
            Line::Pair { i, j, moved, changed, marks } => RowOut::Row {
                t: if changed { "changed" } else { "same" },
                moved: Some(moved),
                old: Some(a.rows[i].num),
                new: Some(b.rows[j].num),
                cells: match marks {
                    Some(m) => cmp.marked(&a.rows[i], &b.rows[j], &m),
                    None => cmp.cells(Some(&a.rows[i]), Some(&b.rows[j])),
                },
            },
        };
        if let RowOut::Row { cells, .. } = &row {
            if !budget.fits(cells) {
                truncated = true;
                break;
            }
        }
        if skipped > 0 {
            rows.push(RowOut::Gap { t: "gap", n: std::mem::take(&mut skipped) });
        }
        rows.push(row);
    }
    if skipped > 0 && !truncated {
        rows.push(RowOut::Gap { t: "gap", n: skipped });
    }
    let changed = cmp.counts != Counts::default();
    let renamed_from = al.renamed.then(|| a.name.clone());
    Ok(SheetDiff {
        name: b.name.clone(),
        status: if changed || al.renamed { "changed" } else { "same" },
        renamed_from,
        columns: cmp.columns,
        rows,
        truncated,
        total_rows: None,
        changed: Some(changed),
        changed_rows: Some(changed_rows),
        counts: Some(cmp.counts),
        highlights: Some(cmp.highlights),
    })
}

type Contents = HashSet<(u32, u32)>;

fn contents(s: &Keyed) -> Contents {
    s.rows.iter().flatten().copied().collect()
}

fn overlap(a: &Contents, b: &Contents) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let (small, big) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    2.0 * small.iter().filter(|k| big.contains(k)).count() as f64 / (a.len() + b.len()) as f64
}

fn preview_sheet(s: &Sheet, status: &'static str, budget: &mut Budget) -> SheetDiff {
    let cols: std::collections::BTreeSet<u32> = s.rows.iter().flat_map(|r| r.cells.iter().map(|c| c.0)).collect();
    let mut rows = Vec::new();
    for r in s.rows.iter().take(MAX_PREVIEW) {
        let cells: Vec<Option<CellOut>> = cols.iter().map(|c| r.get(*c).map(plain)).collect();
        if !budget.fits(&cells) {
            break;
        }
        rows.push(RowOut::Row { t: "same", moved: None, old: Some(r.num), new: Some(r.num), cells });
    }
    SheetDiff {
        name: s.name.clone(),
        status,
        truncated: s.rows.len() > rows.len(),
        rows,
        columns: cols.iter().map(|c| Column { old: Some(*c), new: Some(*c), label: num_to_col(*c) }).collect(),
        total_rows: Some(s.rows.len()),
        ..SheetDiff::default()
    }
}

pub fn preview_workbook(wb: &Workbook) -> Diff {
    let mut budget = Budget(MAX_OUTPUT);
    Diff { sheets: wb.sheets.iter().map(|s| preview_sheet(s, "same", &mut budget)).collect() }
}

pub fn diff_workbooks(a: &Workbook, b: &Workbook) -> Diff {
    diff_workbooks_with(a, b, &|| false).unwrap_or(Diff { sheets: Vec::new() })
}

/// Like [`diff_workbooks`], but gives up soon after `stop` returns true.
pub fn diff_workbooks_with(a: &Workbook, b: &Workbook, stop: &dyn Fn() -> bool) -> Result<Diff, Cancelled> {
    let mut keys = Interner(HashMap::new());
    let ka: Vec<Keyed> = a.sheets.iter().map(|s| Keyed::new(s, &mut keys)).collect();
    let kb: Vec<Keyed> = b.sheets.iter().map(|s| Keyed::new(s, &mut keys)).collect();
    let mut free = vec![true; ka.len()];
    let mut named: HashMap<String, VecDeque<usize>> = HashMap::new();
    for (i, a) in ka.iter().enumerate() {
        named.entry(a.sheet.name.to_lowercase()).or_default().push_back(i);
    }
    let mut pairs: Vec<Option<usize>> = kb
        .iter()
        .map(|b| {
            let i = named.get_mut(&b.sheet.name.to_lowercase())?.pop_front()?;
            free[i] = false;
            Some(i)
        })
        .collect();
    // Renamed sheets: no sheet of that name before, but one with much the same contents.
    let unpaired = pairs.iter().filter(|p| p.is_none()).count();
    if unpaired * free.iter().filter(|f| **f).count() <= MAX_RENAME_PAIRS {
        let old: Vec<Option<Contents>> = ka.iter().zip(&free).map(|(a, f)| f.then(|| contents(a))).collect();
        for (p, b) in pairs.iter_mut().zip(&kb).filter(|(p, _)| p.is_none()) {
            let new = contents(b);
            let mut best = 0.5;
            for i in (0..ka.len()).filter(|i| free[*i]) {
                if stop() {
                    return Err(Cancelled);
                }
                let s = old[i].as_ref().map_or(0.0, |o| overlap(o, &new));
                if s > best {
                    (best, *p) = (s, Some(i));
                }
            }
            if let Some(i) = p {
                free[*i] = false;
            }
        }
    }
    let mut aligned = Vec::with_capacity(kb.len());
    for (p, b) in pairs.iter().zip(&kb) {
        if stop() {
            return Err(Cancelled);
        }
        aligned.push(match p {
            Some(i) => Some(align_sheet(&ka[*i], b, stop)?),
            None => None,
        });
    }
    let by_name: ByName =
        pairs.iter().zip(&aligned).filter_map(|(p, al)| Some((ka[(*p)?].sheet.name.to_lowercase(), al.as_ref()?))).collect();
    let (mut sheets, mut budget) = (Vec::new(), Budget(MAX_OUTPUT));
    for ((p, al), b) in pairs.iter().zip(&aligned).zip(&kb) {
        sheets.push(match (p, al) {
            (Some(i), Some(al)) => diff_sheet(&ka[*i], b, al, &by_name, &mut budget, stop)?,
            _ => preview_sheet(b.sheet, "added", &mut budget),
        });
    }
    for (a, _) in ka.iter().zip(&free).filter(|(_, free)| **free) {
        sheets.push(preview_sheet(a.sheet, "removed", &mut budget));
    }
    Ok(Diff { sheets })
}

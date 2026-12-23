//! Finding and rewriting cell references inside formulas.

pub fn col_to_num(s: &str) -> u32 {
    s.bytes().fold(0u32, |n, b| {
        n.saturating_mul(26)
            .saturating_add(u32::from(b.to_ascii_uppercase().saturating_sub(64)))
    })
}

pub fn num_to_col(mut n: u32) -> String {
    let mut out = Vec::new();
    while n > 0 {
        out.push(b'A' + ((n - 1) % 26) as u8);
        n = (n - 1) / 26;
    }
    out.iter().rev().map(|b| *b as char).collect()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub col_abs: bool,
    pub col: Option<u32>,
    pub row_abs: bool,
    pub row: Option<u32>,
}

impl Point {
    fn print(&self, out: &mut String) {
        if let Some(c) = self.col {
            if self.col_abs {
                out.push('$');
            }
            out.push_str(&num_to_col(c));
        }
        if let Some(r) = self.row {
            if self.row_abs {
                out.push('$');
            }
            out.push_str(&r.to_string());
        }
    }
}

/// One reference: `A1`, `A1:B2`, `A:A` or `1:1`, with an optional sheet name.
pub struct Reference {
    pub sheet: Option<String>,
    pub from: Point,
    pub to: Option<Point>,
}

fn is_id(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b >= 0x80
}

fn point(b: &[u8], mut i: usize) -> Option<(Point, usize)> {
    let dollar = |i: &mut usize| {
        let yes = b.get(*i) == Some(&b'$');
        *i += usize::from(yes);
        yes
    };
    let mut p = Point::default();
    let lead = dollar(&mut i);
    let start = i;
    while i < b.len() && b[i].is_ascii_uppercase() && i - start < 3 {
        i += 1;
    }
    if i > start {
        p.col_abs = lead;
        p.col = Some(col_to_num(std::str::from_utf8(&b[start..i]).ok()?));
        let mark = i;
        p.row_abs = dollar(&mut i);
        if !b.get(i).is_some_and(u8::is_ascii_digit) {
            i = mark;
            p.row_abs = false;
            return Some((p, i));
        }
    } else {
        p.row_abs = lead;
    }
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() && i - start < 7 {
        i += 1;
    }
    if i == start {
        return None;
    }
    p.row = Some(std::str::from_utf8(&b[start..i]).ok()?.parse().ok()?);
    Some((p, i))
}

/// Parses a reference starting exactly at `i`.
fn reference(b: &[u8], i: usize) -> Option<(Point, Option<Point>, usize)> {
    let ends = |i: usize| b.get(i).is_none_or(|c| !is_id(*c) && *c != b'(' && *c != b'!');
    let (p, after) = point(b, i)?;
    if b.get(after) == Some(&b':') {
        if let Some((q, end)) = point(b, after + 1) {
            let same_kind = p.col.is_some() == q.col.is_some() && p.row.is_some() == q.row.is_some();
            if same_kind && ends(end) {
                return Some((p, Some(q), end));
            }
        }
    }
    // A lone `A` or `12` is a name or a number, not a reference.
    (p.col.is_some() && p.row.is_some() && ends(after)).then_some((p, None, after))
}

/// End of a `'quoted name'` starting at `i`, just past the closing quote.
fn quoted_end(b: &[u8], i: usize, quote: u8) -> Option<usize> {
    let mut j = i + 1;
    while j < b.len() {
        if b[j] == quote {
            if b.get(j + 1) == Some(&quote) {
                j += 2;
                continue;
            }
            return Some(j + 1);
        }
        j += 1;
    }
    None
}

fn print_sheet(name: &str, out: &mut String) {
    let plain = name.bytes().all(is_id) && !name.as_bytes().first().is_some_and(u8::is_ascii_digit);
    // Names that look like a cell (`Q1`) need quotes too.
    if plain && reference(name.as_bytes(), 0).is_none() {
        out.push_str(name);
    } else {
        out.push('\'');
        out.push_str(&name.replace('\'', "''"));
        out.push('\'');
    }
    out.push('!');
}

/// Calls `f` for each reference in a formula. `f` may edit it, or return false for `#REF!`.
/// Text in strings, other workbooks and table references is left alone.
pub fn rewrite_refs(formula: &str, mut f: impl FnMut(&mut Reference) -> bool) -> String {
    let b = formula.as_bytes();
    let mut out = String::with_capacity(formula.len() + 8);
    let (mut i, mut copied) = (0, 0);
    while i < b.len() {
        let c = b[i];
        let mut sheet = None;
        let mut at = i;
        if c == b'"' {
            i = quoted_end(b, i, b'"').unwrap_or(b.len());
            continue;
        } else if c == b'[' {
            i = b[i..].iter().position(|x| *x == b']').map_or(b.len(), |n| i + n + 1);
            // `[2]Sheet1!A1` points at another workbook: skip all of it.
            let mut j = i;
            while j < b.len() && is_id(b[j]) {
                j += 1;
            }
            if b.get(j) == Some(&b'!') {
                i = j + 1;
                while i < b.len() && (is_id(b[i]) || b[i] == b'$' || b[i] == b':') {
                    i += 1;
                }
            }
            continue;
        } else if c == b'\'' {
            let end = quoted_end(b, i, b'\'').unwrap_or(b.len());
            if b.get(end) != Some(&b'!') {
                i = end;
                continue;
            }
            let name = &formula[i + 1..end - 1];
            at = end + 1;
            if name.contains('[') {
                i = at;
                while i < b.len() && (is_id(b[i]) || b[i] == b'$' || b[i] == b':') {
                    i += 1;
                }
                continue;
            }
            sheet = Some(name.replace("''", "'"));
        } else if is_id(c) || c == b'$' {
            let mut j = i;
            while j < b.len() && is_id(b[j]) {
                j += 1;
            }
            if j > i && b.get(j) == Some(&b'!') {
                sheet = Some(formula[i..j].to_string());
                at = j + 1;
            }
        } else {
            i += 1;
            continue;
        }

        if let Some((from, to, end)) = reference(b, at) {
            let before = sheet.clone();
            let mut r = Reference { sheet, from, to };
            out.push_str(&formula[copied..i]);
            if f(&mut r) {
                if r.sheet == before {
                    out.push_str(&formula[i..at]);
                } else if let Some(s) = &r.sheet {
                    print_sheet(s, &mut out);
                }
                r.from.print(&mut out);
                if let Some(q) = r.to {
                    out.push(':');
                    q.print(&mut out);
                }
            } else {
                out.push_str("#REF!");
            }
            i = end;
            copied = end;
        } else {
            i = at;
            while i < b.len() && (is_id(b[i]) || b[i] == b'$') {
                i += 1;
            }
        }
    }
    out.push_str(&formula[copied..]);
    out
}

/// What a formula becomes when filled `dr` rows down and `dc` columns right.
pub fn shift_formula(formula: &str, dr: i64, dc: i64) -> String {
    let shift = |v: &mut Option<u32>, abs: bool, by: i64| match v {
        Some(n) if !abs => match u32::try_from(i64::from(*n) + by) {
            Ok(x) if x >= 1 => {
                *n = x;
                true
            }
            _ => false,
        },
        _ => true,
    };
    rewrite_refs(formula, |r| {
        std::iter::once(&mut r.from)
            .chain(r.to.as_mut())
            .all(|p| shift(&mut p.col, p.col_abs, dc) && shift(&mut p.row, p.row_abs, dr))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_only_real_relative_references() {
        for (from, to) in [
            (r#"IF(A1="A1",LOG10($B$2),'My Sheet'!C$3)+SUM(A:A)"#, r#"IF(B2="A1",LOG10($B$2),'My Sheet'!D$3)+SUM(B:B)"#),
            ("Table1[[#This Row],[A1]]*A1", "Table1[[#This Row],[A1]]*B2"),
            ("[2]Sheet1!A1+A1", "[2]Sheet1!A1+B2"),
            ("'[Book.xlsx]Jan'!A1+A1", "'[Book.xlsx]Jan'!A1+B2"),
            ("SUM(1:1,$2:3)", "SUM(2:2,$2:4)"),
            ("資料!A1&\"é\"&my.name1", "資料!B2&\"é\"&my.name1"),
            ("A1:B2:C3", "B2:C3:D4"),
        ] {
            assert_eq!(shift_formula(from, 1, 1), to);
        }
        assert_eq!(shift_formula("A1+B2", -1, 0), "#REF!+B1");
    }

    #[test]
    fn odd_input_does_not_panic() {
        for s in ["\"", "'", "'a", "[", "$", "$$A", "A", "é'!", "'é'!A1", "A1:", "!", "''!A1", "[1]!"] {
            shift_formula(s, 1, 1);
        }
    }

    #[test]
    fn columns_round_trip() {
        for n in [1, 26, 27, 702, 703, 16384] {
            assert_eq!(col_to_num(&num_to_col(n)), n);
        }
    }
}

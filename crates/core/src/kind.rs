//! The kinds of Office files Sheetlog knows.
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Excel,
    Word,
    PowerPoint,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Excel, Self::Word, Self::PowerPoint];

    /// From a file's name or path. Older formats such as .xls aren't supported.
    pub fn of(name: &str) -> Option<Self> {
        let ext = name.rsplit_once('.')?.1;
        let is = |known: [&str; 2]| known.iter().any(|k| ext.eq_ignore_ascii_case(k));
        Some(match () {
            () if is(["xlsx", "xlsm"]) => Self::Excel,
            () if is(["docx", "docm"]) => Self::Word,
            () if is(["pptx", "pptm"]) => Self::PowerPoint,
            () => return None,
        })
    }

    /// How it is stored in settings and sent to the interface.
    pub fn key(self) -> &'static str {
        match self {
            Self::Excel => "excel",
            Self::Word => "word",
            Self::PowerPoint => "powerpoint",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }

    /// The program that opens it.
    pub fn app(self) -> &'static str {
        match self {
            Self::Excel => "Excel",
            Self::Word => "Word",
            Self::PowerPoint => "PowerPoint",
        }
    }

    /// Whether a part of the package is the one everything else hangs from. Office sometimes
    /// adds a number, as in `word/document2.xml`.
    pub(crate) fn is_main_part(self, part: &str) -> bool {
        let stem = match self {
            Self::Excel => "workbook",
            Self::Word => "document",
            Self::PowerPoint => "presentation",
        };
        let file = part.rsplit('/').next().unwrap_or(part);
        file.strip_prefix(stem).and_then(|r| r.strip_suffix(".xml")).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    }
}

#[cfg(test)]
mod tests {
    use super::Kind;

    #[test]
    fn names() {
        assert_eq!(Kind::of("/a.b/Budget.XLSM"), Some(Kind::Excel));
        assert_eq!(Kind::of("Letter.docx"), Some(Kind::Word));
        assert_eq!(Kind::of("Pitch.v2.pptm"), Some(Kind::PowerPoint));
        for other in ["docx", "a.doc", "a.dotx", "a.docx.exe", "a.xlsx ", ""] {
            assert_eq!(Kind::of(other), None, "{other}");
        }
        for k in Kind::ALL {
            assert_eq!(Kind::from_key(k.key()), Some(k));
        }
        assert!(Kind::Word.is_main_part("word/document2.xml") && !Kind::Word.is_main_part("word/documents.xml"));
    }
}

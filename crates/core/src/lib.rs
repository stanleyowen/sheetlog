//! Reads and compares Excel, Word and PowerPoint files. Works on bytes only: no disk or network access.
mod blocks;
mod diff;
mod kind;
mod office;
mod package;
mod reader;
mod refs;
mod slides;
mod textdiff;
mod word;

pub use diff::{diff_workbooks, diff_workbooks_with, preview_workbook, Cancelled, Diff, SheetDiff};
pub use kind::Kind;
pub use office::{compare_documents, read, Changes, Comparison, Document, Warning};
pub use package::{is_encrypted, read_meta, Meta, ReadError};
pub use reader::{read_workbook, Workbook};
pub use refs::{col_to_num, num_to_col, shift_formula};

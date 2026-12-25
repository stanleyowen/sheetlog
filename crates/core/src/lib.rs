//! Reads and compares Excel workbooks. Works on bytes only: no disk or network access.
mod diff;
mod kind;
mod reader;
mod refs;

pub use diff::{diff_workbooks, diff_workbooks_with, preview_workbook, Cancelled, Diff, SheetDiff};
pub use kind::Kind;
pub use reader::{is_encrypted, read_meta, read_workbook, Meta, ReadError, Workbook};
pub use refs::{col_to_num, num_to_col, shift_formula};

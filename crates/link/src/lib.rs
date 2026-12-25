//! The encrypted connection between Sheetlog and its Office panel.
//!
//! Both sides know a private code. The server in between only learns an identifier derived from
//! it, and passes on messages it can't read, change or replay.
mod client;
mod crypto;

pub use client::{check_address, connect, Handler, Link, Opened, State};
pub use crypto::Code;

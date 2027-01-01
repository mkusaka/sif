//! Finder engine and interactive terminal.

pub mod events;
pub mod functions;
pub mod filter;
pub mod history;
pub mod reader;
pub mod server;
pub mod actions;
pub mod constants;
pub mod options;
pub mod shellwords;
pub mod ansi;
pub mod cache;
pub mod pattern;
pub mod chunklist;
pub mod item;
pub mod matcher;
pub mod merger;
pub mod result;
pub mod tokenizer;

pub use ansi::{AnsiOffset, AnsiState};
pub use chunklist::Chunk;
pub use item::Item;
pub use matcher::MatchResult;
pub use merger::{Merger, Revision};
pub use result::{ItemRef, RankedItem};
pub use tokenizer::{Delimiter, Range, Token, parse_range, tokenize, transform};

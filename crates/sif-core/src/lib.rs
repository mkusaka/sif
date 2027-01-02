//! Finder engine and interactive terminal.

pub mod actions;
pub mod ansi;
pub mod cache;
pub mod chunklist;
pub mod constants;
pub mod coordinator;
pub mod events;
pub mod filter;
pub mod functions;
pub mod history;
pub mod item;
mod kernels;
pub mod matcher;
pub mod merger;
pub mod options;
pub mod pattern;
mod printer;
pub mod proxy;
mod proxy_unix;
pub mod reader;
pub mod result;
pub mod server;
pub mod shellwords;
pub mod terminal;
pub mod tmux;
pub mod tokenizer;
pub mod zellij;

pub use ansi::{AnsiOffset, AnsiState};
pub use chunklist::Chunk;
pub use item::Item;
pub use matcher::MatchResult;
pub use merger::{Merger, Revision};
pub use result::{ItemRef, RankedItem};
pub use tokenizer::{Delimiter, Range, Token, parse_range, tokenize, transform};

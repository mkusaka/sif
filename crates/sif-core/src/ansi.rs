use std::sync::Arc;

use sif_tui::{Attr, Color};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub uri: Vec<u8>,
    pub params: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct AnsiState {
    pub fg: Color,
    pub bg: Color,
    pub ul: Color,
    pub attr: Attr,
    pub lbg: Color,
    pub url: Option<Arc<Url>>,
}

impl Default for AnsiState {
    fn default() -> Self {
        Self { fg: Color::DEFAULT, bg: Color::DEFAULT, ul: Color::DEFAULT, attr: Attr::UNDEFINED, lbg: Color::DEFAULT, url: None }
    }
}

impl AnsiState {
    pub fn colored(&self) -> bool {
        self.fg != Color::DEFAULT || self.bg != Color::DEFAULT || self.ul != Color::DEFAULT || self.attr.0 > 0 || self.lbg.0 >= 0 || self.url.is_some()
    }
}

impl PartialEq for AnsiState {
    fn eq(&self, other: &Self) -> bool {
        self.fg == other.fg && self.bg == other.bg && self.ul == other.ul && self.attr == other.attr && self.lbg == other.lbg && match (&self.url, &other.url) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}
impl Eq for AnsiState {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsiOffset {
    pub offset: [i32; 2],
    pub color: AnsiState,
}

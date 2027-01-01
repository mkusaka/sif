use std::borrow::Cow;
use std::sync::Arc;

use sif_util::chars::{Chars, to_chars};

use crate::ansi::AnsiOffset;

/// An input record and its display/search representation.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub text: Chars,
    pub orig_text: Option<Arc<[u8]>>,
    pub colors: Option<Arc<[AnsiOffset]>>,
}

impl Item {
    pub fn new(bytes: &[u8], index: i32) -> Self {
        let mut text = to_chars(bytes);
        text.index = index;
        Self {
            text,
            ..Self::default()
        }
    }

    pub fn index(&self) -> i32 {
        self.text.index
    }

    pub fn trim_length(&self) -> u16 {
        self.text.trim_length()
    }

    pub fn colors(&self) -> &[AnsiOffset] {
        self.colors.as_deref().unwrap_or_default()
    }

    pub fn original_bytes(&self) -> Cow<'_, [u8]> {
        self.orig_text
            .as_deref()
            .map_or_else(|| self.text.to_bytes(), Cow::Borrowed)
    }

    pub fn uncached_copy(&self) -> Self {
        Self {
            text: self.text.uncached_copy(),
            orig_text: self.orig_text.clone(),
            colors: self.colors.clone(),
        }
    }
}

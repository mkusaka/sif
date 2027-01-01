use std::borrow::Cow;
use std::sync::Arc;

use sif_util::chars::{ByteSlice, Chars, to_chars};

use crate::{
    ansi::{AnsiOffset, strip_ansi},
    tokenizer::{Delimiter, Token, strip_last_delimiter, tokenize},
};

/// An input record and its display/search representation.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub text: Chars,
    pub orig_text: Option<ByteSlice>,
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

    /// Original bytes, optionally without the escape sequences in the original.
    pub fn as_bytes(&self, strip: bool) -> Cow<'_, [u8]> {
        match self.orig_text.as_deref() {
            Some(raw) if strip => strip_ansi(raw),
            _ => self.original_bytes(),
        }
    }

    pub fn accept_nth(
        &self,
        strip: bool,
        delimiter: &Delimiter,
        transformer: &dyn Fn(&[Token], i32) -> Vec<u8>,
    ) -> Vec<u8> {
        let tokens = tokenize(&self.as_bytes(strip), delimiter);
        let mut bytes = transformer(&tokens, self.index());
        bytes.truncate(strip_last_delimiter(&bytes, delimiter).len());
        bytes
    }

    pub(crate) fn detached_copy(&self) -> Self {
        Self {
            text: self.text.detached_copy(),
            orig_text: self.orig_text.as_ref().map(ByteSlice::detached),
            colors: self.colors.clone(),
        }
    }

    pub fn uncached_copy(&self) -> Self {
        Self {
            text: self.text.uncached_copy(),
            orig_text: self.orig_text.clone(),
            colors: self.colors.clone(),
        }
    }
}

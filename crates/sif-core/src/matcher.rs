use std::sync::Arc;

use crate::merger::Merger;

#[derive(Clone, Debug, Default)]
pub struct MatchResult {
    pub merger: Option<Arc<Merger>>,
    pub pass_merger: Option<Arc<Merger>>,
    pub cancelled: bool,
    pub query: String,
    pub header_lines: usize,
}

impl MatchResult {
    pub fn cacheable(&self) -> bool {
        self.merger.as_ref().is_some_and(|m| m.cacheable())
    }

    pub fn is_final(&self) -> bool {
        self.merger.as_ref().is_some_and(|m| m.final_)
    }
}

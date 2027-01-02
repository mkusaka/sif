//! Reusable, worker-local scratch space for matching.

use crate::kernels::slab_lengths;

#[cfg(feature = "profiling")]
#[derive(Debug, Default)]
pub struct ScanCounters {
    pub chunks_scanned: usize,
    pub chunks_skipped_by_cache: usize,
    pub prefilter_rejected: usize,
    pub candidates_scored: usize,
}

#[cfg(feature = "profiling")]
impl ScanCounters {
    pub fn emit(&mut self) {
        let Self {
            chunks_scanned,
            chunks_skipped_by_cache,
            prefilter_rejected,
            candidates_scored,
        } = std::mem::take(self);
        crate::trace::count("chunks_scanned", chunks_scanned);
        crate::trace::count("chunks_skipped_by_cache", chunks_skipped_by_cache);
        crate::trace::count("prefilter_rejected", prefilter_rejected);
        crate::trace::count("candidates_scored", candidates_scored);
    }
}

#[cfg(all(test, feature = "profiling"))]
#[test]
fn emitting_scan_counters_starts_a_fresh_interval() {
    let mut counters = ScanCounters {
        chunks_scanned: 4,
        chunks_skipped_by_cache: 2,
        prefilter_rejected: 7,
        candidates_scored: 11,
    };
    counters.emit();
    assert_eq!(counters.chunks_scanned, 0);
    assert_eq!(counters.chunks_skipped_by_cache, 0);
    assert_eq!(counters.prefilter_rejected, 0);
    assert_eq!(counters.candidates_scored, 0);
}

#[derive(Debug)]
pub struct Slab {
    i16: Box<[i16]>,
    size32: usize,
    indices: Vec<usize>,
    runes: Vec<char>,
    score_limit: Option<usize>,
    #[cfg(feature = "profiling")]
    pub scan_counters: ScanCounters,
}

impl Slab {
    pub fn new(size16: usize, size32: usize) -> Self {
        Self {
            i16: vec![0; size16].into_boxed_slice(),
            size32,
            indices: Vec::new(),
            runes: Vec::new(),
            score_limit: Some(size16),
            #[cfg(feature = "profiling")]
            scan_counters: ScanCounters::default(),
        }
    }

    /// The equivalent of a nil Go slab: allocate on demand without a score budget.
    pub fn unbounded() -> Self {
        Self {
            score_limit: None,
            ..Self::new(0, 0)
        }
    }

    pub fn score_limit(&self) -> Option<usize> {
        self.score_limit
    }

    pub fn scores(&mut self) -> &mut [i16] {
        &mut self.i16
    }

    /// Borrow scores and typed index/rune workspaces at once. A request that
    /// falls outside the slab budget returns an empty workspace for that part.
    pub fn scratch(
        &mut self,
        indices: usize,
        runes: usize,
    ) -> (&mut [i16], &mut [usize], &mut [char]) {
        let (n_indices, n_runes) = slab_lengths(self.size32, indices, runes);
        self.indices.resize(n_indices, 0);
        self.runes.resize(n_runes, '\0');
        (&mut self.i16, &mut self.indices, &mut self.runes)
    }
}

impl Default for Slab {
    fn default() -> Self {
        Self::new(100 * 1024, 2048)
    }
}

pub fn make_slab(size16: usize, size32: usize) -> Slab {
    Slab::new(size16, size32)
}

//! Reusable, worker-local scratch space for matching.

#[derive(Debug)]
pub struct Slab {
    i16: Box<[i16]>,
    size32: usize,
    indices: Vec<usize>,
    runes: Vec<char>,
    score_limit: Option<usize>,
}

impl Slab {
    pub fn new(size16: usize, size32: usize) -> Self {
        Self {
            i16: vec![0; size16].into_boxed_slice(),
            size32,
            indices: Vec::new(),
            runes: Vec::new(),
            score_limit: Some(size16),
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
        let n_indices = if indices < self.size32 { indices } else { 0 };
        let n_runes = if runes < self.size32 - n_indices {
            runes
        } else {
            0
        };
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

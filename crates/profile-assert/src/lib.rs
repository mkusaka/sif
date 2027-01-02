//! Assertions on what a test case costs: exact allocation counts, and the share of CPU samples spent in
//! the functions that match a pattern. Used only by tests.
#![allow(unsafe_code)] // A counting allocator and a signal handler.

mod sampler;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::HashMap,
    fmt::Write as _,
    hint::black_box,
};

use regex::Regex;

/// Install with `#[global_allocator]` in the test binary to count allocations.
pub struct Counting;

thread_local! {
    static ALLOCATED: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

fn count(size: usize) {
    // A thread may still free and allocate while its locals are destroyed.
    let _ = ALLOCATED.try_with(|n| n.set((n.get().0 + 1, n.get().1 + size as u64)));
}

// SAFETY: Every request is forwarded unchanged to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: The caller upholds the contract of this method, which is the same.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: The caller upholds the contract of this method, which is the same.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        // SAFETY: The caller upholds the contract of this method, which is the same.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: The caller upholds the contract of this method, which is the same.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// The cost of one workload.
pub struct Profile {
    /// Calls to allocate or reallocate during one run, and the bytes they asked for.
    pub allocations: u64,
    pub bytes: u64,
    /// Functions at each sampled instruction, innermost inlined function first, with sample counts.
    places: Vec<(Vec<String>, usize)>,
    samples: usize,
}

impl Profile {
    /// Count the allocations of one warm run, then repeat it until `samples` have been taken.
    /// Only the calling thread is observed, so other tests can run at the same time.
    pub fn of<T>(samples: usize, mut work: impl FnMut() -> T) -> Self {
        black_box(work());
        let before = ALLOCATED.get();
        black_box(work());
        let after = ALLOCATED.get();
        let (allocations, bytes) = (after.0 - before.0, after.1 - before.1);
        let addresses = sampler::sample(samples, || {
            black_box(work());
        });
        let mut counts = HashMap::new();
        for address in &addresses {
            *counts.entry(*address).or_insert(0) += 1;
        }
        Self {
            allocations,
            bytes,
            samples: addresses.len(),
            places: counts
                .into_iter()
                .map(|(address, count)| (sampler::functions(address), count))
                .collect(),
        }
    }

    pub fn samples(&self) -> usize {
        self.samples
    }

    /// Share of samples taken in a matching function or in code inlined into it. Time in functions
    /// it calls is not included.
    pub fn share(&self, functions: &str) -> f64 {
        let functions = Regex::new(functions).expect("function pattern");
        let hits: usize = self
            .places
            .iter()
            .filter(|(names, _)| names.iter().any(|name| functions.is_match(name)))
            .map(|(_, count)| count)
            .sum();
        hits as f64 / self.samples.max(1) as f64
    }

    /// Fail if one run makes more than `limit` allocations. The count is exact.
    #[track_caller]
    pub fn allocates_at_most(&self, limit: u64) -> &Self {
        assert!(
            self.allocations <= limit,
            "expected at most {limit} allocations\n{}",
            self.summary()
        );
        self
    }

    /// Fail if the matching functions take more than `limit` of the CPU time. The share is an
    /// estimate, so it has to exceed the limit by three standard errors.
    #[track_caller]
    pub fn spends_at_most(&self, limit: f64, functions: &str) -> &Self {
        let share = self.share(functions);
        let error = (limit * (1.0 - limit) / self.samples.max(1) as f64).sqrt();
        assert!(
            share <= limit + 3.0 * error,
            "expected at most {:.0}% in `{functions}`, found {:.1}%\n{}",
            100.0 * limit,
            100.0 * share,
            self.summary()
        );
        self
    }

    /// The functions with the largest shares, for failure messages.
    pub fn summary(&self) -> String {
        let mut counts = HashMap::new();
        for (names, count) in &self.places {
            let mut names: Vec<_> = names.iter().map(String::as_str).collect();
            names.sort_unstable();
            names.dedup();
            for name in names {
                *counts.entry(name).or_insert(0) += count;
            }
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_unstable_by_key(|&(name, count)| (std::cmp::Reverse(count), name));
        let mut out = format!(
            "{} allocations, {} bytes, {} samples\n",
            self.allocations, self.bytes, self.samples
        );
        for (name, count) in counts.into_iter().take(24) {
            let share = 100.0 * count as f64 / self.samples.max(1) as f64;
            let _ = writeln!(out, "{share:6.1}%  {name}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    // Only operators, so that an unoptimized build spends its time here as well.
    #[inline(never)]
    fn costly(n: u64) -> u64 {
        let (mut a, mut i) = (1, 0);
        while i < n {
            a = (a ^ i) << 5 | a >> 3;
            i += 1;
        }
        a
    }

    #[inline(never)]
    fn cheap(n: u64) -> u64 {
        let (mut a, mut i) = (7, 0);
        while i < n {
            a = (a ^ i) << 3 | a >> 7;
            i += 1;
        }
        a
    }

    fn work() -> (Vec<u64>, Box<u64>) {
        (vec![costly(90_000)], Box::new(cheap(10_000)))
    }

    #[test]
    fn counts_allocations_and_attributes_time() {
        let busy = std::thread::spawn(|| {
            for _ in 0..50 {
                black_box(work());
            }
        });
        let profile = Profile::of(300, work);
        busy.join().unwrap();
        assert_eq!((profile.allocations, profile.bytes), (2, 16));
        assert!(profile.samples() >= 300);
        assert!(profile.share("costly") > 0.7, "{}", profile.summary());
        profile.allocates_at_most(2).spends_at_most(0.25, "cheap");
    }

    #[test]
    #[should_panic(expected = "expected at most 1 allocations")]
    fn rejects_an_extra_allocation() {
        Profile::of(1, work).allocates_at_most(1);
    }

    #[test]
    #[should_panic(expected = "expected at most 50% in `costly`")]
    fn rejects_a_dominant_function() {
        Profile::of(300, work).spends_at_most(0.5, "costly");
    }
}

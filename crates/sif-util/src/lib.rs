//! Text, event and process primitives.

// Ported helpers without a caller
//
// Some functions here and in the other crates are marked "Unused by sif". A coverage review found
// that no production code calls them: sif took another way, or the caller in fzf is specific to
// Windows or to Go. They were kept on purpose. The port carries over every Go test of a file
// (docs/porting.md), and most of these functions are the subject of such a test; removing them
// would drop the test and make it harder to follow changes in fzf. Link-time optimization leaves
// them out of the binary. Do not take their tests or proofs as evidence about the finder itself,
// and remove a function together with its test if fzf does.

pub mod atexit;
pub mod chars;
pub mod concurrent_set;
pub mod eventbox;
mod kernels;
#[cfg(feature = "profiling")]
pub mod trace;

/// Measure an expression without introducing a closure or function boundary.
#[macro_export]
macro_rules! trace_measure {
    ($name:literal, $value:expr) => {{
        #[cfg(feature = "profiling")]
        let _trace_span = $crate::trace::span($name);
        $value
    }};
}
pub mod util;
#[cfg(unix)]
pub mod util_unix;
pub mod width;

pub use atexit::AtExit;
pub use concurrent_set::ConcurrentSet;
pub use eventbox::{Event, EventBox, Events};
pub use util::*;
#[cfg(unix)]
pub use util_unix::*;
pub use width::AmbiguousWidth;
pub mod slab;

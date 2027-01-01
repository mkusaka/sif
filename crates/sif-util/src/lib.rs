//! Text, event and process primitives.

pub mod atexit;
pub mod chars;
pub mod concurrent_set;
pub mod eventbox;
mod kernels;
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

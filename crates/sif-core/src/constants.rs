use std::time::Duration;

// Core
pub const COORDINATOR_DELAY_MAX: Duration = Duration::from_millis(100);
pub const COORDINATOR_DELAY_STEP: Duration = Duration::from_millis(10);

// Reader
pub const READER_BUFFER_SIZE: usize = 64 * 1024;
pub const READER_SLAB_SIZE: usize = 128 * 1024;
pub const READER_POLL_INTERVAL_MIN: Duration = Duration::from_millis(10);
pub const READER_POLL_INTERVAL_STEP: Duration = Duration::from_millis(5);
pub const READER_POLL_INTERVAL_MAX: Duration = Duration::from_millis(50);

// Terminal
pub const INITIAL_DELAY: Duration = Duration::from_millis(20);
pub const INITIAL_DELAY_TAC: Duration = Duration::from_millis(100);
pub const SPINNER_DURATION: Duration = Duration::from_millis(100);
pub const PREVIEW_CANCEL_WAIT: Duration = Duration::from_millis(500);
pub const PREVIEW_CHUNK_DELAY: Duration = Duration::from_millis(100);
pub const PREVIEW_DELAYED: Duration = Duration::from_millis(500);
pub const MAX_PATTERN_LENGTH: usize = 1000;
pub const MAX_MULTI: i32 = i32::MAX;

// Background processes
pub const MAX_BG_PROCESSES: usize = 30;
pub const MAX_BG_PROCESSES_PER_ACTION: usize = 3;

// Matcher
pub const PROGRESS_MIN_DURATION: Duration = Duration::from_millis(200);

// Capacity of each chunk
pub const CHUNK_SIZE: usize = 1024;
pub const CHUNK_BIT_WORDS: usize = CHUNK_SIZE.div_ceil(64);

// Pre-allocated memory slices to minimize GC
pub const SLAB16_SIZE: usize = 100 * 1024; // 200KB * 32 = 12.8MB
pub const SLAB32_SIZE: usize = 2048; // 8KB * 32 = 256KB

// Do not cache results of low selectivity queries
pub const QUERY_CACHE_MAX: usize = CHUNK_SIZE / 2;

// Not to cache mergers with large lists
pub const MERGER_CACHE_MAX: usize = 100000;

// History
pub const DEFAULT_HISTORY_MAX: usize = 1000;

// Jump labels
pub const DEFAULT_JUMP_LABELS: &str =
    "asdfghjklqwertyuiopzxcvbnm1234567890ASDFGHJKLQWERTYUIOPZXCVBNM`~;:,<.>/?'\"!@#$%^&*()[{]}-_=+";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventType {
    ReadNew,
    ReadFin,
    SearchNew,
    SearchProgress,
    SearchFin,
    Ready,
    Quit,
}

pub const EXIT_OK: i32 = 0;
pub const EXIT_NO_MATCH: i32 = 1;
pub const EXIT_ERROR: i32 = 2;
pub const EXIT_BECOME: i32 = 126;
pub const EXIT_INTERRUPT: i32 = 130;

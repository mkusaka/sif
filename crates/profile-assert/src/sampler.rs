//! Samples the instruction pointer on CPU time. The handler only stores an address in a fixed buffer;
//! symbols, including inlined functions, are resolved after the timer has stopped.

use std::{
    ffi::{CStr, c_int, c_void},
    mem::{MaybeUninit, zeroed},
    ptr,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

const CAPACITY: usize = 1 << 16;
static ADDRESSES: [AtomicUsize; CAPACITY] = [const { AtomicUsize::new(0) }; CAPACITY];
static COUNT: AtomicUsize = AtomicUsize::new(0);
static THREAD: AtomicUsize = AtomicUsize::new(0);
// The interval timer belongs to the process.
static ACTIVE: Mutex<()> = Mutex::new(());

extern "C" fn record(_: c_int, _: *mut libc::siginfo_t, context: *mut c_void) {
    if this_thread() != THREAD.load(Relaxed) {
        return;
    }
    // SAFETY: The kernel passes a valid context to a handler installed with SA_SIGINFO.
    let address = unsafe { instruction(&*context.cast::<libc::ucontext_t>()) };
    if let Some(slot) = ADDRESSES.get(COUNT.fetch_add(1, Relaxed)) {
        slot.store(address, Relaxed);
    }
}

fn this_thread() -> usize {
    // SAFETY: `pthread_self` has no preconditions and only reads the thread register.
    unsafe { libc::pthread_self() as usize }
}

fn instruction(context: &libc::ucontext_t) -> usize {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    // SAFETY: The machine context of a delivered signal is valid during the handler.
    return unsafe { (*context.uc_mcontext).__ss.__pc as usize };
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    // SAFETY: As above.
    return unsafe { (*context.uc_mcontext).__ss.__rip as usize };
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    return context.uc_mcontext.pc as usize;
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return context.uc_mcontext.gregs[libc::REG_RIP as usize] as usize;
}

fn timer(microseconds: libc::suseconds_t) {
    let tick = libc::timeval {
        tv_sec: 0,
        tv_usec: microseconds,
    };
    let value = libc::itimerval {
        it_interval: tick,
        it_value: tick,
    };
    // SAFETY: Both arguments are valid for the call; the old value is not requested.
    let result = unsafe { libc::setitimer(libc::ITIMER_PROF, &value, ptr::null_mut()) };
    assert_eq!(result, 0, "set the profiling timer");
}

/// Repeat `work` until this thread has been interrupted `samples` times, about once per millisecond
/// of CPU time, and return the addresses.
pub fn sample(samples: usize, mut work: impl FnMut()) -> Vec<usize> {
    // A failed assertion elsewhere does not affect the sampler.
    let _active = ACTIVE.lock().unwrap_or_else(PoisonError::into_inner);
    THREAD.store(this_thread(), Relaxed);
    COUNT.store(0, Relaxed);
    // SAFETY: A zeroed sigaction is valid, and `record` only uses atomics.
    unsafe {
        let mut action: libc::sigaction = zeroed();
        action.sa_sigaction = record as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        let result = libc::sigaction(libc::SIGPROF, &action, ptr::null_mut());
        assert_eq!(result, 0, "install the profiling handler");
    }
    timer(997);
    while COUNT.load(Relaxed) < samples.min(CAPACITY) {
        work();
    }
    timer(0);
    // A late signal must not meet the default action, which ends the process, so the handler stays.
    let count = COUNT.load(Relaxed).min(CAPACITY);
    ADDRESSES[..count].iter().map(|a| a.load(Relaxed)).collect()
}

/// Names of the functions at an address, innermost first. Code without debug information is named
/// by its library, as `[libsystem_malloc.dylib]`.
pub fn functions(address: usize) -> Vec<String> {
    let mut names = vec![library(address)];
    let mut found = Vec::new();
    // `resolve` expects a return address and looks up the instruction before it.
    backtrace::resolve((address + 1) as *mut c_void, |symbol| {
        if let Some(name) = symbol.name() {
            found.push(format!("{name:#}"));
        }
    });
    found.append(&mut names);
    found
}

fn library(address: usize) -> String {
    let mut info = MaybeUninit::<libc::Dl_info>::zeroed();
    // SAFETY: `dladdr` accepts any address and fills `info` when it returns nonzero.
    let path = unsafe {
        if libc::dladdr(address as *const c_void, info.as_mut_ptr()) == 0 {
            return "[unknown]".into();
        }
        let info = info.assume_init();
        if info.dli_fname.is_null() {
            return "[unknown]".into();
        }
        CStr::from_ptr(info.dli_fname).to_string_lossy()
    };
    format!("[{}]", path.rsplit('/').next().unwrap_or_default())
}

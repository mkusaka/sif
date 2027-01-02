// Unused by sif: fzf writes its pprof files from these callbacks, while sif has a tracing session
// that its entry point closes. Kept for its Go test; see the note in the crate root.

/// An owned registry of exit callbacks. The application explicitly runs this
/// registry on shutdown; registering a callback does not install a libc hook.
#[derive(Default)]
pub struct AtExit {
    funcs: Vec<Box<dyn FnOnce() + Send>>,
}

impl AtExit {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a callback to be run once, in reverse registration order.
    pub fn at_exit(&mut self, callback: impl FnOnce() + Send + 'static) {
        self.funcs.push(Box::new(callback));
    }

    pub fn run_at_exit_funcs(&mut self) {
        while let Some(callback) = self.funcs.pop() {
            callback();
        }
    }
}

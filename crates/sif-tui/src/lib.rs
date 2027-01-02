//! Terminal renderer.

#[cfg(unix)]
mod kernels;
#[cfg(unix)]
pub mod light;
#[cfg(unix)]
pub mod light_unix;
#[cfg(unix)]
pub mod ttyname_unix;
pub mod tui;
mod width;

#[cfg(unix)]
pub use light::{
    CancelHandle, DEFAULT_TTY_DEVICE, LightInput, LightRenderer, LightWindow, new_light_renderer,
};
#[cfg(unix)]
pub use light_unix::is_light_renderer_supported;
#[cfg(unix)]
pub use ttyname_unix::{tty_in, tty_out};
pub use tui::*;

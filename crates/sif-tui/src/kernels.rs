// The normal build erases contracts; Verus reads the same executable bodies.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(by $method:ident)? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name($($arg: $ty),*) -> $ret $body
    };
}

macro_rules! kernel_while {
    ([$cond:expr] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        while $cond $body
    };
}

macro_rules! kernel_proof {
    ($($proof:tt)*) => {};
}

macro_rules! pterm_specs {
    ($($item:item)*) => {};
}

macro_rules! verified_constants {
    ($($item:item)*) => { $($item)* };
}

use sif_util::width::decode as decode_scalar;

#[path = "event_bodies.rs"]
mod event;
pub use event::EventType;
pub(crate) use event::*;

#[path = "input_bodies.rs"]
mod input;
pub(crate) use input::*;

#[path = "kernel_bodies.rs"]
mod bodies;
pub(crate) use bodies::*;

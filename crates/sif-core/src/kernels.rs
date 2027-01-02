// Keep executable bodies in kernel_bodies.rs. Normal builds discard contracts;
// verification/main.rs reads the same bodies with a Verus-aware macro.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident <$($generic:ident : $bound:path),+>
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name<$($generic: $bound),+>($($arg: $ty),*) -> $ret $body
    };
    ($(#[$attr:meta])* fn $name:ident $(<const $n:ident: $nt:ty>)?
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(by $method:ident)? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name $(<const $n: $nt>)? ($($arg: $ty),*) -> $ret $body
    };
}

// The verifier sees the same iteration and adds facts at its loop head.
macro_rules! verified_for {
    ($pat:pat in $iter:expr, $ghost:ident, invariant [$($inv:tt)*] $body:block) => {
        for $pat in $iter $body
    };
}

// Verus-only facts inside shared executable code.
macro_rules! kernel_proof {
    ($($proof:tt)*) => {};
}

macro_rules! kernel_while {
    ([true] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        loop $body
    };
    ([$cond:expr] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        while $cond $body
    };
}

macro_rules! verified_constants {
    ($($item:item)*) => { $($item)* };
}

macro_rules! pterm_snapshot {
    ($name:ident, $ty:ty, $($spec:tt)*) => {};
}

macro_rules! pterm_specs {
    ($($item:item)*) => {};
}

macro_rules! pterm_measure {
    (trait $trait:ident { fn $name:ident(&mut $self:ident, $($arg:ident: $ty:ty),*)
        -> [$out:ident: $ret:ty] requires [$($pre:tt)*] ensures [$($post:tt)*]; }) => {
        pub(crate) trait $trait {
            fn $name(&mut $self, $($arg: $ty),*) -> $ret;
        }
    };
}

macro_rules! pterm_sink {
    (trait $trait:ident { view [$($view:tt)*]
        fn $name:ident(&mut $self:ident $(, $arg:ident: $ty:ty)*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*]; }) => {
        pub(crate) trait $trait {
            fn $name(&mut $self $(, $arg: $ty)*) -> $ret;
        }
    };
}

#[path = "screen_bodies.rs"]
mod screen;
pub(crate) use screen::*;

#[path = "kernel_bodies.rs"]
mod bodies;
pub(crate) use bodies::*;

#[cfg(test)]
mod tests;

// Keep executable bodies in kernel_bodies.rs. Normal builds discard contracts;
// verification/main.rs reads the same bodies with a Verus-aware macro.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident generics [$($params:tt)*]
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        ghost [$($witness:ident: $witness_ty:ty),+] requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name<$($params)*>($($arg: $ty),*) -> $ret $body
    };
    ($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($witness:ident: $witness_ty:ty),+])?
        $(by $method:ident)? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name($($arg: $ty),*) -> $ret $body
    };
}

macro_rules! verified_constants {
    ($($item:item)*) => { $($item)* };
}

#[path = "kernel_bodies.rs"]
mod bodies;
pub(crate) use bodies::*;

macro_rules! kernel_while {
    ([$cond:expr] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        while $cond $body
    };
}

macro_rules! scan_while {
    ([$cond:expr] invariant [$($inv:tt)*] ensures [$($post:tt)*] decreases [$($dec:tt)*] $body:block) => {
        while $cond $body
    };
}

macro_rules! kernel_proof {
    ($($proof:tt)*) => {{}};
}

macro_rules! scan_imports {
    () => {
        use super::bodies::{
            BONUS_BOUNDARY, BONUS_CAMEL_123, BONUS_CONSECUTIVE, BONUS_FIRST_CHAR_MULTIPLIER,
            BONUS_NON_WORD, SCORE_MATCH, gap, index_at, reversed_span,
        };
    };
}

macro_rules! scan_snapshot {
    ([$name:ident = $($expr:tt)*] $body:block) => {
        $body
    };
}

macro_rules! verified_for {
    ($pat:pat in $iter:expr, $ghost:ident, invariant [$($inv:tt)*] $body:block) => {
        for $pat in $iter $body
    };
}

macro_rules! scan_closure {
    (|$($arg:ident: $ty:ty),*| -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        |$($arg: $ty),*| -> $ret { $body }
    };
}

macro_rules! scan_call {
    ($fun:ident($($arg:expr),*) ghost [$($ghost:tt)*]) => { $fun($($arg),*) };
}

#[path = "scan_bodies.rs"]
pub(crate) mod scans;

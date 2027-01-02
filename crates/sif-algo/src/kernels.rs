// Keep executable bodies in kernel_bodies.rs. Normal builds discard contracts;
// verification/main.rs reads the same bodies with a Verus-aware macro.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident $(<const $n:ident: $nt:ty>)? ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($witness:ident: $witness_ty:ty),+])?
        $(by $method:ident)? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name $(<const $n: $nt>)? ($($arg: $ty),*) -> $ret $body
    };
}

macro_rules! verified_constants {
    ($($item:item)*) => { $($item)* };
}

#[path = "kernel_bodies.rs"]
mod bodies;
use bodies as matching;
pub(crate) use bodies::*;

macro_rules! v2_specs {
    ($($tt:tt)*) => {};
}

macro_rules! v2_loop {
    (invariant [$($inv:tt)*] decreases [$($dec:tt)*] $body:block) => { loop $body };
}

macro_rules! v2_ghost {
    ($($tt:tt)*) => {};
}

macro_rules! v2_call {
    ($f:ident $(::<$last:tt>)? ($($arg:expr),*), [$($ghost:tt)*]) => { $f $(::<$last>)? ($($arg),*) };
}

macro_rules! kernel_while {
    ([$cond:expr] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        while $cond $body
    };
}

macro_rules! verified_for {
    ($pat:pat in $iter:expr, $ghost:ident, invariant [$($inv:tt)*] $body:block) => {
        for $pat in $iter $body
    };
}

macro_rules! kernel_proof {
    ($($proof:tt)*) => {};
}

macro_rules! v2_closure {
    ([$($args:tt)*] -> [$out:ident: $ty:ty] requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        |$($args)*| -> $ty { $body }
    };
}

#[path = "v2_bodies.rs"]
mod v2;
pub(crate) use v2::*;

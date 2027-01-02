// Keep executable bodies in kernel_bodies.rs. Normal builds discard contracts;
// verification/main.rs reads the same bodies with a Verus-aware macro.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident $(<const $n:ident: $nt:ty>)?
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($ghost:ident: $ghost_ty:ty),+])?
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
    ([$cond:expr] invariant [$($inv:tt)*] decreases [$($dec:tt)*] $body:block) => {
        while $cond $body
    };
}

macro_rules! order_uses {
    ($($name:ident),+) => { use crate::kernels::{$($name),+}; };
}

macro_rules! order_imports {
    ($($tt:tt)*) => {};
}

macro_rules! order_ghost {
    (let $($decl:tt)*) => {};
}

#[path = "kernel_bodies.rs"]
mod bodies;
pub(crate) use bodies::*;

macro_rules! order_trait {
    (trait $name:ident $(<$type_arg:ident>)? { spec [$($spec:tt)*] $(fn $method:ident($($args:tt)*) -> [$out:ident: $ret:ty]
        ensures [$($post:tt)*];)* }) => {
        pub(crate) trait $name $(<$type_arg>)? { $(fn $method($($args)*) -> $ret;)* }
    };
}

macro_rules! order_generic {
    ($(#[$attr:meta])* fn $name:ident<$($tyvar:ident),+ $(; $($gvar:ident),+)?>($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($ghost:ident: $gty:ty),+])? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name<$($tyvar),+>($($arg: $ty),*) -> $ret $body
    };
}

macro_rules! order_call {
    ($name:ident($($arg:expr),*), $($ghost:expr),+) => { $name($($arg),*) };
}

macro_rules! order_structs {
    ($($item:item)*) => { $($item)* };
}

pub(crate) use order::*;
pub use order::{CHUNK_SIZE, Criterion};
#[path = "order_bodies.rs"]
mod order;

#[cfg(test)]
mod order_tests;
#[cfg(test)]
mod tests;

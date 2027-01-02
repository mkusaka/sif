// Keep executable bodies in kernel_bodies.rs. Normal builds discard contracts;
// verification/main.rs reads the same bodies with a Verus-aware macro.
macro_rules! verified_kernel {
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

#[path = "kernel_bodies.rs"]
mod bodies;
pub(crate) use bodies::*;

#[cfg(test)]
mod tests;

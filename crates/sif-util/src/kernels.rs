// Keep executable bodies in kernel_bodies.rs. Normal builds discard contracts;
// verification/main.rs reads the same bodies with a Verus-aware macro.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(by $method:ident)? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name($($arg: $ty),*) -> $ret $body
    };
}

#[path = "kernel_bodies.rs"]
mod bodies;
pub(crate) use bodies::*;

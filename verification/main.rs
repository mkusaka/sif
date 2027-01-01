// The executable block is substituted unchanged by both macro definitions.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident($arg:ident: $ty:ty) -> [$out:ident: $ret:ty]
        by bit_vector requires [] ensures [$($post:expr,)*] $body:block) => {
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name($arg: $ty) -> ($out: $ret)
                ensures $($post,)*
            {
                let $out = $body;
                proof {
                    $(assert($post) by (bit_vector) requires $out == $body;) *
                }
                $out
            }
        }
    };
    ($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name($($arg: $ty),*) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
    // Contracts about products and quotients of variables.
    ($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        by nonlinear_arith requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            #[verifier::nonlinear]
            pub(crate) fn $name($($arg: $ty),*) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
}

#[path = "../crates/sif-util/src/kernel_bodies.rs"]
mod text;
#[path = "../crates/sif-algo/src/kernel_bodies.rs"]
mod matching;
#[path = "../crates/sif-core/src/kernel_bodies.rs"]
mod engine;

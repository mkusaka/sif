// The executable block is substituted unchanged by both macro definitions.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        by bit_vector requires [] ensures [$($post:expr,)*] $body:block) => {
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name($($arg: $ty),*) -> ($out: $ret)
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
    ($(#[$attr:meta])* fn $name:ident $(<const $n:ident: $nt:ty>)?
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($witness:ident: $witness_ty:ty),+])?
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name $(<const $n: $nt>)? ($($arg: $ty),* $(, $(Ghost($witness): Ghost<$witness_ty>),+)?) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
    ($(#[$attr:meta])* fn $name:ident<$($param:ident),+>
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($witness:ident: $witness_ty:ty),+])?
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name<$($param),+>($($arg: $ty),* $(, $(Ghost($witness): Ghost<$witness_ty>),+)?) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
    // Contracts about products and quotients of variables.
    ($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$witness:ident: $witness_ty:ty])?
        by nonlinear_arith requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            #[verifier::nonlinear]
            pub(crate) fn $name($($arg: $ty),* $(, Ghost($witness): Ghost<$witness_ty>)?) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
}

macro_rules! verified_constants {
    ($($item:item)*) => { vstd::prelude::verus! { $($item)* } };
}

macro_rules! kernel_while {
    ([loop] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {
            loop
                invariant $($invariant)*
                decreases $($decreases)*
            $body
        }
    };
    ([$cond:expr] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {
            while $cond
                invariant $($invariant)*
                decreases $($decreases)*
            $body
        }
    };
}

macro_rules! verified_for {
    ($pat:pat in $iter:expr, $ghost:ident, invariant [$($inv:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {
            for $pat in $ghost: $iter
                invariant $($inv)*
            $body
        }
    };
}

macro_rules! kernel_proof {
    ($($proof:tt)*) => {
        vstd::prelude::verus_exec_expr! { proof { $($proof)* } }
    };
}

macro_rules! kernel_with_snapshot {
    ($name:ident = [$($expr:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {{
            let ghost $name = $($expr)*;
            $body
        }}
    };
    ([$name:ident] = [$($expr:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {{
            let ghost mut $name = $($expr)*;
            $body
        }}
    };
}

mod lemmas_algo;
mod lemmas_core;
mod lemmas_util;
mod lemmas_ptext;

#[path = "../crates/sif-util/src/kernel_bodies.rs"]
mod text;
use text::{continuation_bits, trimmed_len};
#[path = "../crates/sif-util/src/text_bodies.rs"]
mod text_loops;
#[path = "../crates/sif-algo/src/table_bodies.rs"]
mod text_search;
#[path = "../crates/sif-algo/src/kernel_bodies.rs"]
mod matching;
#[path = "../crates/sif-core/src/kernel_bodies.rs"]
mod engine;
#[path = "../crates/sif-tui/src/kernel_bodies.rs"]
mod terminal;

macro_rules! shared_rank {
    ($($rank:tt)*) => {
        vstd::prelude::verus! { $($rank)* }
    };
}
#[path = "../crates/sif-core/src/ranked_item.rs"]
mod result;

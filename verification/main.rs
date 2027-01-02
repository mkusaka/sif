#![feature(allocator_ext)]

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

mod lemmas_algo;
mod lemmas_core;
mod lemmas_psort;
mod lemmas_util;

macro_rules! order_imports {
    ($($item:item)*) => { $($item)* };
}
macro_rules! order_ghost {
    (let $($decl:tt)*) => {
        vstd::prelude::proof_decl! { let ghost $($decl)*; }
    };
}

#[path = "../crates/sif-util/src/kernel_bodies.rs"]
mod text;
#[path = "../crates/sif-algo/src/kernel_bodies.rs"]
mod matching;
#[path = "../crates/sif-core/src/kernel_bodies.rs"]
mod engine;
use engine as kernels;
macro_rules! order_trait {
    (trait $name:ident $(<$type_arg:ident>)? { spec [$($spec:tt)*] $(fn $method:ident($($args:tt)*) -> [$out:ident: $ret:ty]
        ensures [$($post:tt)*];)* }) => {
        vstd::prelude::verus! {
            pub(crate) trait $name $(<$type_arg>)? {
                $($spec)*
                $(fn $method($($args)*) -> ($out: $ret) ensures $($post)*;)*
            }
        }
    };
}
macro_rules! order_generic {
    ($(#[$attr:meta])* fn $name:ident<$($tyvar:ident),+ $(; $($gvar:ident),+)?>($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($ghost:ident: $gty:ty),+])? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name<$($tyvar),+ $(, $($gvar),+)?>($($arg: $ty,)* $($(Ghost($ghost): Ghost<$gty>),+)?) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
}
macro_rules! order_call {
    ($name:ident($($arg:expr),*), $($ghost:expr),+) => {
        vstd::prelude::verus_exec_expr! { $name($($arg,)* $(Ghost($ghost)),+) }
    };
}
macro_rules! order_structs {
    ($($item:item)*) => { vstd::prelude::verus! { $($item)* } };
}
#[path = "../crates/sif-core/src/order_bodies.rs"]
mod order;
#[path = "../crates/sif-tui/src/kernel_bodies.rs"]
mod terminal;

macro_rules! shared_rank {
    ($($rank:tt)*) => {
        vstd::prelude::verus! { $($rank)* }
    };
}
#[path = "../crates/sif-core/src/ranked_item.rs"]
mod result;

#![feature(allocator_ext)]

// The executable block is substituted unchanged by both macro definitions.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* const fn $name:ident $(<$($param:ident),+>)?
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) const fn $name $(<$($param),+>)? ($($arg: $ty),*) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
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
    ($(#[$attr:meta])* fn $name:ident generics [$($params:tt)*]
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($witness:ident: $witness_ty:ty),+])? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name<$($params)*>($($arg: $ty),* $(, $(Ghost($witness): Ghost<$witness_ty>),+)?) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
    ($(#[$attr:meta])* fn $name:ident <$($generic:ident : $bound:path),+>
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        use vstd::prelude::*;
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name<$($generic: $bound),+>($($arg: $ty),*) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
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
    ([true] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {
            loop invariant $($invariant)* decreases $($decreases)* $body
        }
    };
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

macro_rules! v2_specs {
    ($($tt:tt)*) => { vstd::prelude::verus! { $($tt)* } };
}

macro_rules! v2_loop {
    (invariant [$($inv:tt)*] decreases [$($dec:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! { loop invariant $($inv)* decreases $($dec)* $body }
    };
}

macro_rules! v2_ghost {
    ($name:ident : $ty:ty = $value:tt) => {
        let $name: Ghost<$ty> = vstd::prelude::verus_exec_expr! { Ghost($value) };
    };
}

macro_rules! v2_call {
    ($f:ident $(::<$last:tt>)? ($($arg:expr),*), [$($ghost:tt)*]) => {
        vstd::prelude::verus_exec_expr! { $f $(::<$last>)? ($($arg,)* $($ghost)*) }
    };
}

macro_rules! v2_closure {
    ([$($args:tt)*] -> [$out:ident: $ty:ty] requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! { |$($args)*| -> ($out: $ty)
            requires $($pre)*
            ensures $($post)*
            $body
        }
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
mod lemmas_pv2;
#[path = "../crates/sif-algo/src/v2_bodies.rs"]
mod v2;
mod lemmas_core;
#[macro_use]
mod lemmas_psort;
mod lemmas_util;
#[macro_use]
mod lemmas_pv1;

#[path = "../crates/sif-algo/src/scan_bodies.rs"]
mod scans;
mod lemmas_pterm;
mod lemmas_pview;

macro_rules! pterm_snapshot {
    ($name:ident, $ty:ty, $($spec:tt)*) => {
        let $name: Ghost<$ty> = vstd::prelude::verus_exec_expr! { Ghost($($spec)*) };
    };
}

macro_rules! pterm_specs {
    ($($item:item)*) => { $($item)* };
}

macro_rules! pterm_measure {
    (trait $trait:ident { $(view [$($view:tt)*])? fn $name:ident(&mut $self:ident, $($arg:ident: $ty:ty),*)
        -> [$out:ident: $ret:ty] requires [$($pre:tt)*] ensures [$($post:tt)*]; }) => {
        vstd::prelude::verus! {
            pub(crate) trait $trait {
                $($($view)*)?
                fn $name(&mut $self, $($arg: $ty),*) -> ($out: $ret)
                    requires $($pre)*
                    ensures $($post)*;
            }
        }
    };
}

macro_rules! pterm_sink {
    (trait $trait:ident { view [$($view:tt)*]
        fn $name:ident(&mut $self:ident $(, $arg:ident: $ty:ty)*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*]; }) => {
        vstd::prelude::verus! {
            pub(crate) trait $trait {
                $($view)*
                fn $name(&mut $self $(, $arg: $ty)*) -> ($out: $ret)
                    requires $($pre)*
                    ensures $($post)*;
            }
        }
    };
}

#[path = "../crates/sif-core/src/view_bodies.rs"]
mod view;
#[path = "../crates/sif-core/src/screen_bodies.rs"]
mod screen;
#[path = "../crates/sif-tui/src/input_bodies.rs"]
mod input;
use input::{csi_end, digits, offset_reply, string_end};
use terminal::modifier;
#[path = "../crates/sif-tui/src/event_bodies.rs"]
mod event;
mod lemmas_ptext;
mod lemmas_pglyph;
#[path = "../crates/sif-util/src/glyph_bodies.rs"]
mod glyph;

#[path = "../crates/sif-util/src/kernel_bodies.rs"]
mod text;
use text as bodies;
use text::{continuation_bits, slab_lengths, tab_width, trimmed_len};
#[path = "../crates/sif-util/src/text_bodies.rs"]
mod text_loops;
use text_loops::{bitmap_contains, byte_offset, copy_byte_runes, count_runes, decode_scalar};
#[path = "../crates/sif-algo/src/table_bodies.rs"]
mod text_search;
use text_search as runeindex;
mod class {
    use crate::{lemmas_pglyph::*, lemmas_ptext::disjoint_ranges};
    include!("../crates/sif-algo/src/class_bodies.rs");
}
#[path = "../crates/sif-algo/src/kernel_bodies.rs"]
mod matching;
use matching::{BONUS_BOUNDARY, MAX_BONUS};
#[path = "../crates/sif-core/src/kernel_bodies.rs"]
mod engine;
mod kernels {
    pub(crate) use crate::screen::{FieldOffsets, ItemLineCounts, OscTerminator, ansi_escape, constrain_list, sgr_number};
    pub(crate) use crate::engine::list_viewport;
    pub(crate) use crate::terminal::mouse_sub;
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

mod lemmas_popts;
#[path = "../crates/sif-core/src/parse_bodies.rs"]
mod parse;
macro_rules! env_sink {
    (trait $trait:ident<$lt:lifetime> { views [$($views:tt)*]
        $(fn $name:ident(&mut $self:ident $(, $arg:ident: $ty:ty)*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*];)* }) => {
        vstd::prelude::verus! {
            pub(crate) trait $trait<$lt> {
                $($views)*
                $(fn $name(&mut $self $(, $arg: $ty)*) -> ($out: $ret)
                    requires $($pre)*
                    ensures $($post)*;)*
            }
        }
    };
}

#[path = "../crates/sif-util/src/quote_bodies.rs"]
mod quote;

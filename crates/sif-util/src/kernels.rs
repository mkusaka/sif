// Keep executable bodies in kernel_bodies.rs. Normal builds discard contracts;
// verification/main.rs reads the same bodies with a Verus-aware macro.
macro_rules! verified_kernel {
    ($(#[$attr:meta])* fn $name:ident generics [$($params:tt)*]
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($witness:ident: $witness_ty:ty),+])?
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name<$($params)*>($($arg: $ty),*) -> $ret $body
    };
    ($(#[$attr:meta])* fn $name:ident<$($param:ident),+>
        ($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($witness:ident: $witness_ty:ty),+])?
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        $(#[$attr])*
        pub(crate) fn $name<$($param),+>($($arg: $ty),*) -> $ret $body
    };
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

macro_rules! kernel_while {
    ([loop] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        loop $body
    };
    ([$cond:expr] invariant [$($invariant:tt)*] decreases [$($decreases:tt)*] $body:block) => {
        while $cond $body
    };
}

macro_rules! kernel_proof {
    ($($proof:tt)*) => {};
}

macro_rules! verified_for {
    ($pat:pat in $iter:expr, $ghost:ident, invariant [$($inv:tt)*] $body:block) => {
        for $pat in $iter $body
    };
}

macro_rules! kernel_with_snapshot {
    ($name:ident = [$($expr:tt)*] $body:block) => {{ $body }};
    ([$name:ident] = [$($expr:tt)*] $body:block) => {{ $body }};
}

#[path = "kernel_bodies.rs"]
mod bodies;
#[path = "glyph_bodies.rs"]
mod glyph;
#[path = "text_bodies.rs"]
mod text;
macro_rules! env_sink {
    (trait $trait:ident<$lt:lifetime> { views [$($views:tt)*]
        $(fn $name:ident(&mut $self:ident $(, $arg:ident: $ty:ty)*) -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*];)* }) => {
        pub(crate) trait $trait<$lt> {
            $(fn $name(&mut $self $(, $arg: $ty)*) -> $ret;)*
        }
    };
}

#[path = "quote_bodies.rs"]
mod quote;
pub(crate) use {bodies::*, glyph::*, quote::*, text::*};

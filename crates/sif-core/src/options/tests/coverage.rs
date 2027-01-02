use super::*;

fn parsed(words: &[&str]) -> Options {
    parse(words).unwrap_or_else(|error| panic!("{words:?}: {error}"))
}

fn size(size: f64, percent: bool) -> SizeSpec {
    SizeSpec { size, percent }
}

mod arguments;
mod parsers;
mod runtime;

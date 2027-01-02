verified_constants! {
    #[derive(Clone, Copy)]
    pub(crate) enum Quote {
        Posix,
        Fish,
        Nu,
    }
}

verified_kernel! {
    #[inline]
    fn quote_bytes(entry: &[u8], style: Quote) -> [out: Vec<u8>]
    requires [entry.len() <= usize::MAX - 2]
    ensures [out@ == crate::lemmas_popts::quoted(entry@, style)] {
        let quote = if matches!(style, Quote::Nu) { b'"' } else { b'\'' };
        let mut out = Vec::with_capacity(entry.len() + 2);
        out.push(quote);
        kernel_proof! {
            reveal(crate::lemmas_popts::encoded);
            assert(entry@.take(0) =~= Seq::<u8>::empty());
            assert(out@ =~= seq![quote] + crate::lemmas_popts::encoded(entry@.take(0), style));
        }
        verified_for!(b in entry.iter(), seen, invariant [
            quote == crate::lemmas_popts::quote_mark(style),
            out@ == seq![quote] + crate::lemmas_popts::encoded(entry@.take(seen.index@), style),
        ] {
            kernel_with_snapshot!(old = [out@] {
                match (style, *b) {
                    (Quote::Posix, b'\'') => out.extend_from_slice(&[*b, b'\\', *b, *b]),
                    (Quote::Fish, b'\\' | b'\'') | (Quote::Nu, b'\\' | b'"') => {
                        out.extend_from_slice(&[b'\\', *b]);
                    }
                    _ => out.push(*b),
                }
                kernel_proof! {
                    use crate::lemmas_popts::{encoded_push, encoded, fragment};
                    let i = seen.index@;
                    assert(*b == entry@[i]);
                    assert(out@ =~= old + fragment(*b, style));
                    encoded_push(entry@.take(i), *b, style);
                    assert(entry@.take(i).push(*b) =~= entry@.take(i + 1));
                    assert(out@ =~= seq![quote] + encoded(entry@.take(i + 1), style));
                }
            });
        });
        out.push(quote);
        kernel_proof! { assert(entry@.take(entry@.len() as int) =~= entry@); }
        out
    }
}

// The canonical one-word case of the shell scanner. Other shell syntax is
// handled by the surrounding scanner, not accepted by this fast path.
verified_kernel! {
    #[inline]
    fn scan_posix_word(entry: &[u8]) -> [out: Option<Vec<u8>>]
    ghost [original: Seq<u8>]
    requires []
    ensures [
        match out {
            Some(bytes) => entry@ == crate::lemmas_popts::quoted(bytes@, Quote::Posix),
            None => true,
        },
        entry@ == crate::lemmas_popts::quoted(original, Quote::Posix) ==>
            out.is_some() && out.unwrap()@ == original,
    ] {
        if entry.len() < 2 || entry[0] != b'\'' || entry[entry.len() - 1] != b'\'' {
            return None;
        }
        let end = entry.len() - 1;
        let mut i = 1;
        let mut word = Vec::new();
        kernel_proof! {
            use crate::lemmas_popts::{encoded, quoted, word_rest};
            reveal(encoded);
            assert(word@ =~= original.take(0));
            assert(original.skip(0) =~= original);
            if entry@ == quoted(original, Quote::Posix) {
                assert(entry@.subrange(1, end as int) =~= encoded(original, Quote::Posix));
            }
        }
        kernel_while!([i < end] invariant [
            1 <= i <= end, end + 1 == entry.len(), entry@[0] == b'\'', entry@[end as int] == b'\'',
            entry@.subrange(1, i as int) == crate::lemmas_popts::encoded(word@, Quote::Posix),
            entry@ == crate::lemmas_popts::quoted(original, Quote::Posix) ==>
                crate::lemmas_popts::word_rest(entry@, original, i as int, end as int, word@),
        ] decreases [end - i] {
            let b = entry[i];
            kernel_proof! {
                use crate::lemmas_popts::{quoted, advance_word, fragment};
                if entry@ == quoted(original, Quote::Posix) {
                    advance_word(entry@, original, i as int, end as int, word@);
                    let expected = original[word@.len() as int];
                    assert(fragment(expected, Quote::Posix)[0] == b);
                    assert(expected == b);
                }
            }
            let width = if b == b'\'' {
                if end - i < 4 || entry[i + 1] != b'\\' || entry[i + 2] != b'\'' || entry[i + 3] != b'\'' {
                    return None;
                }
                4
            } else {
                1
            };
            kernel_proof! {
                use crate::lemmas_popts::{encoded_push, encoded, fragment};
                let part = fragment(b, Quote::Posix);
                assert(entry@.subrange(i as int, i + width) =~= part);
                assert(entry@.subrange(1, i + width) =~= entry@.subrange(1, i as int) + part);
                encoded_push(word@, b, Quote::Posix);
            }
            word.push(b);
            i += width;
        });
        kernel_proof! {
            use crate::lemmas_popts::{quoted, encoded, encoded_front};
            assert(entry@ =~= quoted(word@, Quote::Posix));
            if entry@ == quoted(original, Quote::Posix) {
                let rest = original.skip(word@.len() as int);
                encoded_front(rest);
                if rest.len() != 0 {
                    assert(crate::lemmas_popts::fragment(rest[0], Quote::Posix).len() > 0);
                    assert(encoded(rest, Quote::Posix).len() > 0);
                    assert(entry@.subrange(i as int, end as int).len() == 0);
                    assert(false);
                }
                assert(word@.len() == original.len());
                assert(original.take(original.len() as int) =~= original);
            }
        }
        Some(word)
    }
}

verified_kernel! {
    #[inline]
    fn env_entry_separator(s: &[u8]) -> [out: Option<Option<usize>>]
    requires []
    ensures [
        out.is_some() == crate::lemmas_popts::env_valid(s@),
        out.is_some() ==> crate::lemmas_popts::env_separator(s@, out.unwrap()),
        out.is_some() && out.unwrap().is_some() ==> out.unwrap().unwrap() < s.len(),
    ] {
        if s.is_empty() || s.contains(&0) {
            return None;
        }
        let leading = s[0] == b'=';
        let start = leading as usize;
        let rest = &s[start..];
        verified_for!(pair in rest.iter().enumerate(), seen, invariant [
            crate::lemmas_popts::env_valid(s@), leading == (s@[0] == b'='),
            start == leading as int, rest@ == s@.skip(start as int),
            forall|i: int| start <= i < start as int + seen.index@ ==> #[trigger] s@[i] != b'=',
        ] {
            let (i, b) = pair;
            kernel_proof! { assert(i == seen.index@ && *b == s@[start + i]); }
            if *b == b'=' {
                return Some(Some(start + i));
            }
        });
        Some(if leading { Some(0) } else { None })
    }
}

env_sink! {
    trait EnvSink<'a> {
        views [
            spec fn keys(&self) -> Set<Seq<u8>>;
            spec fn entries(&self) -> Seq<Seq<u8>>;
        ]
        fn insert_key(&mut self, key: &'a [u8]) -> [fresh: bool]
        requires [] ensures [
            fresh == !old(self).keys().contains(key@),
            final(self).keys() == old(self).keys().insert(key@),
            final(self).entries() == old(self).entries(),
        ];
        fn push_entry(&mut self, entry: &'a [u8]) -> [out: ()]
        requires [crate::lemmas_popts::env_valid(entry@)] ensures [
            final(self).entries() == old(self).entries().push(entry@),
            final(self).keys() == old(self).keys(),
        ];
        fn reverse(&mut self) -> [out: ()]
        requires [] ensures [final(self).entries() == old(self).entries().reverse()];
    }
}

verified_kernel! {
    #[inline]
    fn select_env_entries generics ['a, W: EnvSink<'a>]
        (count: usize, get: impl Fn(usize) -> &'a [u8], out: &mut W) -> [done: ()]
    ghost [entries: Seq<Seq<u8>>]
    requires [
        entries.len() == count, old(out).keys() == Set::<Seq<u8>>::empty(), old(out).entries().len() == 0,
        forall|i: usize| i < count ==> #[trigger] get.requires((i,)),
        forall|i: usize, s: &'a [u8]| i < count && #[trigger] get.ensures((i,), s) ==> s@ == entries[i as int],
    ]
    ensures [final(out).entries() == crate::lemmas_popts::env_retained(entries, 0)] {
        let mut i = count;
        kernel_proof! { reveal(crate::lemmas_popts::env_retained); }
        kernel_while!([i > 0] invariant [
            i <= count == entries.len(),
            forall|j: usize| j < count ==> #[trigger] get.requires((j,)),
            forall|j: usize, s: &'a [u8]| j < count && #[trigger] get.ensures((j,), s) ==> s@ == entries[j as int],
            out.entries() == crate::lemmas_popts::env_retained(entries, i as int).reverse(),
            forall|k: Seq<u8>| #[trigger] out.keys().contains(k) == crate::lemmas_popts::env_seen(entries, i as int, k),
        ] decreases [i] {
            i -= 1;
            let entry = get(i);
            let separator = env_entry_separator(entry);
            kernel_proof! {
                use crate::lemmas_popts::{env_retained_step, env_index_unique, env_key};
                env_retained_step(entries, i as int);
                if let Some(sep) = separator {
                    env_index_unique(entry@, sep);
                }
            }
            kernel_with_snapshot!(prior = [out.keys()] {
                let keep = match separator {
                    Some(Some(end)) => out.insert_key(&entry[..end]),
                    Some(None) => true,
                    None => false,
                };
                kernel_proof! {
                    use crate::lemmas_popts::{env_key, env_keep, env_seen, env_seen_step};
                    assert(entry@ == entries[i as int]);
                    if let Some(Some(end)) = separator {
                        assert(prior.contains(entry@.take(end as int)) == env_seen(entries, i + 1, entry@.take(end as int)));
                    }
                    assert(keep == env_keep(entries, i as int));
                    assert forall|k: Seq<u8>| #[trigger] out.keys().contains(k) == env_seen(entries, i as int, k) by {
                        env_seen_step(entries, i as int, k);
                        assert(prior.contains(k) == env_seen(entries, i + 1, k));
                    };
                }
                if keep { out.push_entry(entry); }
            });
        });
        out.reverse();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_dialect_encodings_and_canonical_raw_byte_round_trip() {
        let all: Vec<_> = (0..=255).collect();
        for bytes in [b"".as_slice(), b"a\\'\xff\"", b"''\n\\\t", all.as_slice()] {
            let encoded = quote_bytes(bytes, Quote::Posix);
            assert_eq!(scan_posix_word(&encoded).as_deref(), Some(bytes));
        }
        assert_eq!(
            quote_bytes(b"a\\'\xff\"", Quote::Posix),
            b"'a\\'\\''\xff\"'"
        );
        assert_eq!(quote_bytes(b"a\\'\xff\"", Quote::Fish), b"'a\\\\\\'\xff\"'");
        assert_eq!(quote_bytes(b"a\\'\xff\"", Quote::Nu), b"\"a\\\\'\xff\\\"\"");
        for noncanonical in [
            b"".as_slice(),
            b"'",
            b"'x",
            b"'a' 'b'",
            b"'a''b'",
            b"'a'\\'b'",
        ] {
            assert_eq!(scan_posix_word(noncanonical), None);
        }
        assert_eq!(
            crate::util_unix::scan_posix_quoted_word("'猫'\\''犬'"),
            Some("猫'犬".to_string())
        );
    }

    #[test]
    fn environment_separator_keeps_special_and_unkeyed_entries_distinct() {
        assert_eq!(env_entry_separator(b""), None);
        assert_eq!(env_entry_separator(b"A=1\0"), None);
        assert_eq!(env_entry_separator(b"bare"), Some(None));
        assert_eq!(env_entry_separator(b"A=1=2"), Some(Some(1)));
        assert_eq!(env_entry_separator(b"=A=1=2"), Some(Some(2)));
        assert_eq!(env_entry_separator(b"=A"), Some(Some(0)));
    }
}

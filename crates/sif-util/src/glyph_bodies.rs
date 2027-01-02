verified_kernel! {
    /// Length of the leading ASCII run.
    #[inline]
    fn ascii_prefix(bytes: &[u8]) -> [n: usize]
    requires []
    ensures [crate::lemmas_pglyph::ascii_run(bytes@, n as int)] {
        let (words, tail) = bytes.as_chunks::<8>();
        verified_for!((i, word) in words.iter().enumerate(), seen, invariant [
            seen.seq().len() == words.len(),
            8 * words.len() + tail.len() == bytes.len(),
            forall|j: int| 0 <= j < words.len() ==> (#[trigger] words@[j])@ == bytes@.subrange(8*j, 8*j + 8),
            forall|j: int| 0 <= j < words.len() ==> (#[trigger] seen.seq()[j]).0 == j && *seen.seq()[j].1 == words@[j],
            forall|j: int| 0 <= j < 8 * seen.index@ ==> #[trigger] bytes@[j] < 128,
        ] {
            let bits = u64::from_le_bytes(*word);
            let high = bits & 0x8080_8080_8080_8080;
            kernel_proof! {
                use crate::lemmas_pglyph::*;
                assert(i == seen.index@ && *word == words@[i as int]);
                ascii_lanes(word@, bits, high);
            }
            if high != 0 {
                let lane = high.trailing_zeros() as usize / 8;
                kernel_proof! {
                    crate::lemmas_pglyph::first_high_lane(word@, high, lane as int);
                    assert(bytes@[8*i + lane] == word@[lane as int]);
                    assert forall|j: int| 0 <= j < 8*i + lane implies #[trigger] bytes@[j] < 128 by {
                        if j >= 8*i { assert(bytes@[j] == word@[j - 8*i]); }
                    }
                }
                return i * 8 + lane;
            }
            kernel_proof! {
                assert forall|j: int| 8*i <= j < 8*i+8 implies #[trigger] bytes@[j] < 128 by {
                    crate::lemmas_pglyph::high_lane_zero(high, (j - 8*i) as u64);
                    assert(bytes@[j] == word@[j - 8*i]);
                }
            }
        });
        let base = words.len() * 8;
        let mut i = 0;
        verified_for!(b in tail.iter(), seen, invariant [
            i == seen.index@, base as int + tail.len() == bytes.len(),
            tail@ == bytes@.subrange(base as int, bytes.len() as int),
            forall|j: int| 0 <= j < base as int + i ==> #[trigger] bytes@[j] < 128,
        ] {
            kernel_proof! { assert(*b == bytes@[base as int + i]); }
            if !b.is_ascii() {
                return base + i;
            }
            i += 1;
        });
        base + i
    }
}

verified_kernel! {
    #[inline]
    fn simple_lowercase(ranges: &[(u32, u32, u32, i32)], ch: char) -> [result: char]
    requires [crate::lemmas_util::disjoint_lowercase_runs(ranges), crate::lemmas_pglyph::lowercase_table_valid(ranges)]
    ensures [
        ch as int <= 127 ==> result as int == if 'A' <= ch <= 'Z' { ch as int + 32 } else { ch as int },
        ch as int > 127 && (forall|i: int| 0 <= i < ranges.len() ==> !((#[trigger] ranges@[i]).0 <= ch as u32 <= ranges@[i].1)) ==> result == ch,
        forall|i: int| 0 <= i < ranges.len() && ch as int > 127 && (#[trigger] ranges@[i]).0 <= ch as u32 <= ranges@[i].1
            ==> result as int == crate::lemmas_pglyph::lowercase_mapping(ranges@[i], ch as int),
    ] {
        let cp = ch as u32;
        if cp < 128 {
            return ch.to_ascii_lowercase();
        }
        if let Some(index) = super::bodies::lowercase_range(ranges, cp) {
            let (start, _, stride, delta) = ranges[index];
            kernel_proof! {
                assert(crate::lemmas_pglyph::lowercase_mapping_valid(ranges@[index as int], cp as int));
            }
            if (cp - start).is_multiple_of(stride) {
                return char::from_u32((cp as i32 + delta) as u32).unwrap();
            }
        }
        ch
    }
}

verified_constants! {
#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Prop {
    Any,
    Prepend,
    Cr,
    Lf,
    Control,
    Extend,
    RegionalIndicator,
    SpacingMark,
    L,
    V,
    T,
    Lv,
    Lvt,
    Zwj,
    ExtendedPictographic,
}

#[derive(Clone, Copy)]
pub(crate) enum State {
    Any,
    Cr,
    ControlLf,
    L,
    LvV,
    LvtT,
    Prepend,
    Pictographic,
    PictographicZwj,
    RiOdd,
    RiEven,
}

    pub(crate) const ALL_PROPS: [Prop; 15] = {
        use Prop::*;
        [
            Any,
            Prepend,
            Cr,
            Lf,
            Control,
            Extend,
            RegionalIndicator,
            SpacingMark,
            L,
            V,
            T,
            Lv,
            Lvt,
            Zwj,
            ExtendedPictographic,
        ]
    };

}

verified_kernel! {
    #[inline]
    fn initial_state(prop: Prop) -> [state: State]
    requires []
    ensures [state == crate::lemmas_pglyph::start_state(prop)] {
        use State::*;
        match prop {
            Prop::Cr => Cr,
            Prop::Control | Prop::Lf => ControlLf,
            Prop::L => L,
            Prop::Lv | Prop::V => LvV,
            Prop::Lvt | Prop::T => LvtT,
            Prop::Prepend => Prepend,
            Prop::ExtendedPictographic => Pictographic,
            Prop::RegionalIndicator => RiOdd,
            _ => Any,
        }
    }
}

verified_kernel! {
    /// Advance within a cluster; `None` indicates a boundary.
    #[inline]
    fn next_state(state: State, prop: Prop) -> [next: Option<State>]
    requires []
    ensures [next == crate::lemmas_pglyph::joined_state(state, prop)] {
        use State::*;
        Some(match (state, prop) {
            (Cr, Prop::Lf) => ControlLf, // GB3
            (Cr | ControlLf, _) | (_, Prop::Cr | Prop::Lf | Prop::Control) => return None, // GB4/5
            (L, Prop::L) => L,           // GB6
            (L, Prop::V | Prop::Lv) | (LvV, Prop::V) => LvV, // GB6/7
            (L, Prop::Lvt) | (LvV | LvtT, Prop::T) => LvtT, // GB6/7/8
            (Pictographic, Prop::Extend) => Pictographic, // GB11
            (Pictographic, Prop::Zwj) => PictographicZwj, // GB11
            (_, Prop::Extend | Prop::Zwj | Prop::SpacingMark) => Any, // GB9/9a
            (Prepend, p) => initial_state(p), // GB9b
            (PictographicZwj, Prop::ExtendedPictographic) => Pictographic, // GB11
            (RiOdd, Prop::RegionalIndicator) => RiEven, // GB12/13
            _ => return None,            // GB999
        })
    }
}

verified_kernel! {
    #[inline]
    fn classify(runs: &[u32], c: char, ambiguous: i32) -> [info: (Prop, i32)]
    requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2]
    ensures [info == crate::lemmas_pglyph::glyph_info(runs@, c, ambiguous), 0 <= info.1 <= 4] {
        let cp = c as u32;
        if cp < 128 {
            return match c {
                '\r' => (Prop::Cr, 0),
                '\n' => (Prop::Lf, 0),
                '\0'..='\x1f' | '\x7f' => (Prop::Control, 0),
                _ => (Prop::Any, 1),
            };
        }
        if (0xac00..=0xd7a3).contains(&cp) {
            let prop = if (cp - 0xac00).is_multiple_of(28) { Prop::Lv } else { Prop::Lvt };
            return (prop, 2);
        }
        let run = super::bodies::width_run(runs, cp);
        let entry = runs[run];
        let packed = entry as u8 & 0x7f;
        let width = packed & 7;
        let prop = packed >> 3;
        kernel_proof! {
            use crate::lemmas_pglyph::*;
            glyph_run_selected(runs@, cp, run as int);
            assert(run == glyph_run(runs@, cp));
            assert(prop == prop_id(entry)) by (bit_vector)
                requires packed == ((entry as u8) & 0x7f), prop == packed >> 3u8;
            assert(width == raw_width(entry)) by (bit_vector)
                requires packed == ((entry as u8) & 0x7f), width == packed & 7u8;
        }
        let width = if width == 5 { ambiguous } else { i32::from(width) };
        (ALL_PROPS[usize::from(prop)], width)
    }
}

verified_kernel! {
    #[inline]
    fn joined_width(first: Prop, c: char, total: i32, cells: i32) -> [width: i32]
    requires []
    ensures [width == crate::lemmas_pglyph::join_width(first, c, total, cells)] {
        match first {
            Prop::ExtendedPictographic => match c {
                '\u{fe0e}' => 1,
                '\u{fe0f}' => 2,
                _ => total,
            },
            Prop::RegionalIndicator | Prop::L => total,
            _ => total.wrapping_add(cells),
        }
    }
}

verified_constants! {
    /// The same cluster cursor is used for UTF-8 and already-decoded scalars.
    #[derive(Clone, Copy)]
    pub(crate) struct Cluster {
        pub(crate) first: Prop,
        pub(crate) state: State,
        pub(crate) width: i32,
    }
}

verified_kernel! {
    #[inline]
    fn cluster_start(runs: &[u32], c: char, ambiguous: i32) -> [cluster: Cluster]
    requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2]
    ensures [cluster == crate::lemmas_pglyph::cluster_initial(runs@, c, ambiguous)] {
        let (first, width) = classify(runs, c, ambiguous);
        Cluster { first, state: initial_state(first), width }
    }
}

verified_kernel! {
    #[inline]
    fn cluster_push(runs: &[u32], cluster: &mut Cluster, c: char, ambiguous: i32) -> [completed: Option<i32>]
    requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2]
    ensures [
        completed == if crate::lemmas_pglyph::cluster_join(runs@, *old(cluster), c, ambiguous).is_some() {
            None
        } else { Some(old(cluster).width) },
        *final(cluster) == crate::lemmas_pglyph::cluster_join(runs@, *old(cluster), c, ambiguous)
            .unwrap_or(crate::lemmas_pglyph::cluster_initial(runs@, c, ambiguous)),
    ] {
        let (prop, width) = classify(runs, c, ambiguous);
        let Some(state) = next_state(cluster.state, prop) else {
            let completed = cluster.width;
            *cluster = Cluster { first: prop, state: initial_state(prop), width };
            return Some(completed);
        };
        cluster.state = state;
        cluster.width = joined_width(cluster.first, c, cluster.width, width);
        None
    }
}

// Share the loop shape and its invariant without introducing dynamic dispatch or
// materializing a classification/decoding buffer in either production path.
macro_rules! cluster_tail {
    ($name:ident, $t:ty, $spec:ident, $read:path) => {
        verified_kernel! {
            #[inline]
            fn $name(runs: &[u32], input: &[$t], initial: Cluster, ambiguous: i32) -> [out: (usize, i32, Cluster)]
            requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2]
            ensures [
                out.0 <= input.len(),
                (out.0 as int, out.1, out.2) == crate::lemmas_pglyph::$spec(runs@, input@, initial, ambiguous),
            ] {
                let mut cluster = initial;
                let mut remaining = input;
                kernel_while!([!remaining.is_empty()] invariant [
                    crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2,
                    remaining.len() <= input.len(), remaining@ == input@.skip(input.len() - remaining.len()),
                    ( {
                        let result = crate::lemmas_pglyph::$spec(runs@, remaining@, cluster, ambiguous);
                        crate::lemmas_pglyph::$spec(runs@, input@, initial, ambiguous) ==
                            (input.len() - remaining.len() + result.0, result.1, result.2)
                    } ),
                ] decreases [remaining.len()] {
                    let (ch, n) = $read(remaining);
                    kernel_with_snapshot!(before = [cluster] {
                        let completed = cluster_push(runs, &mut cluster, ch, ambiguous);
                        kernel_proof! {
                            reveal_with_fuel(crate::lemmas_pglyph::$spec, 2);
                            assert(remaining@.skip(n as int) =~= input@.skip(input.len() - remaining.len() + n));
                        }
                        if let Some(width) = completed {
                            return (input.len() - remaining.len(), width, cluster);
                        }
                        remaining = &remaining[n..];
                    });
                });
                (input.len(), cluster.width, cluster)
            }
        }
    };
}

verified_kernel! {
    #[inline]
    fn first_rune(input: &[char]) -> [item: (char, usize)]
    requires [input.len() > 0]
    ensures [item == (input@[0], 1usize)] {
        (input[0], 1)
    }
}

cluster_tail!(byte_cluster_tail, u8, byte_tail, super::decode_scalar);
cluster_tail!(rune_cluster_tail, char, rune_tail, first_rune);

verified_kernel! {
    #[inline]
    fn byte_cluster(runs: &[u32], input: &[u8], ambiguous: i32) -> [piece: Option<(usize, i32)>]
    requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2]
    ensures [
        input.len() == 0 ==> piece.is_none(),
        input.len() > 0 ==> piece.is_some() && 0 < piece.unwrap().0 <= input.len()
            && (piece.unwrap().0 as int, piece.unwrap().1) == crate::lemmas_pglyph::first_byte_cluster(runs@, input@, ambiguous),
    ] {
        let (&first, rest) = input.split_first()?;
        if first.is_ascii() && (rest.is_empty() || rest[0].is_ascii()) {
            kernel_proof! { crate::lemmas_pglyph::ascii_cluster(runs@, input@, ambiguous); }
            if first == b'\r' && !rest.is_empty() && rest[0] == b'\n' {
                return Some((2, 0));
            }
            return Some((1, (first >= 32 && first != 127) as i32));
        }
        let (ch, n) = super::decode_scalar(input);
        let initial = cluster_start(runs, ch, ambiguous);
        let (end, width, _) = byte_cluster_tail(runs, &input[n..], initial, ambiguous);
        Some((n + end, width))
    }
}

verified_kernel! {
    #[inline]
    fn newline_cells(piece: &[u8], raw: i32, newlines: bool) -> [width: i32]
    requires []
    ensures [width == crate::lemmas_pglyph::line_cells(piece@, raw, newlines)] {
        if !newlines { return raw; }
        match piece {
            [b'\r', b'\n'] => 2,
            [b'\r' | b'\n'] => 1,
            _ => raw,
        }
    }
}

verified_kernel! {
    #[inline]
    fn sum_cluster_widths(runs: &[u32], input: &[u8], ambiguous: i32, newlines: bool) -> [width: i32]
    requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2]
    ensures [width == crate::lemmas_pglyph::string_cells(runs@, input@, ambiguous, newlines, 0)] {
        let mut total = 0i32;
        if ascii_prefix(input) == input.len() {
            kernel_proof! { assert(input@.skip(0) =~= input@); }
            verified_for!(b in input.iter(), seen, invariant [
                forall|j: int| 0 <= j < input.len() ==> #[trigger] input@[j] < 128,
                crate::lemmas_pglyph::string_cells(runs@, input@, ambiguous, newlines, 0)
                    == crate::lemmas_pglyph::string_cells(runs@, input@.skip(seen.index@), ambiguous, newlines, total),
            ] {
                kernel_proof! {
                    let s = input@.skip(seen.index@);
                    assert(*b == s[0]);
                    crate::lemmas_pglyph::ascii_string_step(runs@, s, ambiguous, newlines, total);
                    assert(s.skip(1) =~= input@.skip(seen.index@ + 1));
                }
                let visible = (*b >= 32 && *b != 127) || (newlines && matches!(*b, b'\r' | b'\n'));
                total = total.wrapping_add(visible as i32);
            });
            return total;
        }
        let mut rest = input;
        kernel_while!([!rest.is_empty()] invariant [
            crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2,
            crate::lemmas_pglyph::string_cells(runs@, input@, ambiguous, newlines, 0)
                == crate::lemmas_pglyph::string_cells(runs@, rest@, ambiguous, newlines, total),
        ] decreases [rest.len()] {
            let (n, raw) = byte_cluster(runs, rest, ambiguous).unwrap();
            let (piece, next) = rest.split_at(n);
            let width = newline_cells(piece, raw, newlines);
            kernel_proof! {
                reveal_with_fuel(crate::lemmas_pglyph::string_cells, 2);
            }
            total = total.wrapping_add(width);
            rest = next;
        });
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_prefix_finds_every_lane_and_scalar_tail() {
        for len in 0..40 {
            let mut bytes = vec![0x7f; len];
            assert_eq!(ascii_prefix(&bytes), len);
            for i in 0..len {
                bytes[i] = if i % 2 == 0 { 0x80 } else { 0xff };
                assert_eq!(ascii_prefix(&bytes), i);
                bytes[i] = 0;
            }
        }
    }
}

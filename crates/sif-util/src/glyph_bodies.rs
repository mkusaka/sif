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
    fn byte_cluster generics ['a](runs: &[u32], input: &'a [u8], ambiguous: i32)
        -> [piece: (&'a [u8], &'a [u8], i32)]
    requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2, input.len() > 0]
    ensures [
        {
            let (prefix, suffix, width) = piece;
            let n = prefix.len() as int;
            &&& 0 < n <= input.len()
            &&& prefix@ == input@.take(n) && suffix@ == input@.skip(n)
            &&& (n, width) == crate::lemmas_pglyph::first_byte_cluster(runs@, input@, ambiguous)
        },
    ] {
        let first = input[0];
        if first.is_ascii() && (input.len() == 1 || input[1].is_ascii()) {
            kernel_proof! { crate::lemmas_pglyph::ascii_cluster(runs@, input@, ambiguous); }
            if first == b'\r' && input.len() > 1 && input[1] == b'\n' {
                let (piece, rest) = input.split_at(2);
                return (piece, rest, 0);
            }
            let (piece, rest) = input.split_at(1);
            return (piece, rest, (first >= 32 && first != 127) as i32);
        }
        let (ch, n) = super::decode_scalar(input);
        let initial = cluster_start(runs, ch, ambiguous);
        let (end, width, _) = byte_cluster_tail(runs, &input[n..], initial, ambiguous);
        let (piece, rest) = input.split_at(n + end);
        (piece, rest, width)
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
    fn sum_cluster_widths<const NEWLINES: bool>(runs: &[u32], input: &[u8], ambiguous: i32) -> [width: i32]
    requires [crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2]
    ensures [width == crate::lemmas_pglyph::string_cells(runs@, input@, ambiguous, NEWLINES, 0)] {
        let mut total = 0i32;
        if ascii_prefix(input) == input.len() {
            kernel_proof! { assert(input@.skip(0) =~= input@); }
            verified_for!(b in input.iter(), seen, invariant [
                forall|j: int| 0 <= j < input.len() ==> #[trigger] input@[j] < 128,
                crate::lemmas_pglyph::string_cells(runs@, input@, ambiguous, NEWLINES, 0)
                    == crate::lemmas_pglyph::string_cells(runs@, input@.skip(seen.index@), ambiguous, NEWLINES, total),
            ] {
                kernel_proof! {
                    let s = input@.skip(seen.index@);
                    assert(*b == s[0]);
                    crate::lemmas_pglyph::ascii_string_step(runs@, s, ambiguous, NEWLINES, total);
                    assert(s.skip(1) =~= input@.skip(seen.index@ + 1));
                }
                let visible = (*b >= 32 && *b != 127) || (NEWLINES && matches!(*b, b'\r' | b'\n'));
                total = total.wrapping_add(visible as i32);
            });
            return total;
        }
        let mut rest = input;
        kernel_while!([!rest.is_empty()] invariant [
            crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2,
            crate::lemmas_pglyph::string_cells(runs@, input@, ambiguous, NEWLINES, 0)
                == crate::lemmas_pglyph::string_cells(runs@, rest@, ambiguous, NEWLINES, total),
        ] decreases [rest.len()] {
            let (piece, next, raw) = byte_cluster(runs, rest, ambiguous);
            let width = newline_cells(piece, raw, NEWLINES);
            kernel_proof! {
                reveal_with_fuel(crate::lemmas_pglyph::string_cells, 2);
            }
            total = total.wrapping_add(width);
            rest = next;
        });
        total
    }
}

verified_kernel! {
    #[inline]
    fn runes_are_ascii(s: &[char]) -> [ascii: bool]
    requires []
    ensures [ascii == (forall|i: int| 0 <= i < s.len() ==> (#[trigger] s@[i]) as u32 <= 127)] {
        let (blocks, tail) = s.as_chunks::<8>();
        verified_for!(b in blocks.iter(), seen, invariant [
            8 * blocks.len() + tail.len() == s.len(),
            forall|k: int| 0 <= k < blocks.len() ==> (#[trigger] blocks@[k])@ == s@.subrange(8*k, 8*k+8),
            forall|i: int| 0 <= i < 8 * seen.index@ ==> (#[trigger] s@[i]) as u32 <= 127,
        ] {
            let (a, c, d, e, f, g, h, j) = (b[0] as u32, b[1] as u32, b[2] as u32, b[3] as u32,
                b[4] as u32, b[5] as u32, b[6] as u32, b[7] as u32);
            let or = a | c | d | e | f | g | h | j;
            kernel_proof! {
                assert((or <= 127) == (a <= 127 && c <= 127 && d <= 127 && e <= 127
                    && f <= 127 && g <= 127 && h <= 127 && j <= 127)) by (bit_vector)
                    requires or == a | c | d | e | f | g | h | j;
                assert(b@ == s@.subrange(8 * seen.index@, 8 * seen.index@ + 8));
            }
            if or > 127 {
                kernel_proof! {
                    let lane = if a > 127 { 0int } else if c > 127 { 1int } else if d > 127 { 2int }
                        else if e > 127 { 3int } else if f > 127 { 4int } else if g > 127 { 5int }
                        else if h > 127 { 6int } else { 7int };
                    let i = 8 * seen.index@ + lane;
                    assert(s@[i] == b@[lane]);
                    assert(s@[i] as u32 > 127);
                }
                return false;
            }
            kernel_proof! {
                assert forall|i: int| 8 * seen.index@ <= i < 8 * (seen.index@ + 1)
                    implies (#[trigger] s@[i]) as u32 <= 127 by {
                    let lane = i - 8 * seen.index@;
                    assert(s@[i] == b@[lane]);
                    assert(lane == 0 || lane == 1 || lane == 2 || lane == 3 || lane == 4
                        || lane == 5 || lane == 6 || lane == 7);
                }
            }
        });
        verified_for!(c in tail.iter(), seen, invariant [
            8 * blocks.len() + tail.len() == s.len(), tail@ == s@.skip(8 * blocks.len()),
            forall|i: int| 0 <= i < 8 * blocks.len() + seen.index@ ==> (#[trigger] s@[i]) as u32 <= 127,
        ] {
            kernel_proof! { assert(*c == s@[8 * blocks.len() + seen.index@]); }
            if (*c as u32) > 127 { return false; }
        });
        true
    }
}

verified_kernel! {
    #[inline]
    fn append_widened(dest: &mut Vec<char>, ascii: &[u8]) -> [out: ()]
    requires [old(dest)@.len() + ascii.len() <= usize::MAX]
    ensures [final(dest)@ == old(dest)@ + crate::lemmas_pglyph::widened(ascii@)] {
        if ascii.is_empty() { return; }
        let start = dest.len();
        dest.resize(start + ascii.len(), '\0');
        let (_prefix, tail) = dest.split_at_mut(start);
        kernel_proof! {
            assert(_prefix@ == old(dest)@);
            assert(tail.len() == ascii.len());
        }
        super::copy_byte_runes(ascii, tail, 0);
        kernel_proof! {
            assert(tail@ =~= crate::lemmas_pglyph::widened(ascii@));
            assert(final(dest)@ =~= _prefix@ + tail@);
        }
    }
}

verified_kernel! {
    /// Decode exactly one replacement scalar per invalid byte.
    #[inline]
    fn decode_runes(bytes: &[u8], bits: &[u8], base: u32) -> [decoded: (Vec<char>, bool, bool)]
    requires [128 <= base, base as int + bits.len() * 8 <= 0x1_0000_0000int,
        base % 8 == 0, crate::lemmas_pglyph::foldless_cjk(bits@, base)]
    ensures [
        decoded.0@ == crate::lemmas_pglyph::go_scalars(bytes@),
        decoded.1 == crate::lemmas_pglyph::fold_present(bits@, base, decoded.0@),
        decoded.2 == crate::lemmas_pglyph::invalid_utf8(bytes@),
    ] {
        let mut runes = Vec::with_capacity(super::count_runes(bytes));
        let mut fold = false;
        let mut invalid = false;
        let mut rest = bytes;
        kernel_while!([!rest.is_empty()] invariant [
            128 <= base, base as int + bits.len() * 8 <= 0x1_0000_0000int,
            base % 8 == 0, crate::lemmas_pglyph::foldless_cjk(bits@, base),
            runes@.len() + rest.len() <= bytes.len(),
            crate::lemmas_pglyph::go_scalars(bytes@) == runes@ + crate::lemmas_pglyph::go_scalars(rest@),
            fold == crate::lemmas_pglyph::fold_present(bits@, base, runes@),
            crate::lemmas_pglyph::invalid_utf8(bytes@) == (invalid || crate::lemmas_pglyph::invalid_utf8(rest@)),
        ] decreases [rest.len()] {
            kernel_with_snapshot!(prefix = [runes@] {
                if rest[0].is_ascii() {
                    let n = ascii_prefix(rest);
                    let (ascii, tail) = rest.split_at(n);
                    append_widened(&mut runes, ascii);
                    kernel_proof! {
                        use crate::lemmas_pglyph::*;
                        ascii_decode_prefix(rest@, n as int);
                        assert(!fold_present(bits@, base, widened(ascii@)));
                        fold_present_append(bits@, base, prefix, widened(ascii@));
                        assert((prefix + widened(ascii@)) + go_scalars(tail@)
                            =~= prefix + (widened(ascii@) + go_scalars(tail@)));
                    }
                    rest = tail;
                } else {
                    let (ch, n) = super::decode_scalar(rest);
                    let tail = &rest[n..];
                    let cp = ch as u32;
                    if !fold && !(0x3000..0xa000).contains(&cp) {
                        fold = super::bitmap_contains(bits, base, cp);
                    }
                    invalid |= n == 1;
                    runes.push(ch);
                    kernel_proof! {
                        use crate::lemmas_pglyph::*;
                        if 0x3000 <= cp < 0xa000 { cjk_cannot_fold(bits@, base, ch); }
                        single_invalid_byte(rest@);
                        crate::lemmas_ptext::utf8_prefix(rest@);
                        assert(n == 1 ==> !vstd::utf8::valid_first_scalar(rest@));
                        fold_present_single(bits@, base, ch);
                        fold_present_append(bits@, base, prefix, seq![ch]);
                        assert(prefix.push(ch) =~= prefix + seq![ch]);
                        assert(runes@ + go_scalars(tail@) =~= prefix + go_scalars(rest@));
                    }
                    rest = tail;
                }
            });
        });
        (runes, fold, invalid)
    }
}

verified_kernel! {
    #[inline]
    fn resize_scratch(indices: &mut Vec<usize>, runes: &mut Vec<char>,
        capacity: usize, index_request: usize, rune_request: usize) -> [out: ()]
    requires []
    ensures [
        final(indices)@.len() == if index_request < capacity { index_request as int } else { 0int },
        final(runes)@.len() == if rune_request < capacity - final(indices)@.len() { rune_request as int } else { 0int },
        final(indices)@.len() + final(runes)@.len() <= capacity,
        forall|i: int| 0 <= i < final(indices)@.len() ==> #[trigger] final(indices)@[i]
            == if i < old(indices)@.len() { old(indices)@[i] } else { 0usize },
        forall|i: int| 0 <= i < final(runes)@.len() ==> #[trigger] final(runes)@[i]
            == if i < old(runes)@.len() { old(runes)@[i] } else { '\0' },
    ] {
        let (n_indices, n_runes) = super::slab_lengths(capacity, index_request, rune_request);
        indices.resize(n_indices, 0);
        runes.resize(n_runes, '\0');
    }
}

verified_constants! {
    pub(crate) enum RuneView<'a> {
        Bytes(&'a [u8]),
        Scalars(&'a [char]),
    }
}

verified_kernel! {
    #[inline]
    fn view_len(view: RuneView<'_>) -> [len: usize]
    requires []
    ensures [len == crate::lemmas_pglyph::rune_view(view).len()] {
        match view {
            RuneView::Bytes(bytes) => bytes.len(),
            RuneView::Scalars(runes) => runes.len(),
        }
    }
}

verified_kernel! {
    #[inline]
    fn view_get(view: RuneView<'_>, index: usize) -> [rune: char]
    requires [index < crate::lemmas_pglyph::rune_view(view).len()]
    ensures [rune == crate::lemmas_pglyph::rune_view(view)[index as int]] {
        match view {
            RuneView::Bytes(bytes) => bytes[index] as char,
            RuneView::Scalars(runes) => runes[index],
        }
    }
}

verified_kernel! {
    #[inline]
    fn widen_byte(b: &u8) -> [r: char]
    requires []
    ensures [r == *b as char] {
        *b as char
    }
}

verified_kernel! {
    #[inline]
    fn widen_runes(bytes: &[u8]) -> [runes: Vec<char>]
    requires []
    ensures [runes@ == crate::lemmas_pglyph::widened(bytes@)] {
        let iter = bytes.iter();
        let mapped = iter.map(widen_byte);
        let result: Vec<char> = mapped.collect();
        kernel_proof! {
            use vstd::std_specs::iter::IteratorSpec;
            broadcast use vstd::std_specs::iter::map_postcondition;
            assert forall|i: int| 0 <= i < bytes.len() implies #[trigger] result@[i] == bytes@[i] as char by {
                assert(mapped.produces()[i]);
                assert(result@[i] == mapped.remaining()[i]);
                assert(widen_byte.ensures((iter.remaining()[i],), mapped.remaining()[i]));
            }
            assert(result@ =~= crate::lemmas_pglyph::widened(bytes@));
        }
        result
    }
}

verified_kernel! {
    #[inline]
    fn prefix_slice<T>(slice: &[T], end: usize) -> [prefix: &[T]]
    requires [end <= slice.len()]
    ensures [prefix@ == slice@.take(end as int)] {
        &slice[..end]
    }
}

verified_kernel! {
    #[inline]
    fn decoded_byte_prefix(bytes: &[u8], end: usize) -> [prefix: &[u8]]
    requires [end <= crate::lemmas_pglyph::go_scalars(bytes@).len()]
    ensures [
        prefix@ == bytes@.take(crate::lemmas_ptext::go_prefix_offset(bytes@, end as int)),
        crate::lemmas_pglyph::go_scalars(prefix@) == crate::lemmas_pglyph::go_scalars(bytes@).take(end as int),
    ] {
        let offset = super::byte_offset(bytes, end);
        kernel_proof! { crate::lemmas_pglyph::decoded_prefix(bytes@, end as int); }
        prefix_slice(bytes, offset)
    }
}

verified_kernel! {
    #[inline]
    fn prepend_runes(prefix: &str, view: RuneView<'_>) -> [runes: Vec<char>]
    requires [prefix@.len() + crate::lemmas_pglyph::rune_view(view).len() <= usize::MAX]
    ensures [runes@ == prefix@ + crate::lemmas_pglyph::rune_view(view)] {
        let mut runes: Vec<char> = prefix.chars().collect();
        match view {
            RuneView::Bytes(bytes) => append_widened(&mut runes, bytes),
            RuneView::Scalars(scalars) => runes.extend_from_slice(scalars),
        }
        runes
    }
}

verified_kernel! {
    #[inline]
    fn prepend_bytes(prefix: &[u8], suffix: &[u8]) -> [output: Vec<u8>]
    requires [prefix.len() as int + suffix.len() <= usize::MAX]
    ensures [
        output@ == prefix@ + suffix@,
        vstd::utf8::valid_utf8(prefix@) ==>
            crate::lemmas_pglyph::go_scalars(output@) == vstd::utf8::decode_utf8(prefix@) + crate::lemmas_pglyph::go_scalars(suffix@),
    ] {
        let mut output = Vec::with_capacity(prefix.len() + suffix.len());
        output.extend_from_slice(prefix);
        output.extend_from_slice(suffix);
        kernel_proof! {
            assert(output@ =~= prefix@ + suffix@);
            if vstd::utf8::valid_utf8(prefix@) {
                crate::lemmas_pglyph::valid_prefix_appends(prefix@, suffix@);
                assert(crate::lemmas_pglyph::go_scalars(output@) == crate::lemmas_pglyph::go_scalars(prefix@ + suffix@));
            }
        }
        output
    }
}

verified_kernel! {
    #[inline]
    fn byte_width_limit<const TABS: bool>(runs: &[u32], input: &[u8], ambiguous: i32,
        prefix: i32, tabstop: i32, limit: i32) -> [out: (usize, i32, Option<i32>)]
    requires [
        crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2,
        crate::lemmas_pglyph::byte_walk_safe(runs@, input@, ambiguous, 0, limit, prefix, tabstop, TABS),
    ]
    ensures [
        out.0 <= input.len(),
        (out.0 as int, out.1, out.2) == crate::lemmas_pglyph::byte_walk(runs@, input@, ambiguous, 0, limit, prefix, tabstop, TABS),
        out.2.is_some() ==> out.2.unwrap() > limit,
    ] {
        let mut remaining = input;
        let mut width = 0i32;
        kernel_while!([!remaining.is_empty()] invariant [
            crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2,
            remaining.len() <= input.len(),
            crate::lemmas_pglyph::byte_walk_safe(runs@, remaining@, ambiguous, width, limit, prefix, tabstop, TABS),
            ({
                let (end, accepted, overflow) = crate::lemmas_pglyph::byte_walk(runs@, remaining@, ambiguous, width, limit, prefix, tabstop, TABS);
                (input.len() - remaining.len() + end, accepted, overflow)
                    == crate::lemmas_pglyph::byte_walk(runs@, input@, ambiguous, 0, limit, prefix, tabstop, TABS)
            }),
        ] decreases [remaining.len()] {
            let (piece, rest, raw) = byte_cluster(runs, remaining, ambiguous);
            let w = if TABS && matches!(piece, [b'\t']) {
                kernel_proof! { crate::lemmas_pglyph::byte_tab_safe(runs@, remaining@, ambiguous,
                    width, limit, prefix, tabstop, piece.len() as int); }
                let cells = super::tab_width(width, prefix, tabstop);
                kernel_proof! {
                    crate::lemmas_pglyph::tab_width_is_cells(cells, width, prefix, tabstop);
                }
                cells
            } else {
                newline_cells(piece, raw, true)
            };
            let next = width.wrapping_add(w);
            kernel_proof! {
                use crate::lemmas_pglyph::*;
                assert(w == byte_measure(piece@, raw, width, prefix, tabstop, TABS));
                byte_walk_step(runs@, remaining@, ambiguous, width, limit, prefix, tabstop,
                    TABS, piece.len() as int, raw, next);
            }
            if next > limit {
                return (input.len() - remaining.len(), width, Some(next));
            }
            remaining = rest;
            width = next;
        });
        kernel_proof! { reveal(crate::lemmas_pglyph::byte_walk); }
        (input.len(), width, None)
    }
}

verified_kernel! {
    #[inline]
    fn rune_width_limit(runs: &[u32], input: &[char], ambiguous: i32,
        prefix: i32, tabstop: i32, limit: i32) -> [out: (usize, i32, Option<i32>)]
    requires [
        crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2,
        input.len() > 0 ==> crate::lemmas_pglyph::rune_walk_safe(runs@, input@,
            crate::lemmas_pglyph::cluster_initial(runs@, input@[0], ambiguous), ambiguous, 0, limit, prefix, tabstop),
    ]
    ensures [
        out.0 <= input.len(), out.2.is_some() ==> out.2.unwrap() > limit,
        input.len() == 0 ==> out == (0usize, 0i32, None),
        input.len() > 0 ==> (out.0 as int, out.1, out.2) == crate::lemmas_pglyph::rune_walk(runs@, input@,
            crate::lemmas_pglyph::cluster_initial(runs@, input@[0], ambiguous), ambiguous, 0, limit, prefix, tabstop),
    ] {
        let Some(&first) = input.first() else { return (0, 0, None); };
        let mut cluster = cluster_start(runs, first, ambiguous);
        let mut remaining = input;
        let mut width = 0i32;
        kernel_while!([!remaining.is_empty()] invariant [
            crate::lemmas_pglyph::valid_width_table(runs), 1 <= ambiguous <= 2,
            0 < input.len(), remaining.len() <= input.len(),
            crate::lemmas_pglyph::rune_walk_safe(runs@, remaining@, cluster, ambiguous, width, limit, prefix, tabstop),
            ({
                let (end, accepted, overflow) = crate::lemmas_pglyph::rune_walk(runs@, remaining@, cluster, ambiguous, width, limit, prefix, tabstop);
                (input.len() - remaining.len() + end, accepted, overflow) == crate::lemmas_pglyph::rune_walk(runs@, input@,
                    crate::lemmas_pglyph::cluster_initial(runs@, input@[0], ambiguous), ambiguous, 0, limit, prefix, tabstop)
            }),
        ] decreases [remaining.len()] {
            let (extra, cells, next_cluster) = rune_cluster_tail(runs, &remaining[1..], cluster, ambiguous);
            let (current, rest) = remaining.split_at(1 + extra);
            let w = match current {
                ['\t'] => {
                    let cells = super::tab_width(width, prefix, tabstop);
                    kernel_proof! {
                        crate::lemmas_pglyph::tab_width_is_cells(cells, width, prefix, tabstop);
                    }
                    cells
                }
                ['\r', '\n'] => 2,
                ['\r' | '\n'] => 1,
                _ => cells,
            };
            let next = width.wrapping_add(w);
            kernel_proof! {
                use crate::lemmas_pglyph::*;
                reveal_with_fuel(rune_walk, 2);
                reveal_with_fuel(rune_walk_safe, 2);
                assert(w == rune_measure(current@, cells, width, prefix, tabstop));
            }
            if next > limit { return (input.len() - remaining.len(), width, Some(next)); }
            remaining = rest;
            cluster = next_cluster;
            width = next;
        });
        (input.len(), width, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_keeps_the_live_prefix_and_zeroes_new_slots() {
        let mut slots = vec![4, 5, 6, 7];
        let mut runes = vec!['a'];
        resize_scratch(&mut slots, &mut runes, 7, 2, 3);
        assert_eq!(slots, [4, 5]);
        assert_eq!(runes, ['a', '\0', '\0']);
        resize_scratch(&mut slots, &mut runes, 7, 7, 1);
        assert!(slots.is_empty());
        assert_eq!(runes, ['a']);
        resize_scratch(&mut slots, &mut runes, 7, 2, 5);
        assert_eq!(slots, [0, 0]);
        assert!(runes.is_empty());
    }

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

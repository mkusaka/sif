pterm_specs! { use crate::lemmas_pterm::*; }

verified_kernel! {
    #[inline]
    fn awk_start(text: &[u8]) -> [start: usize]
    requires []
    ensures [
        start <= text@.len(),
        forall|i: int| 0 <= i < start ==> awk_white(#[trigger] text@[i]),
        start < text@.len() ==> !awk_white(text@[start as int]),
    ] {
        let mut i = 0;
        kernel_while! {
            [i < text.len() && matches!(text[i], b' ' | b'\t' | b'\n')]
            invariant [i <= text.len(), forall|j: int| 0 <= j < i ==> awk_white(#[trigger] text@[j])]
            decreases [text.len() - i]
            { i += 1; }
        }
        i
    }
}

verified_kernel! {
    #[inline]
    fn awk_end(text: &[u8], start: usize) -> [end: usize]
    requires [start < text@.len(), !awk_white(text@[start as int])]
    ensures [
        start < end <= text@.len(),
        end < text@.len() ==> awk_boundary(text@, end as int),
        forall|j: int| start < j < end ==> !(#[trigger] awk_boundary(text@, j)),
    ] {
        let mut i = start + 1;
        let mut was_white = false;
        kernel_while! {
            [i < text.len()]
            invariant [
                start < i <= text.len(), was_white == awk_white(text@[i - 1]),
                forall|j: int| start < j < i ==> !(#[trigger] awk_boundary(text@, j)),
            ]
            decreases [text.len() - i]
            {
                let white = matches!(text[i], b' ' | b'\t' | b'\n');
                if was_white && !white {
                    return i;
                }
                kernel_proof! { assert(!awk_boundary(text@, i as int)); }
                was_white = white;
                i += 1;
            }
        }
        i
    }
}

verified_kernel! {
    #[inline]
    fn field_fragment(text: &[u8], begin: usize, end: usize) -> [field: &[u8]]
    requires [begin <= end <= text@.len()]
    ensures [field@ == text@.subrange(begin as int, end as int)] {
        &text[begin..end]
    }
}

verified_kernel! {
    #[inline(always)]
    fn rune_separator<const AWK: bool>(c: char, sep: char) -> [hit: bool]
    requires []
    ensures [hit == rune_sep::<AWK>(c, sep)] {
        if AWK { (c == ' ') | (c == '\t') | (c == '\n') } else { c == sep }
    }
}

verified_kernel! {
    #[inline(always)]
    fn rune_separator_mask<const AWK: bool>(block: &[char; 8], sep: char) -> [mask: u16]
    requires []
    ensures [mask < 256, forall|i: u16| i < 8 ==> (#[trigger] (mask >> i) & 1 == 1)
        == rune_sep::<AWK>(block@[i as int], sep)] {
        let mask = (rune_separator::<AWK>(block[0], sep) as u16)
            | (rune_separator::<AWK>(block[1], sep) as u16) << 1
            | (rune_separator::<AWK>(block[2], sep) as u16) << 2
            | (rune_separator::<AWK>(block[3], sep) as u16) << 3
            | (rune_separator::<AWK>(block[4], sep) as u16) << 4
            | (rune_separator::<AWK>(block[5], sep) as u16) << 5
            | (rune_separator::<AWK>(block[6], sep) as u16) << 6
            | (rune_separator::<AWK>(block[7], sep) as u16) << 7;
        kernel_proof! {
            use crate::lemmas_ptext::{rune_hit_mask, unpack_rune_hit_mask};
            let lanes = Seq::new(8, |i: int| rune_sep::<AWK>(block@[i], sep));
            assert(mask == rune_hit_mask(lanes));
            unpack_rune_hit_mask(lanes, mask);
        }
        mask
    }
}

verified_kernel! {
    #[inline]
    fn first_rune_separator<const AWK: bool>(s: &[char], from: usize, sep: char) -> [end: usize]
    requires [from <= s.len()]
    ensures [from <= end <= s.len(), end < s.len() ==> rune_sep::<AWK>(s@[end as int], sep),
        forall|j: int| from <= j < end ==> !rune_sep::<AWK>(#[trigger] s@[j], sep)] {
        let (blocks, _tail) = s[from..].as_chunks::<8>();
        let mut at = from;
        verified_for!(block in blocks.iter(), seen, invariant [
            at as int == from as int + 8 * seen.index@,
            from as int + 8 * blocks.len() + _tail.len() == s.len(),
            forall|k: int| 0 <= k < blocks.len() ==> (#[trigger] blocks@[k])@ ==
                s@.subrange(from as int + 8*k, from as int + 8*k + 8),
            forall|j: int| from <= j < at ==> !rune_sep::<AWK>(#[trigger] s@[j], sep),
        ] {
            let mask = rune_separator_mask::<AWK>(block, sep);
            kernel_proof! { assert(block@ == s@.subrange(at as int, at as int + 8)); }
            if mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                kernel_proof! {
                    vstd::std_specs::bits::axiom_u16_trailing_zeros(mask);
                    assert(lane < 16 && (mask >> lane) & 1 == 1);
                    assert(lane < 8) by (bit_vector)
                        requires lane < 16, (mask >> lane) & 1 == 1, mask < 256;
                    assert((mask >> lane as u16) & 1 == 1);
                    assert forall|j: int| at <= j < at as int + lane
                        implies !rune_sep::<AWK>(#[trigger] s@[j], sep) by {
                        let k = (j - at) as u16;
                        assert(block@[k as int] == s@[j] && (mask >> k) & 1 == 0);
                    }
                }
                return at + lane;
            }
            kernel_proof! {
                assert forall|j: int| at <= j < at + 8 implies !rune_sep::<AWK>(#[trigger] s@[j], sep) by {
                    let k = (j - at) as u16;
                    assert(block@[k as int] == s@[j] && (mask >> k) & 1 == 0);
                }
            }
            at += 8;
        });
        kernel_while!([at < s.len()] invariant [
            from <= at <= s.len(),
            forall|j: int| from <= j < at ==> !rune_sep::<AWK>(#[trigger] s@[j], sep),
        ] decreases [s.len() - at] {
            if rune_separator::<AWK>(s[at], sep) { return at; }
            at += 1;
        });
        at
    }
}

verified_kernel! {
    #[inline]
    fn skip_awk_runes(s: &[char], from: usize) -> [end: usize]
    requires [from <= s.len()]
    ensures [from <= end <= s.len(), end < s.len() ==> !rune_sep::<true>(s@[end as int], ' '),
        forall|j: int| from <= j < end ==> rune_sep::<true>(#[trigger] s@[j], ' ')] {
        let mut at = from;
        kernel_while!([at < s.len() && rune_separator::<true>(s[at], ' ')] invariant [
            from <= at <= s.len(),
            forall|j: int| from <= j < at ==> rune_sep::<true>(#[trigger] s@[j], ' '),
        ] decreases [s.len() - at] { at += 1; });
        at
    }
}

verified_kernel! {
    #[inline]
    fn rune_field_spans<const AWK: bool>(s: &[char], sep: char) -> [fields: Vec<(usize, usize)>]
    requires []
    ensures [rune_fields::<AWK>(s@, sep, fields@)] {
        let leading = if AWK { skip_awk_runes(s, 0) } else { 0 };
        let mut begin = leading;
        let mut fields = Vec::new();
        kernel_proof! { reveal(rune_partition); }
        kernel_while!([begin < s.len()] invariant [
            leading <= begin <= s.len(),
            rune_leading::<AWK>(s@, leading as int),
            AWK && begin < s.len() ==> !rune_sep::<true>(s@[begin as int], ' '),
            rune_partition::<AWK>(s@, sep, fields@, leading as int, begin as int),
            fields@.len() > 0 ==> fields@.last().0 < begin,
            !AWK && begin == s.len() && fields@.len() > 0
                ==> rune_sep::<false>(s@[begin as int - 1], sep),
        ] decreases [s.len() - begin] {
            let sep_at = first_rune_separator::<AWK>(s, begin, sep);
            let end = if sep_at == s.len() { sep_at } else if AWK {
                skip_awk_runes(s, sep_at + 1)
            } else { sep_at + 1 };
            pterm_snapshot!(prior, Seq<(usize, usize)>, fields@);
            fields.push((begin, end));
            kernel_proof! {
                assert(fields@.drop_last() =~= prior@);
                prove_rune_field::<AWK>(s@, sep, begin as int, sep_at as int, end as int);
                rune_partition_extend::<AWK>(s@, sep, fields@, leading as int, begin as int, end as int);
            }
            if sep_at == s.len() {
                kernel_proof! { assert(rune_fields::<AWK>(s@, sep, fields@)); }
                return fields;
            }
            begin = end;
        });
        if !AWK {
            pterm_snapshot!(prior, Seq<(usize, usize)>, fields@);
            fields.push((begin, begin));
            kernel_proof! {
                assert(fields@.drop_last() =~= prior@);
                assert(rune_field::<AWK>(s@, sep, begin as int, begin as int)) by { reveal(rune_field); }
                rune_partition_extend::<AWK>(s@, sep, fields@, leading as int, begin as int, begin as int);
            }
        }
        kernel_proof! { assert(rune_fields::<AWK>(s@, sep, fields@)); }
        fields
    }
}

pterm_sink! {
    trait FieldOutput {
        view [spec fn fields(&self) -> Seq<Field>;]
        fn push_field(&mut self, text: &[u8], begin: usize, end: usize, prefix: i32) -> [len: usize]
        requires [begin <= end, end - begin == text@.len()]
        ensures [final(self).fields() == old(self).fields().push(Field {
            text: text@, begin, end, prefix, len,
        })];
    }
}

pterm_sink! {
    trait FieldOffsets {
        view [spec fn ends(&self) -> Seq<usize>;]
        fn next_end(&mut self) -> [end: Option<usize>]
        requires []
        ensures [
            match end {
                None => old(self).ends().len() == 0 && final(self).ends().len() == 0,
                Some(at) => old(self).ends().len() > 0 && at == old(self).ends()[0]
                    && final(self).ends() == old(self).ends().skip(1),
            },
        ];
    }
}

verified_kernel! {
    #[inline]
    fn split_awk<M: FieldOutput>(out: &mut M, text: &[u8]) -> [unit: ()]
    requires [old(out).fields().len() == 0]
    ensures [exists|start: int| 0 <= start <= text@.len()
        && #[trigger] awk_tokens(final(out).fields(), text@, start, text@.len() as int)
        && (forall|i: int| 0 <= i < start ==> awk_white(#[trigger] text@[i]))
        && (start < text@.len() ==> !awk_white(text@[start]))] {
        let leading = awk_start(text);
        let mut begin = leading;
        let mut prefix = leading as i32;
        kernel_proof! { fields_initial(out.fields(), text@, leading as int); }
        kernel_while! {
            [begin < text.len()]
            invariant [
                leading <= begin <= text.len(), begin < text.len() ==> !awk_white(text@[begin as int]),
                forall|i: int| 0 <= i < leading ==> awk_white(#[trigger] text@[i]),
                leading < text.len() ==> !awk_white(text@[leading as int]),
                awk_tokens(out.fields(), text@, leading as int, begin as int),
                prefix == field_prefix(out.fields(), out.fields().len() as int, leading as i32),
            ]
            decreases [text.len() - begin]
            {
                let end = awk_end(text, begin);
                let field = field_fragment(text, begin, end);
                pterm_snapshot!(prior, Seq<Field>, out.fields());
                let len = out.push_field(field, begin, end, prefix);
                kernel_proof! {
                    assert(out.fields().drop_last() =~= prior@);
                    awk_tokens_extend(out.fields(), text@, leading as int, begin as int, end as int);
                    field_prefix_push(out.fields(), leading as i32);
                }
                prefix = prefix.wrapping_add(len as i32);
                begin = end;
            }
        }
        kernel_proof! { assert(awk_tokens(out.fields(), text@, leading as int, text@.len() as int)); }
    }
}

verified_kernel! {
    #[inline]
    fn split_offsets<M: FieldOutput, R: FieldOffsets>(out: &mut M, offsets: &mut R, text: &[u8], final_empty: bool)
        -> [unit: ()]
    requires [old(out).fields().len() == 0, ordered_ends(old(offsets).ends(), 0, text@.len() as int)]
    ensures [
        fields_partition(final(out).fields(), text@, 0, text@.len() as int),
        final(out).fields().len() == old(offsets).ends().len() +
            if final_empty || old(offsets).ends().len() == 0 && text@.len() > 0
                || old(offsets).ends().len() > 0 && old(offsets).ends().last() < text@.len() { 1int } else { 0int },
        forall|i: int| 0 <= i < old(offsets).ends().len() ==>
            (#[trigger] final(out).fields()[i]).end == old(offsets).ends()[i],
    ] {
        let mut start = 0;
        let mut prefix = 0i32;
        kernel_proof! {
            fields_initial(out.fields(), text@, 0);
            assert(offsets.ends().skip(0) =~= offsets.ends());
        }
        kernel_while! {
            [true]
            invariant [
                start <= text.len(), ordered_ends(offsets.ends(), start as int, text@.len() as int),
                fields_partition(out.fields(), text@, 0, start as int),
                prefix == field_prefix(out.fields(), out.fields().len() as int, 0),
                offset_split_prefix(out.fields(), offsets.ends(), old(offsets).ends()),
            ]
            decreases [offsets.ends().len()]
            {
                pterm_snapshot!(before, Seq<usize>, offsets.ends());
                pterm_snapshot!(prior, Seq<Field>, out.fields());
                let Some(end) = offsets.next_end() else {
                    kernel_proof! {
                        partition_end(prior@, text@, 0, start as int);
                        if prior@.len() > 0 {
                            assert(prior@[prior@.len() - 1].end == old(offsets).ends().last());
                        }
                    }
                    if final_empty || start < text.len() {
                        let field = field_fragment(text, start, text.len());
                        let _ = out.push_field(field, start, text.len(), prefix);
                        kernel_proof! {
                            assert(out.fields().drop_last() =~= prior@);
                            fields_extend(out.fields(), text@, 0, start as int, text@.len() as int);
                        }
                    }
                    return;
                };
                kernel_proof! { assert(ordered_ends(offsets.ends(), end as int, text@.len() as int)); }
                let field = field_fragment(text, start, end);
                let len = out.push_field(field, start, end, prefix);
                kernel_proof! {
                    assert(out.fields().drop_last() =~= prior@);
                    assert(offsets.ends() == before@.skip(1));
                    assert(end == old(offsets).ends()[prior@.len() as int]);
                    fields_extend(out.fields(), text@, 0, start as int, end as int);
                    field_prefix_push(out.fields(), 0);
                    offset_split_link(out.fields(), offsets.ends(), old(offsets).ends());
                }
                prefix = prefix.wrapping_add(len as i32);
                start = end;
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn sgr_number(code: &[u8]) -> [parsed: (i64, Option<u8>, &[u8])]
    requires []
    ensures [
        sgr_result(code@, code@.len() - parsed.2@.len() - if parsed.1.is_some() { 1int } else { 0int },
            parsed.0, parsed.1, parsed.2@),
        code@.len() > 0 ==> parsed.2@.len() < code@.len(),
    ] {
        let mut end = 0;
        let mut valid = true;
        let mut number = 0i64;
        kernel_while! {
            [end < code.len()]
            invariant [
                end <= code.len(), valid == digits_between(code@, 0, end as int),
                valid ==> number == sgr_decimal(code@, end as int),
                forall|j: int| 0 <= j < end ==> !sgr_separator(#[trigger] code@[j]),
            ]
            decreases [code.len() - end]
            {
                let b = code[end];
                if b == b';' || b == b':' {
                    let rest = &code[end + 1..];
                    return (if end == 0 || !valid { -1 } else { number }, Some(b), rest);
                }
                if valid && b.is_ascii_digit() {
                    number = number.wrapping_mul(10).wrapping_add(i64::from(b - b'0'));
                    kernel_proof! { reveal_with_fuel(sgr_decimal, 2); }
                } else {
                    kernel_proof! {
                        if digits_between(code@, 0, end as int + 1) {
                            assert(digit(code@[end as int]));
                            assert(digits_between(code@, 0, end as int));
                        }
                    }
                    valid = false;
                }
                end += 1;
            }
        }
        (if end == 0 || !valid { -1 } else { number }, None, &code[end..])
    }
}

verified_kernel! {
    #[inline]
    fn preview_offset(offset: i32, header: i32, body: i32) -> [at: i32]
    requires [0 <= header, 0 <= body, header as int + body <= i32::MAX]
    ensures [
        body == 0 ==> at == header,
        body > 0 ==> header <= at < header as int + body,
        header <= offset < header as int + body ==> at == offset,
        offset < header ==> at == header,
        body > 0 && offset >= header as int + body ==> at == header as int + body - 1,
    ] {
        offset.min(header + body - 1).max(header)
    }
}

verified_kernel! {
    #[inline]
    fn preview_move(offset: i32, amount: i32, header: i32, body: i32, cycle: bool) -> [at: i32]
    requires [0 <= header, body > 0, header as int + body <= i32::MAX,
        header <= offset < header as int + body,
        i32::MIN <= offset as int + amount <= i32::MAX,
        cycle ==> offset as int + amount - header >= i32::MIN]
    ensures [
        header <= at < header as int + body,
        cycle ==> at as int == header as int + (offset as int + amount - header) % (body as int),
        !cycle ==> at as int == vstd::math::max(header as int,
            vstd::math::min(offset as int + amount, header as int + body - 1)),
    ] {
        let next = offset + amount;
        if cycle {
            let relative = next - header;
            let remainder = relative % body;
            kernel_proof! { positive_divisor_remainder(relative as int, body as int); }
            header + if remainder < 0 { remainder + body } else { remainder }
        } else {
            preview_offset(next, header, body)
        }
    }
}

verified_kernel! {
    #[inline]
    fn preview_bar(rows: i32, lines: i32, header: i32, bottom: i32, offset: i32) -> [bar: (i32, i32)]
    by nonlinear_arith
    requires [0 <= header <= bottom, 0 <= bottom - header <= lines,
        bottom > header ==> rows > 0, offset as int - header >= i32::MIN]
    ensures [
        bottom == header ==> bar == (0i32, 0i32),
        bottom > header ==> 1 <= bar.0 <= rows && 0 <= bar.1 && bar.1 as int + bar.0 <= rows,
        bottom > header && offset <= header ==> bar.1 == 0,
        bottom > header && offset >= bottom ==> bar.1 + bar.0 == rows,
    ] {
        let span = bottom - header;
        if span == 0 {
            return (0, 0);
        }
        let length = preview_share(rows, lines - span, lines).max(1);
        let scrolled = (offset - header).min(span).max(0);
        (length, preview_share(rows - length, scrolled, span))
    }
}

verified_kernel! {
    #[inline]
    fn preview_share(rows: i32, n: i32, of: i32) -> [share: i32]
    by nonlinear_arith
    requires [0 <= rows, 0 <= n <= of, of > 0]
    ensures [0 <= share <= rows, share == rows as int * n / (of as int),
        n == of ==> share == rows, n == 0 ==> share == 0] {
        let product = i64::from(rows) * i64::from(n);
        let divisor = i64::from(of);
        kernel_proof! {
            vstd::arithmetic::div_mod::lemma_div_multiples_vanish(rows as int, of as int);
            vstd::arithmetic::div_mod::lemma_div_is_ordered(product as int, rows as int * of, of as int);
        }
        (product / divisor) as i32
    }
}

pterm_sink! {
    trait PreviewComponents {
        view [spec fn components(&self) -> Seq<(bool, i64)>;]
        fn next_component(&mut self) -> [part: Option<(bool, i64)>]
        requires []
        ensures [match part {
            Some(p) => old(self).components().len() > 0 && p == old(self).components()[0]
                && final(self).components() == old(self).components().skip(1),
            None => old(self).components().len() == 0 && final(self).components().len() == 0,
        }];
    }
}

verified_kernel! {
    #[inline]
    fn preview_expression<M: PreviewComponents>(components: &mut M) -> [value: (i64, Option<i64>)]
    requires []
    ensures [
        preview_expression_value(old(components).components(), value,
            old(components).components().len() - final(components).components().len()
                - if value.1.is_some() { 1int } else { 0int }),
    ] {
        let mut base = -1i64;
        kernel_proof! {
            reveal_with_fuel(preview_addends, 1);
            assert(components.components().skip(0) =~= components.components());
        }
        kernel_while! {
            [true]
            invariant [
                preview_prefix(old(components).components(), components.components(), base),
            ]
            decreases [components.components().len()]
            {
                pterm_snapshot!(rest, Seq<(bool, i64)>, components.components());
                match components.next_component() {
                    None => return (base, None),
                    Some((true, n)) => {
                        kernel_proof! {
                            assert(old(components).components()[old(components).components().len() - rest@.len()] == rest@[0]);
                        }
                        return (base, Some(n));
                    }
                    Some((false, n)) => {
                        kernel_proof! {
                            preview_prefix_advance(old(components).components(), rest@, base, n);
                        }
                        base = base.wrapping_add(n);
                    }
                }
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn preview_expression_result(base: i64, rows: i32, denominator: i64) -> [offset: i32]
    requires [0 <= rows]
    ensures [
        offset as int == vstd::math::max(0, vstd::math::min(i32::MAX as int,
            if denominator == 0 { base as int }
            else { vstd::wrapping::i64_specs::wrapping_sub(base,
                vstd::arithmetic::div_mod::rust_div(rows as int, denominator as int) as i64) as int })),
    ] {
        let base = if denominator == 0 { base }
            else { base.wrapping_sub(i64::from(rows) / denominator) };
        base.clamp(0, i64::from(i32::MAX)) as i32
    }
}

verified_kernel! {
    #[inline]
    fn inward_size(base: i32, requested: i32, occupied: i32, minimum: i32) -> [size: i32]
    requires [0 <= base, 0 <= occupied, 0 <= minimum]
    ensures [
        size >= minimum,
        occupied as int + minimum <= base ==> occupied as int + size <= base,
        occupied as int + minimum >= base ==> size == minimum,
        minimum <= requested <= base as int - occupied ==> size == requested,
    ] {
        let maximum = (base - occupied).max(minimum);
        requested.min(maximum).max(minimum)
    }
}

verified_kernel! {
    #[inline]
    fn fit_axis(parent: i32, minimum: i32, border: (i32, i32), spacing: (i128, i128, i128, i128))
        -> [fit: (i32, i32, i32, i32, i32)]
    by nonlinear_arith
    requires [0 <= parent, 0 <= minimum, 0 <= border.0, 0 <= border.1,
        minimum as int + border.0 + border.1 <= i32::MAX,
        0 <= spacing.0 <= i64::MAX, 0 <= spacing.1 <= i64::MAX,
        0 <= spacing.2 <= i64::MAX, 0 <= spacing.3 <= i64::MAX,
        space_total(spacing) <= vstd::math::max(0, parent as int - minimum - border.0 - border.1)
            ==> spacing.0 + border.0 <= i32::MAX && spacing.1 + border.1 <= i32::MAX]
    ensures [
        fit.0 >= border.0, fit.1 >= border.1, fit.2 >= 0, fit.3 >= 0,
        fit.4 as int + fit.0 + fit.1 + fit.2 + fit.3 == parent,
        border.0 as int + border.1 <= parent ==> 0 <= fit.4 <= parent,
        border.0 as int + border.1 + minimum <= parent ==> fit.4 >= minimum,
        fit.0 as int - border.0 == scaled_space(parent as int - minimum - border.0 - border.1, space_total(spacing), spacing.0 as int),
        fit.1 as int - border.1 == scaled_space(parent as int - minimum - border.0 - border.1, space_total(spacing), spacing.1 as int),
        fit.2 as int == scaled_space(parent as int - minimum - border.0 - border.1, space_total(spacing), spacing.2 as int),
        fit.3 as int == scaled_space(parent as int - minimum - border.0 - border.1, space_total(spacing), spacing.3 as int),
    ] {
        let desired = i128::from((parent - minimum - border.0 - border.1).max(0));
        let (m0, m1, p0, p1) = spacing;
        let total = m0 + m1 + p0 + p1;
        let (m0, m1, p0, p1) = if total > desired {
            kernel_proof! { scaled_space_fits(desired as int, spacing); }
            (desired * m0 / total, desired * m1 / total,
             desired * p0 / total, desired * p1 / total)
        } else { spacing };
        let m0 = (m0 + i128::from(border.0)) as i32;
        let m1 = (m1 + i128::from(border.1)) as i32;
        let p0 = p0 as i32;
        let p1 = p1 as i32;
        (m0, m1, p0, p1, parent - m0 - m1 - p0 - p1)
    }
}

verified_kernel! {
    #[inline]
    fn split_axis(origin: i32, extent: i32, span: i32, first: bool) -> [positions: (i32, i32, i32)]
    requires [0 <= span <= extent, origin as int + extent <= i32::MAX]
    ensures [
        positions.2 == extent - span,
        origin <= positions.0 <= positions.0 as int + positions.2 <= origin as int + extent,
        origin <= positions.1 <= positions.1 as int + span <= origin as int + extent,
        first ==> positions.1 == origin && positions.1 as int + span == positions.0,
        !first ==> positions.0 == origin && positions.0 as int + positions.2 == positions.1,
    ] {
        let remaining = extent - span;
        if first { (origin + span, origin, remaining) }
        else { (origin, origin + remaining, remaining) }
    }
}

verified_kernel! {
    #[inline]
    fn inline_rows(available: i32, requested: i32) -> [allocation: (i32, i32)]
    requires []
    ensures [
        available < 2 ==> allocation == (0i32, available),
        available >= 2 ==> 1 <= allocation.0 && 0 <= allocation.1
            && allocation.0 as int + 1 + allocation.1 == available,
        available >= 2 && 1 <= requested < available ==> allocation.0 == requested,
    ] {
        if available < 2 { (0, available) }
        else {
            let content = requested.min(available - 1).max(1);
            (content, available - (content + 1))
        }
    }
}

verified_kernel! {
    #[inline]
    fn word_end(cursor: usize, len: usize, matched: Option<usize>) -> [end: usize]
    requires [cursor <= len, matched.is_some() ==> matched.unwrap() < len - cursor]
    ensures [cursor <= end <= len, end == cursor + match matched { Some(i) => i as int + 1, None => 0int },
        len - (end - cursor) >= cursor] {
        let _ = len;
        cursor + match matched { Some(i) => i + 1, None => 0 }
    }
}

verified_kernel! {
    #[inline]
    fn word_begin(cursor: usize, matched: Option<usize>) -> [begin: usize]
    requires [matched.is_some() ==> matched.unwrap() < cursor]
    ensures [begin <= cursor, begin == match matched { Some(i) => i as int + 1, None => 0int }] {
        let _ = cursor;
        match matched { Some(i) => i + 1, None => 0 }
    }
}

verified_kernel! {
    #[inline]
    fn ansi_utf8_width(s: &[u8], i: usize) -> [width: usize]
    requires [i < s@.len()]
    ensures [
        1 <= width <= 4, i as int + width <= s@.len(),
        width > 1 ==> utf8_multi(s@, i as int, width as int),
        width == 1 ==> !utf8_multi(s@, i as int, 2) && !utf8_multi(s@, i as int, 3)
            && !utf8_multi(s@, i as int, 4),
    ] {
        let a = s[i];
        let len = s.len() - i;
        if !(0xc2..=0xf4).contains(&a) || len < 2 {
            return 1;
        }
        let b = s[i + 1];
        if !(0x80..=0xbf).contains(&b) || a == 0xe0 && b < 0xa0 || a == 0xed && b > 0x9f
            || a == 0xf0 && b < 0x90 || a == 0xf4 && b > 0x8f {
            return 1;
        }
        if a <= 0xdf {
            return 2;
        }
        if len < 3 || !(0x80..=0xbf).contains(&s[i + 2]) {
            return 1;
        }
        if a <= 0xef {
            return 3;
        }
        if len < 4 || !(0x80..=0xbf).contains(&s[i + 3]) {
            return 1;
        }
        4
    }
}

verified_kernel! {
    #[inline]
    fn ansi_backspace(s: &[u8], end: usize) -> [start: usize]
    requires [0 < end <= s@.len()]
    ensures [
        start < end <= start as int + 4,
        start < end - 1 ==> utf8_multi(s@, start as int, end - start),
        forall|i: int| 0 <= i < end - 1 && #[trigger] utf8_multi(s@, i, end - i)
            ==> start == i,
    ] {
        let stop = end.saturating_sub(4);
        let mut i = end;
        kernel_while! {
            [i > stop]
            invariant [stop <= i <= end, 0 < end <= s.len(), stop == vstd::math::max(0, end as int - 4),
                forall|j: int| i <= j < end ==> utf8_tail(#[trigger] s@[j])]
            decreases [i - stop]
            {
                i -= 1;
                if !(0x80..=0xbf).contains(&s[i]) {
                    let width = ansi_utf8_width(s, i);
                    kernel_proof! { utf8_suffix_start(s@, i as int, end as int); }
                    return if width == end - i { i } else { end - 1 };
                }
            }
        }
        end - 1
    }
}

pterm_measure! {
    trait OscTerminator {
        fn first(&mut self, s: &[u8]) -> [at: Option<usize>]
        requires []
        ensures [match at {
            Some(i) => i < s@.len() && osc_terminator(s@[i as int])
                && (forall|j: int| 0 <= j < i ==> !osc_terminator(#[trigger] s@[j])),
            None => forall|j: int| 0 <= j < s@.len() ==> !osc_terminator(#[trigger] s@[j]),
        }];
    }
}

verified_kernel! {
    #[inline]
    fn ansi_osc_end<M: OscTerminator>(search: &mut M, s: &[u8], i: usize) -> [end: Option<usize>]
    requires [i as int + 5 < s@.len(), s@[i + 1] == b']']
    ensures [end.is_some() ==> ansi_osc_span(s@, i as int, end.unwrap() as int)] {
        let begin = i + 2;
        let mut p = begin;
        kernel_while! {
            [p < s.len() && s[p].is_ascii_digit()]
            invariant [begin <= p <= s.len(), begin == i + 2, digits_between(s@, begin as int, p as int)]
            decreases [s.len() - p]
            { p += 1; }
        }
        if p == begin || s.len() - p < 2 || !matches!(s[p], b';' | b':') || s[p + 1] < 32 {
            return None;
        }
        let tail = &s[p + 2..];
        let at = search.first(tail)?;
        let q = p + 2 + at;
        kernel_proof! {
            assert(sgr_separator(s@[p as int]));
            assert(s@[q as int] == tail@[at as int]);
            assert forall|j: int| p + 2 <= j < q implies !osc_terminator(#[trigger] s@[j]) by {
                assert(s@[j] == tail@[j - (p + 2)]);
            }
        }
        if s[q] == 7 {
            kernel_proof! { osc_witness(s@, i as int, p as int, q as int, q as int + 1); }
            return Some(q + 1);
        }
        if q + 1 < s.len() && s[q + 1] == b'\\' {
            kernel_proof! { osc_witness(s@, i as int, p as int, q as int, q as int + 2); }
            return Some(q + 2);
        }
        if p == begin + 1 && at == 0 && s[begin] == b'8' && s[p] == b';' && s[p + 1] == b';' {
            kernel_proof! { osc_witness(s@, i as int, p as int, q as int, q as int + 1); }
            return Some(q + 1);
        }
        None
    }
}

verified_kernel! {
    #[inline]
    fn ansi_candidate_byte(b: u8) -> [hit: bool]
    requires []
    ensures [hit == ansi_candidate(b)] {
        matches!(b, b'\n' | 14 | 15 | 8 | 27)
    }
}

verified_kernel! {
    // Keep the reduction separate from the scalar locator on x86-64 so LLVM
    // can vectorize it. On AArch64, the inline reduction can share the block load.
    #[cfg_attr(target_arch = "x86_64", inline(never))]
    #[cfg_attr(not(target_arch = "x86_64"), inline)]
    fn ansi_block_has_controls(block: &[u8; 16]) -> [hit: bool]
    requires []
    ensures [hit == (exists|i: int| 0 <= i < 16 && #[trigger] block@[i] <= 27)] {
        // A minimum reduction vectorizes even when the caller branches on the result.
        // The exact scanner handles false positives (e.g. tabs).
        let mut lowest = u8::MAX;
        verified_for!(b in block.iter(), seen, invariant [
            seen.seq().len() == 16,
            forall|i: int| 0 <= i < 16 ==> *(#[trigger] seen.seq()[i]) == block@[i],
            (lowest <= 27) == (exists|i: int| 0 <= i < seen.index@ && #[trigger] block@[i] <= 27),
        ] {
            lowest = lowest.min(*b);
            kernel_proof! { assert(*b == block@[seen.index@]); }
        });
        lowest <= 27
    }
}

verified_kernel! {
    #[inline]
    fn ansi_candidate_scalar(bytes: &[u8]) -> [at: usize]
    requires []
    ensures [
        at <= bytes.len(),
        at < bytes.len() ==> ansi_candidate(bytes@[at as int]),
        forall|j: int| 0 <= j < at ==> !ansi_candidate(#[trigger] bytes@[j]),
    ] {
        let mut i = 0;
        verified_for!(b in bytes.iter(), seen, invariant [
            i == seen.index@,
            forall|j: int| 0 <= j < i ==> !ansi_candidate(#[trigger] bytes@[j]),
        ] {
            kernel_proof! { assert(*b == bytes@[i as int]); }
            if ansi_candidate_byte(*b) { return i; }
            i += 1;
        });
        i
    }
}

verified_kernel! {
    #[inline]
    fn ansi_candidate_prefix(bytes: &[u8]) -> [at: usize]
    requires []
    ensures [
        at <= bytes.len(),
        at < bytes.len() ==> ansi_candidate(bytes@[at as int]),
        forall|j: int| 0 <= j < at ==> !ansi_candidate(#[trigger] bytes@[j]),
    ] {
        let (blocks, tail) = bytes.as_chunks::<16>();
        verified_for!((i, block) in blocks.iter().enumerate(), seen, invariant [
            seen.seq().len() == blocks.len(),
            16 * blocks.len() + tail.len() == bytes.len(),
            forall|j: int| 0 <= j < blocks.len() ==> (#[trigger] blocks@[j])@ == bytes@.subrange(16*j, 16*j + 16),
            forall|j: int| 0 <= j < blocks.len() ==> (#[trigger] seen.seq()[j]).0 == j && *seen.seq()[j].1 == blocks@[j],
            forall|j: int| 0 <= j < 16 * seen.index@ ==> !ansi_candidate(#[trigger] bytes@[j]),
        ] {
            kernel_proof! { assert(i == seen.index@ && *block == blocks@[i as int]); }
            let lane = if ansi_block_has_controls(block) { ansi_candidate_scalar(block) } else { 16 };
            if lane < 16 {
                kernel_proof! {
                    assert(bytes@[16*i + lane] == block@[lane as int]);
                    assert forall|j: int| 0 <= j < 16*i + lane implies !ansi_candidate(#[trigger] bytes@[j]) by {
                        if j >= 16*i { assert(bytes@[j] == block@[j - 16*i]); }
                    }
                }
                return 16 * i + lane;
            }
            kernel_proof! {
                assert forall|j: int| 16*i <= j < 16*i+16 implies !ansi_candidate(#[trigger] bytes@[j]) by {
                    assert(bytes@[j] == block@[j - 16*i]);
                }
            }
        });
        let base = blocks.len() * 16;
        let lane = ansi_candidate_scalar(tail);
        kernel_proof! {
            if lane < tail.len() { assert(bytes@[base + lane] == tail@[lane as int]); }
            assert forall|j: int| base <= j < base + lane implies !ansi_candidate(#[trigger] bytes@[j]) by {
                assert(bytes@[j] == tail@[j - base]);
            }
        }
        base + lane
    }
}

verified_kernel! {
    #[inline]
    fn ansi_escape<M: OscTerminator>(search: &mut M, s: &[u8]) -> [span: Option<(usize, usize)>]
    requires []
    ensures [match span {
        None => before_ansi_action(s@, s@.len() as int),
        Some((start, end)) => start < end <= s@.len() && ansi_span(s@, start as int, end as int),
    }] {
        let mut i = 0;
        kernel_while! {
            [i < s.len()]
            invariant [i <= s.len(), before_ansi_action(s@, i as int)]
            decreases [s.len() - i]
            {
                match s[i] {
                    b'\n' | 14 | 15 => {
                        kernel_proof! { reveal(ansi_span); }
                        return Some((i, i + 1));
                    }
                    8 if i > 0 && s[i - 1] != b'\n' => {
                        let start = ansi_backspace(s, i);
                        kernel_proof! { ansi_backspace_witness(s@, start as int, i as int); }
                        return Some((start, i + 1));
                    }
                    27 if i + 1 < s.len() => {
                        let second = s[i + 1];
                        if matches!(second, b'\\' | b'[' | b'(' | b')') {
                            let begin = i + 2;
                            let mut j = begin;
                            kernel_while! {
                                [j < s.len()]
                                invariant [begin == i + 2, begin <= j <= s.len(),
                                    forall|k: int| begin <= k < j ==> ansi_csi_param(#[trigger] s@[k])]
                                decreases [s.len() - j]
                                {
                                    let b = s[j];
                                    if !(b.is_ascii_digit() || matches!(b, b';' | b':' | b'?')) {
                                        break;
                                    }
                                    j += 1;
                                }
                            }
                            if j < s.len() && (s[j].is_ascii_alphabetic() || s[j] == b'@') {
                                kernel_proof! { assert(ansi_csi_span(s@, i as int, j as int + 1)); reveal(ansi_span); }
                                return Some((i, j + 1));
                            }
                        }
                        let osc = if second == b']' && s.len() - i > 5 {
                            ansi_osc_end(search, s, i)
                        } else { None };
                        if let Some(end) = osc {
                            kernel_proof! { reveal(ansi_span); }
                            return Some((i, end));
                        }
                        if second != b'\n' {
                            let len = ansi_utf8_width(s, i + 1);
                            kernel_proof! { reveal(ansi_span); }
                            return Some((i, i + 1 + len));
                        }
                    }
                    8 | 27 => (), // Ignore non-actionable backspace and ESC.
                    _ => {
                        // The dispatch already rejected this byte. Scan subsequent bytes in blocks.
                        let start = i + 1;
                        kernel_proof! { assert(before_ansi_action(s@, start as int)); }
                        if start == s.len() { return None; }
                        let rest = &s[start..];
                        let n = ansi_candidate_prefix(rest);
                        kernel_proof! {
                            assert forall|j: int| 0 <= j < start + n implies !#[trigger] ansi_action(s@, j) by {
                                if j >= start { assert(s@[j] == rest@[j - start]); }
                            }
                        }
                        i = start + n;
                        continue;
                    }
                }
                kernel_proof! { assert(!ansi_action(s@, i as int)); }
                i += 1;
            }
        }
        None
    }
}

verified_constants! {
    #[derive(Clone, Copy)]
    pub(crate) struct ColorCell {
        pub(crate) ansi: Option<usize>,
        pub(crate) matched: bool,
        pub(crate) nth: bool,
        pub(crate) bg: i32,
    }
}

verified_kernel! {
    #[inline]
    fn mark_match_or_nth(cols: &mut [ColorCell], ranges: &[[i32; 2]], is_match: bool) -> [unit: ()]
    requires [
        forall|i: int| 0 <= i < ranges@.len() ==> 0 <= (#[trigger] ranges@[i])@[0]
            <= ranges@[i]@[1] <= old(cols)@.len(),
    ]
    ensures [
        final(cols)@.len() == old(cols)@.len(),
        forall|p: int| 0 <= p < final(cols)@.len() ==> color_mark_property(
            #[trigger] final(cols)@[p], old(cols)@[p], is_match, mark_covers(ranges@, ranges@.len() as int, p)),
    ] {
        let mut i = 0;
        kernel_while! {
            [i < ranges.len()]
            invariant [
                i <= ranges.len(), cols@.len() == old(cols)@.len(),
                forall|j: int| 0 <= j < ranges@.len() ==> 0 <= (#[trigger] ranges@[j])@[0]
                    <= ranges@[j]@[1] <= cols@.len(),
                forall|p: int| 0 <= p < cols@.len() ==> color_mark_property(
                    #[trigger] cols@[p], old(cols)@[p], is_match, mark_covers(ranges@, i as int, p)),
            ]
            decreases [ranges.len() - i]
            {
                let [begin, end] = ranges[i];
                let lo = begin as usize;
                let hi = end as usize;
                // Keep the slice bounds check even for an empty or reversed interval.
                let _ = &cols[lo..hi];
                let mut at = lo;
                kernel_while! {
                    [at < hi]
                    invariant [
                        lo <= at <= hi <= cols@.len(), cols@.len() == old(cols)@.len(),
                        forall|p: int| 0 <= p < cols@.len() ==> color_mark_property(
                            #[trigger] cols@[p], old(cols)@[p], is_match,
                            mark_covers(ranges@, i as int, p) || lo <= p < at),
                    ]
                    decreases [hi - at]
                    {
                        if is_match { cols[at].matched = true; }
                        else { cols[at].nth = true; }
                        at += 1;
                    }
                }
                kernel_proof! {
                    assert forall|p: int| 0 <= p < cols@.len() implies color_mark_property(
                        #[trigger] cols@[p], old(cols)@[p], is_match, mark_covers(ranges@, i as int + 1, p)) by {
                        mark_covers_extend(ranges@, i as int, p);
                    }
                }
                i += 1;
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn mark_ansi(cols: &mut [ColorCell], begin: usize, end: usize, color: usize) -> [unit: ()]
    requires [begin <= end <= old(cols)@.len()]
    ensures [
        final(cols)@.len() == old(cols)@.len(),
        forall|p: int| 0 <= p < final(cols)@.len() ==> {
            let cell = #[trigger] final(cols)@[p];
            let was = old(cols)@[p];
            cell.ansi == (if begin <= p < end { Some(color) } else { was.ansi })
                && cell.bg == was.bg && cell.matched == was.matched && cell.nth == was.nth
        },
    ] {
        let _ = &cols[begin..end];
        let mut at = begin;
        kernel_while! {
            [at < end]
            invariant [
                begin <= at <= end <= cols@.len(), cols@.len() == old(cols)@.len(),
                forall|p: int| 0 <= p < cols@.len() ==> {
                    let cell = #[trigger] cols@[p];
                    let was = old(cols)@[p];
                    cell.ansi == (if begin <= p < at { Some(color) } else { was.ansi })
                        && cell.bg == was.bg && cell.matched == was.matched && cell.nth == was.nth
                },
            ]
            decreases [end - at]
            {
                cols[at].ansi = Some(color);
                at += 1;
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn color_run(cols: &[ColorCell], start: usize) -> [end: usize]
    requires [start < cols@.len()]
    ensures [
        start < end <= cols@.len(),
        forall|p: int| start <= p < end ==> color_same(#[trigger] cols@[p], cols@[start as int]),
        end < cols@.len() ==> !color_same(cols@[end as int], cols@[start as int]),
    ] {
        let curr = cols[start];
        let mut end = start + 1;
        kernel_while! {
            [end < cols.len()]
            invariant [start < end <= cols.len(), color_same(curr, cols@[start as int]),
                forall|p: int| start <= p < end ==> color_same(#[trigger] cols@[p], curr)]
            decreases [cols.len() - end]
            {
                let cell = cols[end];
                if cell.ansi != curr.ansi || cell.matched != curr.matched || cell.nth != curr.nth || cell.bg != curr.bg {
                    return end;
                }
                end += 1;
            }
        }
        end
    }
}

pterm_sink! {
    trait ColorSpans {
        view [spec fn spans(&self) -> Seq<(usize, usize)>;]
        fn emit(&mut self, start: usize, end: usize, cell: ColorCell) -> [unit: ()]
        requires [start <= end <= i32::MAX]
        ensures [
            final(self).spans() == if start < end && color_active(cell) {
                old(self).spans().push((start, end))
            } else { old(self).spans() },
        ];
    }
}

verified_kernel! {
    #[inline]
    fn color_spans<M: ColorSpans>(sink: &mut M, cols: &[ColorCell], limit: usize) -> [unit: ()]
    requires [limit as int + 1 == cols@.len(), limit <= i32::MAX, old(sink).spans().len() == 0]
    ensures [color_partition(final(sink).spans(), cols@, limit as int)] {
        let mut start = 0;
        kernel_while! {
            [start < cols.len()]
            invariant [limit as int + 1 == cols@.len(), limit <= i32::MAX,
                start <= cols.len(), color_partition(sink.spans(), cols@, vstd::math::min(start as int, limit as int))]
            decreases [cols.len() - start]
            {
                let end = color_run(cols, start);
                let capped = end.min(limit);
                kernel_proof! {
                    color_partition_extend(sink.spans(), cols@, start as int, capped as int, cols@[start as int]);
                }
                sink.emit(start, capped, cols[start]);
                start = end;
            }
        }
    }
}

pterm_measure! {
    trait ItemLineCounts {
        fn lines(&mut self, index: i32, limit: i32, count: i32, gap: i32) -> [m: (i32, bool)]
        requires [0 <= index < count, 0 <= gap <= 16383, -1073807360 <= limit <= 65536]
        ensures [
            vstd::math::min(limit as int, 0) <= m.0 <= vstd::math::max(limit as int, 1) + gap,
            limit > 0 ==> m.0 > 0,
        ];
    }
}

verified_kernel! {
    #[inline]
    fn visible_items<M: ItemLineCounts>(measure: &mut M, offset: i32, count: i32, height: i32, gap: i32)
      -> [visible: i32]
    requires [0 <= offset <= count, count > 0, 0 < height <= 65536, 0 <= gap <= 16383]
    ensures [1 <= visible <= count, visible <= height] {
        let mut found = 0;
        let mut sum = 0;
        let after = count - offset;
        kernel_while! {
            [found < count]
            invariant [0 <= found <= count, found <= sum < height, found == 0 ==> sum == 0,
                0 <= offset <= count, after == count - offset, count > 0,
                0 < height <= 65536, 0 <= gap <= 16383]
            decreases [count - found]
            {
                // First look after the offset, then fill from before it.
                let index = if found < after { offset + found } else { count - 1 - found };
                let (lines, overflow) = measure.lines(index, height - sum, count, gap);
                sum += lines;
                if sum >= height {
                    // Allow a clipped item only if it is the first one.
                    return if found == 0 || !overflow { found + 1 } else { found };
                }
                found += 1;
            }
        }
        found
    }
}

verified_kernel! {
    #[inline]
    fn wrapped_margin<M: ItemLineCounts>(measure: &mut M, start: i32, low: i32, high: i32,
        cursor: i32, count: i32, height: i32, gap: i32, margin: i32, forward: bool) -> [offset: i32]
    requires [0 <= low <= start <= high <= cursor < count, cursor - low < height,
        0 < height <= 65536, 0 <= gap <= 16383, 0 <= margin <= height / 2]
    ensures [low <= offset <= high, forward ==> offset >= start, !forward ==> offset <= start] {
        let mut offset = start;
        kernel_while! {
            [true]
            invariant [low <= offset <= high, forward ==> offset >= start, !forward ==> offset <= start,
                0 <= low <= start <= high <= cursor < count, cursor - low < height,
                0 < height <= 65536, 0 <= gap <= 16383, 0 <= margin <= height / 2]
            decreases [if forward { high as int - offset } else { offset as int - low }]
            {
                let (item_height, _) = measure.lines(cursor, height, count, gap);
                let mut before = 0;
                let mut index = offset;
                kernel_while! {
                    [index < cursor]
                    invariant [0 <= offset <= index <= cursor < count, cursor - offset < height,
                        0 < height <= 65536, 0 <= gap <= 16383, 1 <= item_height <= height + gap,
                        height - item_height <= 0 ==> before >= height - item_height,
                        height - item_height > 0 ==> before >= 0,
                        before <= height + 16384 * (index - offset)]
                    decreases [cursor - index]
                    {
                        let (lines, _) = measure.lines(index, height - before - item_height, count, gap);
                        before += lines;
                        index += 1;
                    }
                }
                let after = height - before - item_height;
                if before < margin && after < margin {
                    return offset;
                }
                let next = if !forward && before < margin { low.max(offset - 1) }
                    else if forward && after < margin { high.min(offset + 1) }
                    else { offset };
                if next == offset {
                    return offset;
                }
                offset = next;
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn single_row_margin(offset: i32, low: i32, high: i32, cursor: i32, height: i32, margin: i32, gap: i32) -> [at: i32]
    requires [0 <= low <= offset <= high <= cursor, cursor - low < height,
        height > 0, 0 <= margin <= height / 2, gap <= 0]
    ensures [low <= at <= high,
        vstd::math::max(low as int, cursor as int - (height - 1 - gap - margin))
            <= vstd::math::min(high as int, cursor - margin)
        ==> margin <= cursor - at && margin <= height - (cursor - at) - 1 - gap,
        margin <= cursor - offset && margin <= height - (cursor - offset) - 1 - gap ==> at == offset,
    ] {
        // Phase one increases the rows before the cursor; phase two increases those after it.
        let at = offset.min(low.max(cursor - margin));
        // A negative gap can be supplied by an attached option. Any bound beyond
        // i32::MAX gives the same lower threshold after clamping to nonnegative offsets.
        let after_limit = (i64::from(height - 1 - margin) - i64::from(gap)).min(i64::from(i32::MAX)) as i32;
        at.max(high.min(cursor - after_limit))
    }
}

verified_kernel! {
    #[inline]
    fn constrain_list<M: ItemLineCounts>(measure: &mut M, offset: i32, input_cursor: i32, count: i32,
        height: i32, gap: i32, scroll_off: i32, multi: bool) -> [pos: (i32, i32)]
    requires [0 <= count, 0 <= height <= 65536,
        multi && count > 0 ==> 0 <= gap <= 16383, !multi ==> gap <= 0]
    ensures [0 <= pos.0 <= count,
        height > 0 ==> 0 <= pos.0 <= pos.1 && (count > 0 ==> pos.1 < count && pos.1 - pos.0 < height),
        height > 0 && count == 0 ==> pos == (0i32, 0i32),
        height == 0 ==> pos.1 == input_cursor,
        height > 0 ==> pos.1 == list_cursor(input_cursor as int, count as int),
    ] {
        let mut offset = offset.min(count).max(0);
        if height == 0 {
            return (offset, input_cursor);
        }
        let cursor = input_cursor.min((count - 1).max(0)).max(0);
        let margin = (height / 2).min(scroll_off.max(0));
        if !multi || count == 0 {
            let (at, low, high) = crate::kernels::list_viewport(offset, cursor, count, height);
            let gap = if count == 0 { 0 } else { gap };
            return (single_row_margin(at, low, high, cursor, height, margin, gap), cursor);
        }
        let mut passes = height;
        kernel_while! {
            [passes > 0]
            invariant [0 <= offset <= count, 0 <= passes <= height,
                0 <= cursor < count, cursor == list_cursor(input_cursor as int, count as int),
                0 < height <= 65536, 0 <= gap <= 16383, 0 <= margin <= height / 2,
                passes < height ==> offset <= cursor && cursor - offset < height]
            decreases [passes]
            {
                let visible = visible_items(measure, offset, count, height, gap);
                let (at, low, high) = crate::kernels::list_viewport(offset, cursor, count, visible);
                let at = if scroll_off > 0 {
                    let at = wrapped_margin(measure, at, low, high, cursor, count, height, gap, margin, false);
                    wrapped_margin(measure, at, low, high, cursor, count, height, gap, margin, true)
                } else { at };
                if at == offset {
                    return (at, cursor);
                }
                offset = at;
                passes -= 1;
            }
        }
        (offset, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fields(Vec<(Vec<u8>, i32)>);

    impl FieldOutput for Fields {
        fn push_field(&mut self, text: &[u8], start: usize, end: usize, prefix: i32) -> usize {
            assert_eq!(end - start, text.len());
            self.0.push((text.to_vec(), prefix));
            text.utf8_chunks()
                .map(|c| c.valid().chars().count() + c.invalid().len())
                .sum()
        }
    }

    struct Ends(std::vec::IntoIter<usize>);

    impl FieldOffsets for Ends {
        fn next_end(&mut self) -> Option<usize> {
            self.0.next()
        }
    }

    #[test]
    fn field_splits_keep_exact_bytes_and_rune_prefixes() {
        let mut out = Fields::default();
        split_awk(&mut out, b" \t\xc3\xa9  \xff\nxy \t");
        assert_eq!(
            out.0,
            [
                (b"\xc3\xa9  ".to_vec(), 2),
                (b"\xff\n".to_vec(), 5),
                (b"xy \t".to_vec(), 7)
            ]
        );
        assert_eq!(awk_start(b"\t\n "), 3);
        assert_eq!(awk_end(b"a\rb\tc", 0), 4);
        assert_eq!(field_fragment(b"abc", 3, 3), b"");
        for final_empty in [false, true] {
            let mut out = Fields::default();
            split_offsets(
                &mut out,
                &mut Ends(vec![0, 2, 2, 3].into_iter()),
                b"\xc3\xa9,",
                final_empty,
            );
            let mut expected = vec![
                (vec![], 0),
                (b"\xc3\xa9".to_vec(), 0),
                (vec![], 1),
                (b",".to_vec(), 1),
            ];
            if final_empty {
                expected.push((vec![], 2));
            }
            assert_eq!(out.0, expected);
        }
    }

    #[test]
    fn sgr_number_consumes_even_invalid_and_overflowing_components() {
        assert_eq!(sgr_number(b""), (-1, None, b"".as_slice()));
        assert_eq!(sgr_number(b":7"), (-1, Some(b':'), b"7".as_slice()));
        assert_eq!(sgr_number(b"12x3;4"), (-1, Some(b';'), b"4".as_slice()));
        assert_eq!(
            sgr_number(b"18446744073709551617:2"),
            (1, Some(b':'), b"2".as_slice())
        );
    }

    #[test]
    fn preview_geometry_respects_the_track_and_header() {
        assert_eq!(preview_offset(i32::MIN, 5, 0), 5);
        assert_eq!(preview_offset(i32::MAX, 5, 100), 104);
        assert_eq!(preview_share(i32::MAX, i32::MAX, i32::MAX), i32::MAX);
        assert_eq!(preview_bar(10, 30, 5, 25, 5), (3, 0));
        assert_eq!(preview_bar(10, 30, 5, 25, 25), (3, 7));
        assert_eq!(preview_bar(0, 0, 0, 0, 0), (0, 0));
        assert_eq!(preview_expression_result(30, 11, 2), 25);
        assert_eq!(preview_expression_result(i64::MIN, 11, 2), i32::MAX);
        assert_eq!(preview_expression_result(-1, 11, 0), 0);
        assert_eq!(preview_move(5, -1, 5, 10, true), 14);
        assert_eq!(preview_move(5, -1, 5, 10, false), 5);

        struct Parts(std::vec::IntoIter<(bool, i64)>);
        impl PreviewComponents for Parts {
            fn next_component(&mut self) -> Option<(bool, i64)> {
                self.0.next()
            }
        }
        let mut parts = Parts(vec![(false, 10), (false, -2), (true, 3), (false, 10)].into_iter());
        assert_eq!(preview_expression(&mut parts), (7, Some(3)));
        assert_eq!(parts.next_component(), Some((false, 10)));
        assert_eq!(preview_expression(&mut parts), (-1, None));
    }

    #[test]
    fn axes_partition_the_available_space() {
        assert_eq!(inward_size(10, 100, 8, 1), 2);
        assert_eq!(inward_size(2, 99, 6, 4), 4);
        assert_eq!(fit_axis(20, 7, (1, 2), (8, 4, 4, 4)), (5, 4, 2, 2, 7));
        assert_eq!(fit_axis(1, 3, (1, 1), (200, 4, 4, 4)), (1, 1, 0, 0, -1));
        assert_eq!(split_axis(4, 12, 8, true), (12, 4, 4));
        assert_eq!(split_axis(4, 12, 8, false), (4, 8, 4));
        assert_eq!(inline_rows(1, i32::MAX), (0, 1));
        assert_eq!(inline_rows(8, i32::MAX), (7, 0));
    }

    #[test]
    fn query_ranges_keep_the_cursor_in_bounds() {
        assert_eq!(word_begin(10, None), 0);
        assert_eq!(word_begin(10, Some(9)), 10);
        assert_eq!(word_end(2, 10, Some(7)), 10);
        assert_eq!(word_end(2, 10, None), 2);
    }

    struct Heights<'a>(&'a [i32]);

    impl ItemLineCounts for Heights<'_> {
        fn lines(&mut self, index: i32, limit: i32, _: i32, gap: i32) -> (i32, bool) {
            let lines = self.0[index as usize];
            let measured = lines.min(limit.max(0)) + gap;
            (measured, measured > limit || lines > limit)
        }
    }

    #[test]
    fn list_viewports_keep_the_cursor_and_handle_clipping() {
        let h = &mut Heights(&[1, 2, 1, 1]);
        assert_eq!(visible_items(h, 0, 4, 4, 0), 3);
        assert_eq!(wrapped_margin(h, 0, 0, 1, 2, 4, 4, 0, 1, true), 1);
        assert_eq!(constrain_list(h, 0, 2, 4, 4, 0, 1, true), (1, 2));
        let h = &mut Heights(&[9, 1]);
        assert_eq!(constrain_list(h, 1, 0, 2, 4, 0, 3, true), (0, 0));
        assert_eq!(constrain_list(h, 2, 8, 2, 0, 0, 3, true), (2, 8));
        assert_eq!(constrain_list(h, 0, 2, 3, 3, 0, 1, false), (0, 2));
        assert_eq!(single_row_margin(0, 0, 3, 3, 4, 2, 0), 2);
        assert_eq!(single_row_margin(0, 0, 3, 3, 4, 2, -1), 1);
    }

    struct TestOsc;

    impl OscTerminator for TestOsc {
        fn first(&mut self, tail: &[u8]) -> Option<usize> {
            memchr::memchr2(7, 27, tail)
        }
    }

    #[test]
    fn ansi_spans_preserve_framing_and_backspace_semantics() {
        let mut osc = TestOsc;
        assert_eq!(ansi_escape(&mut osc, b"text\x1b[38;5;2m!"), Some((4, 13)));
        assert_eq!(ansi_escape(&mut osc, b"text\x1b\n!"), Some((5, 6)));
        assert_eq!(ansi_osc_end(&mut osc, b"\x1b]8;;x\x07!", 0), Some(7));
        assert_eq!(ansi_osc_end(&mut osc, b"\x1b]8;;\x1b!", 0), Some(6));
        assert_eq!(ansi_escape(&mut osc, b"x\x1bq!"), Some((1, 3)));
        assert_eq!(ansi_backspace("xé\x08".as_bytes(), 3), 1);
        assert_eq!(ansi_backspace(b"x\xc0\xaf\x08", 3), 2);
        assert_eq!(ansi_utf8_width("\u{10ffff}".as_bytes(), 0), 4);
        assert_eq!(ansi_utf8_width(b"\xf4\x90\x80\x80", 0), 1);
    }

    #[derive(Default)]
    struct Spans(Vec<(usize, usize)>);

    impl ColorSpans for Spans {
        fn emit(&mut self, start: usize, end: usize, cell: ColorCell) {
            if start < end && (cell.ansi.is_some() || cell.matched || cell.nth) {
                self.0.push((start, end));
            }
        }
    }

    #[test]
    fn color_runs_partition_the_union_not_the_entire_track() {
        let empty = ColorCell {
            ansi: None,
            matched: false,
            nth: false,
            bg: -1,
        };
        let mut cols = [empty; 10];
        mark_ansi(&mut cols, 1, 4, 0);
        mark_match_or_nth(&mut cols, &[[3, 5], [8, 9]], true);
        mark_match_or_nth(&mut cols, &[[2, 5]], false);
        assert_eq!(color_run(&cols, 5), 8);
        let mut spans = Spans::default();
        color_spans(&mut spans, &cols, 9);
        assert_eq!(spans.0, [(1, 2), (2, 3), (3, 4), (4, 5), (8, 9)]);
    }
}

//! Executable view kernels shared with Verus. Ordinary Rust erases contracts and proof steps.

use std::collections::{HashMap, VecDeque, hash_map::Entry};

use crate::kernels::{
    FieldOffsets, ItemLineCounts, OscTerminator, ansi_escape, constrain_list, sgr_number,
};

order_imports! {
    use crate::lemmas_pview::*;
    use vstd::std_specs::{hash::hash_map_wf, iter::IteratorSpec};
    vstd::prelude::verus! { broadcast use vstd::std_specs::hash::group_hash_axioms; }
}
order_uses!(field_bounds);

verified_kernel! {
    #[inline]
    fn list_set(target: i64, count: i32) -> [result: (i32, bool)]
    requires [count >= 0]
    ensures [result.0 == cursor_at(target as int, count as int), result.1 == (result.0 as int == target)] {
        let at = target.min(i64::from(count - 1)).max(0);
        (at as i32, at == target)
    }
}

verified_kernel! {
    #[inline]
    fn list_move(cy: i32, step: i32, count: i32, reversed: bool, cycle: bool)
        -> [result: (i32, bool)]
    requires [count >= 0]
    ensures [
        result.0 == cursor_at(cursor_destination(cy as int,
            if reversed { -(step as int) } else { step as int }, count as int, cycle), count as int),
        result.1 == (result.0 as int == cursor_destination(cy as int,
            if reversed { -(step as int) } else { step as int }, count as int, cycle)),
    ] {
        // Preserve the signed direction even at the extremes of i32.
        let delta = i64::from(step);
        let mut dest = i64::from(cy) + if reversed { -delta } else { delta };
        if cycle {
            let last = count - 1;
            if dest > i64::from(last) && cy == last {
                dest = 0;
            } else if dest < 0 && cy == 0 {
                dest = i64::from(last);
            }
        }
        list_set(dest, count)
    }
}

verified_kernel! {
    #[inline]
    fn list_position(n: i64, count: i32) -> [at: i32]
    requires [count >= 0]
    ensures [at == cursor_at(position_target(n as int, count as int), count as int)] {
        let target = if n > 0 { n - 1 } else if n < 0 { n + i64::from(count) } else { 0 };
        list_set(target, count).0
    }
}

verified_kernel! {
    #[inline]
    fn list_page_steps(height: i32, half: bool) -> [steps: i32]
    requires [height >= 0]
    ensures [
        steps == vstd::math::max(1, if half { height as int / 2 } else { height as int - 1 }),
        1 <= steps <= vstd::math::max(1, height as int),
    ] {
        (if half { height / 2 } else { height - 1 }).max(1)
    }
}

verified_kernel! {
    #[inline]
    fn list_jump(label: usize, offset: i32, count: i32, height: i32) -> [at: Option<i32>]
    requires []
    ensures [
        at.is_some() == jump_target(label as int, offset as int, count as int, height as int),
        at.is_some() ==> 0 <= at.unwrap() < count && at.unwrap() == offset as int + label,
    ] {
        if label < height.max(0) as usize && offset >= 0 && offset < count
            && label < (count - offset) as usize
        {
            Some(offset + label as i32)
        } else {
            None
        }
    }
}

verified_kernel! {
    #[inline]
    fn query_insert(text: &mut Vec<char>, at: usize, ch: char) -> [cx: usize]
    requires [at <= old(text)@.len(), old(text)@.len() < usize::MAX]
    ensures [cx == at + 1, cx <= final(text)@.len(),
        final(text)@ == old(text)@.take(at as int).push(ch) + old(text)@.skip(at as int),
    ] {
        text.insert(at, ch);
        at + 1
    }
}

verified_kernel! {
    #[inline]
    fn query_delete(text: &mut Vec<char>, at: usize) -> [deleted: bool]
    requires [at <= old(text)@.len()]
    ensures [
        deleted == (at < old(text)@.len()), at <= final(text)@.len(),
        final(text)@ == if deleted { cut(old(text)@, at as int, at as int + 1) } else { old(text)@ },
    ] {
        if at < text.len() {
            text.remove(at);
            true
        } else {
            false
        }
    }
}

verified_kernel! {
    #[inline]
    fn query_cut(text: &mut Vec<char>, yanked: &mut Vec<char>, lo: usize, hi: usize) -> [cx: usize]
    requires [lo <= hi <= old(text)@.len()]
    ensures [cx == lo, cx <= final(text)@.len(),
        final(text)@ == cut(old(text)@, lo as int, hi as int),
        final(yanked)@ == old(text)@.subrange(lo as int, hi as int),
    ] {
        let end = text.len();
        yanked.clear();
        yanked.extend_from_slice(&text[lo..hi]);
        kernel_proof! { append_copy(Seq::<char>::empty(), yanked@, old(text)@.subrange(lo as int, hi as int)); }
        text.copy_within(hi..end, lo);
        text.truncate(end - (hi - lo));
        kernel_proof! { assert(text@ =~= cut(old(text)@, lo as int, hi as int)); }
        lo
    }
}

verified_kernel! {
    #[inline]
    fn query_kill_line(text: &mut Vec<char>, yanked: &mut Vec<char>, cx: usize) -> [unit: ()]
    requires [cx <= old(text)@.len()]
    ensures [
        final(text)@ == old(text)@.take(cx as int),
        final(yanked)@ == if cx == old(text)@.len() { old(yanked)@ } else { old(text)@.skip(cx as int) },
    ] {
        if cx < text.len() {
            *yanked = text.split_off(cx);
        }
    }
}

verified_kernel! {
    #[inline]
    fn query_yank(text: &mut Vec<char>, part: &[char], at: usize) -> [cx: usize]
    requires [at <= old(text)@.len(), old(text)@.len() + part@.len() <= usize::MAX]
    ensures [cx == at + part@.len(), cx <= final(text)@.len(),
        final(text)@ == old(text)@.take(at as int) + part@ + old(text)@.skip(at as int),
    ] {
        if part.is_empty() {
            kernel_proof! { assert(old(text)@ =~= old(text)@.take(at as int) + part@ + old(text)@.skip(at as int)); }
            return at;
        }
        let end = text.len();
        let next = at + part.len();
        text.resize(end + part.len(), '\0');
        text.copy_within(at..end, next);
        text.as_mut_slice()[at..next].copy_from_slice(part);
        kernel_proof! {
            assert(text@ =~= old(text)@.take(at as int) + part@ + old(text)@.skip(at as int));
        }
        next
    }
}

verified_kernel! {
    #[inline]
    fn buffer_record(out: &mut Vec<u8>, record: &[u8], separator: u8, capacity: usize) -> [flush: bool]
    requires []
    ensures [final(out)@ == (old(out)@ + record@).push(separator),
        flush == block_ready(final(out)@, capacity as int),
    ] {
        out.extend_from_slice(record);
        kernel_proof! { append_copy(old(out)@, out@, record@); }
        out.push(separator);
        out.len() >= capacity
    }
}

pterm_sink! {
    trait BlockWriter {
        view [spec fn blocks(&self) -> Seq<u8>;]
        fn write_block(&mut self, block: &[u8]) -> [unit: ()]
        requires []
        ensures [final(self).blocks() == old(self).blocks() + block@];
    }
}

verified_kernel! {
    #[inline]
    fn flush_buffer<W: BlockWriter>(writer: &mut W, pending: &mut Vec<u8>) -> [unit: ()]
    requires []
    ensures [final(writer).blocks() == old(writer).blocks() + old(pending)@,
        final(pending)@.len() == 0,
    ] {
        if !pending.is_empty() {
            writer.write_block(pending.as_slice());
            pending.clear();
        }
        kernel_proof! {
            if old(pending)@.len() == 0 {
                assert(old(writer).blocks() =~= old(writer).blocks() + old(pending)@);
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn print_record<W: BlockWriter>(writer: &mut W, pending: &mut Vec<u8>, record: &[u8], separator: u8, capacity: usize)
        -> [unit: ()]
    requires []
    ensures [
        final(writer).blocks() + final(pending)@ == (old(writer).blocks() + old(pending)@ + record@).push(separator),
        final(pending)@.len() < capacity || final(pending)@.len() == 0,
    ] {
        if buffer_record(pending, record, separator, capacity) {
            flush_buffer(writer, pending);
        }
        kernel_proof! {
            assert(final(writer).blocks() + final(pending)@ =~=
                (old(writer).blocks() + old(pending)@ + record@).push(separator));
        }
    }
}

verified_kernel! {
    #[inline]
    fn json_hex(n: u16) -> [c: char]
    requires [n < 16]
    ensures [hex(c) == n] {
        let b = if n < 10 { b'0' + n as u8 } else { b'a' + (n - 10) as u8 };
        b as char
    }
}

verified_kernel! {
    #[inline]
    fn write_json_atom(out: &mut String, ch: char) -> [unit: ()]
    requires []
    ensures [
        final(out)@.take(old(out)@.len() as int) == old(out)@,
        old(out)@.len() < final(out)@.len(),
        json_atom(final(out)@.skip(old(out)@.len() as int), ch),
    ] {
        kernel_proof! {
            reveal_strlit("\\\""); reveal_strlit("\\\\");
            reveal_strlit("\\b"); reveal_strlit("\\f"); reveal_strlit("\\n");
            reveal_strlit("\\r"); reveal_strlit("\\t"); reveal_strlit("\\u");
        }
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\x1f' | '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                let n = ch as u16;
                kernel_proof! { hex_parts(n); }
                out.push_str("\\u");
                out.push(json_hex(n >> 12));
                out.push(json_hex((n >> 8) & 15));
                out.push(json_hex((n >> 4) & 15));
                out.push(json_hex(n & 15));
            }
            _ => out.push(ch),
        }
    }
}

verified_kernel! {
    #[inline]
    fn write_json_string(out: &mut String, text: &str) -> [unit: ()]
    requires []
    ensures [
        final(out)@.take(old(out)@.len() as int) == old(out)@,
        json_string(final(out)@.skip(old(out)@.len() as int), text@),
    ] {
        out.push('"');
        order_ghost! { let prefix = out@ }
        kernel_proof! { json_empty(out@.skip(prefix.len() as int), text@.take(0)); }
        verified_for! {
            ch in text.chars(), iter,
            invariant [out@.take(prefix.len() as int) == prefix,
                prefix == old(out)@.push('"'), prefix.len() <= out@.len(),
                iter.seq() == text@, iter.iter.obeys_prophetic_iter_laws(),
                json_decodes(out@.skip(prefix.len() as int), text@.take(iter.index())),
            ]
            {
                order_ghost! { let before = out@ }
                write_json_atom(out, ch);
                kernel_proof! {
                    let part = out@.skip(before.len() as int);
                    assert(out@ =~= before + part);
                    assert(out@.skip(prefix.len() as int) =~= before.skip(prefix.len() as int) + part);
                    let at = iter.index();
                    assert(ch == text@[at]);
                    json_append(before.skip(prefix.len() as int), text@.take(at), part, ch);
                    assert(text@.take(at + 1) =~= text@.take(at).push(ch));
                    assert(out@.take(prefix.len() as int) =~= prefix);
                }
            }
        }
        kernel_proof! {
            assert(text@.take(text@.len() as int) =~= text@);
            assert(json_decodes(out@.skip(prefix.len() as int), text@));
        }
        order_ghost! { let body = out@.skip(prefix.len() as int) }
        out.push('"');
        kernel_proof! {
            let quoted = out@.skip(old(out)@.len() as int);
            assert(quoted.subrange(1, quoted.len() - 1) =~= body);
            assert(out@.take(prefix.len() as int) =~= prefix);
            assert(out@.take(old(out)@.len() as int) =~= old(out)@);
            assert(quoted[0] == prefix[old(out)@.len() as int]);
            assert(quoted[quoted.len() - 1] == '"');
        }
    }
}

order_trait! {
    trait FieldBytes {
        spec [spec fn field_bytes(&self) -> Seq<u8>;]
        fn append_bytes(&self, out: &mut Vec<u8>) -> [unit: ()]
        ensures [final(out)@ == old(out)@ + self.field_bytes()];
    }
}

order_trait! {
    trait FieldRange {
        spec [spec fn field_range(&self) -> (i64, i64);]
        fn bounds(&self) -> [range: (i64, i64)]
        ensures [range == self.field_range()];
    }
}

verified_kernel! {
    #[inline]
    fn field_parts<T: Sized>(tokens: &[T], begin: i64, end: i64) -> [parts: (&[T], i64)]
    requires [tokens@.len() <= i64::MAX]
    ensures [
        parts.0@ == field_selection(tokens@, (begin, end)),
        parts.1 == field_prefix_index(begin, end, tokens@.len() as i64),
    ] {
        let (lo, hi, prefix) = field_bounds(begin, end, tokens.len() as i64);
        kernel_proof! {
            assert forall|p: int| 1 <= p <= tokens@.len() implies (lo < p <= hi) ==
                #[trigger] crate::lemmas_core::field_selected(begin, end, tokens@.len() as i64, p) by {
                assert((p - 1) + 1 == p);
            }
            field_slice_bounds(begin, end, tokens@.len() as i64, lo as int, hi as int);
        }
        let slice = if lo < hi { &tokens[lo as usize..hi as usize] } else { &[] };
        (slice, prefix)
    }
}

verified_kernel! {
    #[inline]
    fn append_tokens<T: FieldBytes>(out: &mut Vec<u8>, tokens: &[T]) -> [unit: ()]
    requires []
    ensures [final(out)@ == old(out)@ + joined_fields(tokens@)] {
        kernel_proof! {
            assert(tokens@.take(0) =~= Seq::<T>::empty());
            joined_empty::<T>();
        }
        verified_for! {
            token in tokens.iter(), iter,
            invariant [out@ == old(out)@ + joined_fields(tokens@.take(iter.index()))]
            {
                token.append_bytes(out);
                kernel_proof! {
                    let i = iter.index();
                    assert(*token == tokens@[i]);
                    assert(tokens@.take(i + 1) =~= tokens@.take(i).push(*token));
                    joined_push(tokens@.take(i), *token);
                }
            }
        }
        kernel_proof! { assert(tokens@.take(tokens@.len() as int) =~= tokens@); }
    }
}

verified_kernel! {
    #[inline]
    fn append_transformed<T: FieldBytes, R: FieldRange>(out: &mut Vec<u8>, tokens: &[T], ranges: &[R]) -> [unit: ()]
    requires [tokens@.len() <= i64::MAX]
    ensures [final(out)@ == old(out)@ + transformed_fields(tokens@, ranges@)] {
        kernel_proof! {
            assert(ranges@.take(0) =~= Seq::<R>::empty());
            transformed_empty::<T, R>(tokens@);
        }
        verified_for! {
            range in ranges.iter(), iter,
            invariant [tokens@.len() <= i64::MAX,
                out@ == old(out)@ + transformed_fields(tokens@, ranges@.take(iter.index()))]
            {
                let (begin, end) = range.bounds();
                let (parts, _) = field_parts(tokens, begin, end);
                append_tokens(out, parts);
                kernel_proof! {
                    let i = iter.index();
                    assert(*range == ranges@[i]);
                    assert(ranges@.take(i + 1) =~= ranges@.take(i).push(*range));
                    transformed_push(tokens@, ranges@.take(i), *range);
                }
            }
        }
        kernel_proof! { assert(ranges@.take(ranges@.len() as int) =~= ranges@); }
    }
}

verified_kernel! {
    #[inline]
    fn buffer_runes(out: &mut Vec<u8>, runes: &[char], separator: u8, capacity: usize) -> [flush: bool]
    requires [old(out)@.len() + 4 * runes@.len() + 1 <= usize::MAX]
    ensures [final(out)@ == (old(out)@ + vstd::utf8::encode_utf8(runes@)).push(separator),
        flush == block_ready(final(out)@, capacity as int),
    ] {
        let start = out.len();
        let mut end = start;
        let limit = start + runes.len() * 4 + 1;
        out.resize(limit, separator);
        kernel_proof! { assert(runes@.take(0) =~= Seq::<char>::empty()); }
        verified_for! {
            rune in runes.iter(), iter,
            invariant [
                out@.len() == limit, limit == start as int + runes@.len() * 4 + 1,
                start <= end <= start as int + iter.index() * 4,
                out@.take(end as int) == old(out)@ + vstd::utf8::encode_utf8(runes@.take(iter.index())),
            ] {
                let written = rune.encode_utf8(&mut out.as_mut_slice()[end..]).len();
                kernel_proof! {
                    let i = iter.index();
                    assert(*rune == runes@[i]);
                    assert(runes@.take(i + 1) =~= runes@.take(i).push(*rune));
                    vstd::utf8::encode_utf8_push(runes@.take(i), *rune);
                    assert(out@.take(end as int + written) =~= old(out)@ + vstd::utf8::encode_utf8(runes@.take(i + 1)));
                }
                end += written;
            }
        }
        kernel_proof! { assert(runes@.take(runes@.len() as int) =~= runes@); }
        out[end] = separator;
        out.truncate(end + 1);
        kernel_proof! { assert(out@ =~= (old(out)@ + vstd::utf8::encode_utf8(runes@)).push(separator)); }
        out.len() >= capacity
    }
}

verified_kernel! {
    #[inline]
    fn print_rune_record<W: BlockWriter>(writer: &mut W, pending: &mut Vec<u8>, runes: &[char], separator: u8, capacity: usize)
        -> [unit: ()]
    requires [old(pending)@.len() + 4 * runes@.len() + 1 <= usize::MAX]
    ensures [
        final(writer).blocks() + final(pending)@ ==
            (old(writer).blocks() + old(pending)@ + vstd::utf8::encode_utf8(runes@)).push(separator),
        final(pending)@.len() < capacity || final(pending)@.len() == 0,
    ] {
        if buffer_runes(pending, runes, separator, capacity) {
            flush_buffer(writer, pending);
        }
        kernel_proof! {
            assert(final(writer).blocks() + final(pending)@ =~=
                (old(writer).blocks() + old(pending)@ + vstd::utf8::encode_utf8(runes@)).push(separator));
        }
    }
}

pterm_measure! {
    trait PreviewHeights {
        view [spec fn heights(&self) -> Seq<i32>;]
        fn line_height(&mut self, index: usize) -> [rows: i32]
        requires [index < old(self).heights().len()]
        ensures [final(self).heights() == old(self).heights(), rows == old(self).heights()[index as int]];
    }
}

verified_kernel! {
    #[inline]
    fn preview_page<M: PreviewHeights>(measure: &mut M, header: i32, body: i32, start: i32,
        direction: i32, rows: i32, cycle: bool) -> [amount: i32]
    requires [
        0 <= header, 0 <= body, header as int + body <= i32::MAX,
        header as int - 1 <= start <= header as int + body,
        direction == 1 || direction == -1, rows >= 0,
        header as int + body <= old(measure).heights().len(),
        forall|j: int| 0 <= j < old(measure).heights().len() ==> #[trigger] old(measure).heights()[j] >= 0,
    ]
    ensures [
        final(measure).heights() == old(measure).heights(),
        page_amount(old(measure).heights().subrange(header as int, header as int + body),
            start as int - header, direction as int, rows as int, cycle, amount as int),
    ] {
        let mut i = start - header;
        let mut count = 0;
        let mut remaining = rows;
        order_ghost! { let heights = measure.heights().subrange(header as int, header as int + body) }
        order_ghost! { let first = start as int - header }
        kernel_proof! { reveal_with_fuel(page_rows, 1); }
        kernel_while! {
            [count < body]
            invariant [
                measure.heights() == old(measure).heights(),
                heights == measure.heights().subrange(header as int, header as int + body),
                0 <= header, 0 <= body, header as int + body <= i32::MAX,
                header as int + body <= measure.heights().len(),
                forall|j: int| 0 <= j < measure.heights().len() ==> #[trigger] measure.heights()[j] >= 0,
                direction == -1 || direction == 1, first == start as int - header, -1 <= first <= body,
                0 <= count <= body, -1 <= i <= body, 0 <= remaining <= rows,
                page_prefix(heights, first, direction as int, cycle, count as int),
                remaining as int + page_rows(heights, first, direction as int, count as int) == rows,
                page_position(i as int, first, direction as int, cycle, count as int, body as int),
            ]
            decreases [body - count]
            {
                kernel_proof! {
                    assert(-(body as int) <= first + count as int * (direction as int) < 2 * body) by (nonlinear_arith)
                        requires direction == 1 || direction == -1, -1 <= first <= body, 0 <= count < body;
                }
                if i < 0 || i >= body {
                    if !cycle {
                        kernel_proof! { page_stop_outside(heights, first, direction as int, rows as int, count as int); }
                        return count.max(1);
                    }
                    i = if i < 0 { body - 1 } else { 0 };
                }
                kernel_proof! {
                    assert(page_position(i as int, first, direction as int, cycle, count as int, body as int));
                    assert(i == page_index(first + count as int * direction as int, body as int));
                    assert((count as int + 1) * direction as int == count as int * direction as int + direction) by (nonlinear_arith);
                }
                let height = measure.line_height((i + header) as usize);
                kernel_proof! {
                    assert(height == heights[i as int]);
                    page_prefix_step(heights, first, direction as int, cycle, count as int);
                    page_rows_step(heights, first, direction as int, count as int);
                }
                if height > remaining {
                    kernel_proof! {
                        page_stop_full(heights, first, direction as int, rows as int, cycle, count as int);
                    }
                    return count.max(1);
                }
                remaining -= height;
                count += 1;
                i += direction;
            }
        }
        kernel_proof! { page_stop_end(heights, first, direction as int, rows as int, cycle, count as int); }
        count.max(1)
    }
}

order_trait! {
    trait PreviewWidths {
        spec [spec fn remaining_widths(&self) -> Seq<i32>;]
        fn next_width(&mut self) -> [width: Option<i32>]
        ensures [match width {
            Some(w) => old(self).remaining_widths().len() > 0 && w == old(self).remaining_widths()[0]
                && final(self).remaining_widths() == old(self).remaining_widths().drop_first(),
            None => old(self).remaining_widths().len() == 0 && final(self).remaining_widths().len() == 0,
        }];
    }
}

verified_kernel! {
    #[inline]
    fn preview_wrap_rows<W: PreviewWidths>(widths: &mut W, initial: i32, prefix: i32, limit: i32, sign: i32)
        -> [rows: i32]
    requires [
        initial >= 0, 0 < limit, 0 <= prefix,
        0 <= sign,
        initial as int + old(widths).remaining_widths().len() + 1 <= i32::MAX,
        forall|i: int| 0 <= i < old(widths).remaining_widths().len() ==> 0 <= #[trigger] old(widths).remaining_widths()[i],
    ]
    ensures [
        final(widths).remaining_widths().len() == 0,
        rows == initial as int + 1 + wrap_overflows(old(widths).remaining_widths(), prefix as int,
            limit as int, vstd::math::max(1, limit as int - sign)),
    ] {
        let mut total = initial + 1;
        let mut width = prefix;
        let mut max = limit;
        let continuation = (limit - sign).max(1);
        kernel_while! {
            [true]
            invariant [
                0 <= width, 1 <= max,
                continuation == vstd::math::max(1, limit as int - sign),
                1 <= continuation,
                0 < total, total as int + widths.remaining_widths().len() <= i32::MAX,
                forall|i: int| 0 <= i < widths.remaining_widths().len() ==> 0 <= #[trigger] widths.remaining_widths()[i],
                total as int + wrap_overflows(widths.remaining_widths(), width as int, max as int, continuation as int)
                    == initial as int + 1 + wrap_overflows(old(widths).remaining_widths(), prefix as int, limit as int, continuation as int),
            ]
            decreases [widths.remaining_widths().len()]
            {
                order_ghost! { let rest = widths.remaining_widths() }
                let Some(w) = widths.next_width() else {
                    kernel_proof! { wrap_empty(rest, width as int, max as int, continuation as int); }
                    return total;
                };
                kernel_proof! {
                    wrap_step(rest, width as int, max as int, continuation as int);
                    assert forall|i: int| 0 <= i < widths.remaining_widths().len() implies
                        0 <= #[trigger] widths.remaining_widths()[i] by { assert(rest[i + 1] == widths.remaining_widths()[i]); }
                }
                if w > max - width {
                    total += 1;
                    width = 0;
                    max = continuation;
                }
                width += w;
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn preview_header<M: PreviewHeights>(measure: &mut M, count: i32, height: i32) -> [rows: Option<i32>]
    requires [
        0 < count <= old(measure).heights().len(), height >= 0,
        forall|j: int| 0 <= j < old(measure).heights().len() ==> #[trigger] old(measure).heights()[j] >= 0,
    ]
    ensures [
        final(measure).heights() == old(measure).heights(),
        rows.is_some() ==> rows.unwrap() == page_rows(old(measure).heights(), 0, 1, count as int)
            && rows.unwrap() < height,
        rows.is_none() ==> exists|i: int| #![auto] 1 <= i <= count
            && page_rows(old(measure).heights(), 0, 1, i) >= height,
    ] {
        let mut rows = 0;
        kernel_proof! { reveal_with_fuel(page_rows, 1); }
        verified_for! {
            i in 0..count, iter,
            invariant [
                height >= 0, 0 <= rows <= height, count > 0, count <= measure.heights().len(),
                measure.heights() == old(measure).heights(),
                forall|j: int| 0 <= j < measure.heights().len() ==> #[trigger] measure.heights()[j] >= 0,
                i32::MIN < count, rows < height || iter.index() == 0,
                rows == page_rows(measure.heights(), 0, 1, iter.index()),
            ] {
                let measured = measure.line_height(i as usize);
                kernel_proof! { page_rows_step(measure.heights(), 0, 1, i as int); }
                if measured >= height - rows {
                    kernel_proof! { assert(page_rows(measure.heights(), 0, 1, i as int + 1) >= height); }
                    return None;
                }
                rows += measured;
            }
        }
        Some(rows)
    }
}

order_structs! {
    #[derive(Clone)]
    pub(crate) struct RunMask {
        pub(crate) first_index: i32,
        pub(crate) reversed: bool,
        pub(crate) initial_len: usize,
        pub(crate) first_order: i64,
        pub(crate) len: usize,
        pub(crate) removed: Vec<u64>,
    }

    #[derive(Clone)]
    pub(crate) struct SelectionRun<M> {
        pub(crate) merger: M,
        pub(crate) mask: RunMask,
    }

    #[derive(Clone)]
    pub(crate) struct SelectedItem<T> {
        pub(crate) order: i64,
        pub(crate) item: T,
    }
}

verified_kernel! {
    #[inline]
    fn new_run_mask(first_index: i32, reversed: bool, len: usize, first_order: i64) -> [mask: RunMask]
    requires [len as int <= 0x1_0000_0000int, first_order as int + len <= i64::MAX]
    ensures [
        mask.first_index == first_index, mask.reversed == reversed, mask.first_order == first_order,
        mask.initial_len == len, mask.len == len, run_valid(&mask),
        live_positions(&mask) == vstd::set_lib::set_int_range(0, len as int),
    ] {
        let mask = RunMask { first_index, reversed, len, initial_len: len, first_order, removed: Vec::new() };
        kernel_proof! { empty_bitmap_run(&mask); }
        mask
    }
}

verified_kernel! {
    #[inline]
    fn run_removed(removed: &[u64], pos: usize) -> [absent: bool]
    requires []
    ensures [absent == removed_bit(removed@, pos as int)] {
        let word = pos / 64;
        if word >= removed.len() {
            return false;
        }
        let bit = (pos % 64) as u32;
        let word = removed[word];
        kernel_proof! { crate::lemmas_core::bitmap_read_bit(word, bit); }
        word & (1 << bit) != 0
    }
}

verified_kernel! {
    #[inline]
    fn run_position(run: &RunMask, index: i32) -> [pos: Option<usize>]
    requires []
    ensures [
        pos.is_some() == live_positions(run).contains(run_distance(run.first_index, run.reversed, index)),
        pos.is_some() ==> pos.unwrap() == run_distance(run.first_index, run.reversed, index),
    ] {
        let (lo, hi) = if run.reversed { (index, run.first_index) } else { (run.first_index, index) };
        let raw = i64::from(hi) - i64::from(lo);
        let pos = raw as u32;
        kernel_proof! { crate::lemmas_psort::wrapping_distance(lo, hi, raw, pos); }
        let pos = pos as usize;
        if pos < run.initial_len && !run_removed(run.removed.as_slice(), pos) { Some(pos) } else { None }
    }
}

verified_kernel! {
    #[inline]
    fn run_next(run: &RunMask, from: usize) -> [pos: Option<usize>]
    requires [from <= run.initial_len]
    ensures [
        pos.is_some() ==> from <= pos.unwrap() < run.initial_len && live_positions(run).contains(pos.unwrap() as int),
        forall|j: int| from <= j < (if pos.is_some() { pos.unwrap() as int } else { run.initial_len as int })
            ==> !live_positions(run).contains(j),
    ] {
        let mut pos = from;
        kernel_while! {
            [pos < run.initial_len]
            invariant [
                from <= pos <= run.initial_len,
                forall|j: int| from <= j < pos ==> !live_positions(run).contains(j),
            ]
            decreases [run.initial_len - pos]
            {
                if !run_removed(run.removed.as_slice(), pos) {
                    return Some(pos);
                }
                kernel_proof! { assert(!live_positions(run).contains(pos as int)); }
                pos += 1;
            }
        }
        None
    }
}

verified_kernel! {
    #[inline]
    fn run_order(run: &RunMask, pos: usize) -> [order: i64]
    requires [pos < run.initial_len, run.initial_len as int <= 0x1_0000_0000int,
        run.first_order as int + run.initial_len <= i64::MAX]
    ensures [order == run.first_order as int + pos] {
        run.first_order + pos as i64
    }
}

verified_kernel! {
    #[inline]
    fn run_remove(run: &mut RunMask, pos: usize) -> [unit: ()]
    requires [run_valid(old(run)), live_positions(old(run)).contains(pos as int)]
    ensures [
        same_run(old(run), final(run)), run_valid(final(run)),
        live_positions(final(run)) == live_positions(old(run)).remove(pos as int),
        final(run).len as int == old(run).len - 1,
    ] {
        if run.removed.is_empty() {
            // Equivalent to div_ceil, without a potentially overflowing addition.
            let words = (run.initial_len - 1) / 64 + 1;
            run.removed.resize(words, 0);
            kernel_proof! { zeros_remove_nothing(run.removed@); }
        }
        kernel_proof! {
            assert(pos / 64 <= (run.initial_len as int - 1) / 64);
            assert(live_positions(old(run)) =~= live_positions(run));
        }
        order_ghost! { let before = run.removed@ }
        let bit = (pos % 64) as u32;
        let word = &mut run.removed[pos / 64];
        order_ghost! { let original = *word }
        *word |= 1 << bit;
        kernel_proof! {
            crate::lemmas_core::bitmap_write_bit(original, bit, true, *word);
            remove_one_bit(before, run.removed@, pos as int);
            assert(live_positions(run) =~= live_positions(old(run)).remove(pos as int));
        }
        run.len -= 1;
    }
}

verified_kernel! {
    #[inline]
    fn selection_insert<M: Sized, T: Sized>(run: &Option<SelectionRun<M>>,
        singles: &mut HashMap<i32, SelectedItem<T>>, index: i32, item: T, order: i64) -> [inserted: bool]
    requires [hash_map_wf(old(singles)), selection_valid(run, old(singles)@)]
    ensures [
        hash_map_wf(final(singles)), selection_valid(run, final(singles)@),
        inserted == (selected_order(run, old(singles)@, index).is_none()),
        final(singles)@ == if inserted { old(singles)@.insert(index, SelectedItem { order, item }) } else { old(singles)@ },
        forall |key: i32| #[trigger] selected_order(run, final(singles)@, key) ==
            if inserted && key == index { Some(order as int) } else { selected_order(run, old(singles)@, key) },
    ] {
        if match run {
            Some(run) => run_position(&run.mask, index).is_some(),
            None => false,
        } {
            return false;
        }
        if let Entry::Vacant(entry) = singles.entry(index) {
            entry.insert(SelectedItem { order, item });
            true
        } else {
            false
        }
    }
}

verified_kernel! {
    #[inline]
    fn selection_remove<M: Sized, T: Sized>(run: &mut Option<SelectionRun<M>>,
        singles: &mut HashMap<i32, SelectedItem<T>>, index: i32) -> [removed: bool]
    requires [hash_map_wf(old(singles)), selection_valid(old(run), old(singles)@)]
    ensures [
        hash_map_wf(final(singles)), selection_valid(final(run), final(singles)@),
        removed == selected_order(old(run), old(singles)@, index).is_some(),
        final(singles)@ == old(singles)@.remove(index),
        run_selected(old(run), index).is_none() ==> *final(run) == *old(run),
        forall |key: i32| #[trigger] selected_order(final(run), final(singles)@, key) ==
            if key == index { None } else { selected_order(old(run), old(singles)@, key) },
    ] {
        let Some(active) = run else { return singles.remove(&index).is_some(); };
        let Some(pos) = run_position(&active.mask, index) else { return singles.remove(&index).is_some(); };
        run_remove(&mut active.mask, pos);
        if active.mask.len == 0 {
            kernel_proof! { zero_run_is_empty(&active.mask); }
            *run = None;
        }
        kernel_proof! {
            selection_remove_run(old(run), run, old(singles)@, index);
        }
        true
    }
}

verified_kernel! {
    #[inline]
    fn run_length_eligible(len: usize, count: usize) -> [eligible: bool]
    requires []
    ensures [eligible == (len >= 64 && 2 * len as int >= count && len <= count)] {
        len >= 64 && len >= count / 2 + count % 2 && len <= count
    }
}

verified_kernel! {
    #[inline]
    fn selection_toggle<M: Sized, T: Sized>(run: &mut Option<SelectionRun<M>>,
        singles: &mut HashMap<i32, SelectedItem<T>>, index: i32, item: T, version: &mut i64, limit: usize) -> [changed: bool]
    requires [
        hash_map_wf(old(singles)), selection_valid(old(run), old(singles)@), *old(version) < i64::MAX,
        selection_len(old(run), old(singles)@) <= usize::MAX,
    ]
    ensures [
        hash_map_wf(final(singles)), selection_valid(final(run), final(singles)@),
        changed == (selected_order(old(run), old(singles)@, index).is_some()
            || selection_len(old(run), old(singles)@) < limit),
        *final(version) == *old(version) as int + if changed { 1int } else { 0int },
        forall |key: i32| #[trigger] selected_order(final(run), final(singles)@, key) ==
            if key == index && changed {
                if selected_order(old(run), old(singles)@, index).is_some() { None } else { Some(*final(version) as int) }
            } else { selected_order(old(run), old(singles)@, key) },
    ] {
        if selection_remove(run, singles, index) {
            *version += 1;
            return true;
        }
        let in_run = if let Some(active) = run { active.mask.len } else { 0 };
        if singles.len() + in_run >= limit {
            return false;
        }
        *version += 1;
        let inserted = selection_insert(run, singles, index, item, *version);
        kernel_proof! { assert(inserted); }
        inserted
    }
}

order_trait! {
    trait SelectionSource<T> {
        spec [spec fn source(&self) -> Seq<(i32, T)>;]
        fn own_at(&self, position: usize) -> [entry: (i32, T)]
        requires [position < self.source().len()]
        ensures [entry == self.source()[position as int]];
    }
}

verified_kernel! {
    #[inline]
    fn materialize_selection<T: Sized, M: SelectionSource<T>>(run: &SelectionRun<M>,
        singles: &mut HashMap<i32, SelectedItem<T>>) -> [unit: ()]
    requires [
        hash_map_wf(old(singles)), run_valid(&run.mask),
        run.mask.initial_len <= run.merger.source().len(),
        forall |p: int| 0 <= p < run.mask.initial_len ==> run_distance(run.mask.first_index, run.mask.reversed,
            (#[trigger] run.merger.source()[p]).0) == p,
        forall |p: int| live_positions(&run.mask).contains(p) ==> !old(singles)@.contains_key((#[trigger] run.merger.source()[p]).0),
    ]
    ensures [
        hash_map_wf(final(singles)), materialized_prefix(run, old(singles)@, final(singles)@, run.mask.initial_len as int),
    ] {
        let mut from = 0;
        kernel_while! {
            [true]
            invariant [
                0 <= from <= run.mask.initial_len, hash_map_wf(singles), run_valid(&run.mask),
                run.mask.initial_len <= run.merger.source().len(),
                forall |p: int| 0 <= p < run.mask.initial_len ==> run_distance(run.mask.first_index, run.mask.reversed,
                    (#[trigger] run.merger.source()[p]).0) == p,
                forall |p: int| live_positions(&run.mask).contains(p) ==> !old(singles)@.contains_key((#[trigger] run.merger.source()[p]).0),
                materialized_prefix(run, old(singles)@, singles@, from as int),
            ]
            decreases [run.mask.initial_len - from]
            {
                let Some(position) = run_next(&run.mask, from) else {
                    kernel_proof! {
                        materialize_skip(run, old(singles)@, singles@, from as int, run.mask.initial_len as int);
                    }
                    return;
                };
                kernel_proof! { materialize_skip(run, old(singles)@, singles@, from as int, position as int); }
                let (index, item) = run.merger.own_at(position);
                let order = run_order(&run.mask, position);
                order_ghost! { let before = singles@ }
                singles.insert(index, SelectedItem { item, order });
                kernel_proof! { materialize_one(run, old(singles)@, before, singles@, position as int); }
                from = position + 1;
            }
        }
    }
}

order_structs! {
    #[derive(Clone, Copy)]
    pub(crate) struct SgrStyle {
        pub(crate) fg: i32,
        pub(crate) bg: i32,
        pub(crate) ul: i32,
        pub(crate) attr: i32,
    }
}

// Match the ANSI-related Attr flags (checked in the production adapter).
verified_constants! {
    pub(crate) const SGR_BOLD: i32 = 1;
    pub(crate) const SGR_BLINK: i32 = 2;
    pub(crate) const SGR_REVERSE: i32 = 4;
    pub(crate) const SGR_UNDERLINE: i32 = 8;
    pub(crate) const SGR_DIM: i32 = 16;
    pub(crate) const SGR_ITALIC: i32 = 32;
    pub(crate) const SGR_STRIKE: i32 = 64;
    pub(crate) const SGR_UL_SHIFT: u32 = 13;
    pub(crate) const SGR_UL_MASK: i32 = 7 << SGR_UL_SHIFT;
}

verified_kernel! {
    #[inline]
    fn sgr_reset() -> [style: SgrStyle]
    requires []
    ensures [style == empty_sgr()] {
        SgrStyle { fg: -1, bg: -1, ul: -1, attr: 0 }
    }
}

verified_kernel! {
    #[inline]
    fn sgr_color(style: &mut SgrStyle, target: i64) -> [channel: &mut i32]
    requires [target == 38 || target == 48 || target == 58]
    ensures [*channel == sgr_channel(*old(style), target),
        *final(style) == sgr_assign(*old(style), target, *final(channel))]
    {
        match target {
            38 => &mut style.fg,
            48 => &mut style.bg,
            _ => &mut style.ul,
        }
    }
}

verified_kernel! {
    #[inline]
    fn sgr_step(style: &mut SgrStyle, mode: i32, target: i64, num: i64, sep: Option<u8>, tail: &mut &[u8])
        -> [next: (i32, i64)]
    requires [valid_sgr_state(mode, target), num != -1]
    ensures [
        valid_sgr_state(next.0, next.1),
        final(tail)@.len() <= old(tail)@.len(),
        {
            let extra = mode == 0 && num == 4 && sep == Some(b':');
            let sub = if extra { Some(sgr_comp(old(tail)@).0) } else { None };
            &&& (*final(style), next.0, next.1) == sgr_transition(*old(style), mode, target, num, sub)
            &&& final(tail)@ == if extra { sgr_comp(old(tail)@).2 } else { old(tail)@ }
        },
    ] {
        let n = num as i32;
        kernel_proof! {
            let attr = old(style).attr;
            assert(attr & !0i32 == attr) by (bit_vector);
            assert(forall|x: i32| #[trigger] (x | 0i32) == x) by (bit_vector);
            assert((SGR_BOLD | SGR_DIM) == 17i32) by (bit_vector);
            assert((SGR_UL_MASK | SGR_UNDERLINE) == (SGR_UNDERLINE | SGR_UL_MASK)) by (bit_vector);
        }
        match mode {
            1 => (match num { 2 => 10, 5 => 2, _ => 0 }, target),
            2 => {
                *sgr_color(style, target) = n;
                (0, target)
            }
            10 => {
                *sgr_color(style, target) = (1 << 24) | n.wrapping_shl(16);
                (11, target)
            }
            11 => {
                *sgr_color(style, target) |= n.wrapping_shl(8);
                (12, target)
            }
            12 => {
                *sgr_color(style, target) |= n;
                (0, target)
            }
            _ => {
                match num {
                    38 | 48 | 58 => return (1, num),
                    39 | 49 | 59 => *sgr_color(style, num - 1) = -1,
                    1 => style.attr |= SGR_BOLD,
                    2 => style.attr |= SGR_DIM,
                    3 => style.attr |= SGR_ITALIC,
                    4 if sep == Some(b':') => {
                        let (sub, _sep, next) = sgr_number(tail);
                        kernel_proof! { sgr_parse_exact(old(tail)@, sub, _sep, next@); }
                        *tail = next;
                        if sub == 0 {
                            style.attr &= !(SGR_UNDERLINE | SGR_UL_MASK);
                        } else {
                            let ul = if (2..=5).contains(&sub) { (sub - 1) as i32 } else { 0 };
                            style.attr = (style.attr & !SGR_UL_MASK) | (SGR_UNDERLINE | (ul << SGR_UL_SHIFT));
                        }
                    }
                    4 => style.attr |= SGR_UNDERLINE,
                    5 => style.attr |= SGR_BLINK,
                    7 => style.attr |= SGR_REVERSE,
                    9 => style.attr |= SGR_STRIKE,
                    22 => style.attr &= !(SGR_BOLD | SGR_DIM),
                    23 => style.attr &= !SGR_ITALIC,
                    24 => style.attr &= !(SGR_UNDERLINE | SGR_UL_MASK),
                    25 => style.attr &= !SGR_BLINK,
                    27 => style.attr &= !SGR_REVERSE,
                    29 => style.attr &= !SGR_STRIKE,
                    0 => *style = sgr_reset(),
                    30..=37 => style.fg = n - 30,
                    40..=47 => style.bg = n - 40,
                    90..=97 => style.fg = n - 82,
                    100..=107 => style.bg = n - 92,
                    _ => (),
                }
                (0, target)
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn sgr_style(code: &[u8], previous: SgrStyle) -> [out: SgrStyle]
    requires []
    ensures [out == sgr_fold(code@, previous, 0, 38, false)] {
        let mut rest = code;
        let mut style = previous;
        let mut mode = 0;
        let mut target = 38;
        let mut seen = false;
        kernel_while! {
            [!rest.is_empty()]
            invariant [valid_sgr_state(mode, target),
                sgr_fold(code@, previous, 0, 38, false) == sgr_fold(rest@, style, mode, target, seen),
            ]
            decreases [rest@.len()]
            {
                order_ghost! { let input = rest@ }
                order_ghost! { let before = style }
                let (num, sep, tail) = sgr_number(rest);
                rest = tail;
                kernel_proof! { sgr_parse_exact(input, num, sep, rest@); }
                if num == -1 {
                    kernel_proof! { sgr_fold_step(input, before, mode, target, seen); }
                    continue;
                }
                kernel_proof! { sgr_fold_step(input, before, mode, target, seen); }
                (mode, target) = sgr_step(&mut style, mode, target, num, sep, &mut rest);
                seen = true;
            }
        }
        kernel_proof! { reveal_with_fuel(sgr_fold, 1); }
        if !seen {
            style = sgr_reset();
        }
        if mode != 0 {
            *sgr_color(&mut style, target) = -1;
        }
        style
    }
}

order_structs! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ColoredSpan<S> {
        pub offset: [i32; 2],
        pub color: S,
    }
}

order_trait! {
    trait AnsiObserver<S> {
        spec []
        fn rune_count(&self, bytes: &[u8]) -> [n: usize]
        ensures [n == crate::lemmas_ptext::decoded_count(bytes@), n <= bytes@.len()];
        fn fragment(&mut self, bytes: &[u8], state: Option<&S>) -> [keep: bool]
        ensures [];
        fn transition(&self, code: &[u8], state: Option<&S>, newline: bool) -> [change: Option<(Option<S>, Option<S>)>]
        ensures [newline ==> change.is_some(), !newline && change.is_some() ==> change.unwrap().0.is_none()];
    }
}

verified_kernel! {
    #[inline]
    fn ansi_close<S: Sized>(offsets: &mut [ColoredSpan<S>], end: i32) -> [unit: ()]
    requires [0 < old(offsets)@.len(),
        ordered_spans(old(offsets)@, end as int),
    ]
    ensures [
        ordered_spans(final(offsets)@, end as int), final(offsets)@.len() == old(offsets)@.len(),
        final(offsets)@.last().offset@[1] == end,
        final(offsets)@.drop_last() == old(offsets)@.drop_last(),
        final(offsets)@.last().offset@[0] == old(offsets)@.last().offset@[0],
        final(offsets)@.last().color == old(offsets)@.last().color,
    ] {
        let last = offsets.len() - 1;
        offsets[last].offset[1] = end;
        kernel_proof! {
            assert(offsets@.drop_last() =~= old(offsets)@.drop_last());
            span_closed(old(offsets)@, offsets@, end as int);
        }
    }
}

verified_kernel! {
    #[inline]
    fn ansi_open<S: Sized>(offsets: &mut Vec<ColoredSpan<S>>, at: i32, color: S) -> [unit: ()]
    requires [at >= 0, ordered_spans(old(offsets)@, at as int)]
    ensures [ordered_spans(final(offsets)@, at as int),
        final(offsets)@ == old(offsets)@.push(ColoredSpan { offset: [at, at], color }),
    ] {
        offsets.push(ColoredSpan { offset: [at, at], color });
        kernel_proof! {
            assert(offsets@.drop_last() =~= old(offsets)@);
            span_opened(old(offsets)@, offsets@, at as int);
        }
    }
}

verified_kernel! {
    #[inline]
    fn ansi_take<M: OscTerminator, S: Clone, C: AnsiObserver<S>>(search: &mut M, observer: &mut C,
        text: &[u8], mut_state: Option<S>, output: &mut Vec<u8>, offsets: &mut Vec<ColoredSpan<S>>)
        -> [cap: Option<(bool, Option<S>)>]
    requires [text@.len() <= i32::MAX]
    ensures [match cap {
        None => final(output)@.len() == 0 && final(offsets)@.len() == 0,
        Some((owned, _)) => {
            let actual = if owned { final(output)@ } else { text@ };
            &&& (owned || final(output)@.len() == 0)
            &&& ansi_extracted(text@, actual, final(offsets)@)
        }
    }] {
        offsets.clear();
        output.clear();
        let mut state = mut_state;
        kernel_proof! { empty_spans(offsets@); }
        if let Some(s) = &state {
            ansi_open(offsets, 0, s.clone());
        }
        let mut owned = false;
        let mut rest = text;
        let mut count = 0;
        order_ghost! { let mut steps = Seq::<(int,int)>::empty() }
        kernel_proof! { ansi_initial(text@); }
        kernel_while! {
            [true]
            invariant [
                text@.len() <= i32::MAX, rest@.len() <= text@.len(),
                rest@ == text@.skip(trace_end(steps)),
                0 <= count <= trace_end(steps) <= text@.len(),
                count == trace_runes(text@, steps), ansi_trace(text@, steps),
                output@ == trace_bytes(text@, steps),
                !owned ==> steps.len() == 0 && output@.len() == 0,
                ordered_spans(offsets@, count as int),
                state.is_some() ==> offsets@.len() > 0 && offsets@.last().offset@[1] == offsets@.last().offset@[0],
            ]
            decreases [rest@.len()]
            {
                let Some((start, end)) = ansi_escape(search, rest) else {
                    observer.fragment(rest, state.as_ref());
                    if state.is_some() {
                        order_ghost! { let last = count as int }
                        count += observer.rune_count(rest) as i32;
                        kernel_proof! { widen_spans(offsets@, last, count as int); }
                        ansi_close(offsets.as_mut_slice(), count);
                    }
                    kernel_proof! {
                        if state.is_none() {
                            let tail = crate::lemmas_ptext::decoded_count(rest@);
                            decoded_nonnegative(rest@);
                            widen_spans(offsets@, count as int, count as int + tail);
                        }
                    }
                    if owned {
                        order_ghost! { let before = output@ }
                        output.extend_from_slice(rest);
                        kernel_proof! { append_copy(before, output@, rest@); }
                    }
                    kernel_proof! { extracted_witness(text@, if owned { Some(output@) } else { None }, offsets@, steps); }
                    return Some((owned, state));
                };
                let before = &rest[..start];
                if !observer.fragment(before, state.as_ref()) {
                    output.clear();
                    offsets.clear();
                    return None;
                }
                if !owned {
                    output.reserve(text.len());
                    owned = true;
                    kernel_proof! { ansi_initial(text@); assert(steps =~= Seq::<(int,int)>::empty()); }
                }
                order_ghost! { let old_buf = output@ }
                output.extend_from_slice(before);
                kernel_proof! { append_copy(old_buf, output@, before@); }
                order_ghost! { let old_count = count as int }
                count += observer.rune_count(before) as i32;
                kernel_proof! { widen_spans(offsets@, old_count, count as int); }
                let code = &rest[start..end];
                let newline = code.len() == 1 && code[0] == b'\n';
                order_ghost! { let raw = rest@ }
                order_ghost! { let copied = output@ }
                kernel_proof! {
                    assert(before@ =~= raw.take(start as int));
                    assert(newline == trace_newline(raw, start as int, end as int));
                }
                rest = &rest[end..];
                if let Some((marker, next)) = observer.transition(code, state.as_ref(), newline) {
                    if state.is_some() {
                        ansi_close(offsets.as_mut_slice(), count);
                    }
                    if newline {
                        output.push(b'\n');
                        count += 1;
                        kernel_proof! { widen_spans(offsets@, count as int - 1, count as int); }
                    }
                    if let Some(marker) = marker {
                        ansi_open(offsets, count, marker);
                    }
                    if let Some(next) = &next {
                        ansi_open(offsets, count, next.clone());
                    }
                    state = next;
                }
                kernel_proof! {
                    let from = trace_end(steps);
                    trace_step(text@, steps, raw, start as int, end as int);
                    assert(output@ =~= copied + if newline { seq![b'\n'] } else { Seq::empty() });
                    steps = steps.push((from + start, from + end));
                    assert(output@ =~= trace_bytes(text@, steps));
                }
            }
        }

    }
}

verified_kernel! {
    #[inline]
    fn ansi_strip<M: OscTerminator>(search: &mut M, text: &[u8]) -> [bytes: Option<Vec<u8>>]
    requires []
    ensures [ansi_stripped(text@, if bytes.is_some() { bytes.unwrap()@ } else { text@ })] {
        let mut rest = text;
        let mut output = Vec::new();
        let mut owned = false;
        order_ghost! { let mut steps = Seq::<(int,int)>::empty() }
        kernel_proof! { ansi_initial(text@); }
        kernel_while! {
            [true]
            invariant [
                ansi_trace(text@, steps), rest@ == text@.skip(trace_end(steps)),
                if owned { output@ == trace_bytes(text@, steps) }
                else { output@.len() == 0 && trace_bytes(text@, steps) == text@.take(trace_end(steps)) },
            ]
            decreases [rest@.len()]
            {
                let Some((start, end)) = ansi_escape(search, rest) else {
                    kernel_proof! { strip_complete(text@, steps); }
                    if owned {
                        order_ghost! { let before = output@ }
                        output.extend_from_slice(rest);
                        kernel_proof! { append_copy(before, output@, rest@); }
                        return Some(output);
                    }
                    kernel_proof! { assert(trace_bytes(text@, steps) + rest@ =~= text@); }
                    return None;
                };
                let newline = end - start == 1 && rest[start] == b'\n';
                order_ghost! { let raw = rest@ }
                order_ghost! { let from = trace_end(steps) }
                kernel_proof! { trace_step(text@, steps, raw, start as int, end as int); }
                if owned {
                    order_ghost! { let before = output@ }
                    output.extend_from_slice(&rest[..start]);
                    kernel_proof! { append_copy(before, output@, raw.take(start as int)); }
                    if newline { output.push(b'\n'); }
                } else if !newline {
                    // Keep borrowing on the no-escape and newline-only paths.
                    let prefix = text.len() - rest.len() + start;
                    output.reserve(text.len());
                    output.extend_from_slice(&text[..prefix]);
                    kernel_proof! {
                        append_copy(Seq::<u8>::empty(), output@, text@.take(prefix as int));
                        assert(output@ =~= trace_bytes(text@, steps) + raw.take(start as int));
                    }
                    owned = true;
                }
                rest = &rest[end..];
                kernel_proof! {
                    if owned {
                        assert(output@ =~= trace_bytes(text@, steps) + raw.take(start as int)
                            + if newline { seq![b'\n'] } else { Seq::empty() });
                    } else {
                        assert(trace_bytes(text@, steps) + raw.take(start as int) + seq![b'\n']
                            =~= text@.take(from + end));
                    }
                    steps = steps.push((from + start, from + end));
                }
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn trim_ascii_left(len: usize, width: i32, ellipsis: i32) -> [skip: usize]
    requires [ellipsis >= 0]
    ensures [
        skip <= len, len - skip == vstd::math::min(len as int, trim_budget(width, ellipsis)),
    ] {
        let limit = (width.max(0) - ellipsis).max(0) as u32;
        len.saturating_sub(limit as usize)
    }
}

verified_kernel! {
    #[inline]
    fn trim_right_prefix(runes: &[char], overflow: Option<usize>) -> [out: (&[char], bool)]
    requires [overflow.is_some() ==> overflow.unwrap() < runes@.len()]
    ensures [out.1 == overflow.is_some(),
        out.0@ == runes@.take(if overflow.is_some() { overflow.unwrap() as int } else { runes@.len() as int }),
    ] {
        if let Some(i) = overflow { (&runes[..i], true) } else { (runes, false) }
    }
}

verified_kernel! {
    #[inline]
    fn trim_drain(queue: &mut VecDeque<(usize, i32)>, adjusted: i32, trimmed: usize, limit: i32) -> [out: (i32, usize)]
    requires [
        trim_sizes(old(queue)@), adjusted as int - trim_width(old(queue)@) >= i32::MIN,
        trimmed as int + trim_len(old(queue)@) <= usize::MAX,
    ]
    ensures [
        trim_queue_cut(old(queue)@, final(queue)@, adjusted as int, trimmed as int, limit as int, out),
    ] {
        let mut width = adjusted;
        let mut skip = trimmed;
        kernel_proof! { trim_queue_start(old(queue)@, adjusted as int, trimmed as int, limit as int); }
        kernel_while! {
            [width > limit]
            invariant [
                trim_sizes(queue@), width as int - trim_width(queue@) >= i32::MIN,
                skip as int + trim_len(queue@) <= usize::MAX,
                trim_queue_progress(old(queue)@, queue@, adjusted as int, trimmed as int, limit as int, width as int, skip as int),
            ]
            decreases [queue@.len()]
            {
                order_ghost! { let before = queue@ }
                let Some((len, w)) = queue.pop_front() else {
                    return (width, skip);
                };
                kernel_proof! {
                    trim_queue_step(old(queue)@, before, adjusted as int, trimmed as int, limit as int, width as int, skip as int);
                    trim_nonnegative(queue@);
                    trim_sum_step(before);
                }
                width -= w;
                skip += len;
            }
        }
        (width, skip)
    }
}

verified_kernel! {
    #[inline]
    fn preview_axis(origin: i32, extent: i32, span: i32, first: bool, extra: bool) -> [bands: (i32, i32, i32)]
    requires [
        0 <= span, !first || !extra,
        i32::MIN <= extent as int - span,
        first ==> origin as int + span <= i32::MAX,
        !first ==> i32::MIN <= origin as int + extent - span
            && origin as int + extent - span + (if extra { 1int } else { 0int }) <= i32::MAX,
        extent as int - span + (if extra { 1int } else { 0int }) <= i32::MAX,
    ]
    ensures [
        bands.2 == extent as int - span + (if extra { 1int } else { 0int }),
        first ==> bands.1 == origin && bands.1 as int + span == bands.0,
        !first ==> bands.0 == origin && bands.0 as int + bands.2 == bands.1,
        // Includes the sticky scrollbar column only if the caller has actually
        // budgeted that column in the enclosing frame.
        forall|parent: int, bound: int| #[trigger] adjoining_bands(parent, bound,
            bands.0 as int, bands.2 as int, bands.1 as int, span as int) ==
            (parent <= origin && span <= extent as int + (if extra { 1int } else { 0int })
                && origin as int + extent + (if extra { 1int } else { 0int }) <= bound),
    ] {
        let remaining = extent - span + if extra { 1 } else { 0 };
        if first { (origin + span, origin, remaining) }
        else { (origin, origin + remaining, remaining) }
    }
}

verified_kernel! {
    #[inline]
    fn section_axis(origin: i32, extent: i32, near: i32, far: i32, cap: i32) -> [axis: (i32, i32)]
    requires [
        near >= 0, far >= 0, origin as int + near <= i32::MAX,
        extent as int - near - far >= i32::MIN,
    ]
    ensures [axis.0 == origin as int + near, axis.1 == vstd::math::min(cap as int, extent as int - near - far),
        // Tiny sections with fixed borders can have an inverted content
        // extent. Their bounds are not covered before renderer clipping.
        contained_axis(origin as int, origin as int + extent, axis.0 as int, axis.1 as int)
            == (cap >= 0 && near as int + far <= extent),
    ] {
        (origin + near, (extent - near - far).min(cap))
    }
}

verified_kernel! {
    #[inline]
    fn inline_slot(cursor: i32, lines: i32, on_top: bool) -> [placement: (i32, i32, i32)]
    requires [0 <= lines < i32::MAX, i32::MIN < cursor < i32::MAX,
        on_top ==> cursor as int + lines + 1 <= i32::MAX,
        !on_top ==> cursor as int - lines - 1 >= i32::MIN,
    ]
    ensures [
        lines == 0 ==> placement.2 == cursor,
        on_top ==> placement.0 == cursor && placement.1 as int == cursor + lines,
        !on_top ==> placement.0 as int + lines == cursor as int + 1 && placement.1 as int == cursor - lines,
        lines > 0 ==> if on_top {
            adjoining_bands(cursor as int, placement.2 as int, placement.0 as int, lines as int, placement.1 as int, 1)
                && placement.2 as int == placement.1 as int + 1
        } else {
            adjoining_bands(placement.2 as int + 1, cursor as int + 1, placement.0 as int, lines as int, placement.1 as int, 1)
                && placement.2 as int == placement.1 as int - 1
        },
    ] {
        if on_top {
            let divider = cursor + lines;
            (cursor, divider, if lines == 0 { cursor } else { divider + 1 })
        } else {
            let divider = cursor - lines;
            (divider + 1, divider, if lines == 0 { cursor } else { divider - 1 })
        }
    }
}

order_structs! {
    #[derive(Clone, Copy)]
    pub(crate) struct PageGeometry {
        pub(crate) count: i32,
        pub(crate) height: i32,
        pub(crate) gap: i32,
        pub(crate) scroll_off: i32,
    }
}

verified_kernel! {
    #[inline]
    fn wrapped_page_edge<M: ItemLineCounts>(measure: &mut M, offset: i32, geometry: PageGeometry,
        forward: bool) -> [edge: i32]
    requires [0 <= offset <= geometry.count, 0 <= geometry.height <= 65536, 0 <= geometry.gap <= 16383]
    ensures [-1 <= edge <= geometry.count, page_edge(offset as int, geometry, forward, edge as int)] {
        let mut edge = offset;
        let mut rows = 0i64;
        let count = geometry.count;
        let height = geometry.height;
        let direction = if forward { 1 } else { -1 };
        order_ghost! { let mut measured = Seq::<i32>::empty() }
        kernel_proof! { edge_start(measured, height as int); }
        kernel_while! {
            [0 <= edge && edge < count]
            invariant [
                0 <= offset <= count == geometry.count, 0 <= height == geometry.height <= 65536,
                0 <= geometry.gap <= 16383, -1 <= edge <= count,
                edge == offset as int + (if forward { measured.len() as int } else { -(measured.len() as int) }),
                direction == if forward { 1 } else { -1 },
                rows == page_rows(measured, 0, 1, measured.len() as int),
                0 <= rows, measured.len() == 0 && rows == 0 || rows < height,
                edge_prefix(measured, offset as int, geometry, forward),
            ]
            decreases [if forward { count as int - edge } else { edge as int + 1 }]
            {
                let (lines, _) = measure.lines(edge, height, count, geometry.gap);
                rows += i64::from(lines);
                kernel_proof! {
                    edge_step(measured, lines, offset as int, geometry, forward);
                    measured = measured.push(lines);
                }
                if rows >= i64::from(height) {
                    if !forward && rows > i64::from(height) {
                        edge += 1;
                    }
                    kernel_proof! { edge_stop(measured, offset as int, geometry, forward, edge as int); }
                    return edge;
                }
                edge += direction;
            }
        }
        kernel_proof! { edge_stop(measured, offset as int, geometry, forward, edge as int); }
        edge
    }
}

verified_kernel! {
    #[inline]
    fn wrapped_page_move<M: ItemLineCounts>(measure: &mut M, offset: i32, cursor: i32,
        geometry: PageGeometry, forward: bool, half: bool) -> [pos: (i32,i32)]
    requires [0 <= geometry.count, 0 <= geometry.height <= 65536, 0 <= geometry.gap <= 16383]
    ensures [
        0 <= pos.0 <= geometry.count, 0 <= pos.1 < vstd::math::max(1, geometry.count as int),
        geometry.height > 0 ==> pos.0 <= pos.1 && pos.1 as int - pos.0 < geometry.height,
        // After constraining the initial viewport, paging accepts one legal
        // item step before it tests crossing the measured page edge.
        geometry.height > 0 || cursor == cursor_at(cursor as int, geometry.count as int) ==> {
            let start = cursor_at(cursor as int, geometry.count as int);
            let delta = if forward { pos.1 as int - start } else { start - pos.1 as int };
            let room = if forward { vstd::math::max(0, geometry.count as int - 1) - start } else { start };
            0 <= delta <= vstd::math::max(1, if half { geometry.height as int / 2 } else { geometry.height as int - 1 })
                && (room == 0 ==> delta == 0) && (room > 0 ==> delta > 0)
        },
    ] {
        let count = geometry.count;
        let height = geometry.height;
        let gap = geometry.gap;
        let margin = geometry.scroll_off;
        let (mut offset, mut cy) = constrain_list(measure, offset, cursor, count, height, gap, margin, true);
        order_ghost! { let initial = cy as int }
        order_ghost! { let valid_start = initial == cursor_at(cursor as int, count as int) }
        let edge = wrapped_page_edge(measure, offset, geometry, forward);
        let steps = list_page_steps(height, half);
        let direction = if forward { 1 } else { -1 };
        verified_for! {
            i in 0..steps, iter,
            invariant [
                0 <= count == geometry.count, 0 <= height == geometry.height <= 65536,
                0 <= gap <= 16383, 0 <= offset <= count,
                valid_start || iter.index() > 0 ==> 0 <= cy < vstd::math::max(1, count as int),
                height > 0 ==> offset <= cy && cy as int - offset < height,
                initial == (if height == 0 { cursor as int } else { cursor_at(cursor as int, count as int) }),
                valid_start == (initial == cursor_at(cursor as int, count as int)),
                direction == if forward { 1 } else { -1 },
                0 < steps == vstd::math::max(1, if half { height as int / 2 } else { height as int - 1 }),
                valid_start ==> cy as int == initial + (if forward { iter.index() } else { -iter.index() }),
            ] {
                let dest = list_set(i64::from(cy) + i64::from(direction), count).0;
                let (next_offset, next_cy) = constrain_list(measure, offset, dest, count, height, gap, margin, true);
                if cy == next_cy {
                    return (next_offset, cy);
                }
                if i > 0 && (if forward { next_offset > edge } else { next_offset < edge }) {
                    return (offset, cy);
                }
                offset = next_offset;
                cy = next_cy;
            }
        }
        (offset, cy)
    }
}

verified_kernel! {
    #[inline]
    fn query_put(text: &mut Vec<char>, insert: &str, at: usize) -> [cx: usize]
    requires [at <= old(text)@.len(), old(text)@.len() + insert@.len() <= usize::MAX]
    ensures [cx == at as int + insert@.len(), cx <= final(text)@.len(),
        final(text)@ == old(text)@.take(at as int) + insert@ + old(text)@.skip(at as int),
    ] {
        let count = insert.chars().count();
        if count == 0 {
            kernel_proof! { assert(old(text)@ =~= old(text)@.take(at as int) + insert@ + old(text)@.skip(at as int)); }
            return at;
        }
        let end = text.len();
        let next = at + count;
        text.resize(end + count, '\0');
        text.copy_within(at..end, next);
        verified_for! {
            (i, ch) in insert.chars().enumerate(), iter,
            invariant [
                count == insert@.len(),
                text@.len() == end as int + count, next == at as int + count, end == old(text)@.len(),
                at as int + iter.index() <= next <= text@.len(),
                text@.take(at as int + iter.index()) == old(text)@.take(at as int) + insert@.take(iter.index()),
                text@.skip(next as int) == old(text)@.skip(at as int),
            ] {
                kernel_proof! { assert(i == iter.index() && ch == insert@[iter.index()]); }
                let pos = at + i;
                order_ghost! { let before = text@ }
                text[pos] = ch;
                kernel_proof! {
                    assert(text@.take(pos as int + 1) =~= before.take(pos as int).push(ch));
                    assert(insert@.take(iter.index() + 1) =~= insert@.take(iter.index()).push(ch));
                    assert(text@.take(pos as int + 1) =~= old(text)@.take(at as int) + insert@.take(iter.index() + 1));
                    assert(text@.skip(next as int) =~= old(text)@.skip(at as int));
                }
            }
        }
        kernel_proof! {
            assert(insert@.take(insert@.len() as int) =~= insert@);
            assert(text@ =~= old(text)@.take(at as int) + insert@ + old(text)@.skip(at as int));
        }
        next
    }
}

order_trait! {
    trait RecordRanges {
        spec [spec fn slots(&self) -> Seq<(usize, usize)>; spec fn limit(&self) -> usize;]
        fn emit(&mut self, begin: usize, end: usize) -> [unit: ()]
        requires [begin <= end < old(self).limit()]
        ensures [final(self).limit() == old(self).limit(), final(self).slots() == old(self).slots().push((begin, end))];
    }
}

verified_kernel! {
    #[inline]
    fn dispatch_records<S: RecordRanges, E: FieldOffsets>(sink: &mut S, ends: &mut E) -> [unit: ()]
    requires [old(sink).slots().len() == 0, strict_ends(old(ends).ends(), old(sink).limit() as int)]
    ensures [
        final(sink).limit() == old(sink).limit(), final(ends).ends().len() == 0,
        final(sink).slots() == record_ranges(old(ends).ends()),
    ] {
        let mut start = 0;
        kernel_proof! { records_start(old(ends).ends(), sink.slots()); }
        kernel_while! {
            [true]
            invariant [
                sink.limit() == old(sink).limit(), strict_ends(old(ends).ends(), sink.limit() as int),
                record_frontier(old(ends).ends(), ends.ends(), sink.slots(), start as int),
            ]
            decreases [ends.ends().len()]
            {
                let Some(end) = ends.next_end() else {
                    kernel_proof! { assert(old(ends).ends().take(sink.slots().len() as int) =~= old(ends).ends()); }
                    return;
                };
                order_ghost! { let before = sink.slots() }
                sink.emit(start, end);
                start = end + 1;
                kernel_proof! {
                    assert(sink.slots().drop_last() =~= before);
                    records_advance(old(ends).ends(), ends.ends(), sink.slots(), start as int);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;

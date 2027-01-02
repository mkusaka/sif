use vstd::prelude::*;

verus! {
use crate::scans::CharClass;

pub(crate) open spec fn scheme_config(name: Seq<u8>, windows: bool) -> Option<(i16, i16, CharClass, Seq<u8>)> {
    use crate::matching::{BONUS_BOUNDARY, MAX_BONUS};
    let standard = seq![b'/', b',', b':', b';', b'|'];
    if name.len() == 7 && name[0] == b'd' && name[1] == b'e' && name[2] == b'f'
        && name[3] == b'a' && name[4] == b'u' && name[5] == b'l' && name[6] == b't' {
        Some((MAX_BONUS, (BONUS_BOUNDARY + 1) as i16, CharClass::White, standard))
    } else if name.len() == 4 && name[0] == b'p' && name[1] == b'a' && name[2] == b't' && name[3] == b'h' {
        Some((BONUS_BOUNDARY, (BONUS_BOUNDARY + 1) as i16, CharClass::Delimiter,
            if windows { seq![b'/', b'\\'] } else { seq![b'/'] }))
    } else if name.len() == 7 && name[0] == b'h' && name[1] == b'i' && name[2] == b's'
        && name[3] == b't' && name[4] == b'o' && name[5] == b'r' && name[6] == b'y' {
        Some((BONUS_BOUNDARY, BONUS_BOUNDARY, CharClass::White, standard))
    } else { None }
}

pub(crate) open spec fn ascii_class(ds: Seq<u8>, b: u8) -> CharClass {
    if b'a' <= b <= b'z' { CharClass::Lower }
    else if b'A' <= b <= b'Z' { CharClass::Upper }
    else if b'0' <= b <= b'9' { CharClass::Number }
    else if b == b' ' || b'\t' <= b <= b'\r' { CharClass::White }
    else if ds.contains(b) { CharClass::Delimiter }
    else { CharClass::NonWord }
}

use crate::class::{BLOCK_WIDTH, ClassRange};
use crate::lemmas_ptext::disjoint_ranges;

pub open spec fn ranges_before<A, B>(table: Seq<(u32, u32, A, B)>, at: int, cp: int) -> bool {
    forall|i: int| 0 <= i < at ==> (#[trigger] table[i]).1 < cp
}

pub open spec fn range_gap<A, B>(table: Seq<(u32, u32, A, B)>, lo: int, end: int) -> bool {
    forall|i: int| 0 <= i < table.len() ==> (#[trigger] table[i]).1 < lo || end <= table[i].0
}

// The cursor skips precisely an initial run of ranges ending below `lo`.
pub proof fn gap_after_cursor<A, B>(table: Seq<(u32, u32, A, B)>, at: int, lo: int, end: int)
    requires disjoint_ranges(table), 0 <= at <= table.len(), ranges_before(table, at, lo),
        at < table.len() ==> end <= table[at].0,
    ensures range_gap(table, lo, end),
{
    assert forall|i: int| 0 <= i < table.len() implies (#[trigger] table[i]).1 < lo || end <= table[i].0 by {
        if i > at { assert(table[at].0 <= table[at].1 < table[i].0); }
    }
}

pub open spec fn category_entry(range: ClassRange, cp: int) -> CharClass {
    if (cp - range.0) % 2 == 0 { range.2 } else { range.3 }
}

pub open spec fn category_answer(table: Seq<ClassRange>, cp: int, class: Option<CharClass>) -> bool {
    &&& class.is_some() ==> exists|i: int| 0 <= i < table.len() && (#[trigger] table[i]).0 <= cp <= table[i].1
    &&& forall|i: int| 0 <= i < table.len() && (#[trigger] table[i]).0 <= cp <= table[i].1 ==>
        class == Some(category_entry(table[i], cp))
}

pub proof fn class_in_gap(table: Seq<ClassRange>, lo: int, end: int, cp: int)
    requires range_gap(table, lo, end), lo <= cp < end,
    ensures category_answer(table, cp, None),
{
}

pub proof fn class_in_range(table: Seq<ClassRange>, at: int, cp: int)
    requires disjoint_ranges(table), 0 <= at < table.len(), table[at].0 <= cp <= table[at].1,
    ensures category_answer(table, cp, Some(category_entry(table[at], cp))),
{
    assert(exists|i: int| 0 <= i < table.len() && (#[trigger] table[i]).0 <= cp <= table[i].1) by {
        assert(table[at].0 <= cp <= table[at].1);
    }
    assert forall|i: int| 0 <= i < table.len() && (#[trigger] table[i]).0 <= cp <= table[i].1 implies i == at by {
        if i < at { assert(table[i].1 < table[at].0); }
        if at < i { assert(table[at].1 < table[i].0); }
    }
}

pub(crate) open spec fn block_category(table: Seq<ClassRange>, block: int, cached: Option<Option<CharClass>>) -> bool {
    cached.is_some() ==> forall|cp: int| block * BLOCK_WIDTH <= cp < (block + 1) * BLOCK_WIDTH ==>
        #[trigger] category_answer(table, cp, cached.unwrap())
}

pub open spec fn case_answer(table: Seq<(u32, u32, i32, i32)>, c: char, lower: bool, result: char) -> bool {
    let cp = c as int;
    &&& (forall|i: int| 0 <= i < table.len() ==> !((#[trigger] table[i]).0 <= cp <= table[i].1)) ==> result == c
    &&& forall|i: int| 0 <= i < table.len() && (#[trigger] table[i]).0 <= cp <= table[i].1 ==>
        result as int == case_target(table[i], cp, lower)
}

pub open spec fn scalar(cp: int) -> bool {
    0 <= cp <= 0x10ffff && !(0xd800 <= cp <= 0xdfff)
}

pub open spec fn case_target(entry: (u32, u32, i32, i32), cp: int, lower: bool) -> int {
    let d = (if lower { entry.3 } else { entry.2 }) as int;
    if d == 0x110000 { cp - (cp - entry.0) % 2 + if lower { 1int } else { 0int } }
    else { cp + d }
}

pub open spec fn case_range_valid(entry: (u32, u32, i32, i32), cp: int, lower: bool) -> bool {
    entry.0 <= cp <= entry.1 ==> scalar(case_target(entry, cp, lower))
}

pub open spec fn case_table_valid(table: Seq<(u32, u32, i32, i32)>) -> bool {
    forall|i: int, cp: int, lower: bool| 0 <= i < table.len() ==>
        #[trigger] case_range_valid(table[i], cp, lower)
}

pub open spec fn lowercase_mapping(entry: (u32, u32, u32, i32), cp: int) -> int {
    if (cp - entry.0) % entry.2 as int == 0 { cp + entry.3 } else { cp }
}

pub open spec fn lowercase_mapping_valid(entry: (u32, u32, u32, i32), cp: int) -> bool {
    entry.0 <= cp <= entry.1 && scalar(cp) ==> entry.2 > 0 && scalar(lowercase_mapping(entry, cp))
}

pub open spec fn lowercase_table_valid(table: &[(u32, u32, u32, i32)]) -> bool {
    forall|i: int, cp: int| 0 <= i < table.len() ==> #[trigger] lowercase_mapping_valid(table@[i], cp)
}

use crate::glyph::{Prop, State};

pub(crate) open spec fn start_state(p: Prop) -> State {
    match p {
        Prop::Cr => State::Cr,
        Prop::Lf | Prop::Control => State::ControlLf,
        Prop::L => State::L,
        Prop::V | Prop::Lv => State::LvV,
        Prop::T | Prop::Lvt => State::LvtT,
        Prop::Prepend => State::Prepend,
        Prop::ExtendedPictographic => State::Pictographic,
        Prop::RegionalIndicator => State::RiOdd,
        _ => State::Any,
    }
}

// A boundary is the absence of a GB3, GB6–9b, GB11 or GB12/13 join,
// with controls taking priority except in CRLF (GB4/5).
pub(crate) open spec fn joined_state(s: State, p: Prop) -> Option<State> {
    if s == State::Cr && p == Prop::Lf { Some(State::ControlLf) }
    else if s == State::Cr || s == State::ControlLf || p == Prop::Cr || p == Prop::Lf || p == Prop::Control { None }
    else if (s == State::L && (p == Prop::L || p == Prop::V || p == Prop::Lv || p == Prop::Lvt))
        || (s == State::LvV && p == Prop::V) || ((s == State::LvV || s == State::LvtT) && p == Prop::T) {
        Some(start_state(p))
    } else if s == State::Pictographic && p == Prop::Extend { Some(State::Pictographic) }
    else if s == State::Pictographic && p == Prop::Zwj { Some(State::PictographicZwj) }
    else if p == Prop::Extend || p == Prop::Zwj || p == Prop::SpacingMark { Some(State::Any) }
    else if s == State::Prepend || (s == State::PictographicZwj && p == Prop::ExtendedPictographic) { Some(start_state(p)) }
    else if s == State::RiOdd && p == Prop::RegionalIndicator { Some(State::RiEven) }
    else { None }
}

pub open spec fn prop_id(entry: u32) -> u8 { ((entry >> 3u32) & 15u32) as u8 }
pub open spec fn raw_width(entry: u32) -> u8 { (entry & 7u32) as u8 }

pub open spec fn valid_width_table(runs: &[u32]) -> bool {
    &&& runs.len() > 0
    &&& runs@[0] >> 7u32 == 128
    &&& crate::lemmas_util::ordered_width_runs(runs)
    &&& forall|i: int| 0 <= i < runs.len() ==> prop_id(#[trigger] runs@[i]) < 15 && raw_width(runs@[i]) <= 5
}

pub open spec fn width_run_at(runs: Seq<u32>, cp: u32, i: int) -> bool {
    0 <= i < runs.len() && (runs[i] >> 7u32) <= cp
        && (i + 1 == runs.len() || cp < (runs[i + 1] >> 7u32))
}

pub closed spec fn glyph_run(runs: Seq<u32>, cp: u32) -> int {
    choose|i: int| #[trigger] width_run_at(runs, cp, i)
}

pub proof fn glyph_run_selected(runs: Seq<u32>, cp: u32, selected: int)
    requires width_run_at(runs, cp, selected)
    ensures width_run_at(runs, cp, glyph_run(runs, cp))
{
    assert(exists|i: int| #[trigger] width_run_at(runs, cp, i)) by { assert(width_run_at(runs, cp, selected)); }
}

pub(crate) open spec fn glyph_info(runs: Seq<u32>, c: char, ambiguous: i32) -> (Prop, i32) {
    let cp = c as u32;
    if cp < 128 {
        if c == '\r' { (Prop::Cr, 0) }
        else if c == '\n' { (Prop::Lf, 0) }
        else if cp < 32 || cp == 127 { (Prop::Control, 0) }
        else { (Prop::Any, 1) }
    } else if 0xac00 <= cp <= 0xd7a3 {
        (if (cp as int - 0xac00) % 28 == 0 { Prop::Lv } else { Prop::Lvt }, 2)
    } else {
        let r = runs[glyph_run(runs, cp)];
        (crate::glyph::ALL_PROPS@[prop_id(r) as int], if raw_width(r) == 5 { ambiguous } else { raw_width(r) as i32 })
    }
}

pub open spec fn add_cells(a: i32, b: i32) -> i32 {
    let n = a as int + b;
    (if n > i32::MAX { n - 0x1_0000_0000 } else if n < i32::MIN { n + 0x1_0000_0000 } else { n }) as i32
}

pub(crate) open spec fn join_width(first: Prop, c: char, total: i32, cells: i32) -> i32 {
    if first == Prop::ExtendedPictographic && c == '\u{fe0e}' { 1 }
    else if first == Prop::ExtendedPictographic && c == '\u{fe0f}' { 2 }
    else if first == Prop::ExtendedPictographic || first == Prop::RegionalIndicator || first == Prop::L { total }
    else { add_cells(total, cells) }
}

use crate::glyph::Cluster;

pub(crate) open spec fn cluster_initial(runs: Seq<u32>, c: char, ambiguous: i32) -> Cluster {
    let (prop, width) = glyph_info(runs, c, ambiguous);
    Cluster { first: prop, state: start_state(prop), width }
}

pub(crate) open spec fn cluster_join(runs: Seq<u32>, current: Cluster, c: char, ambiguous: i32) -> Option<Cluster> {
    let (prop, width) = glyph_info(runs, c, ambiguous);
    match joined_state(current.state, prop) {
        Some(state) => Some(Cluster { first: current.first, state, width: join_width(current.first, c, current.width, width) }),
        None => None,
    }
}

pub open spec fn decode_head(input: Seq<u8>) -> char {
    if vstd::utf8::valid_first_scalar(input) { vstd::utf8::decode_first_scalar(input) as char }
    else { '\u{fffd}' }
}

pub(crate) open spec fn rune_tail(runs: Seq<u32>, s: Seq<char>, init: Cluster, ambiguous: i32) -> (int, i32, Cluster)
    decreases s.len(),
{
    if s.len() == 0 { (0, init.width, init) }
    else {
        match cluster_join(runs, init, s[0], ambiguous) {
            None => (0, init.width, cluster_initial(runs, s[0], ambiguous)),
            Some(next) => {
                let (n, width, end) = rune_tail(runs, s.skip(1), next, ambiguous);
                (1 + n, width, end)
            },
        }
    }
}

pub(crate) open spec fn byte_tail(runs: Seq<u32>, s: Seq<u8>, init: Cluster, ambiguous: i32) -> (int, i32, Cluster)
    decreases s.len(),
{
    let n = crate::lemmas_ptext::scalar_step(s);
    if !(0 < n <= s.len()) { (0, init.width, init) }
    else {
        let ch = decode_head(s);
        match cluster_join(runs, init, ch, ambiguous) {
            None => (0, init.width, cluster_initial(runs, ch, ambiguous)),
            Some(next) => {
                let (used, width, end) = byte_tail(runs, s.skip(n), next, ambiguous);
                (n + used, width, end)
            },
        }
    }
}

pub(crate) open spec fn first_byte_cluster(runs: Seq<u32>, s: Seq<u8>, ambiguous: i32) -> (int, i32) {
    if s.len() == 0 { (0, 0) }
    else {
        let first = crate::lemmas_ptext::scalar_step(s);
        let (rest, width, _) = byte_tail(runs, s.skip(first), cluster_initial(runs, decode_head(s), ambiguous), ambiguous);
        (first + rest, width)
    }
}

pub proof fn ascii_head(s: Seq<u8>)
    requires s.len() > 0, s[0] < 128,
    ensures crate::lemmas_ptext::scalar_step(s) == 1, decode_head(s) == s[0] as char,
{
    crate::lemmas_ptext::utf8_prefix(s);
    let b = s[0];
    assert(b & 0x7fu8 == b) by (bit_vector) requires b < 128;
}

pub(crate) proof fn ascii_cluster(runs: Seq<u32>, s: Seq<u8>, ambiguous: i32)
    requires s.len() > 0, s[0] < 128, s.len() > 1 ==> s[1] < 128,
    ensures first_byte_cluster(runs, s, ambiguous) == (
        if s.len() > 1 && s[0] == 13 && s[1] == 10 { 2int } else { 1int },
        if s[0] < 32 || s[0] == 127 { 0i32 } else { 1i32 },
    ),
{
    ascii_head(s);
    reveal_with_fuel(byte_tail, 2);
    if s.len() > 1 {
        ascii_head(s.skip(1));
        if s[0] == 13 && s[1] == 10 {
            let tail = s.skip(1).skip(1);
            let init = cluster_initial(runs, decode_head(s), ambiguous);
            let next = cluster_join(runs, init, '\n', ambiguous).unwrap();
            assert(next.state == State::ControlLf);
            assert(next.width == 0);
            assert(byte_tail(runs, tail, next, ambiguous).0 == 0);
        }
    }
}

pub proof fn scalar_step_bounds(s: Seq<u8>)
    ensures if s.len() == 0 { crate::lemmas_ptext::scalar_step(s) == 0 }
        else { 1 <= crate::lemmas_ptext::scalar_step(s) <= s.len() },
{
    if s.len() != 0 { crate::lemmas_ptext::utf8_prefix(s); }
}

pub open spec fn go_scalars(s: Seq<u8>) -> Seq<char>
    decreases s.len(),
{
    let n = crate::lemmas_ptext::scalar_step(s);
    if !(0 < n <= s.len()) { Seq::empty() }
    else { seq![decode_head(s)] + go_scalars(s.skip(n)) }
}

pub(crate) proof fn byte_rune_tail_agree(runs: Seq<u32>, s: Seq<u8>, init: Cluster, a: i32)
    ensures
        byte_tail(runs, s, init, a).0 == crate::lemmas_ptext::go_prefix_offset(s, rune_tail(runs, go_scalars(s), init, a).0),
        byte_tail(runs, s, init, a).1 == rune_tail(runs, go_scalars(s), init, a).1,
        byte_tail(runs, s, init, a).2 == rune_tail(runs, go_scalars(s), init, a).2,
        0 <= rune_tail(runs, go_scalars(s), init, a).0 <= go_scalars(s).len(),
    decreases s.len(),
{
    use crate::lemmas_ptext::*;
    scalar_step_bounds(s);
    let tail = s.skip(scalar_step(s));
    reveal_with_fuel(go_scalars, 2);
    reveal_with_fuel(byte_tail, 2);
    reveal_with_fuel(rune_tail, 2);
    if s.len() > 0 {
        assert(go_scalars(s).skip(1) =~= go_scalars(tail));
        if let Some(next) = cluster_join(runs, init, decode_head(s), a) {
            byte_rune_tail_agree(runs, tail, next, a);
        }
    }
}

pub(crate) proof fn byte_rune_cluster_agree(runs: Seq<u32>, s: Seq<u8>, a: i32)
    requires s.len() > 0,
    ensures {
        let (used, cells) = first_byte_cluster(runs, s, a);
        let r = go_scalars(s);
        let (n, width, _) = rune_tail(runs, r.skip(1), cluster_initial(runs, r[0], a), a);
        1 <= n + 1 <= r.len() && used == crate::lemmas_ptext::go_prefix_offset(s, n + 1) && width == cells
    },
{
    use crate::lemmas_ptext::*;
    scalar_step_bounds(s);
    let tail = s.skip(scalar_step(s));
    assert(go_scalars(s).skip(1) =~= go_scalars(tail));
    byte_rune_tail_agree(runs, tail, cluster_initial(runs, decode_head(s), a), a);
}

pub(crate) proof fn byte_tail_bounds(runs: Seq<u32>, s: Seq<u8>, init: Cluster, a: i32)
    ensures 0 <= byte_tail(runs, s, init, a).0 <= s.len(),
    decreases s.len(),
{
    use crate::lemmas_ptext::scalar_step;
    scalar_step_bounds(s);
    if s.len() > 0 {
        if let Some(next) = cluster_join(runs, init, decode_head(s), a) {
            byte_tail_bounds(runs, s.skip(scalar_step(s)), next, a);
        }
    }
}

pub proof fn decoded_split(s: Seq<u8>, count: int)
    requires 0 <= count <= go_scalars(s).len(),
    ensures {
        let end = crate::lemmas_ptext::go_prefix_offset(s, count);
        go_scalars(s) == go_scalars(s.take(end)) + go_scalars(s.skip(end))
            && go_scalars(s.take(end)).len() == count
    },
    decreases count,
{
    use crate::lemmas_ptext::*;
    decoded_prefix(s, count);
    if count == 0 {
        assert(s.skip(0) =~= s);
        assert(go_scalars(s.take(0)) =~= Seq::<char>::empty());
    } else {
        scalar_step_bounds(s);
        let n = scalar_step(s);
        let tail = s.skip(n);
        let end = go_prefix_offset(s, count);
        assert(end == n + go_prefix_offset(tail, count - 1));
        decoded_prefix(tail, count - 1);
        decoded_split(tail, count - 1);
        assert(tail.skip(end - n) =~= s.skip(end));
        assert(go_scalars(tail) == go_scalars(s).skip(1)) by { assert(go_scalars(tail) =~= go_scalars(s).skip(1)); }
        assert(go_scalars(s).skip(count) =~= go_scalars(tail).skip(count - 1));
        assert(go_scalars(tail).skip(count - 1) =~= go_scalars(s.skip(end)));
        assert(go_scalars(s) =~= go_scalars(s).take(count) + go_scalars(s).skip(count));
    }
}

pub(crate) proof fn cluster_partitions(runs: Seq<u32>, s: Seq<u8>, a: i32)
    requires s.len() > 0,
    ensures {
        let (end, raw) = first_byte_cluster(runs, s, a);
        &&& 0 < end <= s.len()
        &&& go_scalars(s) == go_scalars(s.take(end)) + go_scalars(s.skip(end))
        &&& go_scalars(s.take(end)).len() > 0
    },
{
    use crate::lemmas_ptext::*;
    let n = scalar_step(s);
    scalar_step_bounds(s);
    byte_tail_bounds(runs, s.skip(n), cluster_initial(runs, decode_head(s), a), a);
    byte_rune_cluster_agree(runs, s, a);
    let r = go_scalars(s);
    let count = 1 + rune_tail(runs, r.skip(1), cluster_initial(runs, r[0], a), a).0;
    decoded_split(s, count);
}

pub open spec fn line_cells(s: Seq<u8>, cells: i32, newlines: bool) -> i32 {
    if newlines && s.len() == 2 && s[0] == b'\r' && s[1] == b'\n' { 2 }
    else if newlines && s.len() == 1 && (s[0] == b'\r' || s[0] == b'\n') { 1 }
    else { cells }
}

pub(crate) open spec fn string_cells(runs: Seq<u32>, s: Seq<u8>, a: i32, newlines: bool, prefix: i32) -> i32
    decreases s.len(),
{
    let (n, width) = first_byte_cluster(runs, s, a);
    if 0 < n <= s.len() {
        string_cells(runs, s.skip(n), a, newlines, add_cells(prefix, line_cells(s.take(n), width, newlines)))
    } else { prefix }
}

pub open spec fn ascii_cell(b: u8, newlines: bool) -> i32 {
    if (b >= 32 && b != 127) || (newlines && (b == 13 || b == 10)) { 1 } else { 0 }
}

pub(crate) proof fn ascii_string_step(runs: Seq<u32>, s: Seq<u8>, a: i32, newlines: bool, prefix: i32)
    requires s.len() > 0, s[0] < 128, s.len() > 1 ==> s[1] < 128,
    ensures string_cells(runs, s, a, newlines, prefix) ==
        string_cells(runs, s.skip(1), a, newlines, add_cells(prefix, ascii_cell(s[0], newlines))),
{
    ascii_cluster(runs, s, a);
    reveal_with_fuel(string_cells, 2);
    if s.len() > 1 && s[0] == 13 && s[1] == 10 {
        if s.len() > 2 { assert(s.skip(1)[1] == s[2]); }
        // On an entirely ASCII suffix the LF is a singleton. In the only
        // remaining case (a non-ASCII lookahead), GB4 gives the same result.
        ascii_head(s.skip(1));
        reveal_with_fuel(byte_tail, 2);
        scalar_step_bounds(s.skip(2));
        assert(s.skip(1).skip(1) =~= s.skip(2));
        assert(first_byte_cluster(runs, s.skip(1), a) == (1int, 0i32));
        assert(s.take(2) =~= seq![13u8, 10]);
        assert(s.skip(1).take(1) =~= seq![10u8]);
        assert(add_cells(add_cells(prefix, ascii_cell(13, newlines)), ascii_cell(10, newlines)) ==
            add_cells(prefix, if newlines { 2i32 } else { 0i32 }));
    } else {
        let (n, width) = first_byte_cluster(runs, s, a);
        assert(n == 1);
        assert(s.take(1) =~= seq![s[0]]);
        assert(line_cells(s.take(1), width, newlines) == ascii_cell(s[0], newlines));
    }
}

pub open spec fn nibble(b: u8) -> Option<i32> {
    let n = b as int;
    if 48 <= n <= 57 { Some((n - 48) as i32) }
    else if 65 <= n <= 70 { Some((n - 55) as i32) }
    else if 97 <= n <= 102 { Some((n - 87) as i32) }
    else { None }
}

pub open spec fn hex_component(a: u8, b: u8) -> int {
    if let Some(low) = nibble(b) {
        if a == 43 { low as int }
        else if a == 45 { -(low as int) }
        else if let Some(high) = nibble(a) { high as int * 16 + low }
        else { 0 }
    } else { 0 }
}

pub(crate) open spec fn sgr_value(color: i32, primary: i32) -> crate::event::SgrColor {
    use crate::event::SgrColor::*;
    let c = color as int;
    let p = primary as int;
    if color > 0 && color & 0x1000000i32 != 0 {
        Rgb((c / 65536 % 256) as i32, (c / 256 % 256) as i32, (c % 256) as i32)
    } else if !(0 <= c < 256) { Unset }
    else if p == 58 || c >= 16 { Indexed(color) }
    else if c < 8 { Direct((c + p - 8) as i32) }
    else { Direct((c - 8 + p + 52) as i32) }
}

pub open spec fn byte_at(input: Seq<u8>, at: int) -> u8 {
    if 0 <= at < input.len() { input[at] } else { 0 }
}

pub open spec fn meta_index(c: u8) -> Option<usize> {
    // xterm's decimal 10–16 aliases for Meta, with optional Shift/Ctrl.
    if c == b'1' { Some(2) }
    else if c == b'0' || c == b'2' { Some(3) }
    else if c == b'3' || c == b'5' { Some(6) }
    else if c == b'4' || c == b'6' { Some(7) }
    else { None }
}

pub(crate) open spec fn navigation(c: u8, m: int) -> crate::event::EventType {
    use crate::event::EventType::*;
    let key = if c == b'H' { 4int } else if c == b'F' { 5int } else { c as int - b'A' };
    if !(b'A' <= c <= b'D' || c == b'H' || c == b'F') { Invalid }
    else {
        let table = seq![
            seq![Up, Down, Right, Left, Home, End],
            seq![ShiftUp, ShiftDown, ShiftRight, ShiftLeft, ShiftHome, ShiftEnd],
            seq![AltUp, AltDown, AltRight, AltLeft, AltHome, AltEnd],
            seq![AltShiftUp, AltShiftDown, AltShiftRight, AltShiftLeft, AltShiftHome, AltShiftEnd],
            seq![CtrlUp, CtrlDown, CtrlRight, CtrlLeft, CtrlHome, CtrlEnd],
            seq![CtrlShiftUp, CtrlShiftDown, CtrlShiftRight, CtrlShiftLeft, CtrlShiftHome, CtrlShiftEnd],
            seq![CtrlAltUp, CtrlAltDown, CtrlAltRight, CtrlAltLeft, CtrlAltHome, CtrlAltEnd],
            seq![CtrlAltShiftUp, CtrlAltShiftDown, CtrlAltShiftRight, CtrlAltShiftLeft, CtrlAltShiftHome, CtrlAltShiftEnd],
        ];
        table[m][key]
    }
}

pub open spec fn escape_prefix(s: Seq<u8>) -> int {
    if s.len() > 2 && s[1] == 27 { 1 } else { 0 }
}

pub(crate) open spec fn short_escape(lead: u8, m: int) -> Option<crate::event::EventType> {
    use crate::event::EventType::*;
    if b'A' <= lead <= b'D' { Some(navigation(lead, m)) }
    else if b'P' <= lead <= b'S' { Some(seq![F1, F2, F3, F4][lead as int - b'P']) }
    else { match lead { b'F' => Some(End), b'H' => Some(Home), b'Z' => Some(ShiftTab), b'<' => Some(Mouse), _ => None } }
}

pub open spec fn modifier_index(c: u8) -> Option<usize> {
    if b'1' <= c <= b'8' { Some((c as int - b'1') as usize) }
    else if c == b'9' { Some(2) } else { None }
}

pub open spec fn supported_csi_frame(s: Seq<u8>) -> bool {
    crate::lemmas_pterm::all_csi_parameters(s, s.len() as int)
        || exists|i: int| 2 <= i < s.len() && #[trigger] crate::lemmas_pterm::csi_final(s, i)
            && crate::lemmas_pterm::all_csi_parameters(s, i)
}

pub(crate) open spec fn editing_key(k: u8, modifier: int) -> crate::event::EventType {
    use crate::event::EventType::*;
    let row = if k == b'3' { seq![Delete, ShiftDelete, AltDelete, AltShiftDelete, CtrlDelete,
        CtrlShiftDelete, CtrlAltDelete, CtrlAltShiftDelete] }
    else if k == b'5' { seq![PageUp, ShiftPageUp, AltPageUp, AltShiftPageUp, CtrlPageUp,
        CtrlShiftPageUp, CtrlAltPageUp, CtrlAltShiftPageUp] }
    else { seq![PageDown, ShiftPageDown, AltPageDown, AltShiftPageDown, CtrlPageDown,
        CtrlShiftPageDown, CtrlAltPageDown, CtrlAltShiftPageDown] };
    row[modifier]
}

pub(crate) open spec fn numeric_event(s: Seq<u8>, key: u8) -> Option<crate::event::EventType> {
    use crate::event::EventType::*;
    let b = byte_at(s, 3);
    let c = byte_at(s, 4);
    let d = byte_at(s, 5);
    let e = byte_at(s, 6);
    let rxvt = b == b'~' || b == b'$' || b == b'^' || b == b'@';
    let m = modifier_index(c);
    let meta = if c == b'1' { meta_index(d) } else { None };
    if s.len() < 4 { Some(Invalid) }
    else if key == b'2' {
        if b == b'~' { Some(Insert) }
        else if b == b'0' && d == b'~' && c == b'0' { Some(BracketedPasteBegin) }
        else if b == b'0' && d == b'~' && c == b'1' { Some(BracketedPasteEnd) }
        else if c == b'~' {
            Some(match b { b'0' => F9, b'1' => F10, b'3' => F11, b'4' => F12, _ => Invalid })
        } else { Some(Invalid) }
    } else if key == b'3' || key == b'5' || key == b'6' {
        let index = if b == b'~' { Some(0usize) }
            else if e == b'~' && meta.is_some() { meta }
            else if d == b'~' && m.is_some() && m.unwrap() != 0 { m }
            else { None };
        Some(if let Some(i) = index { editing_key(key, i as int) } else { Invalid })
    } else if key == b'4' || key == b'8' { if rxvt { Some(End) } else { None } }
    else if key == b'7' { if rxvt { Some(Home) } else { None } }
    else if b == b'~' { Some(Home) }
    else if b'1' <= b <= b'9' && b != b'6' {
        let f = seq![F1, F2, F3, F4, F5, Invalid, F6, F7, F8];
        Some(if c == b'~' { f[b as int - b'1'] } else { Invalid })
    } else if b == b';' {
        let final_byte = if meta.is_some() { e } else { d };
        if s.len() < 6 || meta.is_some() && s.len() < 7 { Some(Invalid) }
        else if m.is_some() && (b'A' <= final_byte <= b'D' || final_byte == b'H' || final_byte == b'F') {
            let modifier = if meta.is_some() { meta.unwrap() } else { m.unwrap() };
            Some(navigation(final_byte, modifier as int))
        } else { None }
    } else { None }
}

pub proof fn supported_frame_not_malformed(s: Seq<u8>, n: int)
    requires supported_csi_frame(s), 2 <= n < s.len(),
        crate::lemmas_pterm::all_csi_parameters(s, n), crate::lemmas_pterm::no_csi_final(s, n),
        !crate::lemmas_pterm::csi_parameter(s[n]),
    ensures crate::lemmas_pterm::csi_final(s, n),
{
    use crate::lemmas_pterm::*;
    if !all_csi_parameters(s, s.len() as int) {
        let i = choose|i: int| 2 <= i < s.len() && #[trigger] csi_final(s, i) && all_csi_parameters(s, i);
        if i < n { assert(!csi_final(s, i)); }
        if i > n { assert(csi_parameter(s[n])); }
    }
}

pub open spec fn is_paste_reply(s: Seq<u8>) -> bool {
    &&& s.len() >= 11
    &&& s[0] == 27 && s[1] == b'[' && s[2] == b'?' && s[3] == b'2' && s[4] == b'0'
        && s[5] == b'0' && s[6] == b'4' && s[7] == b';'
    &&& b'0' <= s[8] <= b'4' && s[9] == b'$' && s[10] == b'y'
}

pub open spec fn is_string_reply(s: Seq<u8>) -> bool {
    s.len() >= 2 && match s[1] {
        b']' => { let p = s.skip(2); exists|i: int| 0 < i < p.len()
            && #[trigger] p[i] == b';' && crate::lemmas_pterm::digits_between(p, 0, i) },
        b'P' => s.len() >= 4 && (s[2] == b'>' || s[2] == b'!') && s[3] == b'|'
            || s.len() >= 5 && (s[2] == b'0' || s[2] == b'1') && (s[3] == b'$' || s[3] == b'+') && s[4] == b'r',
        b'_' => s.len() >= 5 && s[2] == b'G' && (b'a' <= s[3] <= b'z' || b'A' <= s[3] <= b'Z') && s[4] == b'=',
        _ => false,
    }
}

pub proof fn osc_reply(p: Seq<u8>, run: Option<usize>)
    requires match run {
        Some(n) => 0 < n <= p.len() && crate::lemmas_pterm::digits_between(p, 0, n as int)
            && (n < p.len() ==> !crate::lemmas_pterm::digit(p[n as int])),
        None => p.len() == 0 || !crate::lemmas_pterm::digit(p[0]),
    },
    ensures (run.is_some() && run.unwrap() < p.len() && p[run.unwrap() as int] == b';')
        <==> exists|i: int| 0 < i < p.len() && #[trigger] p[i] == b';' && crate::lemmas_pterm::digits_between(p, 0, i),
{
    use crate::lemmas_pterm::*;
    if run.is_some() && run.unwrap() < p.len() && p[run.unwrap() as int] == b';' {
        assert(exists|i: int| 0 < i < p.len() && #[trigger] p[i] == b';' && digits_between(p, 0, i)) by {
            let i = run.unwrap() as int;
            assert(p[i] == b';');
        }
    } else if exists|i: int| 0 < i < p.len() && #[trigger] p[i] == b';' && digits_between(p, 0, i) {
        let i = choose|i: int| 0 < i < p.len() && #[trigger] p[i] == b';' && digits_between(p, 0, i);
        assert(digit(p[0]));
        let n = run.unwrap() as int;
        if i < n { assert(digit(p[i])); }
        if n < i { assert(digit(p[n])); }
    }
}

pub(crate) open spec fn rune_view(view: crate::glyph::RuneView<'_>) -> Seq<char> {
    match view {
        crate::glyph::RuneView::Bytes(bytes) => widened(bytes@),
        crate::glyph::RuneView::Scalars(runes) => runes@,
    }
}

pub open spec fn widened(s: Seq<u8>) -> Seq<char> {
    Seq::new(s.len(), |i: int| s[i] as char)
}

pub open spec fn invalid_utf8(s: Seq<u8>) -> bool
    decreases s.len(),
{
    let n = crate::lemmas_ptext::scalar_step(s);
    0 < n <= s.len() && (!vstd::utf8::valid_first_scalar(s) || invalid_utf8(s.skip(n)))
}

pub proof fn ascii_decode_prefix(s: Seq<u8>, n: int)
    requires 0 <= n <= s.len(), forall|j: int| 0 <= j < n ==> #[trigger] s[j] < 128,
    ensures go_scalars(s) == widened(s.take(n)) + go_scalars(s.skip(n)),
        invalid_utf8(s) == invalid_utf8(s.skip(n)),
    decreases n,
{
    if n == 0 {
        assert(s.skip(0) =~= s);
        assert(widened(s.take(0)) =~= Seq::<char>::empty());
    } else {
        ascii_head(s);
        let rest = s.skip(1);
        assert forall|j: int| 0 <= j < n - 1 implies #[trigger] rest[j] < 128 by { assert(rest[j] == s[j + 1]); }
        ascii_decode_prefix(rest, n - 1);
        assert(widened(s.take(n)) =~= seq![s[0] as char] + widened(rest.take(n - 1)));
        assert(rest.skip(n - 1) =~= s.skip(n));
        assert((seq![s[0] as char] + widened(rest.take(n - 1))) + go_scalars(s.skip(n))
            =~= seq![s[0] as char] + (widened(rest.take(n - 1)) + go_scalars(s.skip(n))));
    }
}

pub open spec fn fold_bit(bits: Seq<u8>, base: u32, c: char) -> bool {
    let offset = c as int - base;
    0 <= offset < bits.len() * 8
        && bits[offset / 8] & (1u8 << (offset % 8) as u8) != 0
}

pub open spec fn foldless_cjk(bits: Seq<u8>, base: u32) -> bool {
    forall|i: int| 0 <= i < bits.len() && 0x3000 <= base + i * 8 < 0xa000 ==> #[trigger] bits[i] == 0
}

pub proof fn cjk_cannot_fold(bits: Seq<u8>, base: u32, ch: char)
    requires base % 8 == 0, foldless_cjk(bits, base), 0x3000 <= (ch as int) < 0xa000,
    ensures !fold_bit(bits, base, ch),
{
    let off = ch as int - base;
    if 0 <= off < bits.len() * 8 {
        vstd::arithmetic::div_mod::lemma_fundamental_div_mod(off, 8);
        vstd::arithmetic::div_mod::lemma_fundamental_div_mod(base as int, 8);
        assert(0x3000 <= base + (off / 8) * 8 < 0xa000);
        assert(bits[off / 8] == 0);
        let shift = (off % 8) as u8;
        let mask = 1u8 << shift;
        assert(0u8 & mask == 0) by (bit_vector);
    }
}

pub open spec fn fold_present(bits: Seq<u8>, base: u32, runes: Seq<char>) -> bool {
    exists|i: int| 0 <= i < runes.len() && fold_bit(bits, base, #[trigger] runes[i])
}

pub proof fn fold_present_single(bits: Seq<u8>, base: u32, ch: char)
    ensures fold_present(bits, base, seq![ch]) == fold_bit(bits, base, ch),
{
    let s = seq![ch];
    assert(s[0] == ch);
    if fold_present(bits, base, s) {
        let i = choose|i: int| 0 <= i < s.len() && fold_bit(bits, base, #[trigger] s[i]);
        assert(i == 0);
    } else if fold_bit(bits, base, ch) {
        assert(exists|i: int| 0 <= i < s.len() && fold_bit(bits, base, #[trigger] s[i])) by { assert(s[0] == ch); }
    }
}

pub proof fn fold_present_append(bits: Seq<u8>, base: u32, a: Seq<char>, b: Seq<char>)
    ensures fold_present(bits, base, a + b) <==> fold_present(bits, base, a) || fold_present(bits, base, b),
{
    let c = a + b;
    if fold_present(bits, base, c) {
        let i = choose|i: int| 0 <= i < c.len() && fold_bit(bits, base, #[trigger] c[i]);
        if i < a.len() { assert(a[i] == c[i]); }
        else { assert(b[i - a.len()] == c[i]); }
    } else {
        if fold_present(bits, base, a) {
            let i = choose|i: int| 0 <= i < a.len() && fold_bit(bits, base, #[trigger] a[i]);
            assert(c[i] == a[i]);
        }
        if fold_present(bits, base, b) {
            let i = choose|i: int| 0 <= i < b.len() && fold_bit(bits, base, #[trigger] b[i]);
            assert(c[a.len() + i] == b[i]);
        }
    }
}

pub proof fn single_invalid_byte(s: Seq<u8>)
    requires s.len() > 0,
    ensures !vstd::utf8::valid_first_scalar(s) <==>
        decode_head(s) == '\u{fffd}' && crate::lemmas_ptext::scalar_step(s) == 1,
{
    use crate::lemmas_ptext::*;
    utf8_prefix(s);
    if vstd::utf8::valid_first_scalar(s) && scalar_step(s) == 1 { ascii_head(s); }
}

pub proof fn decode_head_prefix(s: Seq<u8>, n: int)
    requires 0 < s.len(), crate::lemmas_ptext::scalar_step(s) <= n <= s.len(),
    ensures
        crate::lemmas_ptext::scalar_step(s.take(n)) == crate::lemmas_ptext::scalar_step(s),
        decode_head(s.take(n)) == decode_head(s),
    {
        use crate::lemmas_ptext::*;
        use vstd::utf8::*;
        let p = s.take(n);
        scalar_step_bounds(s);
        utf8_prefix(s);
        utf8_prefix(p);
        if valid_first_scalar(s) && s[0] >= 128 {
            assert(multibyte_width(s[0]) <= n);
        }
        assert(valid_first_scalar(p) == valid_first_scalar(s));
        if valid_first_scalar(s) {
            if s[0] < 128 { ascii_head(s); ascii_head(p); }
            else if multibyte_width(s[0]) == 2 {} else if multibyte_width(s[0]) == 3 {} else {}
            assert(decode_first_scalar(p) == decode_first_scalar(s));
        }
    }

pub proof fn decoded_prefix(s: Seq<u8>, count: int)
    requires 0 <= count <= go_scalars(s).len(),
    ensures
        0 <= crate::lemmas_ptext::go_prefix_offset(s, count) <= s.len(),
        go_scalars(s.take(crate::lemmas_ptext::go_prefix_offset(s, count))) == go_scalars(s).take(count),
    decreases count,
{
    use crate::lemmas_ptext::*;
    if count == 0 {
        assert(go_scalars(s).take(0) =~= Seq::<char>::empty());
    } else {
        scalar_step_bounds(s);
        assert(s.len() > 0);
        let n = scalar_step(s);
        let tail = s.skip(n);
        decoded_prefix(tail, count - 1);
        let offset = go_prefix_offset(s, count);
        decode_head_prefix(s, offset);
        assert(s.take(offset).skip(n) =~= tail.take(offset - n));
        assert(go_scalars(s).take(count) =~= seq![decode_head(s)] + go_scalars(tail).take(count - 1));
    }
}

pub proof fn valid_prefix_appends(a: Seq<u8>, rest: Seq<u8>)
    requires vstd::utf8::valid_utf8(a),
    ensures go_scalars(a + rest) == vstd::utf8::decode_utf8(a) + go_scalars(rest),
    decreases a.len(),
{
    use crate::lemmas_ptext::*;
    use vstd::utf8::*;
    reveal(valid_utf8);
    reveal(decode_utf8);
    if a.len() == 0 {
        assert(a + rest =~= rest);
    } else {
        let s = a + rest;
        let n = scalar_step(a);
        scalar_step_bounds(a);
        utf8_prefix(a);
        utf8_prefix(s);
        if a[0] >= 128 {
            assert(n == multibyte_width(a[0]));
        }
        assert(valid_first_scalar(s));
        assert(scalar_step(s) == n);
        assert(s.take(a.len() as int) =~= a);
        decode_head_prefix(s, a.len() as int);
        assert(a.skip(n) =~= pop_first_scalar(a));
        valid_prefix_appends(a.skip(n), rest);
        assert(s.skip(n) =~= a.skip(n) + rest);
        assert((seq![decode_head(a)] + decode_utf8(a.skip(n))) + go_scalars(rest)
            =~= seq![decode_head(a)] + (decode_utf8(a.skip(n)) + go_scalars(rest)));
    }
}

pub open spec fn is_tab(piece: Seq<u8>) -> bool { piece.len() == 1 && piece[0] == b'\t' }

pub open spec fn tab_fits(width: i32, prefix: i32, tabstop: i32) -> bool {
    0 <= prefix as int + width <= i32::MAX && tabstop > 0
}

pub open spec fn tab_cells(width: i32, prefix: i32, tabstop: i32) -> i32 {
    (tabstop as int - (prefix as int + width) % tabstop as int) as i32
}

// Kept apart from the width loops, where nonlinear facts depend on the surrounding context.
pub proof fn tab_width_is_cells(cells: i32, width: i32, prefix: i32, tabstop: i32)
    requires
        0 < tabstop, 0 <= prefix as int + width, 1 <= cells <= tabstop,
        prefix as int + width + cells == ((prefix as int + width) / (tabstop as int) + 1) * tabstop,
    ensures cells == tab_cells(width, prefix, tabstop),
{
    let x = prefix as int + width;
    let d = tabstop as int;
    vstd::arithmetic::div_mod::lemma_fundamental_div_mod(x, d);
    vstd::arithmetic::div_mod::lemma_mod_bound(x, d);
    assert((x / d + 1) * d == d * (x / d) + d) by (nonlinear_arith);
}

pub open spec fn byte_measure(piece: Seq<u8>, raw: i32, width: i32, prefix: i32, tabstop: i32, tabs: bool) -> i32 {
    if tabs && is_tab(piece) { tab_cells(width, prefix, tabstop) }
    else { line_cells(piece, raw, true) }
}

// A tab is measured only if the scan actually reaches it. No constraint on
// tabstop or prefix is needed to truncate (no tab expansion).
#[verifier::opaque]
pub(crate) open spec fn byte_walk_safe(runs: Seq<u32>, s: Seq<u8>, a: i32,
    width: i32, limit: i32, prefix: i32, tabstop: i32, tabs: bool) -> bool
    decreases s.len(),
{
    let (n, raw) = first_byte_cluster(runs, s, a);
    let p = s.take(n);
    let next = add_cells(width, byte_measure(p, raw, width, prefix, tabstop, tabs));
    !tabs || (0 < n <= s.len() ==> (is_tab(p) ==> tab_fits(width, prefix, tabstop))
        && (next <= limit ==> byte_walk_safe(runs, s.skip(n), a, next, limit, prefix, tabstop, tabs)))
}

#[verifier::opaque]
pub(crate) open spec fn byte_walk(runs: Seq<u32>, s: Seq<u8>, a: i32,
    width: i32, limit: i32, prefix: i32, tabstop: i32, tabs: bool) -> (int, i32, Option<i32>)
    decreases s.len(),
{
    let (n, raw) = first_byte_cluster(runs, s, a);
    if !(0 < n <= s.len()) { (0, width, None) }
    else {
        let next = add_cells(width, byte_measure(s.take(n), raw, width, prefix, tabstop, tabs));
        if next > limit { (0, width, Some(next)) }
        else {
            let (end, accepted, overflow) = byte_walk(runs, s.skip(n), a, next, limit, prefix, tabstop, tabs);
            (n + end, accepted, overflow)
        }
    }
}

pub(crate) proof fn byte_tab_safe(runs: Seq<u32>, s: Seq<u8>, a: i32,
    width: i32, limit: i32, prefix: i32, tabstop: i32, n: int)
    requires 0 < n <= s.len(), n == first_byte_cluster(runs, s, a).0, is_tab(s.take(n)),
        byte_walk_safe(runs, s, a, width, limit, prefix, tabstop, true),
    ensures tab_fits(width, prefix, tabstop),
{
    reveal(byte_walk_safe);
}

pub(crate) proof fn byte_walk_step(runs: Seq<u32>, s: Seq<u8>, a: i32,
    width: i32, limit: i32, prefix: i32, tabstop: i32, tabs: bool, n: int, raw: i32, next: i32)
    requires 0 < n <= s.len(), (n, raw) == first_byte_cluster(runs, s, a),
        next == add_cells(width, byte_measure(s.take(n), raw, width, prefix, tabstop, tabs)),
        byte_walk_safe(runs, s, a, width, limit, prefix, tabstop, tabs),
    ensures
        next > limit ==> byte_walk(runs, s, a, width, limit, prefix, tabstop, tabs) == (0int, width, Some(next)),
        next <= limit ==> byte_walk_safe(runs, s.skip(n), a, next, limit, prefix, tabstop, tabs) && {
            let (used, w, over) = byte_walk(runs, s.skip(n), a, next, limit, prefix, tabstop, tabs);
            byte_walk(runs, s, a, width, limit, prefix, tabstop, tabs) == (n + used, w, over)
        },
{
    reveal(byte_walk_safe);
    reveal(byte_walk);
}

pub open spec fn rune_tab(s: Seq<char>) -> bool { s.len() == 1 && s[0] == '\t' }

pub open spec fn rune_measure(s: Seq<char>, raw: i32, width: i32, prefix: i32, tabstop: i32) -> i32 {
    if rune_tab(s) { tab_cells(width, prefix, tabstop) }
    else if s.len() == 1 && (s[0] == '\r' || s[0] == '\n') { 1 }
    else if s.len() == 2 && s[0] == '\r' && s[1] == '\n' { 2 }
    else { raw }
}

pub(crate) open spec fn rune_walk_safe(runs: Seq<u32>, s: Seq<char>, cluster: Cluster, a: i32,
    width: i32, limit: i32, prefix: i32, tabstop: i32) -> bool
    decreases s.len(),
{
    let (n, raw, lookahead) = rune_tail(runs, s.skip(1), cluster, a);
    let p = s.take(n + 1);
    let next = add_cells(width, rune_measure(p, raw, width, prefix, tabstop));
    0 < n + 1 <= s.len() ==> (rune_tab(p) ==> tab_fits(width, prefix, tabstop))
        && (next <= limit ==> rune_walk_safe(runs, s.skip(n + 1), lookahead, a, next, limit, prefix, tabstop))
}

pub(crate) open spec fn rune_walk(runs: Seq<u32>, s: Seq<char>, cluster: Cluster, a: i32,
    width: i32, limit: i32, prefix: i32, tabstop: i32) -> (int, i32, Option<i32>)
    decreases s.len(),
{
    let (n, raw, lookahead) = rune_tail(runs, s.skip(1), cluster, a);
    if !(0 < n + 1 <= s.len()) { (0, width, None) }
    else {
        let next = add_cells(width, rune_measure(s.take(n + 1), raw, width, prefix, tabstop));
        if next > limit { (0, width, Some(next)) }
        else {
            let (end, accepted, overflow) = rune_walk(runs, s.skip(n + 1), lookahead, a, next, limit, prefix, tabstop);
            (n + 1 + end, accepted, overflow)
        }
    }
}

pub open spec fn rune_hit(runes: Seq<char>, sensitive: bool) -> spec_fn(usize, char) -> bool {
    |i: usize, needle: char| if (needle as int) < 128 {
        crate::lemmas_ptext::ascii_match(runes[i as int], sensitive, needle as u8)
    } else { runes[i as int] == needle }
}

pub open spec fn ascii_run(bytes: Seq<u8>, n: int) -> bool {
    &&& 0 <= n <= bytes.len()
    &&& forall|j: int| 0 <= j < n ==> #[trigger] bytes[j] < 128
    &&& n < bytes.len() ==> bytes[n] >= 128
}

pub open spec fn high_lane(high: u64, i: u64) -> u64 {
    (high >> (i * 8 + 7)) & 1
}

pub proof fn high_lane_zero(high: u64, i: u64)
    requires high == 0, i < 8
    ensures high_lane(high, i) == 0
{
    assert(high_lane(high, i) == 0) by (bit_vector) requires high == 0, i < 8;
}

pub proof fn ascii_lanes(word: Seq<u8>, bits: u64, high: u64)
    requires word.len() == 8, bits == vstd::bytes::spec_u64_from_le_bytes(word),
        high == bits & 0x8080_8080_8080_8080u64,
    ensures forall|i: int| 0 <= i < 8 ==> (#[trigger] word[i] < 128) == (high_lane(high, i as u64) == 0),
        high & 0x8080_8080_8080_8080u64 == high,
{
    use vstd::bytes::*;
    lemma_auto_spec_u64_to_from_le_bytes();
    spec_u64_to_le_bytes_to_open(bits);
    assert(word == spec_u64_to_le_bytes_open(bits));
    assert(high & 0x8080_8080_8080_8080u64 == high) by (bit_vector)
        requires high == bits & 0x8080_8080_8080_8080u64;
    assert forall|j: int| 0 <= j < 8 implies (#[trigger] word[j] < 128) == (high_lane(high, j as u64) == 0) by {
        let i = j as u64;
        let b = word[j];
        assert(b == crate::lemmas_ptext::lane(bits, i)) by {
            if i == 0 { assert(crate::lemmas_ptext::lane(bits, 0) == (bits & 0xffu64) as u8) by (bit_vector); }
            else if i == 1 { assert(crate::lemmas_ptext::lane(bits, 1) == ((bits >> 8u64) & 0xffu64) as u8) by (bit_vector); }
            else if i == 2 { assert(crate::lemmas_ptext::lane(bits, 2) == ((bits >> 16u64) & 0xffu64) as u8) by (bit_vector); }
            else if i == 3 { assert(crate::lemmas_ptext::lane(bits, 3) == ((bits >> 24u64) & 0xffu64) as u8) by (bit_vector); }
            else if i == 4 { assert(crate::lemmas_ptext::lane(bits, 4) == ((bits >> 32u64) & 0xffu64) as u8) by (bit_vector); }
            else if i == 5 { assert(crate::lemmas_ptext::lane(bits, 5) == ((bits >> 40u64) & 0xffu64) as u8) by (bit_vector); }
            else if i == 6 { assert(crate::lemmas_ptext::lane(bits, 6) == ((bits >> 48u64) & 0xffu64) as u8) by (bit_vector); }
            else { assert(crate::lemmas_ptext::lane(bits, 7) == ((bits >> 56u64) & 0xffu64) as u8) by (bit_vector); }
        }
        assert((b < 128) == (high_lane(high, i) == 0)) by (bit_vector)
            requires i < 8, b == crate::lemmas_ptext::lane(bits, i), high == bits & 0x8080_8080_8080_8080u64;
    }
}

pub proof fn first_high_lane(word: Seq<u8>, high: u64, lane: int)
    requires high != 0, word.len() == 8,
        high & 0x8080_8080_8080_8080u64 == high,
        lane == vstd::std_specs::bits::u64_trailing_zeros(high) as int / 8,
        forall|i: int| 0 <= i < 8 ==> (#[trigger] word[i] < 128) == (high_lane(high, i as u64) == 0),
    ensures 0 <= lane < 8, word[lane] >= 128,
        forall|i: int| 0 <= i < lane ==> #[trigger] word[i] < 128,
{
    use vstd::std_specs::bits::*;
    axiom_u64_trailing_zeros(high);
    let z = u64_trailing_zeros(high) as u64;
    assert((high >> z) & 1 == 1);
    let l = lane as u64;
    assert(z / 8 == l);
    assert(z == l * 8 + 7 && high_lane(high, l) == 1) by (bit_vector)
        requires z < 64, l == z / 8, (high >> z) & 1 == 1, high & 0x8080_8080_8080_8080u64 == high;
    assert forall|i: int| 0 <= i < lane implies #[trigger] word[i] < 128 by {
        let k = (i * 8 + 7) as u64;
        assert(k < z);
        assert((high >> k) & 1 == 0);
    }
}
}

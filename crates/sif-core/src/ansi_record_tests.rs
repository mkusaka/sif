use super::*;
use crate::{
    Delimiter,
    filter::ItemBuilder,
    item::Item,
    pattern::{Pattern, PatternOptions},
};
use sif_util::slab::make_slab;
use std::ops::Range;

// The old byte-at-a-time scanner. Share only the unchanged framing functions.
fn scalar_escape(s: &[u8]) -> Option<Range<usize>> {
    for (i, &b) in s.iter().enumerate() {
        match b {
            b'\n' | 14 | 15 => return Some(i..i + 1),
            8 if i > 0 && s[i - 1] != b'\n' => {
                return Some(kernels::ansi_backspace(s, i)..i + 1);
            }
            27 if i + 1 < s.len() => {
                let second = s[i + 1];
                if matches!(second, b'\\' | b'[' | b'(' | b')') {
                    let mut j = i + 2;
                    while j < s.len() {
                        let b = s[j];
                        if !(b.is_ascii_digit() || matches!(b, b';' | b':' | b'?')) {
                            break;
                        }
                        j += 1;
                    }
                    if j < s.len() && (s[j].is_ascii_alphabetic() || s[j] == b'@') {
                        return Some(i..j + 1);
                    }
                }
                if second == b']'
                    && s.len() - i > 5
                    && let Some(end) = kernels::ansi_osc_end(&mut OscSearch, s, i)
                {
                    return Some(i..end);
                }
                if second != b'\n' {
                    return Some(i..i + 1 + kernels::ansi_utf8_width(s, i + 1));
                }
            }
            _ => (),
        }
    }
    None
}

// The old extraction loop, allocating a fresh pair of buffers for each record.
fn fresh_record(text: &[u8], state: &mut Option<AnsiState>) -> Item {
    let observer = ColorObserver(None);
    let mut offsets = Vec::new();
    let mut rest = text;
    let mut count = 0;
    let mut output = None;
    let open = |offsets: &mut Vec<AnsiOffset>, at, color| {
        offsets.push(AnsiOffset {
            offset: [at, at],
            color,
        });
    };
    if let Some(s) = state.as_ref() {
        open(&mut offsets, 0, s.clone());
    }
    while let Some(frame) = scalar_escape(rest) {
        let buf = output.get_or_insert_with(|| Vec::with_capacity(text.len()));
        let before = &rest[..frame.start];
        buf.extend_from_slice(before);
        count += observer.rune_count(before) as i32;
        let code = &rest[frame.clone()];
        rest = &rest[frame.end..];
        let newline = code == b"\n";
        if let Some((marker, next)) = observer.transition(code, state.as_ref(), newline) {
            if state.is_some() {
                offsets.last_mut().unwrap().offset[1] = count;
            }
            if newline {
                buf.push(b'\n');
                count += 1;
            }
            if let Some(marker) = marker {
                open(&mut offsets, count, marker);
            }
            if let Some(s) = &next {
                open(&mut offsets, count, s.clone());
            }
            *state = next;
        }
    }
    if let Some(s) = state {
        let last = offsets.last_mut().unwrap();
        last.offset[1] = count + observer.rune_count(rest) as i32;
        if s.lbg.0 >= 0 {
            let mut marker = last.clone();
            marker.offset[0] = marker.offset[1];
            marker.color.bg = s.lbg;
            marker.color.attr |= Attr::FULL_BG;
            offsets.push(marker);
            s.lbg = Color::DEFAULT;
        }
    }
    let mut item = if let Some(mut buf) = output {
        buf.extend_from_slice(rest);
        Item::new(&buf, 0)
    } else {
        Item::new(text, 0)
    };
    item.colors = (!offsets.is_empty()).then(|| offsets.into());
    item
}

#[test]
fn block_scan_matches_the_old_scalar_loop() {
    let check = |bytes: &[u8]| {
        assert_eq!(
            next_ansi_escape_sequence(bytes),
            scalar_escape(bytes),
            "{bytes:?}"
        );
    };
    // Test all byte values in every vector lane and across the scalar tail.
    let mut bytes = [b'z'; 65];
    for i in 0..bytes.len() {
        for value in 0..=u8::MAX {
            bytes[i] = value;
            check(&bytes);
        }
        bytes[i] = b'z';
    }
    for i in 0..=32 {
        for frame in [
            b"\x1b[31m".as_slice(),
            b"\x1b\n",
            b"\x1b]8;;url\x07",
            b"\xe9\x9b\xaa\x08",
        ] {
            let mut bytes = vec![b'z'; i];
            bytes.extend_from_slice(frame);
            bytes.extend_from_slice(&[b'z'; 32]);
            check(&bytes);
        }
    }
}

#[test]
fn reused_record_buffers_match_fresh_buffers() {
    let pattern = Pattern::new("'é | ab", PatternOptions::default(), Arc::default());
    let mut slab = make_slab(128, 128);
    let mut builder = ItemBuilder::new(true, Delimiter::Awk, None);
    let mut state = None;
    let mut index = 0;
    let mut check = |text: &[u8]| {
        let mut expected = fresh_record(text, &mut state);
        expected.text.index = index;
        let actual = builder.build(text);
        assert_eq!(actual.index(), index);
        assert_eq!(actual.text.to_bytes(), expected.text.to_bytes(), "{text:?}");
        assert_eq!(actual.text.to_runes(), expected.text.to_runes(), "{text:?}");
        assert_eq!(actual.colors(), expected.colors(), "{text:?}");
        let matched = |item: &Item, slab: &mut _| {
            pattern
                .match_item(item, true, slab)
                .map(|m| (m.points, m.offsets, m.positions))
        };
        assert_eq!(
            matched(&actual, &mut slab),
            matched(&expected, &mut slab),
            "{text:?}"
        );
        index += 1;
    };
    // Preserve the cross-record state and interleave long, short, and empty records.
    for len in [0, 1, 15, 16, 17, 48, 0] {
        check(b"\x1b[41mleft\x1b[K");
        check(&vec![b'a'; len]);
        check(b"\xc3\x1b[31m\xa9\n");
        check(b"\x1b[m");
    }
    let alphabet = [
        b"a".as_slice(),
        b"b",
        b"\n",
        b"\x08",
        b"\x1b",
        b"[",
        b"m",
        b"\xc3",
        b"\xa9",
        b"\x1b[31m",
    ];
    for len in 0..=4 {
        let mut text = Vec::new();
        for mut code in 0..alphabet.len().pow(len) {
            text.clear();
            for _ in 0..len {
                text.extend_from_slice(alphabet[code % alphabet.len()]);
                code /= alphabet.len();
            }
            check(&text);
        }
    }
}

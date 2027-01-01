//! Slow, allocating models shared by property tests and fuzz targets.
#![allow(dead_code)] // Each fuzz target uses a different subset.

use sif_util::{
    chars::{runes_to_chars, to_chars},
    width::{self, AmbiguousWidth},
};
use unicode_segmentation::UnicodeSegmentation;

// A UTF-8 prefix can encode one scalar in at most four bytes. On failure
// consume precisely one byte, including when the invalid prefix is truncated.
fn decode(bytes: &[u8]) -> Vec<(char, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let (c, len) = (1..=4.min(bytes.len() - start))
            .find_map(|n| {
                let s = std::str::from_utf8(&bytes[start..start + n]).ok()?;
                let c = s.chars().next()?;
                (c.len_utf8() == n).then_some((c, n))
            })
            .unwrap_or(('�', 1));
        start += len;
        out.push((c, start));
    }
    out
}

pub fn check_chars(bytes: &[u8], selector: usize, prefix: &str) {
    let decoded = decode(bytes);
    let runes: Vec<_> = decoded.iter().map(|&(c, _)| c).collect();
    let s: String = runes.iter().collect();
    let mut chars = to_chars(bytes);
    assert_eq!(chars.len(), runes.len());
    assert_eq!(chars.is_empty(), runes.is_empty());
    assert_eq!(chars.is_bytes(), bytes.iter().all(|&b| b < 128));
    assert_eq!(chars.to_bytes(), bytes);
    assert_eq!(chars.to_runes(), runes);
    assert_eq!(chars.to_str(), s);
    assert_eq!(chars.to_string(), s);
    assert_eq!(
        chars.trim_length() as usize,
        s.trim().chars().count().min(65535)
    );
    assert_eq!(
        chars.clone().trim_length(),
        chars.uncached_copy().trim_length()
    );
    let cap = selector % 10;
    let lines = 1 + bytes.iter().filter(|&&c| c == b'\n').count();
    // Go checks the cap only when visiting a rune (rune mode) or a newline (byte mode).
    let visited = if chars.is_bytes() {
        lines > 1
    } else {
        !runes.is_empty()
    };
    let num_lines = if visited && cap < lines {
        (cap, true)
    } else {
        (lines, false)
    };
    assert_eq!(chars.num_lines(cap), num_lines);
    let end = selector % (runes.len() + 1);
    let trailing_end = s.trim_end().chars().count().max(end);
    let mut trim_right = chars.clone();
    trim_right.trim_trailing_whitespaces(end);
    assert_eq!(trim_right.to_runes().as_ref(), &runes[..trailing_end]);
    let mut copied = vec!['\0'; runes.len() - end];
    chars.copy_runes(&mut copied, end);
    assert_eq!(copied, runes[end..]);
    let mut suffix = chars.clone();
    suffix.trim_suffix(&runes[end..]);
    chars.slice_right(end);
    assert_eq!(chars.to_runes().as_ref(), &runes[..end]);
    assert_eq!(suffix.to_runes(), chars.to_runes());
    let byte_end = end.checked_sub(1).map_or(0, |i| decoded[i].1);
    assert_eq!(chars.to_bytes().as_ref(), &bytes[..byte_end]);
    assert_eq!(
        chars.trim_length() as usize,
        runes[..end]
            .iter()
            .collect::<String>()
            .trim()
            .chars()
            .count()
            .min(65535)
    );
    chars.prepend(prefix);
    assert_eq!(
        chars.to_bytes(),
        [prefix.as_bytes(), &bytes[..byte_end]].concat()
    );
    let expected = format!("{prefix}{}", runes[..end].iter().collect::<String>());
    assert_eq!(chars.to_str(), expected);
    assert_eq!(
        chars.trim_length() as usize,
        expected.trim().chars().count().min(65535)
    );
}

fn hard_lines(text: &[char], multi: bool) -> Vec<&[char]> {
    if multi {
        text.split_inclusive(|&c| c == '\n')
            .chain((text.is_empty() || text.ends_with(&['\n'])).then_some(&[][..]))
            .collect()
    } else {
        vec![text]
    }
}

pub fn check_lines(
    bytes: &[u8],
    multi: bool,
    max: usize,
    cols: i32,
    sign: i32,
    tab: i32,
    word: bool,
) {
    let runes: Vec<_> = decode(bytes).into_iter().map(|(c, _)| c).collect();
    let mut lines = hard_lines(&runes, multi);
    let overflow = multi && lines.len() > max;
    if multi {
        // With a zero cap, Go still emits the first LF-terminated line before
        // checking the limit. An unterminated final line is not included.
        let hard_cap = if max == 0 && lines.len() > 1 { 1 } else { max };
        lines.truncate(hard_cap);
    }
    let mut expected = Vec::new();
    for line in lines {
        if cols == 0 {
            expected.push(line.to_vec());
            continue;
        }
        let content_end = line.len() - usize::from(line.ends_with(&['\n']));
        let mut left = 0;
        while left <= content_end {
            let limit = if left == 0 { cols } else { cols - sign };
            let content: String = line[left..content_end].iter().collect();
            let mut width = 0;
            let mut fit = 0;
            let mut broke = false;
            // Use uniseg widths through the byte API, not Chars' separate
            // rune-width state machine. Zero-width clusters still count as runes.
            for (grapheme, cells) in width::graphemes(content.as_bytes(), AmbiguousWidth::Narrow) {
                width += if grapheme == b"\t" {
                    tab - width % tab
                } else {
                    cells
                        + grapheme
                            .iter()
                            .filter(|&&b| b == b'\n' || b == b'\r')
                            .count() as i32
                };
                if width > limit {
                    broke = true;
                    break;
                }
                fit += std::str::from_utf8(grapheme).unwrap().chars().count();
            }
            if !broke {
                expected.push(line[left..].to_vec());
                break;
            }
            let mut end = left + fit.max(1);
            if word
                && let Some(last) = line[left..end]
                    .iter()
                    .rposition(|c| matches!(c, ' ' | '\t'))
            {
                end = left + last + 1;
            }
            expected.push(line[left..end].to_vec());
            left = end;
        }
    }
    let overflow = overflow || cols != 0 && expected.len() > max;
    if cols != 0 {
        expected.truncate(max);
    }
    let chars = to_chars(bytes);
    assert_eq!(
        chars.lines(multi, max, cols, sign, tab, word),
        (expected.clone(), overflow)
    );
    assert_eq!(
        runes_to_chars(runes).lines(multi, max, cols, sign, tab, word),
        (expected, overflow)
    );
}

pub fn check_width(bytes: &[u8]) {
    let decoded = decode(bytes);
    let text: String = decoded.iter().map(|&(c, _)| c).collect();
    let mut ends = decoded.iter().map(|&(_, end)| end);
    let mut start = 0;
    let clusters: Vec<_> = text
        .graphemes(true)
        .map(|cluster| {
            let end = ends.nth(cluster.chars().count() - 1).unwrap();
            let slice = &bytes[start..end];
            start = end;
            slice
        })
        .collect();
    let mut all_widths = Vec::new();
    for policy in [AmbiguousWidth::Narrow, AmbiguousWidth::Wide] {
        let mut rest = bytes;
        let mut widths = Vec::new();
        for &expected in &clusters {
            let (cluster, next, width) = width::step(rest, policy).unwrap();
            assert_eq!(cluster, expected, "decoded {text:?}");
            assert_eq!(next, &rest[cluster.len()..]);
            assert!(width >= 0);
            if let [b] = cluster
                && b.is_ascii()
            {
                assert_eq!(width, i32::from(!b.is_ascii_control()));
            }
            if cluster == b"\r\n" {
                assert_eq!(width, 0);
            }
            widths.push(width);
            rest = next;
        }
        assert!(rest.is_empty());
        assert!(width::step(rest, policy).is_none());
        assert_eq!(width::string_width(bytes, policy), widths.iter().sum());
        assert!(
            width::graphemes(bytes, policy)
                .eq(clusters.iter().copied().zip(widths.iter().copied()))
        );
        all_widths.push(widths);
    }
    assert!(
        all_widths[0]
            .iter()
            .zip(&all_widths[1])
            .all(|(n, w)| n <= w)
    );
}

pub const GRAPHEME_ALPHABET: &[&str] = &[
    "a", " ", "\t", "\r", "\n", "\0", "\u{301}", "\u{600}", "界", "ᄀ", "ᅡ", "ᆨ", "각", "👩", "🎉",
    "🏽", "\u{200d}", "\u{fe0e}", "\u{fe0f}", "🇦", "🇧", "🇨", "Ω", "·", "\u{903}",
];

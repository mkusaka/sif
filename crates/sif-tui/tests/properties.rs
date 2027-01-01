use proptest::prelude::*;
use sif_tui::{wrap_line, wrapped_line_count};

proptest! {
    #[test]
    fn wrap_preserves_clusters_and_matches_count(
        atoms in prop::collection::vec(prop::sample::select(vec![("a", 1), ("中", 2), ("e\u{301}", 1), ("👩‍👩‍👧", 2), (" ", 1)]), 0..80),
        width in 2..40i32, sign in 0..4i32, prefix in 0..5i32,
    ) {
        let source = atoms.iter().map(|(s, _)| *s).collect::<String>();
        let rows = wrap_line(&source, prefix, width, 8, sign);
        prop_assert_eq!(wrapped_line_count(&source, prefix, width, 8, sign), rows.len());
        prop_assert_eq!(rows.iter().flat_map(|r| r.text.iter()).copied().collect::<Vec<_>>(), source.as_bytes());
        let mut atoms = atoms.into_iter();
        let mut next = atoms.next();
        for (i, row) in rows.iter().enumerate() {
            let mut size = 0;
            let mut measured = 0;
            while size < row.text.len() {
                let (cluster, w) = next.unwrap();
                size += cluster.len();
                measured += w;
                next = atoms.next();
            }
            prop_assert_eq!(size, row.text.len());
            prop_assert_eq!(measured, row.display_width);
            let limit = if i == 0 { width - prefix } else { (width - sign).max(1) };
            if let Some((_, w)) = next {
                prop_assert!(measured + w > limit);
            }
            // An indivisible wide cluster may overhang a one-column row.
            prop_assert!(measured <= limit.max(2));
        }
        prop_assert!(next.is_none());
    }

    #[test]
    fn tab_expansion_uses_absolute_column(prefix in 0..30i32, tab in 1..16i32, source in "[a-z\t]{0,35}") {
        let mut col = prefix;
        let mut text = Vec::new();
        for byte in source.bytes() {
            if byte == b'\t' {
                let stop = (col / tab + 1) * tab;
                text.resize(text.len() + (stop - col) as usize, b' ');
                col = stop;
            } else {
                text.push(byte);
                col += 1;
            }
        }
        let rows = wrap_line(source, prefix, 1000, tab, 0);
        prop_assert_eq!(rows.len(), 1);
        prop_assert_eq!(&rows[0].text, &text);
        prop_assert_eq!(rows[0].display_width, col - prefix);
    }
}

#[cfg(unix)]
mod input {
    use super::*;
    use sif_tui::{EMPTY_THEME, Event, EventType, Input, LightRenderer, Palette};
    use std::{
        fs::File,
        io::{self, Write},
        net::Shutdown,
        os::{fd::OwnedFd, unix::net::UnixStream},
    };

    fn events(parts: &[&[u8]]) -> Vec<Event> {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let (_, mut input) = LightRenderer::with_output(
            File::from(OwnedFd::from(reader)),
            Box::new(io::sink()),
            EMPTY_THEME,
            Palette::default(),
            false,
            8,
            false,
            true,
            Box::new(|h| h),
        );
        for part in parts {
            writer.write_all(part).unwrap();
        }
        writer.shutdown(Shutdown::Write).unwrap();
        let mut result = Vec::new();
        for _ in 0..=parts.iter().map(|part| part.len()).sum::<usize>() {
            let event = input.get_char(false);
            if event.event_type == EventType::Fatal {
                return result;
            }
            result.push(event);
        }
        panic!("input parser did not consume bytes");
    }

    proptest! {
        #[test]
        fn escape_events_ignore_transport_write_boundaries(
            bytes in prop::collection::vec(any::<u8>(), 0..50),
            frames in prop::collection::vec(prop::sample::select(vec![b"\x1b[A".as_slice(), b"\x1b[1;5D", b"\x1bOP", b"\x1b[200~", b"\x1b[201~", "é中".as_bytes(), b"\x1b\x1b[B"]), 0..6),
            split in any::<usize>(),
        ) {
            let source = frames.into_iter().flatten().chain(&bytes).copied().collect::<Vec<_>>();
            let (a, b) = source.split_at(split % (source.len() + 1));
            // All bytes are queued before polling: an idle ESC timeout is a semantic boundary,
            // unlike an arbitrary division into writes. EOF also makes malformed tails finite.
            prop_assert_eq!(events(&[a, b]), events(&[&source]));
        }
    }
}

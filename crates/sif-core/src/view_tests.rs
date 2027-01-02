use super::*;

#[test]
fn list_motion_clamps_or_cycles_only_from_an_edge() {
    for count in 0..6 {
        for cy in -2..count + 2 {
            for step in [i32::MIN, -9, -1, 0, 1, 9, i32::MAX] {
                for reversed in [false, true] {
                    for cycle in [false, true] {
                        let last = i64::from(count) - 1;
                        let delta = i64::from(step) * if reversed { -1 } else { 1 };
                        let raw = i64::from(cy) + delta;
                        let target = match (cycle, i64::from(cy), raw) {
                            (true, at, to) if at == last && to > last => 0,
                            (true, 0, to) if to < 0 => last,
                            _ => raw,
                        };
                        let at = target.min(last).max(0);
                        assert_eq!(
                            list_move(cy, step, count, reversed, cycle),
                            (at as i32, at == target)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn list_positions_pages_and_jump_use_logical_indices() {
    assert_eq!(list_set(1, 0), (0, false));
    assert_eq!(list_set(1, 2), (1, true));
    assert_eq!(list_position(i64::MIN, 4), 0);
    assert_eq!(list_position(i64::MAX, 4), 3);
    assert_eq!(list_position(-2, 4), 2);
    assert_eq!(list_position(2, 4), 1);
    assert_eq!(list_page_steps(5, true), 2);
    assert_eq!(list_page_steps(5, false), 4);
    assert_eq!(list_page_steps(0, true), 1);
    assert_eq!(list_jump(1, 10, 12, 4), Some(11));
    assert_eq!(list_jump(2, 10, 12, 4), None);
    assert_eq!(list_jump(0, -1, 12, 4), None);
    assert_eq!(list_jump(4, 0, 12, 4), None);
    assert_eq!(list_jump(usize::MAX, 0, 12, 4), None);
}

#[test]
fn query_edits_preserve_both_sides_and_use_scalar_indices() {
    let mut query = vec!['前', '🦀', '後'];
    let mut yanked = vec!['x'];
    let cx = query_insert(&mut query, 1, 'λ');
    assert_eq!(cx, 2);
    assert_eq!(query, ['前', 'λ', '🦀', '後']);
    assert!(query_delete(&mut query, cx));
    assert_eq!(query, ['前', 'λ', '後']);
    assert!(!query_delete(&mut query, 3));
    assert_eq!(query_cut(&mut query, &mut yanked, 0, 2), 0);
    assert_eq!(query, ['後']);
    assert_eq!(yanked, ['前', 'λ']);
    assert_eq!(query_yank(&mut query, &yanked, 0), 2);
    assert_eq!(query, ['前', 'λ', '後']);
    assert_eq!(query_yank(&mut query, &[], 3), 3);
    query_kill_line(&mut query, &mut yanked, 3);
    assert_eq!(yanked, ['前', 'λ']);
    query_kill_line(&mut query, &mut yanked, 1);
    assert_eq!(query, ['前']);
    assert_eq!(yanked, ['λ', '後']);
    query_cut(&mut query, &mut yanked, 0, 0);
    assert!(yanked.is_empty());
    assert_eq!(query, ['前']);
}

#[derive(Default)]
struct Blocks(Vec<Vec<u8>>);

impl BlockWriter for Blocks {
    fn write_block(&mut self, block: &[u8]) {
        self.0.push(block.into());
    }
}

#[test]
fn printer_block_boundaries_never_change_the_byte_stream() {
    let mut writer = Blocks::default();
    let mut pending = Vec::new();
    for cap in [0, 1, 4, 9, 13] {
        print_record(&mut writer, &mut pending, b"\xff", 0, cap);
        print_record(&mut writer, &mut pending, b"", b'\n', cap);
        print_rune_record(
            &mut writer,
            &mut pending,
            &['a', 'é', '界', '🦀'],
            b'\n',
            cap,
        );
        print_rune_record(&mut writer, &mut pending, &[], 0, cap);
        flush_buffer(&mut writer, &mut pending);
        assert!(pending.is_empty());
        let count = writer.0.len();
        flush_buffer(&mut writer, &mut pending);
        assert_eq!(writer.0.len(), count);
        assert_eq!(
            writer.0.concat(),
            [b"\xff\0\n".as_slice(), "aé界🦀\n\0".as_bytes()].concat()
        );
        writer.0.clear();
    }
}

#[test]
fn json_escapes_all_ascii_controls_and_retains_non_ascii_scalars() {
    let mut out = "prefix:".to_owned();
    let input: String = (0..32).map(char::from).collect();
    write_json_string(&mut out, &(input + "\"\\/<&>\u{2028}\u{2029}é🦀"));
    assert_eq!(
        out,
        concat!(
            "prefix:\"\\u0000\\u0001\\u0002\\u0003\\u0004\\u0005\\u0006\\u0007",
            "\\b\\t\\n\\u000b\\f\\r\\u000e\\u000f",
            "\\u0010\\u0011\\u0012\\u0013\\u0014\\u0015\\u0016\\u0017\\u0018\\u0019",
            "\\u001a\\u001b\\u001c\\u001d\\u001e\\u001f",
            "\\\"\\\\/\\u003c\\u0026\\u003e\\u2028\\u2029é🦀\"",
        )
    );
    out.clear();
    write_json_string(&mut out, "");
    assert_eq!(out, "\"\"");
}

struct Heights([i32; 4]);
impl PreviewHeights for Heights {
    fn line_height(&mut self, index: usize) -> i32 {
        self.0[index]
    }
}
struct Widths<I>(I);
impl<I: Iterator<Item = i32>> PreviewWidths for Widths<I> {
    fn next_width(&mut self) -> Option<i32> {
        self.0.next()
    }
}

#[test]
fn preview_pages_count_only_complete_lines_and_wrap_at_most_once() {
    let mut heights = Heights([2, 4, 1, 3]);
    assert_eq!(preview_header(&mut heights, 2, 7), Some(6));
    assert_eq!(preview_header(&mut heights, 2, 6), None);
    assert_eq!(preview_page(&mut heights, 1, 3, 0, -1, 4, true), 2);
    assert_eq!(preview_page(&mut heights, 1, 3, 0, -1, 4, false), 1);
    assert_eq!(preview_page(&mut heights, 1, 3, 3, 1, 99, true), 3);
    assert_eq!(preview_page(&mut heights, 1, 3, 3, 1, 99, false), 1);
    assert_eq!(preview_page(&mut heights, 1, 3, 1, 1, 1, true), 1);
    assert_eq!(preview_page(&mut heights, 1, 0, 1, 1, 10, false), 1);
}

#[test]
fn preview_wraps_wide_glyphs_and_keeps_the_continuation_budget() {
    let mut widths = Widths([2, 0, 2, 2, 1].into_iter());
    assert_eq!(preview_wrap_rows(&mut widths, 3, 1, 3, 1), 7);
    assert_eq!(
        preview_wrap_rows(&mut Widths([3].into_iter()), 0, 0, 1, 0),
        2
    );
    assert_eq!(
        preview_wrap_rows(&mut Widths(std::iter::empty()), 0, 0, 1, 0),
        1
    );
}

struct Keys(Vec<i32>);
impl SelectionSource<usize> for Keys {
    fn own_at(&self, position: usize) -> (i32, usize) {
        (self.0[position], position)
    }
}

#[test]
fn selection_matches_a_reference_map_across_wrap_and_materialization() {
    for reversed in [false, true] {
        let first = if reversed { i32::MIN + 1 } else { i32::MAX - 1 };
        let indices: Vec<_> = (0..129)
            .map(|i| first.wrapping_add(if reversed { -i } else { i }))
            .collect();
        assert!(run_length_eligible(65, 129));
        assert!(!run_length_eligible(64, 129));
        assert!(!run_length_eligible(130, 129));
        let mut run = Some(SelectionRun {
            merger: Keys(indices.clone()),
            mask: new_run_mask(first, reversed, 129, 8),
        });
        let mut singles = HashMap::new();
        let mut reference: HashMap<_, _> = indices
            .iter()
            .copied()
            .enumerate()
            .map(|(i, key)| (key, (i, i as i64 + 8)))
            .collect();
        assert!(!selection_insert(&run, &mut singles, indices[0], 999, 999));
        assert!(run_removed(&[1, 2], 0));
        assert!(!run_removed(&[1, 2], 64));
        assert!(run_removed(&[1, 2], 65));
        let mut order = 136;
        for i in [0, 128, 64, 0, 0, 0, 63, 64] {
            assert!(selection_toggle(
                &mut run,
                &mut singles,
                indices[i],
                i,
                &mut order,
                129
            ));
            if reference.remove(&indices[i]).is_none() {
                reference.insert(indices[i], (i, order));
            }
        }
        assert!(!selection_toggle(
            &mut run,
            &mut singles,
            0,
            usize::MAX,
            &mut order,
            1
        ));
        let run = run.unwrap();
        assert_eq!(run_position(&run.mask, indices[0]), None);
        assert_eq!(run_next(&run.mask, 0), Some(1));
        assert_eq!(run_next(&run.mask, 128), None);
        materialize_selection(&run, &mut singles);
        assert_eq!(
            singles
                .into_iter()
                .map(|(k, v)| (k, (v.item, v.order)))
                .collect::<HashMap<_, _>>(),
            reference
        );
    }
    let mut run = Some(SelectionRun {
        merger: (),
        mask: new_run_mask(5, false, 1, 1),
    });
    let mut singles = HashMap::<_, SelectedItem<usize>>::new();
    assert!(selection_remove(&mut run, &mut singles, 5));
    assert!(run.is_none());
    assert!(!selection_remove(&mut run, &mut singles, 5));
}

#[test]
fn view_bands_meet_at_the_seam_without_hiding_sticky_overhang() {
    assert_eq!(preview_axis(2, 10, 3, true, false), (5, 2, 7));
    assert_eq!(preview_axis(2, 10, 3, false, true), (2, 10, 8));
    assert_eq!(preview_axis(2, 2, 3, false, false), (2, 1, -1));
    assert_eq!(section_axis(5, 10, 2, 1, 5), (7, 5));
    assert_eq!(section_axis(5, 1, 1, 1, 5), (6, -1));
    assert_eq!(inline_slot(4, 3, true), (4, 7, 8));
    assert_eq!(inline_slot(7, 3, false), (5, 4, 3));
    assert_eq!(inline_slot(7, 0, false), (8, 7, 7));
}

#[test]
fn trimming_does_not_drop_part_of_a_cluster() {
    let runes = ['a', '界', 'é', '🦀'];
    assert_eq!(trim_right_prefix(&runes, Some(2)), (&runes[..2], true));
    assert_eq!(trim_right_prefix(&runes, None), (&runes[..], false));
    assert_eq!(trim_ascii_left(10, 6, 2), 6);
    assert_eq!(trim_ascii_left(2, -1, 2), 2);
    assert_eq!(trim_ascii_left(2, 6, 2), 0);
    let mut queue = VecDeque::from([(2, 0), (1, 3), (4, 1)]);
    assert_eq!(trim_drain(&mut queue, 4, 5, 1), (1, 8));
    assert_eq!(queue, [(4, 1)]);
    assert_eq!(trim_drain(&mut queue, 1, 8, -1), (0, 12));
    assert!(queue.is_empty());
}

#[test]
fn sgr_masks_colors_and_incomplete_components() {
    let style = sgr_reset();
    let styled = sgr_style(b"1;4:4;38;2;17;34;51;48;5;123;58;5;4", style);
    assert_eq!((styled.fg, styled.bg, styled.ul), (0x1112233, 123, 4));
    assert_eq!(styled.attr, SGR_BOLD | SGR_UNDERLINE | 3 << SGR_UL_SHIFT);
    let changed = sgr_style(b"22;4:0;39;58;2;9", styled);
    assert_eq!(
        (changed.fg, changed.bg, changed.ul, changed.attr),
        (-1, 123, -1, 0)
    );
    let reset = sgr_style(b";;?;", styled);
    assert_eq!((reset.fg, reset.bg, reset.ul, reset.attr), (-1, -1, -1, 0));
}

#[test]
fn put_inserts_a_unicode_string_between_the_original_fragments() {
    let mut query = vec!['a', 'f'];
    assert_eq!(query_put(&mut query, "é🦀", 1), 3);
    assert_eq!(query, ['a', 'é', '🦀', 'f']);
    assert_eq!(query_put(&mut query, "", 4), 4);
    assert_eq!(query, ['a', 'é', '🦀', 'f']);
}

struct ListRows([i32; 5]);
impl ItemLineCounts for ListRows {
    fn lines(&mut self, index: i32, limit: i32, _count: i32, _gap: i32) -> (i32, bool) {
        let rows = self.0[index as usize];
        (rows.min(limit.max(1)), rows > limit)
    }
}

#[test]
fn wrapped_page_reverses_and_keeps_the_first_legal_step() {
    let mut rows = ListRows([2; 5]);
    let geometry = PageGeometry {
        count: 5,
        height: 5,
        gap: 0,
        scroll_off: 0,
    };
    assert_eq!(wrapped_page_edge(&mut rows, 0, geometry, true), 2);
    assert_eq!(wrapped_page_edge(&mut rows, 4, geometry, false), 3);
    assert_eq!(
        wrapped_page_move(&mut rows, 0, 0, geometry, true, false),
        (2, 3)
    );
    assert_eq!(
        wrapped_page_move(&mut rows, 0, 0, geometry, false, false),
        (0, 0)
    );
    assert_eq!(
        wrapped_page_move(&mut rows, 3, 4, geometry, false, true),
        (2, 2)
    );
}

struct Ends<I>(I);
impl<I: Iterator<Item = usize>> FieldOffsets for Ends<I> {
    fn next_end(&mut self) -> Option<usize> {
        self.0.next()
    }
}

#[derive(Default)]
struct Records(Vec<(usize, usize)>);
impl RecordRanges for Records {
    fn emit(&mut self, begin: usize, end: usize) {
        self.0.push((begin, end));
    }
}

#[test]
fn record_dispatch_keeps_empty_lines_but_not_an_unterminated_tail() {
    let mut emitted = Records::default();
    let block = b"\0abc\0\0unterminated";
    dispatch_records(&mut emitted, &mut Ends(memchr::memchr_iter(0, block)));
    assert_eq!(emitted.0, [(0, 0), (1, 4), (5, 5)]);
}

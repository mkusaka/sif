use std::fs::File;
use std::io::{self, Write};
use std::sync::Mutex;

use sif_tui::{WindowType, make_border_style};
use sif_util::Executor;

use crate::proxy::NativePaneEnv;
use crate::terminal::{CoordinatorEvents, PaneId, Terminal};
use crate::{Chunk, MatchResult, Merger, Revision};

use super::*;

#[derive(Clone, Default)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// The ASCII fixtures only need the renderer's cursor motions. Persist cells
// across frames to test that redraws overwrite old content, not just emit text.
struct Screen {
    cells: Vec<Vec<u8>>,
    red: Vec<Vec<bool>>,
    red_fg: bool,
    x: usize,
    y: usize,
}

impl Screen {
    fn new(width: usize, height: usize) -> Self {
        Self {
            cells: vec![vec![b' '; width]; height],
            red: vec![vec![false; width]; height],
            red_fg: false,
            x: 0,
            y: 0,
        }
    }

    fn apply(&mut self, mut bytes: &[u8]) {
        while let Some((&byte, rest)) = bytes.split_first() {
            bytes = rest;
            match byte {
                b'\r' => self.x = 0,
                b'\x1b' => {
                    assert_eq!(bytes[0], b'[');
                    let end = bytes[1..]
                        .iter()
                        .position(|c| (b'@'..=b'~').contains(c))
                        .unwrap()
                        + 1;
                    let args = std::str::from_utf8(&bytes[1..end]).unwrap();
                    match bytes[end] {
                        b'A' => self.y -= args.parse::<usize>().unwrap(),
                        b'B' => self.y += args.parse::<usize>().unwrap(),
                        b'G' => self.x = args.parse::<usize>().unwrap() - 1,
                        b'm' => self.red_fg = args.contains("38;2;255;0;0"),
                        b'h' | b'l' => (),
                        other => panic!("unexpected CSI {args}{}", char::from(other)),
                    }
                    bytes = &bytes[end + 1..];
                }
                b' '..=b'~' => {
                    let row = &mut self.cells[self.y];
                    let x = self.x.min(row.len() - 1);
                    row[x] = byte;
                    self.red[self.y][x] = self.red_fg;
                    self.x += 1;
                }
                other => panic!("expected an ASCII screen fixture, got {other:#x}"),
            }
        }
    }

    fn rows(&self) -> Vec<&str> {
        self.cells
            .iter()
            .map(|line| std::str::from_utf8(line).unwrap().trim_end())
            .collect()
    }
}

fn terminal(mut opts: Options, width: i32, height: i32) -> (Terminal, Output) {
    opts.unicode = false;
    opts.separator = Some(String::new());
    opts.scrollbar = Some(String::new());
    crate::options::post_process_options(&mut opts);
    let output = Output::default();
    let term = Terminal::with_tty(
        &opts,
        Arc::new(CoordinatorEvents::new()),
        Arc::new(Executor::new("sh -c")),
        crate::options::Printer::discard(),
        &NativePaneEnv::default(),
        File::open("/dev/null").unwrap(),
        Some(Box::new(output.clone())),
    )
    .unwrap();
    {
        let mut state = term.0.state.lock().unwrap();
        state.windows.list = Some(state.renderer.new_window(
            0,
            0,
            width,
            height,
            WindowType::List,
            make_border_style(BorderShape::None, false),
            false,
        ));
        state
            .list_cache
            .prev_lines
            .resize_with(height as usize, ItemLine::default);
    }
    (term, output)
}

fn publish(term: &Terminal, records: &[&[u8]]) {
    let chunks = vec![Arc::new(Chunk::new(
        records
            .iter()
            .enumerate()
            .map(|(i, text)| Item::new(text, i as i32))
            .collect(),
    ))]
    .into();
    let mut merger = Merger::pass(chunks, false, Revision::default(), 0);
    merger.final_ = true;
    let merger = Arc::new(merger);
    term.update_count(records.len(), true, None);
    term.update_list(
        MatchResult {
            merger: Some(Arc::clone(&merger)),
            pass_merger: Some(merger),
            ..MatchResult::default()
        },
        None,
    );
}

fn draw(term: &Terminal, output: &Output) -> Vec<u8> {
    let mut locked = LockedState::lock(&term.0, true);
    locked.print_list(&term.0.config.delimiter);
    locked.print_prompt();
    locked.print_info();
    locked.print_header(&term.0.config.delimiter);
    locked.print_footer(&term.0.config.delimiter);
    locked.renderer.refresh_windows(&[]);
    std::mem::take(&mut *output.0.lock().unwrap())
}

#[test]
fn trims_graphemes_and_recalculates_tabs_from_the_left() {
    let metrics = TextMetrics::new(8, false);
    let text: Vec<_> = "1234\t5678".chars().collect();
    for (width, offset) in [(12, 0), (11, 5), (4, 5), (3, 6), (0, 9)] {
        assert_eq!(
            metrics.trim_left(&text, width, 0),
            (&text[offset..], offset)
        );
    }
    let text: Vec<_> = "xe\u{301}界".chars().collect();
    assert_eq!(metrics.trim_left(&text, 3, 0), (&text[1..], 1));
    assert_eq!(metrics.trim_left(&text, 3, 1), (&text[3..], 3));
    assert_eq!(metrics.trim_right(&text, 2), (&text[..3], true));

    // Like Go, charge a whole tab stop after the pending segment was committed.
    let metrics = TextMetrics::new(4, false);
    let text = ['界', '界', '\t'];
    assert_eq!(metrics.trim_left(&text, 4, 0), (&text[2..], 2));
    assert_eq!(metrics.display_width(&text[1..]), 4);
}

#[test]
fn wraps_default_layout_and_clears_overwritten_rows() {
    let (term, output) = terminal(
        Options {
            layout: LayoutType::Default,
            wrap: true,
            read_zero: true,
            multi_line: true,
            wrap_sign: Some("+ ".into()),
            ..Options::default()
        },
        14,
        7,
    );
    publish(&term, &[b"first", b"long item wraps now", b"last"]);
    let mut screen = Screen::new(14, 7);
    screen.apply(&draw(&term, &output));
    // Same cells as fzf at 14x7, including the order of the wrapped rows.
    assert_eq!(
        screen.rows(),
        [
            "",
            "  last",
            "  long item wr",
            "  + aps now",
            "> first",
            "  3/3",
            ">"
        ]
    );

    publish(&term, &[b"short"]);
    screen.apply(&draw(&term, &output));
    assert_eq!(screen.rows(), ["", "", "", "", "> short", "  1/1", ">"]);
}

#[test]
fn frozen_fields_keep_the_middle_tab_origin() {
    let (term, output) = terminal(
        Options {
            layout: LayoutType::Default,
            tabstop: 2,
            freeze_left: 1,
            ..Options::default()
        },
        14,
        7,
    );
    publish(&term, &[b"1\t2\t3", b"abc blah blah def"]);
    let mut screen = Screen::new(14, 7);
    screen.apply(&draw(&term, &output));
    assert_eq!(
        screen.rows(),
        ["", "", "", "  abc blah b..", "> 1 2 3", "  2/2", ">"]
    );
}

#[test]
fn keep_right_with_an_empty_pattern_matches_the_pass_through_list() {
    let (term, output) = terminal(
        Options {
            layout: LayoutType::Reverse,
            keep_right: true,
            ..Options::default()
        },
        12,
        5,
    );
    publish(&term, &[b"abcdefghijklmnop"]);
    let merger = Arc::clone(&term.0.state.lock().unwrap().list.merger);
    let pattern = Pattern::new("", Default::default(), Arc::new(Default::default()));
    term.update_list(
        MatchResult {
            pass_merger: Some(Arc::clone(&merger)),
            merger: Some(merger),
            ..MatchResult::default()
        },
        Some(Arc::new(pattern)),
    );
    assert!(term.0.state.lock().unwrap().list.display_pattern.is_none());
    let mut screen = Screen::new(12, 5);
    screen.apply(&draw(&term, &output));
    assert_eq!(screen.rows(), [">", "  1/1", "> ..ijklmnop", "", ""]);
}

#[test]
fn horizontal_scroll_keeps_match_highlighting_aligned_with_the_trimmed_text() {
    for (result, query, visible) in [
        (b"abcdefghijklzmnopqrstuvw".as_slice(), "lz", "> ..hijklz.."),
        (b"abcdefghijklzq".as_slice(), "lz", "> ..ghijklzq"),
        (b"abcdefghijklzmnopqrstuvw".as_slice(), "cd", "> abcdefgh.."),
    ] {
        let opts = crate::options::parse_options(
            false,
            &[
                "--layout=reverse".into(),
                "--hscroll-off=0".into(),
                "--color=hl+:#ff0000".into(),
            ],
        )
        .unwrap();
        let (term, output) = terminal(opts, 12, 5);
        publish(&term, &[result]);
        term.0.state.lock().unwrap().list.display_pattern = Some(Arc::new(Pattern::new(
            query,
            Default::default(),
            Arc::new(Default::default()),
        )));
        let mut screen = Screen::new(12, 5);
        screen.apply(&draw(&term, &output));
        assert_eq!(screen.rows()[2], visible);
        let red: Vec<_> = screen.cells[2]
            .iter()
            .zip(&screen.red[2])
            .filter_map(|(&cell, &red)| red.then_some(cell))
            .collect();
        assert_eq!(red, query.as_bytes());
    }
}

#[test]
fn an_inline_header_owns_its_frame_colors_below_a_top_margin() {
    let opts = crate::options::parse_options(
        false,
        &[
            "--layout=reverse".into(),
            "--list-border=sharp".into(),
            "--header-border=inline".into(),
            "--header=heading".into(),
            "--margin=2,0,0,0".into(),
            "--color=header-border:#ff0000".into(),
        ],
    )
    .unwrap();
    let (term, output) = terminal(opts, 80, 24);
    let (width, height, header_row, list_row, border_col) = {
        let mut state = term.0.state.lock().unwrap();
        state.resize_windows(&term.0.config, None, false);
        (
            state.renderer.max_x() as usize,
            state.renderer.max_y() as usize,
            state.windows.get(WindowId::Header).top() as usize,
            state.windows.get(WindowId::List).top() as usize,
            state.windows.list_border.as_ref().unwrap().left() as usize,
        )
    };
    let mut screen = Screen::new(width, height);
    screen.apply(&draw(&term, &output));
    assert_eq!(screen.cells[header_row][border_col], b'|');
    assert!(
        screen.red[header_row][border_col],
        "header side uses header-border color"
    );
    let divider = header_row + 1;
    assert_eq!(screen.cells[divider][border_col + 1], b'-');
    assert!(
        screen.red[divider][border_col + 1],
        "the divider belongs to the header"
    );
    assert_eq!(screen.cells[list_row][border_col], b'|');
    assert!(
        !screen.red[list_row][border_col],
        "list side keeps its own color"
    );
}

#[test]
fn showing_a_preview_does_not_repaint_an_unchanged_outer_frame() {
    let mut opts = Options {
        border_shape: BorderShape::Sharp,
        ..Options::default()
    };
    opts.preview.command = "echo preview".into();
    opts.preview.border = BorderShape::None;
    opts.preview.hidden = true;
    let (term, output) = terminal(opts, 80, 24);
    let mut state = term.0.state.lock().unwrap();
    state.resize_windows(&term.0.config, None, true);
    state.renderer.refresh_windows(&[]);
    let frame = b"--------------------";
    assert!(memchr::memmem::find(&std::mem::take(&mut *output.0.lock().unwrap()), frame).is_some());

    state.previews[PaneId::Primary].active_opts_mut().hidden = false;
    state.resize_windows(&term.0.config, Some(PaneId::Primary), false);
    state.renderer.refresh_windows(&[]);
    assert!(state.previews.primary().has_preview_window());
    assert!(memchr::memmem::find(&output.0.lock().unwrap(), frame).is_none());
}

#[test]
fn preview_resize_clears_stale_text_but_preserves_a_live_result() {
    for (active, version, shown) in [(true, 1, "old preview"), (true, 0, ""), (false, 1, "")] {
        let mut opts = Options::default();
        opts.preview.border = BorderShape::None;
        let (term, output) = terminal(opts, 20, 5);
        let mut state = term.0.state.lock().unwrap();
        let pane = &mut state.previews[PaneId::Primary];
        pane.active = active;
        pane.output.result.version = version;
        let mut old_window = state.renderer.new_window(
            1,
            1,
            12,
            3,
            WindowType::Preview,
            make_border_style(BorderShape::None, false),
            false,
        );
        old_window.move_to(&mut state.renderer, 0, 0);
        old_window.print(&mut state.renderer, b"old preview");
        state.create_preview_windows(1, 1, 12, 3);
        state.renderer.refresh_windows(&[]);
        let mut screen = Screen::new(20, 5);
        screen.apply(&std::mem::take(&mut *output.0.lock().unwrap()));
        assert_eq!(
            screen.rows()[1].trim_start(),
            shown,
            "active={active}, version={version}"
        );
    }
}

#[test]
fn inline_right_clears_a_shrinking_count_and_preserves_held_list() {
    let (term, output) = terminal(
        Options {
            layout: LayoutType::Reverse,
            info_style: InfoStyle::InlineRight,
            info_prefix: "xx ".into(),
            header: vec!["header".into()],
            ..Options::default()
        },
        18,
        4,
    );
    publish(&term, &[b"one", b"two"]);
    term.update_count(100_000, true, None);
    let mut screen = Screen::new(18, 4);
    screen.apply(&draw(&term, &output));
    assert_eq!(
        screen.rows(),
        [">     xx 2/100000", "  header", "> one", "  two"]
    );
    {
        let mut state = term.0.state.lock().unwrap();
        state.tracking.blocked = true;
        state.tracking.key = b"not yet".to_vec();
        state.tracking.sync = true;
        state.info.reading = true;
    }
    let merger = Arc::new(Merger::empty(Revision::default()));
    term.update_list(
        MatchResult {
            merger: Some(Arc::clone(&merger)),
            pass_merger: Some(merger),
            ..MatchResult::default()
        },
        None,
    );
    term.0.state.lock().unwrap().info.count = 2;
    screen.apply(&draw(&term, &output));
    assert_eq!(
        screen.rows(),
        [">          xx 0/2", "  header", "> one", "  two"]
    );
}

#[test]
fn header_line_in_its_own_window_shows_the_first_line_of_the_item() {
    for (own_window, shown, hidden) in [(true, "one", "three"), (false, "three", "one")] {
        let (term, output) = terminal(
            Options {
                layout: LayoutType::Default,
                read_zero: true,
                multi_line: true,
                header_lines: 1,
                ..Options::default()
            },
            14,
            7,
        );
        if own_window {
            let mut state = term.0.state.lock().unwrap();
            state.windows.header = Some(state.renderer.new_window(
                7,
                0,
                14,
                1,
                WindowType::Header,
                make_border_style(BorderShape::None, false),
                false,
            ));
        }
        term.update_header(vec![Item::new(b"one\ntwo\nthree", 0)]);
        let screen = String::from_utf8(draw(&term, &output)).unwrap();
        assert!(screen.contains(shown), "{screen:?}");
        assert!(!screen.contains(hidden), "{screen:?}");
    }
}

#[test]
fn an_overlong_middle_without_colors_is_cut_on_the_left() {
    let (term, output) = terminal(
        Options {
            layout: LayoutType::Reverse,
            freeze_left: 2,
            ..Options::default()
        },
        29,
        3,
    );
    publish(&term, &[b"tab\tseparated\tline"]);
    let mut screen = Screen::new(29, 3);
    screen.apply(&draw(&term, &output));
    // Same cells as fzf.
    assert_eq!(screen.rows()[2], "> tab     separated..line");
}

#[test]
fn a_huge_gap_does_not_overflow_row_counts() {
    for (wrap, scroll_off) in [(false, 0), (true, 0), (false, 5), (true, 5)] {
        let (term, _output) = terminal(
            Options {
                gap: i32::MAX,
                wrap,
                scroll_off,
                ..Options::default()
            },
            20,
            5,
        );
        publish(&term, &[b"a", b"b", b"c"]);
        let mut state = term.0.state.lock().unwrap();
        for cursor in [2, 0, 1] {
            state.list.cy = cursor;
            state.constrain();
            assert_eq!((state.list.cy, state.list.offset), (cursor, cursor));
        }
    }
}

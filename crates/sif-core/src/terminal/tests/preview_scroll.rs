use super::*;

#[test]
fn preview_wrap_counts_ambiguous_width() {
    let pane = new_preview_test_pane(PreviewOpts {
        wrap: true,
        wrap_word: true,
        ..default_preview_opts("")
    });
    let mut measure = pane.measure(context());
    measure.geometry = Some((5, 3));
    measure.wrap_sign_width = 0;
    let words = "·· ··".as_bytes();
    assert_eq!(measure.word_wrap_ansi_line(words, 5, 0), [words]);
    assert_eq!(measure.preview_line_height("···".as_bytes()), (1, false));
    measure.context.metrics = TextMetrics::new(8, true);
    assert_eq!(
        measure.word_wrap_ansi_line(words, 5, 0),
        ["··".as_bytes(); 2]
    );
    assert_eq!(measure.preview_line_height("···".as_bytes()), (2, false));
}
use crate::options::{Options, default_preview_opts, post_process_options};
use crate::terminal::preview::{PaneId, Previews};
use crate::terminal::render::Decorations;
use sif_tui::{BorderShape, Palette, WindowType, make_border_style};

#[derive(Default)]
struct PreviewTextWindow {
    line: i32,
    column: i32,
    text: Vec<u8>,
    sequences: Vec<Vec<u8>>,
}

impl PreviewSurface for PreviewTextWindow {
    fn width(&self) -> i32 {
        40
    }
    fn height(&self) -> i32 {
        3
    }
    fn x(&self) -> i32 {
        self.column
    }
    fn y(&self) -> i32 {
        self.line
    }
    fn move_to(&mut self, y: i32, x: i32) {
        (self.line, self.column) = (y, x);
    }
    fn move_and_clear(&mut self, y: i32, x: i32) {
        self.move_to(y, x);
    }
    fn fill(&mut self, text: &[u8]) -> FillReturn {
        if text == b"\n" {
            self.move_to(self.line + 1, 0);
        } else {
            self.text.extend_from_slice(text);
        }
        FillReturn::Continue
    }
    fn cfill(&mut self, _: ColorPair, text: &[u8]) -> FillReturn {
        self.fill(text)
    }
    fn pass_through(&mut self, bytes: &[u8]) {
        self.sequences.push(bytes.to_vec());
    }
    fn redraw_spinner(&mut self) {}
    fn link_begin(&mut self, _: &[u8], _: &[u8]) {}
    fn link_end(&mut self) {}
}

fn new_preview_test_pane(preview: PreviewOpts) -> PreviewPane {
    let mut opts = Options {
        preview,
        ..Options::default()
    };
    post_process_options(&mut opts);
    let palette = Palette::default();
    let metrics = TextMetrics::new(8, false);
    let decorations = Decorations::new(&opts, metrics, &palette);
    let mut panes = Previews::new(&opts, &palette, metrics, &decorations, true, false);
    let (mut renderer, _) = LightRenderer::with_output(
        std::fs::File::open("/dev/null").unwrap(),
        Box::new(std::io::sink()),
        sif_tui::EMPTY_THEME,
        palette,
        false,
        8,
        false,
        false,
        Box::new(|height| height),
    );
    panes[PaneId::Primary].window = Some(renderer.new_window(
        0,
        0,
        40,
        3,
        WindowType::Preview,
        make_border_style(BorderShape::None, true),
        true,
    ));
    panes.take_primary()
}

fn context() -> PreviewContext {
    PreviewContext {
        metrics: TextMetrics::new(8, false),
        term_size: TermSize::default(),
        unicode: true,
        colored: true,
        tmux: false,
        scrollbar: false,
        info_color: ColorPair::default(),
    }
}

fn lines(data: &[&[u8]]) -> Arc<[Arc<[u8]>]> {
    data.iter().map(|line| Arc::from(*line)).collect()
}
const IMAGE: &[u8] = b"\x1b]1337;File=inline=1:AAAA\x07";
const SIXEL: &[u8] = b"\x1bPq#0~~--\x1b\\";

#[test]
fn preview_wrapped_image_with_unknown_pixel_height() {
    for (name, seq, reserve_window) in [
        (
            "Kitty placeholder",
            b"\x1bPtmux;\x1b\x1b_Ga=T,U=1,f=32;AAAA\x1b\x1b\\\x1b\\".as_slice(),
            false,
        ),
        ("Sixel", b"\x1bP0;1;0q#0~~\x1b\\", true),
        (
            "wrapped Sixel",
            b"\x1bPtmux;\x1b\x1bP0;1;0q#0~~\x1b\x1b\\\x1b\\",
            true,
        ),
        ("iTerm", IMAGE, true),
        (
            "wrapped iTerm",
            b"\x1bPtmux;\x1b\x1b]1337;File=inline=1:AAAA\x07\x1b\\",
            true,
        ),
    ] {
        let mut window = PreviewTextWindow::default();
        let pane = new_preview_test_pane(default_preview_opts(""));
        let placeholder = b"preview placeholder";
        render_preview_text(
            &mut window,
            pane.measure(context()),
            &mut Previewed::default(),
            3,
            &lines(&[seq, placeholder]),
            0,
            false,
        );
        assert_eq!(window.sequences, [seq], "{name}");
        assert_ne!(
            memchr::memmem::find(&window.text, placeholder).is_some(),
            reserve_window,
            "{name}"
        );
    }
}

#[test]
fn a_preview_header_is_fixed_only_if_a_body_row_can_still_be_shown() {
    for (header_lines, data, expected) in [
        (0, &[b"abcdefgh".as_slice(), b"body"][..], (0, 0)),
        (1, &[b"abcdefgh".as_slice(), b"body"][..], (1, 2)),
        (1, &[b"abcdefgh".as_slice()][..], (0, 0)),
        (2, &[b"abcdefgh".as_slice()][..], (0, 0)),
        (1, &[b"abcdefghijk".as_slice(), b"body"][..], (0, 0)),
        (1, &[IMAGE, b"body"][..], (0, 0)),
    ] {
        let pane = new_preview_test_pane(PreviewOpts {
            header_lines,
            wrap: true,
            ..default_preview_opts("")
        });
        let measure = PreviewMeasure {
            geometry: Some((5, 3)),
            wrap_sign_width: 0,
            ..pane.measure(context())
        };
        assert_eq!(
            measure.preview_header_size(&lines(data)),
            expected,
            "{header_lines} header lines, data={data:?}"
        );
    }
}

#[test]
fn initial_preview_offset_waits_for_a_fixed_header_and_requested_line() {
    use std::sync::mpsc;
    use std::time::Duration;

    // Bound the parser call as a regression check for progress as well as
    // the result: a broken component stream could otherwise loop forever.
    let (done, completed) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let term = crate::terminal::test_terminal(Options::default());
        crate::terminal::tests::publish(&term, crate::Revision::default(), true, &[b"9 source"]);
        let item = term.0.state.lock().unwrap().list.current_owned_item();
        let pane = new_preview_test_pane(PreviewOpts {
            header_lines: 1,
            wrap: true,
            ..default_preview_opts("")
        });
        let measure = PreviewMeasure {
            wrap_sign_width: 0,
            ..pane.measure(context())
        };
        let mut opts = pane.active_opts().clone();
        let output = [
            b"abcdefgh".as_slice(),
            b"2",
            b"3",
            b"4",
            b"5",
            b"6",
            b"7",
            b"8",
        ];
        for (scroll, count, spinning, has_window, expected) in [
            ("", 8, true, true, (0, false)),
            ("+13-2-/2+70", 8, true, false, (0, true)),
            // Line 13 minus two, minus half of the six body rows;
            // the expression after the first fraction is ignored.
            ("+13-2-/2+70", 8, true, true, (7, false)),
            ("+13-2-/2+70", 7, true, true, (7, true)),
            ("+13-2-/2+70", 7, false, true, (7, false)),
            ("+2-/3", 1, true, true, (0, true)),
            ("+1/0", 1, true, true, (0, false)),
            ("+5-2", 8, true, true, (2, false)),
            ("+{1}-2", 8, true, true, (6, false)),
        ] {
            opts.scroll = scroll.into();
            let measure = PreviewMeasure {
                opts: &opts,
                geometry: has_window.then_some((5, 8)),
                ..measure
            };
            let result = PreviewResult {
                lines: lines(&output[..count]),
                item: item.clone(),
                spinner: if spinning {
                    "*".into()
                } else {
                    Default::default()
                },
                ..PreviewResult::default()
            };
            assert_eq!(
                measure.evaluate_scroll_offset(
                    ScrollPlaceholders {
                        config: &term.0.config,
                        last_action: &crate::actions::Action::new(
                            crate::actions::ActionType::Start
                        ),
                        prompt: "> "
                    },
                    &result,
                ),
                expected,
                "{scroll}, {count} lines, spinning={spinning}, window={has_window}"
            );
        }
        done.send(()).unwrap();
    });
    match completed.recv_timeout(Duration::from_millis(400)) {
        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => worker.join().unwrap(),
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("offset expression did not terminate"),
    }
}

#[test]
fn preview_last_page_before_draw() {
    let cursor = [IMAGE, b"\x1b[?25h"].concat();
    let indented = [b"  ".as_slice(), IMAGE, b"\n"].concat();
    for (name, input, bottom) in [
        ("fits", lines(&[b"one", b"two", b"three"]), 0),
        ("image then text", lines(&[IMAGE, b"after"]), 1),
        ("text then image", lines(&[b"before", IMAGE]), 1),
        ("trailing blanks", lines(&[IMAGE, b"\n", b"\x1b[?25h"]), 0),
        (
            "blank page after image",
            lines(&[b"before", IMAGE, b"\n", b"\n", b"\n", b"\x1b[?25h"]),
            1,
        ),
        (
            "blank page after text",
            lines(&[b"before", b"text", b"\n", b"\n", b"\n", b"\n"]),
            3,
        ),
        ("cursor after image", lines(&[&cursor, b"\n"]), 0),
        ("indented image", lines(&[&indented, b""]), 0),
        ("sixel", lines(&[SIXEL, b"after"]), 1),
        (
            "wrapped sixel",
            lines(&[b"\x1bPtmux;\x1b\x1bPq#0~~--\x1b\x1b\\\x1b\\", b"after"]),
            1,
        ),
        (
            "unsafe sequence",
            lines(&[b"\x1b]1337;File=inline=1:A\tB\x07", b"after"]),
            0,
        ),
    ] {
        let mut pane = new_preview_test_pane(default_preview_opts(""));
        pane.output.result.lines = input;
        for wrap in [false, true] {
            pane.active_opts_mut().wrap = wrap;
            assert_eq!(
                pane.preview_scroll(context()).bottom,
                bottom,
                "{name}, wrap={wrap}"
            );
        }
    }
}

#[test]
fn preview_scroll_after_trailing_blanks() {
    let mut pane = new_preview_test_pane(default_preview_opts(""));
    let check = |pane: &mut PreviewPane, expected_lines, expected_bottom| {
        let scroll = pane.preview_scroll(context());
        assert_eq!(
            (scroll.body_lines, scroll.bottom),
            (expected_lines, expected_bottom)
        );
    };
    pane.output.result.lines = lines(&[b"before", IMAGE]);
    check(&mut pane, 2, 1);
    pane.output.result.lines = lines(&[b"before", IMAGE, b"\n", b"\x1b[?25h\n"]);
    check(&mut pane, 2, 1);
    pane.active_opts_mut().wrap = true;
    check(&mut pane, 2, 1);
    pane.output.result.lines = lines(&[
        b"before",
        IMAGE,
        b"\n",
        b"\x1b[?25h\n",
        b"\x1b[31mafter\x1b[m\n",
    ]);
    check(&mut pane, 5, 2);
    pane.output.result.version += 1;
    pane.output.result.lines = lines(&[IMAGE, b"\n", b"\n", b"\n", b"\n"]);
    check(&mut pane, 1, 0);
}

#[test]
fn preview_scroll_trailing_controls() {
    let mut data = vec![Arc::<[u8]>::from(b"\x1b[0m\n".as_slice()); 100_000];
    data[0] = Arc::from(b"START\n".as_slice());
    let mut pane = new_preview_test_pane(default_preview_opts(""));
    // Stable Rust's test harness has no benchmark attribute. Keep the workload
    // and black-box the measurements for a test/benchmark runner.
    for _ in 0..10 {
        pane.output.result.version += 1;
        for n in (10_000..=data.len()).step_by(10_000) {
            pane.output.result.lines = data[..n].into();
            std::hint::black_box(pane.preview_scroll(context()));
        }
    }
}

#[test]
fn preview_sixel_height_after_resize() {
    let mut pane = new_preview_test_pane(PreviewOpts {
        header_lines: 1,
        ..default_preview_opts("")
    });
    pane.output.result.lines = lines(&[SIXEL, b"after"]);
    let mut ctx = context();
    ctx.term_size = TermSize {
        lines: 24,
        px_height: 96,
        ..TermSize::default()
    };
    assert_eq!(pane.preview_scroll(ctx).bottom, 1);
    ctx.term_size.px_height = 144;
    let scroll = pane.preview_scroll(ctx);
    assert_eq!((scroll.bottom, scroll.header_lines), (0, 0));
    pane.active_opts_mut().header_lines = 0;
    pane.output.result.lines = lines(&[b"before", SIXEL, b"\x1b[?25h"]);
    assert_eq!(pane.preview_scroll(ctx).bottom, 0);
}

#[test]
fn preview_sixel_trailing_text() {
    let mut ctx = context();
    ctx.term_size = TermSize {
        lines: 24,
        px_height: 144,
        ..TermSize::default()
    };
    for (suffix, want) in [
        (b"".as_slice(), 2),
        (b"\x1b[0m", 2),
        (b" \x1b[?25h", 2),
        (b"\x1b[0mcaption", 3),
    ] {
        let mut window = PreviewTextWindow::default();
        let pane = new_preview_test_pane(default_preview_opts(""));
        let line = [SIXEL, suffix].concat();
        let measure = pane.measure(ctx);
        let rows = measure.preview_line_height(&line).0;
        let height = window.height();
        render_preview_text(
            &mut window,
            measure,
            &mut Previewed::default(),
            height,
            &lines(&[&line]),
            0,
            false,
        );
        assert_eq!((rows, window.y()), (want, want), "{suffix:?}");
    }
}

#[test]
fn preview_indented_sixel_caption() {
    let mut pane = new_preview_test_pane(PreviewOpts {
        wrap: true,
        ..default_preview_opts("")
    });
    let mut ctx = context();
    ctx.term_size = TermSize {
        lines: 24,
        px_height: 144,
        ..TermSize::default()
    };
    for word in [false, true] {
        pane.active_opts_mut().wrap_word = word;
        for n in 36..=37 {
            pane.output.result.version += 1;
            let line = [b"    \x1bPq#0~~-\x1b\\".as_slice(), &vec![b'x'; n]].concat();
            pane.output.result.lines = lines(&[&line, b"after"]);
            assert_eq!(
                pane.preview_scroll(ctx).bottom,
                n as i32 - 36,
                "word={word}, caption={n}"
            );
        }
    }
}

#[test]
fn preview_sixel_caption_after_resize() {
    let mut pane = new_preview_test_pane(PreviewOpts {
        wrap: true,
        ..default_preview_opts("")
    });
    let mut ctx = context();
    ctx.term_size = TermSize {
        columns: 80,
        lines: 24,
        px_width: 640,
        px_height: 144,
    };
    let line = [b"    \x1bPq\"1;1;304;6#0~~-\x1b\\".as_slice(), &[b'x'; 37]].concat();
    pane.output.result.lines = lines(&[&line, b"after"]);
    assert_eq!(pane.preview_scroll(ctx).bottom, 0);
    ctx.term_size.px_width = 800;
    assert_eq!(pane.preview_scroll(ctx).bottom, 1);
}

#[test]
fn preview_images_on_same_line() {
    let short = b"\x1bPq#0~~-\x1b\\";
    let mut pane = new_preview_test_pane(default_preview_opts(""));
    let mut ctx = context();
    ctx.term_size = TermSize {
        lines: 24,
        px_height: 144,
        ..TermSize::default()
    };
    pane.output.result.lines = lines(&[&[short, SIXEL, short].concat(), b"after"]);
    assert_eq!(pane.preview_scroll(ctx).bottom, 0);
    let mut window = PreviewTextWindow::default();
    let height = window.height();
    render_preview_text(
        &mut window,
        pane.measure(ctx),
        &mut Previewed::default(),
        height,
        &pane.output.result.lines[..1],
        0,
        false,
    );
    assert_eq!((window.y(), window.sequences.len()), (2, 3));
}

#[test]
fn word_wrap_ansi_line() {
    let pane = new_preview_test_pane(default_preview_opts(""));
    let measure = PreviewMeasure {
        wrap_sign_width: 2,
        ..pane.measure(context())
    };
    for (input, width, indent, want) in [
        (
            b"hello world".as_slice(),
            7,
            0,
            vec![b"hello".as_slice(), b"world"],
        ),
        (b"hello world", 11, 1, vec![b"hello", b"world"]),
        (b"hello", 10, 0, vec![b"hello"]),
        (
            b"\x1b[31mhello \x1b[32mworld",
            8,
            0,
            vec![b"\x1b[31mhello", b"\x1b[32mworld"],
        ),
        (b"abcdefghij", 5, 0, vec![b"abcdefghij"]),
        (b"aa bb cc dd", 5, 0, vec![b"aa bb", b"cc", b"dd"]),
        (b"", 10, 0, vec![b""]),
        (b"\thi there", 15, 0, vec![b"\thi", b"there"]),
        (b"hello\tworld", 13, 0, vec![b"hello\tworld"]),
        (b"hello\tworld", 12, 0, vec![b"hello", b"world"]),
    ] {
        assert_eq!(
            measure.word_wrap_ansi_line(input, width, indent),
            want,
            "{input:?}"
        );
    }
    assert_eq!(
        measure
            .word_wrap_ansi_line(
                b"\x1b]8;;http://example.com\x1b\\click here\x1b]8;;\x1b\\",
                8,
                0
            )
            .len(),
        2
    );
}

#[test]
fn preview_scrollbar_of_a_long_text() {
    let scroll = PreviewScroll {
        header_lines: 0,
        header_rows: 0,
        body_lines: 100_000_000,
        body_rows: 60,
        bottom: 99_999_941,
    };
    assert_eq!(scroll.scrollbar(0), (1, 0));
    assert_eq!(scroll.scrollbar(50_000_000), (1, 29));
    assert_eq!(scroll.scrollbar(99_999_941), (1, 59));
}

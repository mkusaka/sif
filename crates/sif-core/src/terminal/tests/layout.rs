use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use crate::options::{default_options, parse_preview_window, post_process_options};
use crate::proxy::NativePaneEnv;
use sif_util::Executor;

use super::*;

fn minimal_opts() -> Options {
    let mut opts = default_options(&|_| None);
    post_process_options(&mut opts);
    opts
}

fn measure(opts: &Options) -> LayoutMeasure<&PreviewOpts> {
    let metrics = TextMetrics::new(8, false);
    LayoutMeasure {
        layout: LayoutState::new(opts),
        borders: Borders::new(opts, true, metrics),
        primary: &opts.preview,
        has_previewer: !opts.preview.command.is_empty(),
        inputless: opts.inputless,
        info_style: opts.info_style,
        separator_auto: true,
        separator_len: 1,
        scrollbar: true,
        header_visible: true,
        header_first: opts.header_first,
        header_lines: opts.header_lines,
        header0_lines: opts.header.len() as i32,
        footer_lines: opts.footer.len() as i32,
        needs_list_row: true,
    }
}

fn terminal(opts: &mut Options, output: impl Write + Send + 'static) -> Terminal {
    post_process_options(opts);
    Terminal::with_tty(
        opts,
        Arc::new(super::super::CoordinatorEvents::new()),
        Arc::new(Executor::new("sh -c")),
        crate::options::Printer::discard(),
        &NativePaneEnv::default(),
        File::open("/dev/null").unwrap(),
        Some(Box::new(output)),
    )
    .unwrap()
}

fn geometry(w: &LightWindow) -> (i32, i32, i32, i32) {
    (w.top(), w.left(), w.width(), w.height())
}

#[test]
fn fit_proportional_margin_and_padding_around_a_fixed_border() {
    let cells = |size| SizeSpec {
        size,
        percent: false,
    };
    let opts = Options {
        border_shape: BorderShape::Sharp,
        margin: [cells(4.0), cells(8.0), cells(4.0), cells(8.0)],
        padding: [cells(2.0); 4],
        ..minimal_opts()
    };
    let measure = measure(&opts);
    let (_, size) = measure.window_layout(22, 12, false);
    assert_eq!(size.margin, [3, 7, 3, 7]);
    assert_eq!(size.padding, [1, 1, 1, 1]);
    assert_eq!((size.width, size.height), (6, 4));
    assert_eq!((size.min_list_height, size.min_preview_height), (3, 0));

    let (_, size) = measure.window_layout(3, 1, false);
    assert_eq!(size.margin, [1, 2, 1, 2]);
    assert_eq!(size.padding, [0; 4]);
}

#[test]
fn fit_shrinks_even_very_large_absolute_spacing() {
    let opts = Options {
        margin: [SizeSpec {
            size: f64::from(i32::MAX) * 2.0,
            percent: false,
        }; 4],
        ..minimal_opts()
    };
    let (_, size) = measure(&opts).window_layout(80, 24, false);
    assert_eq!(size.margin, [10, 38, 10, 38]);
    assert_eq!((size.width, size.height), (4, 4));
}

#[test]
fn fit_reserves_embedded_header_only_when_it_fits() {
    let opts = Options {
        header: vec!["header".into(); 6],
        ..minimal_opts()
    };
    let measure = measure(&opts);
    assert_eq!(measure.window_layout(80, 9, false).1.min_list_height, 9);
    assert_eq!(measure.window_layout(80, 8, false).1.min_list_height, 3);
}

#[test]
fn adaptive_height_with_inline_sections() {
    let opts = Options {
        list_border_shape: BorderShape::Rounded,
        header_lines_shape: BorderShape::Inline,
        header_lines: 1,
        ..minimal_opts()
    };
    let measure = measure(&opts);
    assert_eq!(measure.adaptive_height(80, 9, 24), 15);
    assert_eq!(measure.adaptive_height(80, 9, 12), 12);
}

#[test]
fn adaptive_height_above_preview_stops_at_first_primary_height() {
    let mut opts = minimal_opts();
    opts.preview.command = "echo preview".into();
    parse_preview_window(&mut opts.preview, "up,40%,<5(up,12)", false).unwrap();
    let measure = measure(&opts);
    assert_eq!(
        measure.window_layout(80, 12, true).0,
        PreviewVariant::Alternative
    );
    assert_eq!(measure.window_layout(80, 13, true).0, PreviewVariant::Main);
    assert_eq!(measure.adaptive_height(80, 3, 24), 13);
}

#[test]
fn next_preview_threshold_ignores_dragging_and_a_hidden_separator() {
    let mut opts = Options {
        info_style: InfoStyle::Hidden,
        ..minimal_opts()
    };
    opts.preview.command = "echo preview".into();
    parse_preview_window(&mut opts.preview, "next,5,border-bottom,<6(next,2)", false).unwrap();
    opts.preview.drag_size = 1;
    opts.preview.hidden = true;
    opts.preview.was_separator = true;
    let mut measure = measure(&opts);
    measure.needs_list_row = false;
    let main = &opts.preview;
    assert_eq!(measure.separator_length(None), 0);
    assert_eq!(measure.separator_length(Some(main)), 1);
    let (variant, size) = measure.window_layout(80, 8, true);
    assert_eq!(variant, PreviewVariant::Main);
    assert_eq!((size.min_list_height, size.min_preview_height), (2, 0));
    assert_eq!(
        measure.window_layout(80, 7, true).0,
        PreviewVariant::Alternative
    );
}

#[test]
fn next_without_a_previewer_gets_an_input_window_in_each_layout() {
    for kind in [
        LayoutType::Default,
        LayoutType::Reverse,
        LayoutType::ReverseList,
    ] {
        let mut opts = Options {
            layout: kind,
            list_border_shape: BorderShape::Rounded,
            info_style: InfoStyle::Hidden,
            ..default_options(&|_| None)
        };
        opts.preview.position = WindowPosition::Next;
        let terminal = terminal(&mut opts, io::sink());
        let mut state = terminal.0.state.lock().unwrap();
        state.resize_windows(&terminal.0.config, None, false);
        let height = state.renderer.max_y();
        let frame = state.windows.list_border.as_ref().unwrap();
        let input = state.windows.get(WindowId::Input);
        assert!(!state.previews.primary().has_preview_window());
        assert_eq!(state.separator_length(None), 0);
        assert_eq!(input.height(), 1);
        if kind == LayoutType::Reverse {
            assert_eq!(input.top(), 0);
            assert_eq!(frame.top(), input.height());
        } else {
            assert_eq!(frame.top(), 0);
            assert_eq!(input.top(), height - 1);
        }
        assert_eq!(frame.height(), height - 1);
    }
}

#[test]
fn preview_placement_preserves_the_outer_right_edge_and_left_gap() {
    use WindowPosition::{Down, Left, Next, Right, Up};
    for (position, kind) in [
        (Left, LayoutType::Default),
        (Right, LayoutType::Default),
        (Up, LayoutType::Default),
        (Down, LayoutType::Default),
        (Next, LayoutType::Default),
        (Next, LayoutType::Reverse),
        (Next, LayoutType::ReverseList),
    ] {
        let mut opts = Options {
            border_shape: BorderShape::Rounded,
            layout: kind,
            ..default_options(&|_| None)
        };
        opts.preview.command = "echo preview".into();
        opts.preview.position = position;
        opts.preview.border = BorderShape::None;
        opts.preview.size = SizeSpec {
            size: 4.0,
            percent: false,
        };
        let terminal = terminal(&mut opts, io::sink());
        let mut state = terminal.0.state.lock().unwrap();
        state.resize_windows(&terminal.0.config, None, false);
        let (w, h) = (state.renderer.max_x(), state.renderer.max_y());
        let (preview, list, input_top) = match position {
            Left => ((1, 2, 5, h - 2), (1, 8, w - 9, h - 2), None),
            Right => ((1, w - 6, 5, h - 2), (1, 2, w - 8, h - 2), None),
            Up => ((1, 2, w - 3, 4), (5, 2, w - 3, h - 6), None),
            Down => ((h - 5, 2, w - 3, 4), (1, 2, w - 3, h - 6), None),
            Next if kind == LayoutType::Reverse => {
                ((3, 2, w - 3, 4), (7, 2, w - 3, h - 8), Some(1))
            }
            Next => ((h - 7, 2, w - 3, 4), (1, 2, w - 3, h - 8), Some(h - 3)),
            WindowPosition::Center => unreachable!(),
        };
        assert_eq!(
            geometry(state.previews.primary().border.as_ref().unwrap()),
            preview,
            "{position:?}, {kind:?}"
        );
        assert_eq!(
            geometry(state.windows.get(WindowId::List)),
            list,
            "{position:?}, {kind:?}"
        );
        assert_eq!(
            state.windows.input.as_ref().map(LightWindow::top),
            input_top
        );
        assert!(state.previews.primary().active);
    }
}

#[test]
fn a_side_preview_only_borrows_a_column_from_an_eligible_outer_border() {
    for (position, outer, border, right_inset) in [
        (
            WindowPosition::Left,
            BorderShape::None,
            BorderShape::None,
            0,
        ),
        (
            WindowPosition::Right,
            BorderShape::None,
            BorderShape::None,
            0,
        ),
        (
            WindowPosition::Right,
            BorderShape::Rounded,
            BorderShape::Right,
            2,
        ),
    ] {
        let mut opts = Options {
            border_shape: outer,
            ..minimal_opts()
        };
        opts.preview.command = "echo preview".into();
        opts.preview.position = position;
        opts.preview.border = border;
        let terminal = terminal(&mut opts, io::sink());
        let mut state = terminal.0.state.lock().unwrap();
        state.resize_windows(&terminal.0.config, None, false);
        let rightmost = if position == WindowPosition::Left {
            state.windows.get(WindowId::List)
        } else {
            state.previews.primary().border.as_ref().unwrap()
        };
        assert_eq!(
            rightmost.left() + rightmost.width(),
            state.renderer.max_x() - right_inset
        );
    }
}

#[test]
fn preview_content_reserves_the_border_and_optional_scrollbar() {
    for (shape, scrollbar, expected) in [
        (BorderShape::Sharp, true, (3, 5, 16, 8)),
        (BorderShape::Left, true, (2, 5, 17, 10)),
        (BorderShape::None, true, (2, 3, 19, 10)),
        (BorderShape::None, false, (2, 3, 20, 10)),
    ] {
        let mut opts = Options {
            unicode: false,
            scrollbar: Some(if scrollbar { "#" } else { "" }.into()),
            ..minimal_opts()
        };
        opts.preview.border = shape;
        let terminal = terminal(&mut opts, io::sink());
        let mut state = terminal.0.state.lock().unwrap();
        state.create_preview_windows(2, 3, 20, 10);
        let pane = state.previews.primary();
        assert_eq!(geometry(pane.border.as_ref().unwrap()), (2, 3, 20, 10));
        assert_eq!(
            geometry(pane.window.as_ref().unwrap()),
            expected,
            "{shape:?}"
        );
    }
}

#[test]
fn separate_sections_align_with_the_list_and_leave_room_for_their_frames() {
    for (outer, list, header_shape, input_left, header_inset) in [
        (
            BorderShape::Rounded,
            BorderShape::Top,
            BorderShape::Bottom,
            0,
            0,
        ),
        (
            BorderShape::None,
            BorderShape::Top,
            BorderShape::Sharp,
            0,
            3,
        ),
        (
            BorderShape::None,
            BorderShape::Rounded,
            BorderShape::Bottom,
            2,
            1,
        ),
    ] {
        let mut opts = Options {
            border_shape: outer,
            list_border_shape: list,
            header_border_shape: header_shape,
            header: vec!["heading".into()],
            ..minimal_opts()
        };
        let terminal = terminal(&mut opts, io::sink());
        let mut state = terminal.0.state.lock().unwrap();
        state.resize_windows(&terminal.0.config, None, false);
        let frame = state.windows.list_border.as_ref().unwrap();
        let header = state.windows.get(WindowId::Header);
        let input = state.windows.get(WindowId::Input);
        assert_eq!(
            frame.left() + frame.width(),
            state.renderer.max_x() - i32::from(outer == BorderShape::Rounded),
        );
        assert_eq!(input.left() - frame.left(), input_left);
        assert_eq!(
            header.left() - frame.left(),
            if header_shape.has_left() { 2 } else { 0 }
        );
        assert_eq!(header.width(), frame.width() - header_inset);
        assert_eq!(header.height(), 1);
    }
}

#[test]
fn resize_targeting_primary_does_not_reveal_a_hidden_preview() {
    let mut opts = Options::default();
    opts.preview.hidden = true;
    let terminal = terminal(&mut opts, io::sink());
    let mut state = terminal.0.state.lock().unwrap();
    state.previews[PaneId::Primary].forced = true;
    state.resize_windows(&terminal.0.config, Some(PaneId::Primary), false);
    let primary = state.previews.primary();
    assert!(!primary.forced);
    assert!(primary.active_opts().hidden);
    assert!(!primary.active);
    assert!(!primary.has_preview_window());
}

#[test]
fn reverse_list_has_a_separate_header_lines_window() {
    let opts = Options {
        layout: LayoutType::ReverseList,
        header_lines: 3,
        header_lines_shape: BorderShape::Undefined,
        header_border_shape: BorderShape::None,
        ..default_options(&|_| None)
    };
    let mut measure = measure(&opts);
    assert_eq!(
        measure.determine_header_lines_shape(),
        (true, BorderShape::Phantom)
    );
    assert!(!measure.has_header_window());
    measure.borders.header_lines = BorderShape::None;
    assert_eq!(
        measure.determine_header_lines_shape(),
        (true, BorderShape::None)
    );
    measure.header_visible = false;
    assert_eq!(
        measure.determine_header_lines_shape(),
        (false, BorderShape::None)
    );
}

#[test]
fn label_truncation_and_separator_no_ellipsis() {
    let (mut reader, writer) = UnixStream::pair().unwrap();
    let metrics = TextMetrics::new(8, false);
    let color = ColorPair::default();
    assert!(ansi_label_printer(b"\nignored", color, false, metrics).is_none());
    let label = ansi_label_printer(b"abcdefgh\nignored", color, false, metrics).unwrap();
    let fill = ansi_label_printer("x界".as_bytes(), color, true, metrics).unwrap();
    let styled = ansi_label_printer(b"\x1b[31mx\ty", color, false, metrics).unwrap();
    assert_eq!(label.width, 8);
    assert_eq!(styled.width, 9);
    assert!(!styled.plain);
    let (mut renderer, input) = LightRenderer::with_output(
        File::open("/dev/null").unwrap(),
        Box::new(writer),
        sif_tui::DARK256,
        Palette::default(),
        false,
        8,
        false,
        true,
        Box::new(|h| h),
    );
    let mut window = renderer.new_window(
        0,
        0,
        5,
        2,
        WindowType::Base,
        make_border_style(BorderShape::None, true),
        false,
    );
    label.draw(&mut renderer, &mut window, metrics, "··", 5);
    window.move_to(&mut renderer, 1, 0);
    fill.draw(&mut renderer, &mut window, metrics, "··", 5);
    renderer.refresh_windows(&[]);
    drop((renderer, input));
    let mut frame = String::new();
    reader.read_to_string(&mut frame).unwrap();
    assert!(frame.contains("abc··"), "{frame:?}");
    assert!(frame.contains("x界x"), "{frame:?}");
    assert!(!frame.contains("ignored"), "{frame:?}");
}

#[test]
fn inline_sections_share_the_list_frame_outer_to_inner() {
    let mut opts = Options {
        list_border_shape: BorderShape::Rounded,
        header_border_shape: BorderShape::Inline,
        header_lines_shape: BorderShape::Inline,
        footer_border_shape: BorderShape::Inline,
        header: vec!["custom".into(); 2],
        header_lines: 2,
        footer: vec!["footer".into()],
        ..default_options(&|_| None)
    };
    let terminal = terminal(&mut opts, io::sink());
    let mut state = terminal.0.state.lock().unwrap();
    state.resize_windows(&terminal.0.config, None, false);
    let (width, height) = (state.renderer.max_x(), state.renderer.max_y());
    let win = &state.windows;
    assert_eq!(
        geometry(win.list_border.as_ref().unwrap()),
        (0, 0, width, height - 2)
    );
    assert_eq!(geometry(win.get(WindowId::Footer)), (1, 2, width - 3, 1));
    assert_eq!(
        geometry(win.get(WindowId::List)),
        (3, 2, width - 3, height - 12)
    );
    assert_eq!(
        geometry(win.get(WindowId::HeaderLines)),
        (height - 8, 2, width - 3, 2)
    );
    assert_eq!(
        geometry(win.get(WindowId::Header)),
        (height - 5, 2, width - 3, 2)
    );
    assert_eq!(
        geometry(win.get(WindowId::Input)),
        (height - 2, 2, width - 2, 2)
    );
    assert!(
        win.header_border.is_none()
            && win.header_lines_border.is_none()
            && win.footer_border.is_none()
    );
}

#[test]
fn inline_footer_starved_by_non_inline_header_keeps_a_zero_height_window() {
    let mut opts = Options {
        list_border_shape: BorderShape::Rounded,
        header_border_shape: BorderShape::Rounded,
        footer_border_shape: BorderShape::Inline,
        header: vec!["header".into(); 1000],
        footer: vec!["footer".into()],
        ..default_options(&|_| None)
    };
    let terminal = terminal(&mut opts, io::sink());
    let mut state = terminal.0.state.lock().unwrap();
    state.resize_windows(&terminal.0.config, None, false);
    assert_eq!(state.windows.get(WindowId::List).height(), 1);
    assert_eq!(state.windows.get(WindowId::Input).height(), 2);
    assert_eq!(state.windows.get(WindowId::Footer).height(), 0);
    assert!(state.windows.footer_border.is_none());
}

#[test]
fn adaptive_height_follows_a_changed_header() {
    let term = crate::terminal::test_terminal(Options::default());
    let mut state = term.0.state.lock().unwrap();
    let height = state
        .adaptive_height_fn(&File::open("/dev/null").unwrap(), 3)
        .unwrap();
    let before = height(24);
    state.change_header("one\ntwo");
    state.update_adaptive_layout();
    assert_eq!(height(24), before + 2);
    state.change_header("");
    state.update_adaptive_layout();
    assert_eq!(height(24), before);
}

#[test]
fn padding_moves_the_contents_inward_from_each_side() {
    let cells = |size| SizeSpec {
        size,
        percent: false,
    };
    let list = |padding: [f64; 4]| {
        let mut opts = Options {
            padding: padding.map(cells),
            border_shape: BorderShape::Rounded,
            inputless: true,
            ..default_options(&|_| None)
        };
        let terminal = terminal(&mut opts, io::sink());
        let mut state = terminal.0.state.lock().unwrap();
        state.resize_windows(&terminal.0.config, None, false);
        let (top, left, width, height) = geometry(state.windows.get(WindowId::List));
        [top, left, width, height]
    };
    let base = list([0.0; 4]);
    for (padding, moved) in [
        ([1.0, 0.0, 0.0, 0.0], [1, 0, 0, -1]),
        ([0.0, 2.0, 0.0, 0.0], [0, 0, -2, 0]),
        ([0.0, 0.0, 3.0, 0.0], [0, 0, 0, -3]),
        ([0.0, 0.0, 0.0, 4.0], [0, 4, -4, 0]),
        ([1.0, 2.0, 3.0, 4.0], [1, 4, -6, -4]),
    ] {
        let expected = std::array::from_fn(|i| base[i] + moved[i]);
        assert_eq!(list(padding), expected, "{padding:?}");
    }
}

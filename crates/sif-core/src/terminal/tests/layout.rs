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
        Box::new(|_| ()),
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

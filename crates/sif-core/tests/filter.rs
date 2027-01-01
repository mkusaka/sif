use std::{sync::mpsc, thread, time::Duration};

use sif_core::{
    Delimiter,
    filter::{ItemBuilder, run_filter},
    options::{nth_transformer, parse_options_with_env, post_process_options},
};
use sif_tui::{Attr, Color};

fn options(args: &[&str]) -> sif_core::options::Options {
    let args = args.iter().map(|s| (*s).into()).collect::<Vec<_>>();
    let mut options = parse_options_with_env(false, &args, &|_| None, false).unwrap();
    post_process_options(&mut options);
    options
}

#[test]
fn streaming_outputs_before_eof() {
    let mut options = options(&[
        "--filter=foo",
        "--no-sort",
        "--print-query",
        "--header-lines=1",
    ]);
    let (send_input, input) = mpsc::channel();
    let (output, read_output) = mpsc::channel();
    options.input = Some(input);
    options.output = Some(output);
    let handle = thread::spawn(|| run_filter(options).unwrap());
    send_input.send(b"foo header".to_vec()).unwrap();
    send_input.send(b"foo \xe2\x82".to_vec()).unwrap();
    assert_eq!(
        read_output.recv_timeout(Duration::from_secs(1)).unwrap(),
        b"foo"
    );
    assert_eq!(
        read_output.recv_timeout(Duration::from_secs(1)).unwrap(),
        "foo ��".as_bytes()
    );
    drop(send_input);
    assert_eq!(handle.join().unwrap(), 0);
}

#[test]
fn filtering_keeps_the_original_with_nth_record() {
    let mut options = options(&[
        "--filter=^foo",
        "--ansi",
        "-d:",
        "--with-nth=2,1",
        "--nth=1",
        "--tac",
    ]);
    let (send, input) = mpsc::channel();
    for bytes in [&b"\xff:\x1b[31mfoo\x1b[m"[..], b"ab:bar", b"x:foo"] {
        send.send(bytes.into()).unwrap();
    }
    drop(send);
    let (output, recv) = mpsc::channel();
    options.input = Some(input);
    options.output = Some(output);
    assert_eq!(run_filter(options).unwrap(), 0);
    assert_eq!(
        recv.into_iter().collect::<Vec<_>>(),
        [b"x:foo".to_vec(), b"\xff:foo".to_vec()]
    );
}

#[test]
fn field_transforms_match_decoded_runes_without_changing_original_bytes() {
    let mut opts = options(&["--filter=^���$", "-d:", "--with-nth={1}{2}"]);
    let (send, input) = mpsc::channel();
    let (output, recv) = mpsc::channel();
    let bytes = b"\xe2:\x82\xac";
    send.send(bytes.to_vec()).unwrap();
    drop(send);
    opts.input = Some(input);
    opts.output = Some(output);
    assert_eq!(run_filter(opts).unwrap(), 0);
    assert_eq!(recv.recv().unwrap(), bytes);

    let mut opts = options(&["--filter=^foo$", "-d�", "--nth=2"]);
    let (send, input) = mpsc::channel();
    let (output, recv) = mpsc::channel();
    send.send(b"x\xfffoo".to_vec()).unwrap();
    drop(send);
    opts.input = Some(input);
    opts.output = Some(output);
    assert_eq!(run_filter(opts).unwrap(), 0);
    assert_eq!(recv.recv().unwrap(), "x�foo".as_bytes());
}

#[test]
fn ansi_builder_carries_state_and_marks_line_background() {
    let mut build = ItemBuilder::new(true, Delimiter::Awk, None);
    let first = build.build(b"\x1b[44;31mab\x1b[K");
    assert_eq!(&*first.text.to_bytes(), b"ab");
    assert_eq!(first.index(), 0);
    assert_eq!(first.colors()[0].offset, [0, 2]);
    let marker = &first.colors()[2];
    assert_eq!(marker.offset, [2, 2]);
    assert_eq!(marker.color.bg, Color(4));
    assert!(marker.color.attr.intersects(Attr::FULL_BG));
    let next = build.build(b"cd\x1b[m");
    assert_eq!(next.index(), 1);
    assert_eq!(next.colors()[0].color.fg, Color(1));
    assert_eq!(next.colors()[0].color.lbg, Color::DEFAULT);
}

#[test]
fn with_nth_propagates_color_to_reordered_fields() {
    let delimiter = Delimiter::Literal(b":".to_vec());
    let transform = nth_transformer("2,1").unwrap()(&delimiter);
    let mut build = ItemBuilder::new(true, delimiter, Some(transform));
    let item = build.build(b"\x1b[31maa:\x1b[34mbb ");
    assert_eq!(&*item.text.to_bytes(), b"bb aa:");
    assert_eq!(&*item.as_bytes(true), b"aa:bb ");
    let colors: Vec<_> = item
        .colors()
        .iter()
        .map(|o| (o.offset, o.color.fg))
        .collect();
    assert_eq!(
        colors,
        [([0, 0], Color(1)), ([0, 3], Color(4)), ([3, 6], Color(1))]
    );
}

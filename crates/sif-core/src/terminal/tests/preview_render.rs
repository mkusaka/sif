use super::*;

#[test]
#[ignore = "body pending"]
fn extract_passthroughs() {
    for middle in [
        b"\x1bPtmux;\x1b\x1bbar\x1b\\".as_slice(),
        b"\x1bPtmux;\x1b\x1bbar\x1bbar\x1b\\".as_slice(),
        b"\x1b]1337;bar\x1b\\".as_slice(),
        b"\x1b]1337;bar\x1bbar\x1b\\".as_slice(),
        b"\x1b]1337;bar\x07".as_slice(),
        b"\x1b_Ga=T,f=32,s=1258,v=1295,c=74,r=35,m=1\x1b\\".as_slice(),
        b"\x1b_Ga=T,f=32,s=1258,v=1295,c=74,r=35,m=1\x1b\\\r".as_slice(),
        b"\x1b_Ga=T,f=32,s=1258,v=1295,c=74,r=35,m=1\x1bbar\x1b\\\r".as_slice(),
        b"\x1b_Gm=1;AAAAAAAAA=\x1b\\".as_slice(),
        b"\x1b_Gm=1;AAAAAAAAA=\x1b\\\r".as_slice(),
        b"\x1b_Gm=1;\x1bAAAAAAAAA=\x1b\\\r".as_slice(),
    ] {
        let line = [b"foo", middle, b"baz"].concat();
        let loc = find_pass_through(&line).expect("pass-through");
        assert_eq!(&line[..loc.start], b"foo");
        assert_eq!(&line[loc.end..], b"baz");
        let garbage = b"\x1bPtmux;\x1b]1337;\x1b_Ga=\x1b]1337;bar\x1b.";
        let line = [
            [b"foo", middle, middle, b"baz"].concat().repeat(3),
            garbage.to_vec(),
        ]
        .concat();
        let (pass, text, first) = extract_pass_throughs(&line);
        assert_eq!(
            text.as_ref(),
            [b"foobazfoobazfoobaz".as_slice(), garbage].concat()
        );
        assert_eq!(pass.len(), 6);
        assert_eq!(first, Some(3));
    }
}

#[test]
#[ignore = "body pending"]
fn image_columns() {
    let mut size = TermSize {
        lines: 24,
        columns: 80,
        px_width: 800,
        px_height: 480,
    };
    let sixel = b"\x1bP0;1;0q\"1;1;95;60#0~\x1b\\";
    let wrapped = tmux(sixel);
    for (seq, want) in [
        (sixel.as_slice(), 10),
        (&wrapped, 10),
        (b"\x1bP0;1;0q#0~\x1b\\", 1),
        (b"\x1b]1337;File=inline=1:AAAA\x07", 1),
        (b"\x1b]1337;File=inline=1;width=8;height=2:AAAA\x07", 8),
        (b"\x1b]1337;File=width=8;inline=1:AAAA\x07", 8),
        (b"\x1b]1337;MultipartFile=width=8;inline=1\x07", 8),
        (b"\x1b]1337;File=inline=1;width=80px:AAAA\x07", 1),
        (b"\x1b]1337;File=inline=1;width=50%:AAAA\x07", 1),
        (
            b"\x1bPtmux;\x1b\x1b]1337;File=inline=1;width=8:AAAA\x07\x1b\\",
            8,
        ),
        (b"\x1b_Ga=T,f=32,s=80,v=40,c=8,r=2,m=1;AAAA\x1b\\", 8),
        (b"\x1b_Ga=T,f=32,s=80,v=40,m=1;c=8\x1b\\", 1),
        (
            b"\x1bPtmux;\x1b\x1b_Ga=T,U=1,c=8,r=2,m=1\x1b\x1b\\\x1b\\",
            8,
        ),
    ] {
        assert_eq!(super::image_columns(seq, size), want, "{seq:?}");
    }
    size.px_width = 0;
    assert_eq!(super::image_columns(sixel, size), 1);
}

#[test]
#[ignore = "body pending"]
fn is_safe_pass_through() {
    for sequence in [
        b"\x1b_Ga=T,f=100,m=1;iVBORw0KGgo=\x1b\\".as_slice(),
        b"\x1b_Gm=0;AAAA\x1b\\\r".as_slice(),
        b"\x1bP0;1;0q#0;2;0;0;0#0~~@@vv@@~~@-\x1b\\".as_slice(),
        b"\x1b]1337;File=inline=1;size=4:AAAA\x07".as_slice(),
        b"\x1b]1337;File=inline=1:AAAA\x1b\\".as_slice(),
        b"\x1bPtmux;\x1b\x1b_Ga=T,U=1,f=32;AAAA\x1b\x1b\\\x1b\\".as_slice(),
        b"\x1bPtmux;\x1b\x1bP0;1;0q#0~~\x1b\x1b\\\x1b\\".as_slice(),
        b"\x1bPtmux;\x1b\x1b]1337;File=inline=1:AAAA\x07\x1b\\".as_slice(),
    ] {
        assert!(super::is_safe_pass_through(sequence), "{sequence:?}");
    }
    for sequence in [
        b"\x1b_G\x1b[1;1H\x1b[2KFAKE\x1b\\".as_slice(),
        b"\x1b_G\x1b[5n\x1b\\".as_slice(),
        b"\x1b_Ga=T;AA\x18\rFAKE\x1b\\".as_slice(),
        b"\x1bP0;1;0q#0~~\x1b[5n\x1b\\".as_slice(),
        b"\x1b]1337;File=inline=1:AA\x1b[5n\x07".as_slice(),
        b"\x1b]1337;File=inline=1:AA\xc2\x9b5n\x07".as_slice(),
        b"\x1b_Ga=T;AA\x9b5n\x1b\\".as_slice(),
        b"\x1bP0;1;0q#0~~\xc3\xa9\x1b\\".as_slice(),
        b"\x1bPtmux;\x1b\x1b_GAA\x1b[5n\x1b\x1b\\\x1b\\".as_slice(),
        b"\x1bPtmux;\x1b\x1b]52;c;Zm9v\x07\x1b\\".as_slice(),
        b"\x1bPtmux;\x1b\x1bbar\x1b\\".as_slice(),
    ] {
        assert!(!super::is_safe_pass_through(sequence), "{sequence:?}");
    }
}

#[test]
fn wrap_pass_through() {
    for sequence in [
        b"\x1bPtmux;\x1b\x1b_Ga=d,d=A\x1b\x1b\\\x1b\\".as_slice(),
        b"\x1bP0;1;0q#0;2;0;0;0#0~~@@vv@@~~@\x1b\\",
        b"\x1b]1337;File=inline=1:AAAA\x07",
    ] {
        assert_eq!(super::wrap_pass_through(sequence, true).as_ref(), sequence);
    }
    let kitty = b"\x1b_Ga=d,d=A\x1b\\";
    assert_eq!(super::wrap_pass_through(kitty, false).as_ref(), kitty);
    for (sequence, want) in [
        (
            kitty.as_slice(),
            b"\x1bPtmux;\x1b\x1b_Ga=d,d=A\x1b\x1b\\\x1b\\".as_slice(),
        ),
        (
            b"\x1b_Ga=d,d=A\x1b\\\r",
            b"\x1bPtmux;\x1b\x1b_Ga=d,d=A\x1b\x1b\\\x1b\\\r",
        ),
        (
            b"\x1b_Gm=1;\x1bAAA=\x1b\\",
            b"\x1bPtmux;\x1b\x1b_Gm=1;\x1b\x1bAAA=\x1b\x1b\\\x1b\\",
        ),
    ] {
        assert_eq!(super::wrap_pass_through(sequence, true).as_ref(), want);
    }
}

#[test]
#[ignore = "body pending"]
fn is_image_pass_through() {
    for (seq, image) in [
        (
            b"\x1b_Ga=T,f=32,s=1258,v=1295,c=74,r=35,m=1\x1b\\".as_slice(),
            true,
        ),
        (b"\x1b_Ga=p,i=1\x1b\\".as_slice(), true),
        (b"\x1b_Gi=1,a=p\x1b\\".as_slice(), true),
        (b"\x1b_Ga=p\x1b\\".as_slice(), true),
        (b"\x1b_Ga=T,f=100\x1b\\\r".as_slice(), true),
        (b"\x1b_Gi=1,a=d\x1b\\".as_slice(), false),
        (b"\x1b_Ga=d,d=A\x1b\\".as_slice(), false),
        (b"\x1b_Ga=q,i=1\x1b\\".as_slice(), false),
        (b"\x1b_Gi=1,f=100\x1b\\".as_slice(), false),
        (b"\x1b_Gm=1;AAAA\x1b\\".as_slice(), false),
        (b"\x1b_Ga=f,i=1;AAAA\x1b\\".as_slice(), false),
        (b"\x1b_Ga=T,U=1,f=32;AAAA\x1b\\".as_slice(), true),
        (
            b"\x1bPtmux;\x1b\x1b_Ga=T,f=100\x1b\x1b\\\x1b\\".as_slice(),
            true,
        ),
        (
            b"\x1bPtmux;\x1b\x1b_Ga=d,d=A\x1b\x1b\\\x1b\\".as_slice(),
            false,
        ),
        (
            b"\x1bPtmux;\x1b\x1b_Gi=1,a=p\x1b\x1b\\\x1b\\".as_slice(),
            true,
        ),
        (b"\x1b]1337;File=inline=1:AAAA\x07".as_slice(), true),
        (b"\x1b]1337;MultipartFile=inline=1\x07".as_slice(), true),
        (b"\x1b]1337;SetUserVar=foo=YmFy\x07".as_slice(), false),
        (b"\x1b]1337;CurrentDir=/tmp\x07".as_slice(), false),
        (b"\x1bP0;1;0q#0;2;0;0;0#0~~@@vv@@~~@\x1b\\".as_slice(), true),
        (b"\x1bPq#0~~\x1b\\".as_slice(), true),
        (
            b"\x1bPtmux;\x1b\x1bP0;1;0q#0~~\x1b\x1b\\\x1b\\".as_slice(),
            true,
        ),
        (b"".as_slice(), false),
    ] {
        assert_eq!(super::is_image_pass_through(seq), image, "{seq:?}");
    }
    assert!(!contains_image(&lines(&[b"foo", b"bar"])));
    assert!(contains_image(&lines(&[
        b"foo",
        b"bar\x1b_Ga=T,f=100\x1b\\baz"
    ])));
    assert!(!contains_image(&lines(&[b"foo\x1b_Ga=d,d=A\x1b\\"])));
    assert!(contains_image(&lines(&[
        b"\x1b_Ga=d,d=A\x1b\\text\x1b_Ga=T,f=100;AAAA\x1b\\"
    ])));
}

#[test]
#[ignore = "body pending"]
fn split_on_ind() {
    for (name, input, want) in [
        ("no IND", b"foo\n".as_slice(), None),
        (
            "rows at column 0",
            b"AAA\x1b[3D\x1bDBBB\x1b[3D\x1bDCCC\n".as_slice(),
            Some(vec![
                b"AAA\x1b[3D\n".to_vec(),
                b"BBB\x1b[3D\n".to_vec(),
                b"CCC\n".to_vec(),
            ]),
        ),
        (
            "indented rows",
            b"  AAA\x1b[3D\x1bDBBB\x1b[3D\x1bDCCC\n".as_slice(),
            Some(vec![
                b"  AAA\x1b[3D\n".to_vec(),
                b"  BBB\x1b[3D\n".to_vec(),
                b"  CCC\n".to_vec(),
            ]),
        ),
        (
            "tab indent expands to the tab stop",
            b"\tAAA\x1b[3D\x1bDBBB\x1b[3D\x1bDCCC\n".as_slice(),
            Some(vec![
                b"\tAAA\x1b[3D\n".to_vec(),
                b"        BBB\x1b[3D\n".to_vec(),
                b"        CCC\n".to_vec(),
            ]),
        ),
        (
            "bare IND",
            b"AB\x1bDCD\n".as_slice(),
            Some(vec![b"AB\n".to_vec(), b"  CD\n".to_vec()]),
        ),
        (
            "CUB without a parameter moves back one",
            b"AB\x1b[D\x1bDCD\n".as_slice(),
            Some(vec![b"AB\x1b[D\n".to_vec(), b" CD\n".to_vec()]),
        ),
        (
            "CUB past the left edge is clamped",
            b"AB\x1b[9D\x1bDCD\n".as_slice(),
            Some(vec![b"AB\x1b[9D\n".to_vec(), b"CD\n".to_vec()]),
        ),
        (
            "SGR codes take no column",
            b"\x1b[31mAB\x1b[m\x1b[2D\x1bDCD\n".as_slice(),
            Some(vec![
                b"\x1b[31mAB\x1b[m\x1b[2D\n".to_vec(),
                b"CD\n".to_vec(),
            ]),
        ),
        (
            "pass-throughs take no column",
            b"\x1b_Ga=T,c=2,r=1\x1b\\AB\x1b[2D\x1bDCD\n".as_slice(),
            Some(vec![
                b"\x1b_Ga=T,c=2,r=1\x1b\\AB\x1b[2D\n".to_vec(),
                b"CD\n".to_vec(),
            ]),
        ),
    ] {
        assert_eq!(
            super::split_on_ind(input, TextMetrics::new(8, false)),
            want,
            "{name}"
        );
    }
}

fn tmux(sequence: &[u8]) -> Vec<u8> {
    let mut out = b"\x1bPtmux;".to_vec();
    for &b in sequence {
        out.push(b);
        if b == 27 {
            out.push(b);
        }
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

fn lines(data: &[&[u8]]) -> Arc<[Arc<[u8]>]> {
    data.iter().map(|line| Arc::from(*line)).collect()
}

use super::*;
use crate::{Item, actions::ActionType, functions::remove_files};
use proptest::prelude::*;
use std::os::unix::ffi::OsStrExt;

proptest! {
    #[test]
    fn placeholder_flags_are_order_independent(
        plus in any::<bool>(), star in any::<bool>(), space in any::<bool>(),
        raw in any::<bool>(), file in any::<bool>(), escaped in any::<bool>(),
        reverse in any::<bool>(), field in 1..100u8,
    ) {
        let mut flags: Vec<_> = [(plus, '+'), (star, '*'), (space, 's'), (raw, 'r'), (file, 'f')]
            .into_iter().filter_map(|(on, ch)| on.then_some(ch)).collect();
        if reverse { flags.reverse(); }
        let flags: String = flags.into_iter().collect();
        let matched = format!("{{{flags}{field}}}");
        let template = format!("prefix {}{matched} suffix", if escaped { "\\" } else { "" });
        let found = PLACEHOLDER.find(&template).unwrap().as_str();
        let (literal, trimmed, parsed) = super::parse_placeholder(found);
        prop_assert_eq!(literal, escaped);
        if escaped {
            prop_assert_eq!(trimmed, matched);
            prop_assert_eq!(parsed, PlaceholderFlags::default());
            prop_assert_eq!(has_preview_flags(&template), PreviewFlags::default());
        } else {
            prop_assert_eq!(trimmed, format!("{{{field}}}"));
            prop_assert_eq!(parsed, PlaceholderFlags {plus, asterisk: star, preserve_space: space, raw, file, ..PlaceholderFlags::default()});
            prop_assert_eq!(has_preview_flags(&template), PreviewFlags {slot: true, plus, asterisk: star, force_update: false});
        }
    }

    #[test]
    fn shell_recovers_item_bytes_from_placeholder(
        bytes in prop::collection::vec(1..=255u8, 0..128),
    ) {
        // The command is composed only by the production placeholder quoting path.
        // execve cannot transport NUL in a command argument.
        let list = PlusList {
            current: Some(PlaceholderItem::Item(OwnedItemRef::single(Item::new(&bytes, 0)))),
            ..PlusList::default()
        };
        let executor = Executor::new("/bin/sh -c");
        let got = super::replace_placeholder(ReplacePlaceholderParams {
            template: "printf '%s' {}",
            strip_ansi: false,
            delimiter: &Delimiter::Awk,
            print_sep: "\n",
            force_plus: false,
            query: "",
            all_items: &list,
            last_action: &Action::new(ActionType::Ignore),
            prompt: "",
            executor: &executor,
        }).unwrap();
        prop_assert!(got.temp_files.is_empty());
        let output = executor.exec_command(got.command, false).unwrap().output().unwrap();
        prop_assert!(output.status.success(), "{:?}", output.stderr);
        prop_assert_eq!(output.stdout, bytes);
    }
}

fn item(text: &str) -> PlaceholderItem {
    PlaceholderItem::Item(OwnedItemRef::single(Item {
        orig_text: Some(text.as_bytes().into()),
        ..Item::new(&crate::ansi::strip_ansi(text.as_bytes()), 0)
    }))
}
fn items(current: Option<&str>, selected: &[&str]) -> PlusList {
    PlusList {
        current: current.map(item),
        selected: selected.iter().map(|s| item(s)).collect(),
        matched: None,
    }
}
fn expected(text: &str) -> String {
    text.replace("{{.O}}", "'")
        .replace("{{.I}}", "'\\''")
        .replace("{{.S}}", "\n")
}

#[test]
fn all_matches_take_precedence_and_files_keep_the_output_separator() {
    let all_items = PlusList {
        current: Some(PlaceholderItem::Empty),
        selected: vec![item("picked")],
        matched: Some(Arc::new(Merger::pass(
            vec![Arc::new(crate::Chunk::new(vec![
                Item::new(b"first", 3),
                Item::new(b"last", 4),
            ]))]
            .into(),
            true,
            crate::Revision::default(),
            0,
        ))),
    };
    let executor = Executor::new("sh -c");
    let got = super::replace_placeholder(ReplacePlaceholderParams {
        template: "{*+} {} {*fn}",
        strip_ansi: false,
        delimiter: &Delimiter::Awk,
        print_sep: "\0",
        force_plus: true,
        query: "",
        all_items: &all_items,
        last_action: &Action::new(ActionType::Start),
        prompt: "",
        executor: &executor,
    })
    .unwrap();
    assert_eq!(got.temp_files.len(), 1);
    let output = std::fs::read(&got.temp_files[0]);
    let mut expected = OsString::from("'last' 'first' 'picked' ");
    expected.push(executor.quote_entry_bytes(got.temp_files[0].as_os_str().as_bytes()));
    remove_files(&got.temp_files);
    assert_eq!(got.command, expected);
    assert_eq!(output.unwrap(), b"4\x003\x00");
}

#[test]
fn replace_placeholder() {
    let one = items(
        Some("  foo'bar \x1b[31mbaz\x1b[m"),
        &["  foo'bar \x1b[31mbaz\x1b[m"],
    );
    let two = items(
        Some("foo'bar \x1b[31mbaz\x1b[m"),
        &["foo'bar \x1b[31mbaz\x1b[m", "FOO'BAR \x1b[31mBAZ\x1b[m"],
    );
    let empty = items(None, &[]);
    let selected_only = items(None, &["  foo'bar \x1b[31mbaz\x1b[m"]);
    let executor = Executor::new("sh -c");
    let last_action = Action::new(ActionType::BackwardDeleteCharEof);
    let check = |template, strip_ansi, delimiter, force_plus, query, all_items, want| {
        let got = super::replace_placeholder(ReplacePlaceholderParams {
            template,
            strip_ansi,
            delimiter: &delimiter,
            print_sep: "\n",
            force_plus,
            query,
            all_items,
            last_action: &last_action,
            prompt: "prompt",
            executor: &executor,
        })
        .unwrap();
        remove_files(&got.temp_files);
        assert_eq!(
            got.command.as_bytes(),
            expected(want).as_bytes(),
            "{template}"
        );
    };
    check(
        "echo {}",
        false,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.I}}bar \x1b[31mbaz\x1b[m{{.O}}",
    );
    check(
        "echo {}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.I}}bar baz{{.O}}",
    );
    check(
        "echo {r}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo   foo'bar baz",
    );
    check(
        "echo {r..}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo foo'bar baz",
    );
    check(
        "echo {}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &two,
        "echo {{.O}}foo{{.I}}bar baz{{.O}}",
    );
    check(
        "echo {..}",
        false,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo {{.O}}foo{{.I}}bar \x1b[31mbaz\x1b[m{{.O}}",
    );
    check(
        "echo {..}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo {{.O}}foo{{.I}}bar baz{{.O}}",
    );
    check(
        "echo {q:2} {q:s2} {q:-1} {q:9} {q:0}",
        false,
        Delimiter::Literal(b":".to_vec()),
        false,
        "  α forest  lake ",
        &empty,
        "echo 'forest' 'forest  ' 'lake' '' {q:0}",
    );
    check(
        "echo {} {q}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.I}}bar baz{{.O}} {{.O}}query{{.O}}",
    );
    check(
        "echo {+}{q}{+}",
        true,
        Delimiter::Awk,
        false,
        "query 'string'",
        &two,
        "echo {{.O}}foo{{.I}}bar baz{{.O}} {{.O}}FOO{{.I}}BAR BAZ{{.O}}{{.O}}query {{.I}}string{{.I}}{{.O}}{{.O}}foo{{.I}}bar baz{{.O}} {{.O}}FOO{{.I}}BAR BAZ{{.O}}",
    );
    check(
        "echo {}{q}{}",
        true,
        Delimiter::Awk,
        false,
        "query 'string'",
        &two,
        "echo {{.O}}foo{{.I}}bar baz{{.O}}{{.O}}query {{.I}}string{{.I}}{{.O}}{{.O}}foo{{.I}}bar baz{{.O}}",
    );
    check(
        "echo {1}/{2}/{2,1}/{-1}/{-2}/{}/{..}/{n.t}/\\{}/\\{1}/\\{q}/{3}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &one,
        "echo {{.O}}foo{{.I}}bar{{.O}}/{{.O}}baz{{.O}}/{{.O}}bazfoo{{.I}}bar{{.O}}/{{.O}}baz{{.O}}/{{.O}}foo{{.I}}bar{{.O}}/{{.O}}  foo{{.I}}bar baz{{.O}}/{{.O}}foo{{.I}}bar baz{{.O}}/{n.t}/{}/{1}/{q}/{{.O}}{{.O}}",
    );
    check(
        "echo {1}/{2}/{-1}/{-2}/{..}/{n.t}/\\{}/\\{1}/\\{q}/{3}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &two,
        "echo {{.O}}foo{{.I}}bar{{.O}}/{{.O}}baz{{.O}}/{{.O}}baz{{.O}}/{{.O}}foo{{.I}}bar{{.O}}/{{.O}}foo{{.I}}bar baz{{.O}}/{n.t}/{}/{1}/{q}/{{.O}}{{.O}}",
    );
    check(
        "echo {+1}/{+2}/{+-1}/{+-2}/{+..}/{n.t}/\\{}/\\{1}/\\{q}/{+3}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &two,
        "echo {{.O}}foo{{.I}}bar{{.O}} {{.O}}FOO{{.I}}BAR{{.O}}/{{.O}}baz{{.O}} {{.O}}BAZ{{.O}}/{{.O}}baz{{.O}} {{.O}}BAZ{{.O}}/{{.O}}foo{{.I}}bar{{.O}} {{.O}}FOO{{.I}}BAR{{.O}}/{{.O}}foo{{.I}}bar baz{{.O}} {{.O}}FOO{{.I}}BAR BAZ{{.O}}/{n.t}/{}/{1}/{q}/{{.O}}{{.O}} {{.O}}{{.O}}",
    );
    check(
        "echo {1}/{2}/{-1}/{-2}/{..}/{n.t}/\\{}/\\{1}/\\{q}/{3}",
        true,
        Delimiter::Awk,
        true,
        "query",
        &two,
        "echo {{.O}}foo{{.I}}bar{{.O}} {{.O}}FOO{{.I}}BAR{{.O}}/{{.O}}baz{{.O}} {{.O}}BAZ{{.O}}/{{.O}}baz{{.O}} {{.O}}BAZ{{.O}}/{{.O}}foo{{.I}}bar{{.O}} {{.O}}FOO{{.I}}BAR{{.O}}/{{.O}}foo{{.I}}bar baz{{.O}} {{.O}}FOO{{.I}}BAR BAZ{{.O}}/{n.t}/{}/{1}/{q}/{{.O}}{{.O}} {{.O}}{{.O}}",
    );
    check(
        "echo {s1}",
        true,
        Delimiter::Literal(vec![39]),
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.O}}",
    );
    check(
        "echo {s2}",
        true,
        Delimiter::Literal(vec![39]),
        false,
        "query",
        &one,
        "echo {{.O}}bar baz{{.O}}",
    );
    check(
        "echo {s}",
        true,
        Delimiter::Literal(vec![39]),
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.I}}bar baz{{.O}}",
    );
    check(
        "echo {s..}",
        true,
        Delimiter::Literal(vec![39]),
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.I}}bar baz{{.O}}",
    );
    check(
        "echo {s1}",
        true,
        Delimiter::Regex(regex::bytes::Regex::new("\\w+").unwrap()),
        false,
        "query",
        &one,
        "echo {{.O}}  {{.O}}",
    );
    check(
        "echo {s2}",
        true,
        Delimiter::Regex(regex::bytes::Regex::new("\\w+").unwrap()),
        false,
        "query",
        &one,
        "echo {{.O}}{{.I}}{{.O}}",
    );
    check(
        "echo {s3}",
        true,
        Delimiter::Regex(regex::bytes::Regex::new("\\w+").unwrap()),
        false,
        "query",
        &one,
        "echo {{.O}} {{.O}}",
    );
    check(
        "echo {}/{+}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &empty,
        "echo /",
    );
    check(
        "echo {}/{+}",
        true,
        Delimiter::Awk,
        false,
        "query",
        &selected_only,
        "echo /{{.O}}  foo{{.I}}bar baz{{.O}}",
    );
    check(
        "echo {}/{1}/{2}",
        true,
        Delimiter::Literal(vec![39]),
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.I}}bar baz{{.O}}/{{.O}}foo{{.O}}/{{.O}}bar baz{{.O}}",
    );
    check(
        "echo {}/{1}/{3}/{2..3}",
        true,
        Delimiter::Regex(regex::bytes::Regex::new("[oa]+").unwrap()),
        false,
        "query",
        &one,
        "echo {{.O}}  foo{{.I}}bar baz{{.O}}/{{.O}}f{{.O}}/{{.O}}r b{{.O}}/{{.O}}{{.I}}bar b{{.O}}",
    );
    let seven = items(
        Some("1a 1b 1c 1d 1e 1f"),
        &[
            "1a 1b 1c 1d 1e 1f",
            "2a 2b 2c 2d 2e 2f",
            "3a 3b 3c 3d 3e 3f",
            "4a 4b 4c 4d 4e 4f",
            "5a 5b 5c 5d 5e 5f",
            "6a 6b 6c 6d 6e 6f",
            "7a 7b 7c 7d 7e 7f",
        ],
    );
    for (template, want) in [
        ("{}", "{{.O}}1a 1b 1c 1d 1e 1f{{.O}}"),
        (
            "{+}",
            "{{.O}}1a 1b 1c 1d 1e 1f{{.O}} {{.O}}2a 2b 2c 2d 2e 2f{{.O}} {{.O}}3a 3b 3c 3d 3e 3f{{.O}} {{.O}}4a 4b 4c 4d 4e 4f{{.O}} {{.O}}5a 5b 5c 5d 5e 5f{{.O}} {{.O}}6a 6b 6c 6d 6e 6f{{.O}} {{.O}}7a 7b 7c 7d 7e 7f{{.O}}",
        ),
        ("{n}", "0"),
        ("{+n}", "0 0 0 0 0 0 0"),
        ("${nr} ${rn}", "${nr} ${rn}"),
        ("{..}", "{{.O}}1a 1b 1c 1d 1e 1f{{.O}}"),
        ("{1..}", "{{.O}}1a 1b 1c 1d 1e 1f{{.O}}"),
        ("{..2}", "{{.O}}1a 1b{{.O}}"),
        ("{1..2}", "{{.O}}1a 1b{{.O}}"),
        ("{-2..-1}", "{{.O}}1e 1f{{.O}}"),
        ("{1}", "{{.O}}1a{{.O}}"),
        ("{1..1}", "{{.O}}1a{{.O}}"),
        ("{-6}", "{{.O}}1a{{.O}}"),
        ("{1,2}", "{{.O}}1a 1b{{.O}}"),
        ("{1,2,4}", "{{.O}}1a 1b 1d{{.O}}"),
        ("{1,2..4}", "{{.O}}1a 1b 1c 1d{{.O}}"),
        ("{1..2,-4..-3}", "{{.O}}1a 1b 1c 1d{{.O}}"),
        (
            "{+1}",
            "{{.O}}1a{{.O}} {{.O}}2a{{.O}} {{.O}}3a{{.O}} {{.O}}4a{{.O}} {{.O}}5a{{.O}} {{.O}}6a{{.O}} {{.O}}7a{{.O}}",
        ),
        (
            "{+-1}",
            "{{.O}}1f{{.O}} {{.O}}2f{{.O}} {{.O}}3f{{.O}} {{.O}}4f{{.O}} {{.O}}5f{{.O}} {{.O}}6f{{.O}} {{.O}}7f{{.O}}",
        ),
        ("{s1}", "{{.O}}1a {{.O}}"),
        (
            "{+s1..2}",
            "{{.O}}1a 1b {{.O}} {{.O}}2a 2b {{.O}} {{.O}}3a 3b {{.O}} {{.O}}4a 4b {{.O}} {{.O}}5a 5b {{.O}} {{.O}}6a 6b {{.O}} {{.O}}7a 7b {{.O}}",
        ),
        ("{q}", "{{.O}}sample query{{.O}}"),
        ("{fzf:query}", "{{.O}}sample query{{.O}}"),
        (
            "{fzf:action} {fzf:prompt}",
            "backward-delete-char-eof {{.O}}prompt{{.O}}",
        ),
        ("\\{}", "{}"),
        ("\\{q}", "{q}"),
        ("\\{fzf:query}", "{fzf:query}"),
        ("\\{fzf:action}", "{fzf:action}"),
        ("\\{++}", "{++}"),
        (
            "{++}",
            "{{.O}}1a 1b 1c 1d 1e 1f{{.O}} {{.O}}2a 2b 2c 2d 2e 2f{{.O}} {{.O}}3a 3b 3c 3d 3e 3f{{.O}} {{.O}}4a 4b 4c 4d 4e 4f{{.O}} {{.O}}5a 5b 5c 5d 5e 5f{{.O}} {{.O}}6a 6b 6c 6d 6e 6f{{.O}} {{.O}}7a 7b 7c 7d 7e 7f{{.O}}",
        ),
    ] {
        check(
            template,
            false,
            Delimiter::Awk,
            false,
            "sample query",
            &seven,
            want,
        );
    }
    for (template, want) in [
        ("{f}", "1a 1b 1c 1d 1e 1f{{.S}}"),
        (
            "{+f}",
            "1a 1b 1c 1d 1e 1f{{.S}}2a 2b 2c 2d 2e 2f{{.S}}3a 3b 3c 3d 3e 3f{{.S}}4a 4b 4c 4d 4e 4f{{.S}}5a 5b 5c 5d 5e 5f{{.S}}6a 6b 6c 6d 6e 6f{{.S}}7a 7b 7c 7d 7e 7f{{.S}}",
        ),
        ("{nf}", "0{{.S}}"),
        ("{+nf}", "0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}"),
        ("{rf}", "1a 1b 1c 1d 1e 1f{{.S}}"),
        ("{f1}", "1a{{.S}}"),
        ("{fr1}", "1a{{.S}}"),
        (
            "{+sf1..2}",
            "1a 1b {{.S}}2a 2b {{.S}}3a 3b {{.S}}4a 4b {{.S}}5a 5b {{.S}}6a 6b {{.S}}7a 7b {{.S}}",
        ),
        (
            "{+rnf}",
            "0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}",
        ),
        (
            "{+rfn}",
            "0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}",
        ),
        (
            "{+nrf}",
            "0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}",
        ),
        (
            "{+nfr}",
            "0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}",
        ),
        (
            "{+frn}",
            "0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}",
        ),
        (
            "{+fnr}",
            "0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}0{{.S}}",
        ),
    ] {
        let got = super::replace_placeholder(ReplacePlaceholderParams {
            template,
            strip_ansi: false,
            delimiter: &Delimiter::Awk,
            print_sep: "\n",
            force_plus: false,
            query: "",
            all_items: &seven,
            last_action: &last_action,
            prompt: "",
            executor: &executor,
        })
        .unwrap();
        assert_eq!(got.temp_files.len(), 1, "{template}");
        let path = &got.temp_files[0];
        let want_path = if template.contains('r') {
            path.as_os_str().to_owned()
        } else {
            executor.quote_entry_bytes(path.as_os_str().as_bytes())
        };
        let data = std::fs::read(path);
        remove_files(&got.temp_files);
        assert_eq!(got.command, want_path, "{template}");
        assert_eq!(data.unwrap(), expected(want).as_bytes(), "{template}");
    }
}

#[test]
fn parse_placeholder() {
    for (template, want) in [
        ("{}", "{}"),
        ("{+}", "{+}"),
        ("{n}", "{n}"),
        ("{+n}", "{+n}"),
        ("{f}", "{f}"),
        ("{+nf}", "{+nf}"),
        ("{..}", "{..}"),
        ("{1..}", "{1..}"),
        ("{..2}", "{..2}"),
        ("{1..2}", "{1..2}"),
        ("{-2..-1}", "{-2..-1}"),
        ("{1}", "{1}"),
        ("{1..1}", "{1..1}"),
        ("{-6}", "{-6}"),
        ("{1,2}", "{1,2}"),
        ("{1,2,4}", "{1,2,4}"),
        ("{1,2..4}", "{1,2..4}"),
        ("{1..2,-4..-3}", "{1..2,-4..-3}"),
        ("{+1}", "{+1}"),
        ("{+-1}", "{+-1}"),
        ("{s1}", "{s1}"),
        ("{f1}", "{f1}"),
        ("{+s1..2}", "{+s1..2}"),
        ("{+sf1..2}", "{+sf1..2}"),
        ("{q}", "{qq}"),
        ("{q:1}", "{qq:1}"),
        ("{q:2..}", "{qq:2..}"),
        ("{q:..}", "{qq:..}"),
        ("{q:2..-1}", "{qq:2..-1}"),
        ("{q:s2..-1}", "{sqq:2..-1}"),
        ("\\{}", "{}"),
        ("\\{++}", "{++}"),
        ("{++}", "{+}"),
    ] {
        assert!(PLACEHOLDER.is_match(template), "{template}");
        let (_, without_flags, flags) = super::parse_placeholder(template);
        let mut encoded = String::from(&without_flags[..1]);
        for (on, flag) in [
            (flags.asterisk, '*'),
            (flags.plus, '+'),
            (flags.preserve_space, 's'),
            (flags.number, 'n'),
            (flags.file, 'f'),
            (flags.raw, 'r'),
            (flags.force_update, 'q'),
        ] {
            if on {
                encoded.push(flag);
            }
        }
        encoded.push_str(&without_flags[1..]);
        assert_eq!(encoded, want, "{template}");
    }
}

#[test]
fn quote_entry() {
    let executor = Executor::new("cmd");
    for (input, want) in [
        ("'", "''\\'''"),
        ("\"", "'\"'"),
        ("\\", "'\\'"),
        ("\\\"", "'\\\"'"),
        ("\"\\\\\\\"", "'\"\\\\\\\"'"),
        ("$", "'$'"),
        ("$HOME", "'$HOME'"),
        ("'$HOME'", "''\\''$HOME'\\'''"),
        ("&", "'&'"),
        ("|", "'|'"),
        ("<", "'<'"),
        (">", "'>'"),
        ("(", "'('"),
        (")", "')'"),
        ("@", "'@'"),
        ("^", "'^'"),
        ("%", "'%'"),
        ("!", "'!'"),
        ("%USERPROFILE%", "'%USERPROFILE%'"),
        ("C:\\Program Files (x86)\\", "'C:\\Program Files (x86)\\'"),
        ("\"C:\\Program Files\"", "'\"C:\\Program Files\"'"),
    ] {
        assert_eq!(executor.quote_entry(input), want, "{input}");
    }
}

#[test]
fn unix_commands() {
    let executor = Executor::new("sh -c");
    let last_action = Action::new(ActionType::Start);
    for (template, input, want) in [
        ("grep foo {}", "test", "grep foo 'test'"),
        (
            "grep foo {}",
            "/example/records/test",
            "grep foo '/example/records/test'",
        ),
        ("grep foo {}", "./test", "grep foo './test'"),
        ("grep {} ~/test", "~", "grep '~' ~/test"),
        ("cat {}", "~/test", "cat '~/test'"),
        ("cat {}", "$HOME/test", "cat '$HOME/test'"),
    ] {
        let all_items = items(Some(input), &[input]);
        let got = super::replace_placeholder(ReplacePlaceholderParams {
            template,
            strip_ansi: false,
            delimiter: &Delimiter::Awk,
            print_sep: "\n",
            force_plus: false,
            query: "",
            all_items: &all_items,
            last_action: &last_action,
            prompt: "",
            executor: &executor,
        })
        .unwrap();
        remove_files(&got.temp_files);
        assert_eq!(got.command.as_bytes(), want.as_bytes());
    }
}

#[test]
fn items_of_a_command_depend_on_its_placeholders() {
    let term = crate::terminal::test_terminal(crate::options::Options::default());
    let mut state = term.0.state.lock().unwrap();
    let summary = |state: &State, template: &str, force_plus| {
        let (valid, items) = state.build_plus_list(template, force_plus);
        let index = |item: &PlaceholderItem| item.as_ref().map(|item| item.index());
        (
            valid,
            items.current.as_ref().and_then(index),
            items.selected.iter().map(index).collect::<Vec<_>>(),
            items.matched.map(|merger| merger.len()),
        )
    };
    // Without a current item only commands that can do without one are valid.
    for template in ["echo {}", "echo {+}", "{n}"] {
        assert_eq!(
            summary(&state, template, false),
            (false, None, vec![], None)
        );
    }
    assert_eq!(
        summary(&state, "echo", false),
        (true, None, vec![None], None)
    );
    assert_eq!(
        summary(&state, "{q}", false),
        (true, None, vec![None], None)
    );
    assert_eq!(
        summary(&state, "{*}", false),
        (true, None, vec![None], Some(0))
    );

    let items = (0..3).map(|i| Item::new(b"x", i)).collect();
    let chunks: crate::chunklist::Chunks = vec![Arc::new(crate::Chunk::new(items))].into();
    let merger = Arc::new(Merger::pass(chunks, false, Default::default(), 0));
    for (order, at) in [2, 1].into_iter().enumerate() {
        let item = OwnedItemRef::new(&merger, merger.get(at).unwrap());
        assert!(state.list.selected.insert(item, order as i64));
    }
    state.list.merger = merger;
    let only_current = (true, Some(0), vec![Some(0)], None);
    let with_selection = |matched| (true, Some(0), vec![Some(2), Some(1)], matched);
    assert_eq!(summary(&state, "{}", false), only_current);
    assert_eq!(summary(&state, "{}", true), with_selection(None));
    assert_eq!(summary(&state, "{+}", false), with_selection(None));
    assert_eq!(summary(&state, "{} {q}", false), with_selection(None));
    assert_eq!(summary(&state, "{*}", false), with_selection(Some(3)));
    state.list.selected.clear();
    assert_eq!(summary(&state, "{+}", false), only_current);
    assert_eq!(summary(&state, "{}", true), only_current);

    for (template, slot, plus, asterisk, force_update) in [
        ("{q}", true, false, false, true),
        ("{q} {+} {*} {}", true, true, true, true),
        ("\\{q}", false, false, false, false),
    ] {
        let expected = PreviewFlags {
            slot,
            plus,
            asterisk,
            force_update,
        };
        assert_eq!(has_preview_flags(template), expected);
    }
}

#[test]
fn trim_space_preserves_invalid_utf8_and_internal_whitespace() {
    for (input, expected) in [
        (
            &b" \xc2\xa0a\xff\t\xfe z\xe2\x80\x83 "[..],
            &b"a\xff\t\xfe z"[..],
        ),
        (&b"\t\xff\xc2\xa0"[..], &b"\xff"[..]),
        (&b" \xe2\x80\x83\t"[..], &b""[..]),
    ] {
        assert_eq!(trim_space(input), expected);
    }
}

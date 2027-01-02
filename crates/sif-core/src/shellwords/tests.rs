use super::*;

const SIMPLE: &[(&str, &[&str])] = &[
    ("", &[]),
    ("\"\"", &[""]),
    ("''", &[""]),
    ("var --bar=baz", &["var", "--bar=baz"]),
    ("var --bar=\"baz\"", &["var", "--bar=baz"]),
    ("var \"--bar=baz\"", &["var", "--bar=baz"]),
    ("var \"--bar='baz'\"", &["var", "--bar='baz'"]),
    ("var --bar=`baz`", &["var", "--bar=`baz`"]),
    ("var \"--bar=\\\"baz'\"", &["var", "--bar=\"baz'"]),
    ("var \"--bar=\\'baz\\'\"", &["var", "--bar='baz'"]),
    ("var --bar='\\'", &["var", "--bar=\\"]),
    ("var \"--bar baz\"", &["var", "--bar baz"]),
    ("var --\"bar baz\"", &["var", "--bar baz"]),
    ("var  --\"bar baz\"", &["var", "--bar baz"]),
    ("a \"b\"", &["a", "b"]),
    ("a \" b \"", &["a", " b "]),
    ("a \"   \"", &["a", "   "]),
    ("a 'b'", &["a", "b"]),
    ("a ' b '", &["a", " b "]),
    ("a '   '", &["a", "   "]),
    ("foo bar\\  ", &["foo", "bar "]),
    ("foo \"\" bar ''", &["foo", "", "bar", ""]),
    ("foo \\\\", &["foo", "\\"]),
    ("foo \\& bar", &["foo", "&", "bar"]),
    ("var '`(a|b)'", &["var", "`(a|b)"]),
    ("var \"`(a|b)\"", &["var", "`(a|b)"]),
    (
        "sh -c \"printf 'Hello\\tworld\\n'\"",
        &["sh", "-c", "printf 'Hello\tworld\n'"],
    ),
];
const COMMENT: &[(&str, &[&str])] = &[
    ("# comment", &[]),
    ("foo not#comment", &["foo", "not#comment"]),
    ("foo \"bar # baz\" # comment", &["foo", "bar # baz"]),
    (
        "foo \"bar # baz\" # comment\nfoo\nbar # baz",
        &["foo", "bar # baz", "foo", "bar"],
    ),
    (
        "echo '# list all files' # line\\ncomment\n# whole line comment\nls -al '#' # more comment",
        &["echo", "# list all files", "ls", "-al", "#"],
    ),
];

#[test]
fn simple() {
    for &(input, want) in SIMPLE {
        assert_eq!(parse(input).unwrap(), want, "{input:?}");
    }
    assert_eq!(parse("--query #literal").unwrap(), ["--query", "#literal"]);
}

#[test]
fn comment() {
    let mut parser = Parser {
        parse_comment: true,
        ..Default::default()
    };
    for &(input, want) in SIMPLE.iter().chain(COMMENT) {
        assert_eq!(parser.parse(input).unwrap(), want, "{input:?}");
    }
}

#[test]
fn error() {
    for input in ["foo '", "foo \"", "foo `", "foo \\"] {
        assert!(parse(input).is_err(), "{input:?}");
    }
}

fn check_pwd(getenv: &Getenv<'_>) {
    let dir = std::env::current_dir().unwrap();
    let pwd = super::shell_run("pwd", Path::new(""), getenv).unwrap();
    let pwd2 = super::shell_run("pwd", &dir.join("src"), getenv).unwrap();
    assert_ne!(pwd, pwd2);
}

#[test]
fn shell_run() {
    check_pwd(&|var| std::env::var(var).ok());
}

#[test]
fn shell_run_no_env() {
    check_pwd(&|_| None);
}

#[test]
fn backtick() {
    let version = super::shell_run("echo test version", Path::new(""), &|_| None).unwrap();
    let mut parser = Parser {
        parse_backtick: true,
        getenv: Some(&|_| None),
        ..Default::default()
    };
    assert_eq!(
        parser.parse("echo `echo test version`").unwrap(),
        ["echo", &version]
    );
    assert_eq!(parser.parse("echo $(echo foo)").unwrap(), ["echo", "foo"]);
    assert_eq!(
        parser.parse("echo bar=$(echo 200)cm").unwrap(),
        ["echo", "bar=200cm"]
    );
    parser.parse_backtick = false;
    assert_eq!(
        parser.parse(r#"echo $(echo "foo")"#).unwrap(),
        ["echo", r#"$(echo "foo")"#]
    );
    assert_eq!(
        parser.parse("echo $(`echo1)").unwrap(),
        ["echo", "$(`echo1)"]
    );
}

#[test]
fn backtick_multi() {
    let mut parser = Parser {
        parse_backtick: true,
        getenv: Some(&|_| None),
        ..Default::default()
    };
    assert_eq!(
        parser.parse("echo $(echo first && echo second)").unwrap(),
        ["echo", "first\nsecond"]
    );
}

#[test]
fn backtick_error() {
    let mut parser = Parser {
        parse_backtick: true,
        getenv: Some(&|_| None),
        ..Default::default()
    };
    let error = parser.parse("echo `exit 9`").unwrap_err();
    assert!(matches!(error, Error::Exit { .. }));
    for input in [
        "echo $(echo1)",
        "echo FOO=$(echo1)",
        "echo $(echo1",
        "echo $ (echo1",
        "echo (echo1",
        "echo )echo1)",
    ] {
        assert!(parser.parse(input).is_err(), "{input}");
    }
}

#[test]
fn env() {
    let mut parser = Parser {
        parse_env: true,
        getenv: Some(&|k| (k == "FOO").then(|| "bar".into())),
        ..Default::default()
    };
    assert_eq!(parser.parse("echo $FOO").unwrap(), ["echo", "bar"]);
    // Shellwords expands variables in quoted words, even in single quotes.
    assert_eq!(parser.parse("'$FOO'").unwrap(), ["bar"]);
}

#[test]
fn custom_env() {
    let mut parser = Parser {
        parse_env: true,
        getenv: Some(&|k| (k == "FOO").then(|| "baz".into())),
        ..Default::default()
    };
    assert_eq!(parser.parse("echo $FOO").unwrap(), ["echo", "baz"]);
}

#[test]
fn no_env() {
    let mut parser = Parser {
        parse_env: true,
        getenv: Some(&|_| None),
        ..Default::default()
    };
    assert_eq!(parser.parse("echo $BAR").unwrap(), ["echo"]);
}

#[test]
fn env_arguments() {
    let mut parser = Parser {
        parse_env: true,
        getenv: Some(&|k| (k == "FOO").then(|| "bar baz".into())),
        ..Default::default()
    };
    assert_eq!(parser.parse("echo $FOO").unwrap(), ["echo", "bar", "baz"]);
}

#[test]
fn env_arguments_fail() {
    let mut parser = Parser {
        parse_env: true,
        getenv: Some(&|k| (k == "FOO").then(|| "bar '".into())),
        ..Default::default()
    };
    for input in ["echo $FOO", "$FOO", "echo $FOO"] {
        assert!(parser.parse(input).is_err(), "{input}");
    }
    parser.getenv = Some(&|k| (k == "FOO").then(|| "bar `".into()));
    assert!(parser.parse("$FOO ").is_err());
}

#[test]
fn dup_env() {
    let mut parser = Parser {
        parse_env: true,
        getenv: Some(&|k| match k {
            "FOO" => Some("bar".into()),
            "FOO_BAR" => Some("baz".into()),
            _ => None,
        }),
        ..Default::default()
    };
    assert_eq!(parser.parse("echo $FOO$").unwrap(), ["echo", "bar$"]);
    assert_eq!(parser.parse("echo ${FOO_BAR}$").unwrap(), ["echo", "baz$"]);
}

#[test]
fn have_more() {
    let mut parser = Parser {
        parse_env: true,
        ..Default::default()
    };
    let input = "echo 🍺; seq 1 10";
    assert_eq!(parser.parse(input).unwrap(), ["echo", "🍺"]);
    assert_ne!(parser.position, Some(0));
    let rest: String = input.chars().skip(parser.position.unwrap() + 1).collect();
    assert_eq!(parser.parse(&rest).unwrap(), ["seq", "1", "10"]);
    assert!(parser.position.is_none_or(|pos| pos == 0));
}

#[test]
fn have_redirect() {
    let mut parser = Parser {
        parse_env: true,
        ..Default::default()
    };
    let command = "ls -la 2>foo";
    assert_eq!(parser.parse(command).unwrap(), ["ls", "-la"]);
    assert_eq!(&command[parser.position.unwrap()..], "2>foo");
}

#[test]
fn backquote_in_flag() {
    let mut parser = Parser {
        parse_backtick: true,
        getenv: Some(&|_| None),
        ..Default::default()
    };
    assert_eq!(
        parser.parse("cmd -flag=`echo val1` -flag=val2").unwrap(),
        ["cmd", "-flag=val1", "-flag=val2"]
    );
}

#[test]
fn env_in_quoted() {
    let mut parser = Parser {
        parse_env: true,
        getenv: Some(&|k| (k == "FOO").then(|| "bar".into())),
        ..Default::default()
    };
    assert_eq!(
        parser.parse(r#"ssh 127.0.0.1 "echo $FOO""#).unwrap(),
        ["ssh", "127.0.0.1", "echo bar"]
    );
    assert_eq!(
        parser.parse(r#"ssh 127.0.0.1 "echo \\$FOO""#).unwrap(),
        ["ssh", "127.0.0.1", "echo $FOO"]
    );
}

#[test]
fn parse_with_envs() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            "FOO=foo cmd --args=A=B",
            &["FOO=foo"],
            &["cmd", "--args=A=B"],
        ),
        (
            "FOO=foo BAR=bar cmd --args=A=B -A=B",
            &["FOO=foo", "BAR=bar"],
            &["cmd", "--args=A=B", "-A=B"],
        ),
        (
            r#"sh -c "FOO=foo BAR=bar cmd --args=A=B -A=B""#,
            &[],
            &["sh", "-c", "FOO=foo BAR=bar cmd --args=A=B -A=B"],
        ),
        ("cmd --args=A=B -A=B", &[], &["cmd", "--args=A=B", "-A=B"]),
    ];
    for &(input, envs, args) in cases {
        let (got_envs, got_args) = super::parse_with_envs(input).unwrap();
        assert_eq!(got_envs, envs);
        assert_eq!(got_args, args);
    }
}

#[test]
fn sub_shell_env() {
    let mut parser = Parser {
        parse_env: true,
        ..Default::default()
    };
    for (input, want) in [
        ("program -f abc.txt", ["program", "-f", "abc.txt"]),
        ("sh -c 'echo foo'", ["sh", "-c", "echo foo"]),
        (r#"sh -c "echo foo""#, ["sh", "-c", "echo foo"]),
    ] {
        let args = parser.parse(input).unwrap();
        assert_eq!(args.len(), 3);
        assert_eq!(args, want);
    }
}

#[test]
fn quoted_arguments_are_kept_together() {
    assert_eq!(
        parse(r#"--filter="two words" --delimiter 'a:b' --prompt escaped\ space"#).unwrap(),
        [
            "--filter=two words",
            "--delimiter",
            "a:b",
            "--prompt",
            "escaped space"
        ]
    );
}

#[test]
fn unmatched_quote_is_rejected() {
    assert!(parse("--filter 'unterminated").is_err());
}

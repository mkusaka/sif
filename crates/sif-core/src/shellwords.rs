//! Shell-word parsing, ported from github.com/junegunn/go-shellwords (MIT).

use std::{
    fmt, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

#[derive(Debug)]
pub enum Error {
    Invalid,
    Io(io::Error),
    Exit { status: ExitStatus, stderr: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("invalid command line string"),
            Self::Io(err) => write!(f, ": {err}"),
            Self::Exit { status, stderr } => {
                if let Some(code) = status.code() {
                    write!(f, "{stderr}: exit status {code}")
                } else {
                    write!(f, "{stderr}: {status}")
                }
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

type Getenv<'a> = dyn Fn(&str) -> Option<String> + 'a;

#[derive(Default)]
pub struct Parser<'a> {
    pub parse_env: bool,
    pub parse_backtick: bool,
    pub parse_comment: bool,
    /// Rune index of the shell operator, or `None` if all input was consumed.
    pub position: Option<usize>,
    pub dir: PathBuf,
    pub getenv: Option<&'a Getenv<'a>>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum ArgType {
    #[default]
    No,
    Single,
    Quoted,
}

impl Parser<'_> {
    fn getenv(&self, name: &str) -> Option<String> {
        self.getenv
            .map_or_else(|| std::env::var(name).ok(), |lookup| lookup(name))
    }

    fn substitute(&self, command: &str, buf: &mut String, syntax_len: usize) -> Result<(), Error> {
        let output = shell_run(command, &self.dir, &|name| std::env::var(name).ok())?;
        let start = buf
            .len()
            .checked_sub(command.len() + syntax_len)
            .ok_or(Error::Invalid)?;
        if !buf.is_char_boundary(start) {
            return Err(Error::Invalid);
        }
        buf.truncate(start);
        buf.push_str(&output);
        Ok(())
    }

    fn finish_word(
        &self,
        args: &mut Vec<String>,
        buf: &mut String,
        got: ArgType,
    ) -> Result<(), Error> {
        if got != ArgType::No {
            let word = std::mem::take(buf);
            if self.parse_env {
                let expanded = replace_env(&|name| self.getenv(name), &word);
                if got == ArgType::Single {
                    args.extend(parse(&expanded)?);
                } else {
                    args.push(expanded);
                }
            } else {
                args.push(word);
            }
        }
        Ok(())
    }

    pub fn parse(&mut self, line: &str) -> Result<Vec<String>, Error> {
        if !self.parse_env
            && let Some(word) = sif_util::scan_posix_quoted_word(line)
        {
            self.position = None;
            return Ok(vec![word]);
        }
        let mut args = vec![];
        let mut buf = String::new();
        let mut backtick = String::new();
        let (mut escaped, mut double, mut single, mut back, mut dollar, mut comment) =
            (false, false, false, false, false, false);
        let mut got = ArgType::No;
        let mut position = None;
        for (i, r) in line.chars().enumerate() {
            if comment {
                if r == '\n' {
                    comment = false;
                }
                continue;
            }
            if escaped {
                buf.push(match r {
                    't' => '\t',
                    'n' => '\n',
                    _ => r,
                });
                escaped = false;
                got = ArgType::Single;
                continue;
            }
            if r == '\\' {
                if single {
                    buf.push(r);
                } else {
                    escaped = true;
                }
                continue;
            }
            if matches!(r, ' ' | '\t' | '\r' | '\n') {
                if single || double || back || dollar {
                    buf.push(r);
                    backtick.push(r);
                } else {
                    self.finish_word(&mut args, &mut buf, got)?;
                    got = ArgType::No;
                }
                continue;
            }
            match r {
                '`' if !single && !double && !dollar => {
                    if self.parse_backtick && back {
                        self.substitute(&backtick, &mut buf, 0)?;
                    }
                    backtick.clear();
                    back = !back;
                    if self.parse_backtick {
                        continue;
                    }
                }
                ')' if !single && !double && !back => {
                    if self.parse_backtick && dollar {
                        self.substitute(&backtick, &mut buf, 2)?;
                    }
                    backtick.clear();
                    dollar = !dollar;
                    if self.parse_backtick {
                        continue;
                    }
                }
                '(' if !single && !double && !back => {
                    if dollar || !buf.ends_with('$') {
                        return Err(Error::Invalid);
                    }
                    dollar = true;
                    buf.push('(');
                    continue;
                }
                '"' if !single && !dollar => {
                    if double {
                        got = ArgType::Quoted;
                    }
                    double = !double;
                    continue;
                }
                '\'' if !double && !dollar => {
                    if single {
                        got = ArgType::Quoted;
                    }
                    single = !single;
                    continue;
                }
                ';' | '&' | '|' | '<' | '>' if !single && !double && !back && !dollar => {
                    if r == '>' && buf.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                        position = Some(i - 1);
                        got = ArgType::No;
                    } else {
                        position = Some(i);
                    }
                    break;
                }
                '#' if self.parse_comment && buf.is_empty() && !single && !double => {
                    comment = true;
                    continue;
                }
                _ => {}
            }
            got = ArgType::Single;
            buf.push(r);
            if back || dollar {
                backtick.push(r);
            }
        }
        self.finish_word(&mut args, &mut buf, got)?;
        if escaped || single || double || back || dollar {
            return Err(Error::Invalid);
        }
        self.position = position;
        Ok(args)
    }

    pub fn parse_with_envs(&mut self, line: &str) -> Result<(Vec<String>, Vec<String>), Error> {
        let mut args = self.parse(line)?;
        let first_arg = args
            .iter()
            .position(|arg| arg.bytes().filter(|&b| b == b'=').count() != 1);
        let argv = first_arg.map_or_else(Vec::new, |i| args.split_off(i));
        Ok((args, argv))
    }
}

fn replace_env(getenv: &Getenv<'_>, s: &str) -> String {
    static NAME_CHAR: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^[\p{L}\p{Nd}_]$").unwrap());
    let rs: Vec<char> = s.chars().collect();
    let mut buf = String::new();
    let mut i = 0;
    while i < rs.len() {
        match rs[i] {
            '\\' => {
                i += 1;
                let Some(&r) = rs.get(i) else {
                    break;
                };
                buf.push(r);
            }
            '$' => {
                i += 1;
                if i == rs.len() {
                    buf.push('$');
                    break;
                }
                let braced = rs[i] == '{';
                i += usize::from(braced);
                let start = i;
                let mut last = if braced { '{' } else { '$' };
                while i < rs.len() {
                    last = rs[i];
                    if last == '\\' {
                        i += 1;
                        if i == rs.len() {
                            return s.to_owned();
                        }
                    } else if !NAME_CHAR.is_match(last.encode_utf8(&mut [0; 4])) {
                        break;
                    }
                    i += 1;
                }
                if braced && last != '}' {
                    return s.to_owned();
                }
                // Upstream uses rune offsets to slice the original bytes.
                if i > start {
                    let key = String::from_utf8_lossy(&s.as_bytes()[start..i]);
                    if let Some(value) = getenv(&key) {
                        buf.push_str(&value);
                    }
                    if !braced {
                        i -= 1;
                    }
                } else if !braced {
                    buf.push_str(&String::from_utf8_lossy(&s.as_bytes()[start..]));
                }
            }
            r => buf.push(r),
        }
        i += 1;
    }
    buf
}

fn shell_run(line: &str, dir: &Path, getenv: &Getenv<'_>) -> Result<String, Error> {
    let (var, default, flag) = if cfg!(windows) {
        ("COMSPEC", "cmd", "/c")
    } else {
        ("SHELL", "/bin/sh", "-c")
    };
    let shell = getenv(var).filter(|s| !s.is_empty());
    let mut cmd = Command::new(shell.as_deref().unwrap_or(default));
    cmd.args([flag, line]);
    if !dir.as_os_str().is_empty() {
        cmd.current_dir(dir);
    }
    let out = cmd.output().map_err(Error::Io)?;
    if !out.status.success() {
        return Err(Error::Exit {
            status: out.status,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn parse(line: &str) -> Result<Vec<String>, Error> {
    Parser::default().parse(line)
}

pub fn parse_with_envs(line: &str) -> Result<(Vec<String>, Vec<String>), Error> {
    Parser::default().parse_with_envs(line)
}

#[test]
fn posix_quote_round_trips_but_fish_quote_is_not_posix_syntax() {
    use sif_util::Executor;

    let posix = Executor::new("sh -c");
    for word in [
        "",
        "'",
        "'\\'",
        "\t\n",
        "$HOME",
        "`date`",
        "雪🌱",
        "# ; & | < >",
    ] {
        assert_eq!(parse(&posix.quote_entry(word)).unwrap(), [word]);
    }
    let fish = Executor::new("fish -c");
    assert!(parse(&fish.quote_entry("'")).is_err());
}

#[cfg(test)]
mod tests;

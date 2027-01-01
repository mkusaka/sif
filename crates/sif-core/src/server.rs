use std::fs;
use std::hint::black_box;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::actions::{Action, parse_single_action_list};

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;

const CRLF: &str = "\r\n";
const HTTP_OK: &str = "HTTP/1.1 200 OK\r\n";
const HTTP_BAD_REQUEST: &str = "HTTP/1.1 400 Bad Request\r\n";
const HTTP_UNAUTHORIZED: &str = "HTTP/1.1 401 Unauthorized\r\n";
const HTTP_UNAVAILABLE: &str = "HTTP/1.1 503 Service Unavailable\r\n";
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(10);
const CHANNEL_TIMEOUT: Duration = Duration::from_secs(2);
const JSON_CONTENT_TYPE: &str = "Content-Type: application/json\r\n";
const MAX_CONTENT_LENGTH: usize = 1024 * 1024;
const MAX_TOKEN_SIZE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GetParams {
    pub limit: i64,
    pub offset: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListenAddress {
    pub host: String,
    pub port: u16,
    pub sock: String,
}

impl Default for ListenAddress {
    fn default() -> Self {
        Self {
            host: "localhost".into(),
            port: 0,
            sock: String::new(),
        }
    }
}

impl ListenAddress {
    pub fn is_local(&self) -> bool {
        matches!(self.host.as_str(), "localhost" | "127.0.0.1") || !self.sock.is_empty()
    }
}

pub fn parse_listen_address(address: &str) -> Result<ListenAddress, String> {
    if address.ends_with(".sock") {
        return Ok(ListenAddress {
            host: String::new(),
            port: 0,
            sock: address.into(),
        });
    }
    let (host, port) = address.split_once(':').unwrap_or(("localhost", address));
    if port.contains(':') {
        return Err(format!("invalid listen address: {address}"));
    }
    let port = port
        .parse::<i64>()
        .ok()
        .and_then(|num| u16::try_from(num).ok())
        .ok_or_else(|| format!("invalid listen port: {port}"))?;
    let host = if host.is_empty() { "localhost" } else { host };
    Ok(ListenAddress {
        host: host.into(),
        port,
        sock: String::new(),
    })
}

/// Owns the listening address. Dropping it stops accepting requests and unlinks its Unix socket.
pub struct HttpListener {
    close: Option<Box<dyn FnOnce() + Send>>,
    sock: Option<PathBuf>,
}

impl Drop for HttpListener {
    fn drop(&mut self) {
        if let Some(close) = self.close.take() {
            close();
        }
        if let Some(path) = &self.sock {
            let _ = fs::remove_file(path);
        }
    }
}

/// Bind a listener and return its lifetime handle and port (zero for Unix sockets).
pub fn start_http_server(
    address: ListenAddress,
    action_channel: SyncSender<Vec<Action>>,
    get_handler: impl Fn(GetParams) -> String + Send + 'static,
) -> io::Result<(HttpListener, u16)> {
    let api_key = std::env::var_os("FZF_API_KEY")
        .unwrap_or_default()
        .into_encoded_bytes();
    start_http_server_with_key(address, action_channel, get_handler, parse_actions, api_key)
}

fn parse_actions(body: &[u8]) -> Result<Vec<Action>, String> {
    parse_single_action_list(&String::from_utf8_lossy(body), false)
}

fn start_http_server_with_key<A: Send + 'static>(
    address: ListenAddress,
    action_channel: SyncSender<Vec<A>>,
    get_handler: impl Fn(GetParams) -> String + Send + 'static,
    parse_actions: impl Fn(&[u8]) -> Result<Vec<A>, String> + Send + 'static,
    api_key: Vec<u8>,
) -> io::Result<(HttpListener, u16)> {
    if !address.is_local() && api_key.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "FZF_API_KEY is required to allow remote access",
        ));
    }
    let sock = (!address.sock.is_empty()).then(|| PathBuf::from(&address.sock));
    let server = HttpServer {
        api_key,
        action_channel,
        get_handler,
        parse_actions,
    };
    if let Some(path) = sock {
        if path.exists() {
            if UnixStream::connect(&path).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("socket already in use: {}", path.display()),
                ));
            }
            let _ = fs::remove_file(&path);
        }
        let listener = UnixListener::bind(&path).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("failed to listen on {}", path.display()),
            )
        })?;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        if let Err(err) = listener.set_nonblocking(true) {
            let _ = fs::remove_file(&path);
            return Err(err);
        }
        let handle = serve(
            listener,
            Some(path.clone()),
            |l| {
                let (stream, _) = l.accept()?;
                stream.set_nonblocking(false)?;
                Ok(stream)
            },
            server,
        );
        if handle.is_err() {
            let _ = fs::remove_file(path);
        }
        Ok((handle?, 0))
    } else {
        // Go's localhost listener prefers the IPv4 loopback.
        let host = if address.host == "localhost" {
            "127.0.0.1"
        } else {
            &address.host
        };
        let listener = TcpListener::bind((host, address.port)).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("failed to listen on {}:{}", address.host, address.port),
            )
        })?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let handle = serve(
            listener,
            None,
            |l| {
                let (stream, _) = l.accept()?;
                stream.set_nonblocking(false)?;
                Ok(stream)
            },
            server,
        )?;
        Ok((handle, port))
    }
}

fn serve<A: Send + 'static, L: AsFd + Send + 'static, C: Connection>(
    listener: L,
    sock: Option<PathBuf>,
    accept: impl Fn(&L) -> io::Result<C> + Send + 'static,
    server: HttpServer<
        A,
        impl Fn(GetParams) -> String + Send + 'static,
        impl Fn(&[u8]) -> Result<Vec<A>, String> + Send + 'static,
    >,
) -> io::Result<HttpListener> {
    let (wake, cancelled) = UnixStream::pair()?;
    let state = Arc::new(Mutex::new(Some(listener)));
    let worker = state.clone();
    thread::spawn(move || {
        loop {
            let guard = worker.lock().unwrap();
            let Some(listener) = guard.as_ref() else {
                break;
            };
            let cancel = Some(cancelled.as_fd());
            if !matches!(
                sif_util::wait_readable(Some(listener.as_fd()), cancel, None),
                Ok((true, false))
            ) {
                break;
            }
            let accepted = accept(listener);
            // Drop may close the listening socket even while a client is connected.
            drop(guard);
            match accepted {
                Ok(mut conn) => {
                    let response = server.handle_http_request(&mut conn);
                    let _ = conn.write_all(response.as_bytes());
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::Interrupted
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::ConnectionAborted
                    ) => {}
                // Do not spin if a persistent accept failure (e.g. EMFILE)
                // leaves the listening socket readable.
                Err(_) if !wait_retry(cancel) => break,
                Err(_) => (),
            }
        }
    });
    Ok(HttpListener {
        sock,
        close: Some(Box::new(move || {
            let _ = wake.shutdown(Shutdown::Both);
            drop(state.lock().unwrap().take());
        })),
    })
}

fn wait_retry(cancel: Option<BorrowedFd<'_>>) -> bool {
    matches!(
        sif_util::wait_readable(None, cancel, Some(Duration::from_millis(10))),
        Ok((false, false))
    )
}

trait Connection: Read + Write {
    fn read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl Connection for TcpStream {
    fn read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(timeout)
    }
}

impl Connection for UnixStream {
    fn read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(timeout)
    }
}

/// Exercise request parsing against an in-memory connection; never listens or executes actions.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub fn exercise_request_parser(bytes: &[u8]) -> String {
    struct Request<'a>(&'a [u8]);
    impl Read for Request<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.0.read(buffer)
        }
    }
    impl Write for Request<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Connection for Request<'_> {
        fn read_timeout(&self, _: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }
    let (action_channel, _receiver) = std::sync::mpsc::sync_channel(1);
    HttpServer {
        api_key: Vec::new(),
        action_channel,
        get_handler: |_| "{}".to_owned(),
        parse_actions,
    }
    .handle_http_request(&mut Request(bytes))
}

struct HttpServer<A, G, P> {
    api_key: Vec<u8>,
    action_channel: SyncSender<Vec<A>>,
    get_handler: G,
    parse_actions: P,
}

fn answer(status: &str, content_type: &str, message: &str) -> String {
    format!(
        "{status}{content_type}Content-Length: {}\r\n\r\n{message}\n",
        message.len() + 1
    )
}

fn bad(message: &str) -> String {
    answer(HTTP_BAD_REQUEST, "", message)
}

fn get_query(line: &[u8]) -> Option<&[u8]> {
    let path = line.strip_prefix(b"GET /")?;
    if path.starts_with(b" HTTP") {
        return Some(b"");
    }
    let query = path.strip_prefix(b"?")?;
    let end = query
        .iter()
        .position(|b| !matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'=' | b'&'))?;
    (end > 0 && query[end..].starts_with(b" HTTP")).then_some(&query[..end])
}

pub fn parse_get_params(query: &str) -> GetParams {
    let mut params = GetParams {
        limit: 100,
        offset: 0,
    };
    for pair in query.split('&') {
        if let Some((key, value)) = pair.split_once('=')
            && let Ok(value) = value.parse()
        {
            match key {
                "limit" => params.limit = value,
                "offset" => params.offset = value,
                _ => (),
            }
        }
    }
    params
}

fn trim_space(bytes: &[u8]) -> &[u8] {
    fn space(ch: char) -> bool {
        ch.is_whitespace() && !matches!(ch, '\u{1c}'..='\u{1f}')
    }
    let mut bytes = bytes;
    while let Some(ch) = (1..=4)
        .find_map(|n| std::str::from_utf8(bytes.get(..n)?).ok()?.chars().next())
        .filter(|&ch| space(ch))
    {
        bytes = &bytes[ch.len_utf8()..];
    }
    while let Some(ch) = (1..=4)
        .find_map(|n| {
            std::str::from_utf8(bytes.get(bytes.len().checked_sub(n)?..)?)
                .ok()?
                .chars()
                .next()
        })
        .filter(|&ch| space(ch))
    {
        bytes = &bytes[..bytes.len() - ch.len_utf8()];
    }
    bytes
}

fn header_is(name: &[u8], expected: &str) -> bool {
    if name.is_ascii() {
        return name.eq_ignore_ascii_case(expected.as_bytes());
    }
    // Go uses Unicode simple lowercase for header names. These are the two
    // non-ASCII characters that have an ASCII lowercase counterpart.
    std::str::from_utf8(name).is_ok_and(|name| {
        name.chars()
            .map(|ch| match ch {
                '\u{130}' => 'i',
                '\u{212a}' => 'k',
                _ => ch.to_ascii_lowercase(),
            })
            .eq(expected.chars())
    })
}

fn key_matches(expected: &[u8], actual: &[u8]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .zip(actual)
            .fold(0, |diff, (a, b)| black_box(diff | (a ^ b)))
            == 0
}

// Like the Go scanner, split at CRLF first; if no CRLF is buffered, the
// remaining bytes become a final token as soon as content-length is satisfied.
struct Scanner<'a, C> {
    conn: &'a mut C,
    data: Vec<u8>,
    start: usize,
    end: usize,
    deadline: Instant,
    eof: bool,
    done: bool,
}

impl<'a, C: Connection> Scanner<'a, C> {
    fn new(conn: &'a mut C) -> Self {
        Self {
            conn,
            data: vec![0; 4096],
            start: 0,
            end: 0,
            deadline: Instant::now() + HTTP_READ_TIMEOUT,
            eof: false,
            done: false,
        }
    }

    fn next(&mut self, body_size: usize, content_length: usize) -> Option<&[u8]> {
        while !self.done {
            let data = &self.data[self.start..self.end];
            if let Some(i) = memchr::memmem::find(data, CRLF.as_bytes()) {
                let end = self.start + i + 2;
                let start = std::mem::replace(&mut self.start, end);
                return Some(&self.data[start..end]);
            }
            if self.eof || (!data.is_empty() && body_size + data.len() >= content_length) {
                self.done = true;
                return Some(&self.data[self.start..self.end]);
            }
            if self.start > 0 && (self.end == self.data.len() || self.start > self.data.len() / 2) {
                self.data.copy_within(self.start..self.end, 0);
                self.end -= self.start;
                self.start = 0;
            }
            if self.end == self.data.len() {
                if self.end == MAX_TOKEN_SIZE {
                    self.done = true;
                    break;
                }
                self.data.resize((2 * self.end).min(MAX_TOKEN_SIZE), 0);
            }
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.eof = true;
                continue;
            }
            let _ = self.conn.read_timeout(Some(left));
            match self.conn.read(&mut self.data[self.end..]) {
                Ok(0) => self.eof = true,
                Ok(n) => self.end += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => (),
                Err(_) => self.eof = true,
            }
        }
        None
    }
}

impl<A, G: Fn(GetParams) -> String, P: Fn(&[u8]) -> Result<Vec<A>, String>> HttpServer<A, G, P> {
    fn handle_http_request(&self, conn: &mut impl Connection) -> String {
        let mut content_length = 0;
        let mut api_key = Vec::new();
        let mut body = Vec::new();
        let mut scanner = Scanner::new(conn);
        let mut section = 0;
        let mut query = None;
        while let Some(line) = scanner.next(body.len(), content_length) {
            match section {
                0 => {
                    query = get_query(line)
                        .map(|query| String::from_utf8(query.to_vec()).expect("ASCII query"));
                    if query.is_none() && !line.starts_with(b"POST / HTTP") {
                        return bad("invalid request method");
                    }
                    section += 1;
                }
                1 => {
                    if line == CRLF.as_bytes() {
                        if query.is_some() {
                            break;
                        }
                        if content_length == 0 {
                            return bad("content-length header missing");
                        }
                        section += 1;
                        continue;
                    }
                    if let Some(i) = line.iter().position(|&b| b == b':') {
                        let name = &line[..i];
                        let value = trim_space(&line[i + 1..]);
                        if header_is(name, "content-length") {
                            match std::str::from_utf8(value)
                                .ok()
                                .and_then(|v| v.parse::<usize>().ok())
                            {
                                Some(n) if (1..=MAX_CONTENT_LENGTH).contains(&n) => {
                                    content_length = n
                                }
                                _ => return bad("invalid content length"),
                            }
                        } else if header_is(name, "x-api-key") {
                            api_key.clear();
                            api_key.extend_from_slice(value);
                        }
                    }
                }
                _ => body.extend_from_slice(line),
            }
        }
        if !self.api_key.is_empty() && !key_matches(&self.api_key, &api_key) {
            return answer(HTTP_UNAUTHORIZED, "", "invalid api key");
        }
        if let Some(query) = query {
            let response = (self.get_handler)(parse_get_params(&query));
            return if response.is_empty() {
                answer(
                    HTTP_UNAVAILABLE,
                    JSON_CONTENT_TYPE,
                    r#"{"error":"timeout"}"#,
                )
            } else {
                answer(HTTP_OK, JSON_CONTENT_TYPE, &response)
            };
        }
        if body.len() < content_length {
            return bad("incomplete request");
        }
        let mut body = &body[..content_length];
        while body.first().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            body = &body[1..];
        }
        while body.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            body = &body[..body.len() - 1];
        }
        let actions = match (self.parse_actions)(body) {
            Ok(actions) if actions.is_empty() => return bad("no action specified"),
            Ok(actions) => actions,
            Err(err) => return bad(&err),
        };
        let deadline = Instant::now() + CHANNEL_TIMEOUT;
        let mut pending = actions;
        loop {
            match self.action_channel.try_send(pending) {
                Ok(()) => return HTTP_OK.to_owned() + CRLF,
                Err(TrySendError::Full(actions)) => pending = actions,
                Err(TrySendError::Disconnected(_)) => break,
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            thread::sleep(remaining.min(Duration::from_millis(1)));
        }
        HTTP_UNAVAILABLE.to_owned() + CRLF
    }
}

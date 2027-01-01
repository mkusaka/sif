use super::*;
use crate::functions::TestDir;
use std::net::Shutdown;
use std::path::Path;
use std::sync::mpsc;

fn parse(body: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    if body.is_empty() {
        return Ok(Vec::new());
    }
    if body == b"invalid" {
        return Err("unknown action".into());
    }
    Ok(vec![body.to_vec()])
}

fn make_listener(
    address: ListenAddress,
    key: &[u8],
) -> (HttpListener, u16, mpsc::Receiver<Vec<Vec<u8>>>) {
    let (tx, rx) = mpsc::sync_channel(1);
    let (listener, port) = start_http_server_with_key(
        address,
        tx,
        |params| {
            if params.limit == 0 {
                String::new()
            } else {
                format!(r#"{{"limit":{},"offset":{}}}"#, params.limit, params.offset)
            }
        },
        parse,
        key.to_vec(),
    )
    .unwrap();
    (listener, port, rx)
}

fn tcp_request(port: u16, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream.write_all(request).unwrap();
    stream.shutdown(Shutdown::Write).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn parse_addresses_and_queries() {
    assert_eq!(parse_listen_address("0").unwrap(), ListenAddress::default());
    assert_eq!(parse_listen_address(":+8").unwrap().port, 8);
    assert_eq!(
        parse_listen_address("host:65536").unwrap_err(),
        "invalid listen port: 65536"
    );
    assert_eq!(
        parse_listen_address("::1:4").unwrap_err(),
        "invalid listen address: ::1:4"
    );
    let socket = parse_listen_address("path.sock").unwrap();
    assert!(socket.is_local());
    assert_eq!(socket.sock, "path.sock");
    assert!(
        !parse_listen_address("example.invalid:8")
            .unwrap()
            .is_local()
    );
    assert_eq!(
        parse_get_params("limit=7&offset=-3&limit=invalid&unknown=1"),
        GetParams {
            limit: 7,
            offset: -3
        }
    );
    assert_eq!(
        parse_get_params("limit=1&limit=2&offset=x"),
        GetParams {
            limit: 2,
            offset: 0
        }
    );
}

#[test]
fn serves_get_and_posts_bytes_over_tcp() {
    let (listener, port, rx) = make_listener(ListenAddress::default(), b"key");
    assert_eq!(
        tcp_request(
            port,
            b"GET /?limit=7&offset=3 HTTP/1.1\r\nx-API-key: key\r\n\r\n"
        ),
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 23\r\n\r\n{\"limit\":7,\"offset\":3}\n"
    );
    assert!(tcp_request(port, b"GET / HTTP/1.1\r\n\r\n").starts_with(HTTP_UNAUTHORIZED));
    assert!(
        tcp_request(port, "GET / HTTP/1.1\r\nX-APİ-KEY: key\r\n\r\n".as_bytes())
            .starts_with(HTTP_OK)
    );
    assert!(
        tcp_request(port, b"GET /?limit=0 HTTP/1.1\r\nx-api-key: key\r\n\r\n")
            .starts_with(HTTP_UNAVAILABLE)
    );
    assert!(tcp_request(port, b"GET /?offset=-3 HTTP/1.1\r\n\r\n").starts_with(HTTP_BAD_REQUEST));
    assert_eq!(
        tcp_request(
            port,
            b"POST / HTTP/1.1\r\nx-api-key: key\r\ncontent-length: 4\r\n\r\n\r\n\xff\nignored"
        ),
        "HTTP/1.1 200 OK\r\n\r\n"
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        [vec![0xff]]
    );
    drop(listener);
    // A test that is forking a child right now can hold a copy of the socket until the child's exec.
    let closed = (0..100).any(|_| {
        TcpStream::connect(("127.0.0.1", port)).is_err() || {
            std::thread::sleep(Duration::from_millis(20));
            false
        }
    });
    assert!(closed, "the port is still open");
}

#[test]
fn rejects_bad_requests_and_times_out_when_action_queue_is_full() {
    let (_listener, port, _rx) = make_listener(ListenAddress::default(), b"");
    for (request, message) in [
        (
            &b"POST / HTTP/1.1\r\n\r\n"[..],
            "content-length header missing",
        ),
        (
            &b"POST / HTTP/1.1\r\nContent-Length: 1048577\r\n\r\n"[..],
            "invalid content length",
        ),
        (
            &b"POST / HTTP/1.1\r\nContent-Length: 6\r\n\r\nshort"[..],
            "incomplete request",
        ),
        (
            &b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\n\r\n"[..],
            "no action specified",
        ),
        (
            &b"POST / HTTP/1.1\r\nContent-Length: 7\r\n\r\ninvalid"[..],
            "unknown action",
        ),
    ] {
        assert_eq!(tcp_request(port, request), bad(message));
    }
    let request = b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\nok";
    assert_eq!(tcp_request(port, request), HTTP_OK.to_owned() + CRLF);
    assert_eq!(
        tcp_request(port, request),
        HTTP_UNAVAILABLE.to_owned() + CRLF
    );
}

#[test]
fn dispatches_cli_actions_and_disallows_bare_put() {
    use crate::actions::ActionType;

    let (tx, rx) = mpsc::sync_channel(1);
    let (_listener, port) = start_http_server_with_key(
        ListenAddress::default(),
        tx,
        |_| String::new(),
        parse_actions,
        vec![],
    )
    .unwrap();
    let request = |body: &str| {
        tcp_request(
            port,
            format!(
                "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
    };
    assert_eq!(request("down+change-query(a+b)"), HTTP_OK.to_owned() + CRLF);
    let actions = rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].t, ActionType::Down);
    assert_eq!(actions[1].t, ActionType::ChangeQuery);
    assert_eq!(actions[1].a, "a+b");
    assert!(request("put").starts_with(HTTP_BAD_REQUEST));
    assert_eq!(request("put(x)"), HTTP_OK.to_owned() + CRLF);
    let actions = rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].t, ActionType::Put);
    assert_eq!(actions[0].a, "x");
}

#[test]
fn owns_unix_socket_and_replaces_stale_socket() {
    let dir = TestDir::new();
    let path = dir
        .0
        .strip_prefix(env!("CARGO_MANIFEST_DIR"))
        .unwrap()
        .join("http.sock");
    let address = parse_listen_address(path.to_str().unwrap()).unwrap();
    drop(UnixListener::bind(&path).unwrap());
    // On Unix a concurrent fork can transiently retain a listener until exec.
    let deadline = Instant::now() + Duration::from_secs(2);
    while UnixStream::connect(&path).is_ok() {
        assert!(Instant::now() < deadline, "test socket never became stale");
        thread::sleep(Duration::from_millis(10));
    }
    let (listener, port, _rx) = make_listener(address.clone(), b"");
    assert_eq!(port, 0);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let (tx, _rx) = mpsc::sync_channel(1);
    let error = start_http_server_with_key(address, tx, |_| String::new(), parse, vec![])
        .err()
        .unwrap();
    assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
    let mut conn = UnixStream::connect(Path::new(&path)).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    conn.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut response = String::new();
    conn.read_to_string(&mut response).unwrap();
    assert!(response.ends_with("{\"limit\":100,\"offset\":0}\n"));
    drop(listener);
    assert!(!path.exists());
}

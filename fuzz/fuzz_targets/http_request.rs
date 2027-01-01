#![no_main]

use libfuzzer_sys::fuzz_target;
use sif_core::server::exercise_request_parser;

fuzz_target!(|data: &[u8]| {
    let well_formed = |response: &str| assert!(response.starts_with("HTTP/1.1 "), "{response:?}");
    well_formed(&exercise_request_parser(data));
    // Get past the framing, which random bytes rarely satisfy.
    let split = data.iter().position(|&b| b == 0).unwrap_or(0);
    let (query, body) = data.split_at(split);
    well_formed(&exercise_request_parser(
        &[b"GET /?", query, b" HTTP/1.1\r\n\r\n"].concat(),
    ));
    let head = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", body.len());
    well_formed(&exercise_request_parser(&[head.as_bytes(), body].concat()));
});

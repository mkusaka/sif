#![no_main]

use libfuzzer_sys::fuzz_target;
use sif_tui::{EMPTY_THEME, EventType, Input, LightRenderer, Palette};
use std::{
    fs::File,
    io::{self, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
};

fuzz_target!(|data: &[u8]| {
    let (reader, mut writer) = UnixStream::pair().unwrap();
    let (_, mut input) = LightRenderer::with_output(
        File::from(OwnedFd::from(reader)),
        Box::new(io::sink()),
        EMPTY_THEME,
        Palette::default(),
        true,
        8,
        false,
        true,
        Box::new(|h| h),
    );
    writer.write_all(data).unwrap();
    writer.shutdown(Shutdown::Write).unwrap();
    for _ in 0..=data.len() {
        if input.get_char(false).event_type == EventType::Fatal {
            return;
        }
    }
    panic!("input parser did not consume bytes");
});

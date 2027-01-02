use super::*;
use crate::functions::write_temporary_file;
use crate::{Chunk, MatchResult};

pub(super) fn publish(term: &Terminal, revision: Revision, final_: bool, rows: &[&[u8]]) {
    let chunks = vec![Arc::new(Chunk::new(
        rows.iter()
            .enumerate()
            .map(|(index, row)| Item::new(row, index as i32))
            .collect(),
    ))]
    .into();
    let mut merger = Merger::pass(chunks, false, revision, 0);
    merger.final_ = final_;
    let merger = Arc::new(merger);
    term.update_list(
        MatchResult {
            merger: Some(Arc::clone(&merger)),
            pass_merger: Some(merger),
            ..MatchResult::default()
        },
        None,
    );
}

fn request() -> SearchRequest {
    SearchRequest {
        sort: false,
        nth: Vec::new(),
        with_nth: None,
        header_lines: 0,
        command: None,
        changed: false,
        excluded: Exclusions::default(),
        revision: Revision::default(),
    }
}

#[test]
fn pending_reload() {
    let box_ = CoordinatorEvents::new();
    let file = write_temporary_file(&[b"old"], b"\n").expect("create temporary file");
    let old = ReloadCommand {
        command: "old".into(),
        temp_files: vec![file.clone()],
        environ: None,
        sync: false,
    };
    let next = || ReloadCommand {
        command: "new".into(),
        temp_files: Vec::new(),
        environ: Some(vec!["FZF_QUERY=original".into()]),
        sync: true,
    };
    SearchRequest {
        command: Some(old),
        ..request()
    }
    .submit(&box_);
    let pending = next();
    let allocation = pending.command.as_encoded_bytes().as_ptr();
    SearchRequest {
        command: Some(pending),
        ..request()
    }
    .submit(&box_);
    assert_eq!(
        std::fs::metadata(file).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    SearchRequest {
        changed: true,
        header_lines: 2,
        ..request()
    }
    .submit(&box_);
    let check = |want: Option<ReloadCommand>, allocation| {
        box_.wait(|events| {
            let Some(CoreEvent::SearchNew(got)) = events.remove(&CoreEventType::SearchNew) else {
                panic!("missing search request");
            };
            let fields = |command: ReloadCommand| {
                (
                    command.command,
                    command.temp_files,
                    command.environ,
                    command.sync,
                )
            };
            assert_eq!(
                got.command
                    .as_ref()
                    .map(|cmd| cmd.command.as_encoded_bytes().as_ptr()),
                allocation
            );
            assert_eq!(got.command.map(fields), want.map(fields));
            assert!(got.changed);
            assert_eq!(got.header_lines, 2);
            events.clear();
        });
    };
    check(Some(next()), Some(allocation));
    SearchRequest {
        changed: true,
        header_lines: 1,
        ..request()
    }
    .submit(&box_);
    let pending = next();
    let allocation = pending.command.as_encoded_bytes().as_ptr();
    SearchRequest {
        command: Some(pending),
        header_lines: 2,
        ..request()
    }
    .submit(&box_);
    check(Some(next()), Some(allocation));
    SearchRequest {
        changed: true,
        header_lines: 2,
        ..request()
    }
    .submit(&box_);
    check(None, None);
}

//! In-memory fixtures for the Criterion target. No real tty or child process.

use super::{
    CoordinatorEvents, Terminal,
    list::{ItemLine, OwnedItemRef},
    placeholder::{PlaceholderItem, PlusList, ReplacePlaceholderParams, replace_placeholder},
};
use crate::{
    Chunk, Item, MatchResult, Merger, Revision,
    actions::{Action, ActionType},
    options::{Options, post_process_options},
    proxy::NativePaneEnv,
};
use sif_tui::{BorderShape, Renderer, WindowType, make_border_style};
use sif_util::Executor;
use std::{fs::File, io, sync::Arc};

pub struct ListKernel(Terminal);

impl ListKernel {
    pub fn new(record: &[u8], wrap: bool) -> Self {
        let mut opts = Options {
            wrap,
            ..Options::default()
        };
        post_process_options(&mut opts);
        let term = Terminal::with_tty(
            &opts,
            Arc::new(CoordinatorEvents::new()),
            Arc::new(Executor::new("sh -c")),
            crate::options::Printer::discard(),
            &NativePaneEnv::default(),
            File::open("/dev/null").unwrap(),
            Some(Box::new(io::sink())),
        )
        .unwrap();
        let mut merger = Merger::pass(
            vec![Arc::new(Chunk::new(vec![Item::new(record, 0)]))].into(),
            false,
            Revision::default(),
            0,
        );
        merger.final_ = true;
        let merger = Arc::new(merger);
        {
            let height = if wrap { 20 } else { 3 };
            let mut state = term.0.state.lock().unwrap();
            state.windows.list = Some(state.renderer.new_window(
                0,
                0,
                80,
                height,
                WindowType::List,
                make_border_style(BorderShape::None, opts.unicode),
                false,
            ));
            state
                .list_cache
                .prev_lines
                .resize_with(height as usize, ItemLine::default);
        }
        term.update_count(1, true, None);
        term.update_list(
            MatchResult {
                merger: Some(Arc::clone(&merger)),
                pass_merger: Some(merger),
                ..MatchResult::default()
            },
            None,
        );
        Self(term)
    }

    pub fn render(&self) {
        let mut state = self.0.0.state.lock().unwrap();
        state.force_rerender_list();
        state.print_list(&self.0.0.config.delimiter);
        state.renderer.refresh_windows(&[]);
    }

    pub fn wrap(&self) -> (Vec<Vec<char>>, bool) {
        let state = self.0.0.state.lock().unwrap();
        state
            .decorations
            .item_lines(state.list.merger.get(0).unwrap(), 100, 80, state.metrics)
    }

    pub fn expand(&self) -> std::ffi::OsString {
        let shared = &self.0.0;
        let state = shared.state.lock().unwrap();
        let owned = OwnedItemRef::new(&state.list.merger, state.list.merger.get(0).unwrap());
        let items = PlusList {
            selected: vec![PlaceholderItem::Item(owned.clone())],
            current: Some(PlaceholderItem::Item(owned)),
            ..PlusList::default()
        };
        replace_placeholder(ReplacePlaceholderParams {
            template: "printf '%s\\n' {} {+2..} {n} {q:2..} {fzf:prompt}",
            strip_ansi: true,
            delimiter: &shared.config.delimiter,
            print_sep: "\n",
            force_plus: false,
            query: "query with 'quotes'",
            all_items: &items,
            last_action: &Action::new(ActionType::Start),
            prompt: "> ",
            executor: &shared.config.executor,
        })
        .unwrap()
        .command
    }
}

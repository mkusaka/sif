use crate::actions::Action;
use crate::options::WindowPosition;

use super::Req;
use super::event_loop::EventLoop;
use super::preview::{PaneId, PreviewRefresh};
use super::preview_render::PreviewScroll;

impl EventLoop<'_> {
    /// Preview command/window actions and scrolling (for either pane).
    pub fn do_preview_action(&mut self, action: &Action, pane: PaneId) -> bool {
        todo!("Loop.doAction/preview")
    }

    pub fn flush_preview(&mut self) {
        let shared = self.locked.shared;
        for id in self.locked.previews.ids() {
            if self.locked.previews[id].refresh == PreviewRefresh::Pending {
                let command = self.locked.previews[id].opts.command.clone();
                self.locked.enqueue(shared, id, &command, false);
                self.locked.previews[id].refresh = PreviewRefresh::Started;
            }
        }
    }

    pub fn update_preview_window(&mut self, changing: Option<PaneId>) {
        let was_active = self
            .locked
            .previews
            .secondary_preview()
            .is_some_and(|pane| pane.active);
        let config = &self.locked.shared.config;
        self.locked.resize_windows(config, changing, false);
        if let Some(second) = self.locked.previews.get_mut(PaneId::Secondary)
            && second.active
            && !was_active
        {
            second.refresh = PreviewRefresh::Pending;
        }
        self.req(&[
            Req::Prompt,
            Req::List,
            Req::Info,
            Req::Header,
            Req::Footer,
            Req::PreviewRefresh,
        ]);
    }

    pub fn toggle_preview(&mut self, id: PaneId) {
        let was_separator = if id == PaneId::Primary {
            let opts = self.locked.previews[id].active_opts();
            opts.position == WindowPosition::Next
                && !opts.hidden
                && self.locked.measure_layout().separated_by_border(None)
        } else {
            false
        };
        let pane = &mut self.locked.previews[id];
        let opts = pane.active_opts_mut();
        if id == PaneId::Primary {
            opts.was_separator = was_separator;
        }
        opts.toggle();
        pane.forced = false;
        self.update_preview_window(None);
    }

    pub fn update_layout(&mut self) {
        let was_active = self.locked.previews.primary().active;
        self.update_preview_window(None);
        if !was_active && self.locked.previews.primary().active {
            self.locked.previews[PaneId::Primary].list_version = -1;
        }
    }

    pub fn set_preview_offset(&mut self, id: PaneId, scroll: PreviewScroll, offset: i32) {
        let output = &mut self.locked.previews[id].output;
        output.offset_pending = false;
        let offset = if offset == scroll.header_lines {
            0
        } else {
            offset
        };
        if output.offset != offset {
            output.offset = offset;
            self.req(&[Req::PreviewRefresh]);
        }
    }

    pub fn scroll_preview_by(&mut self, id: PaneId, amount: i32) {
        todo!("Loop.scrollPreviewBy")
    }

    pub fn scroll_preview_page(&mut self, id: PaneId, direction: i32, divisor: i32) {
        let context = self.locked.preview_context(self.locked.shared.config.tmux);
        let pane = &mut self.locked.previews[id];
        if !pane.has_preview_window() {
            return;
        }
        let scroll = pane.preview_scroll(context);
        let start = scroll.constrain(pane.output.offset) - i32::from(direction < 0);
        let rows = (scroll.body_rows / divisor).max(1);
        let cycle = pane.active_opts().cycle && scroll.bottom > scroll.header_lines;
        let amount = pane.measure(context).preview_page_lines(
            &pane.output.result.lines,
            scroll,
            start,
            direction,
            rows,
            cycle,
        );
        self.scroll_preview_by(id, direction * amount);
    }
}

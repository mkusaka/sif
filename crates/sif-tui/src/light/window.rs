//! Window geometry and ANSI drawing.

use super::*;
use crate::kernels::{clear_columns, window_contains};
use std::fmt::Write as _;

pub struct LightWindow {
    window_type: WindowType,
    border: BorderStyle,
    top: i32,
    left: i32,
    width: i32,
    height: i32,
    posx: i32,
    posy: i32,
    tabstop: i32,
    fg: Color,
    bg: Color,
    wrap_sign: String,
    wrap_sign_width: i32,
}

impl LightWindow {
    pub(super) fn new(
        r: &mut LightRenderer,
        top: i32,
        left: i32,
        width: i32,
        height: i32,
        window_type: WindowType,
        border: BorderStyle,
        erase: bool,
    ) -> Self {
        let t = &r.theme;
        let (fg, bg) = match window_type {
            WindowType::Base => (t.fg, t.bg),
            WindowType::List => (t.list_fg, t.list_bg),
            WindowType::Input => (t.input, t.input_bg),
            WindowType::Header => (t.header, t.header_bg),
            WindowType::Footer => (t.footer, t.footer_bg),
            WindowType::Preview => (t.preview_fg, t.preview_bg),
            WindowType::Preview2 => (t.preview2_fg, t.preview2_bg),
        };
        let mut w = Self {
            window_type,
            border,
            top,
            left,
            width: width.max(0),
            height: height.max(0),
            posx: 0,
            posy: 0,
            tabstop: r.tabstop,
            fg: fg.color,
            bg: bg.color,
            wrap_sign: String::new(),
            wrap_sign_width: 0,
        };
        if erase && !w.bg.is_default() && w.border.shape != BorderShape::None && w.height > 0 {
            w.erase(r);
        }
        w.draw_frame(r, false);
        w
    }

    fn draw_h_line(
        &mut self,
        r: &mut LightRenderer,
        row: i32,
        line: char,
        left: Option<char>,
        right: Option<char>,
        color: ColorPair,
    ) {
        self.move_to(r, row, 0);
        let hw = width::rune_width(line, r.ambiguous);
        let mut available = self.width;
        let mut buf = [0; 4];
        if let Some(left) = left {
            self.cprint(r, color, left.encode_utf8(&mut buf).as_bytes());
            available -= width::rune_width(left, r.ambiguous);
        }
        if let Some(right) = right {
            available -= width::rune_width(right, r.ambiguous);
        }
        let available = available.max(0);
        self.cprint(
            r,
            color,
            format!(
                "{}{}",
                line.encode_utf8(&mut buf).repeat((available / hw) as usize),
                " ".repeat((available % hw) as usize)
            )
            .as_bytes(),
        );
        if let Some(right) = right {
            self.cprint(r, color, right.encode_utf8(&mut buf).as_bytes());
        }
    }

    fn outer_horizontal(&mut self, r: &mut LightRenderer, top: bool, color: ColorPair) {
        let b = self.border;
        let (row, line, left, right) = if top {
            (0, b.top, b.top_left, b.top_right)
        } else {
            (self.height - 1, b.bottom, b.bottom_left, b.bottom_right)
        };
        self.draw_h_line(
            r,
            row,
            line,
            b.shape.has_left().then_some(left),
            b.shape.has_right().then_some(right),
            color,
        );
    }

    fn vertical(&mut self, r: &mut LightRenderer, row: i32, right_width: i32, color: ColorPair) {
        if self.border.shape.has_left() {
            self.move_to(r, row, 0);
            self.cprint(r, color, format!("{} ", self.border.left).as_bytes());
        }
        if self.border.shape.has_right() {
            self.move_to(r, row, self.width - right_width - 1);
            self.cprint(r, color, format!(" {}", self.border.right).as_bytes());
        }
    }

    fn draw_frame(&mut self, r: &mut LightRenderer, horizontal_only: bool) {
        let shape = self.border.shape;
        if self.height == 0 || shape == BorderShape::None {
            return;
        }
        let color = r.palette.border_color(self.window_type);
        if shape.has_top() {
            self.outer_horizontal(r, true, color);
        }
        if !horizontal_only && (shape.has_left() || shape.has_right()) {
            let vw = width::rune_width(self.border.left, r.ambiguous);
            for y in 0..self.height {
                // Corner rows are already painted by the horizontal lines.
                if (y == 0 && shape.has_top()) || (y == self.height - 1 && shape.has_bottom()) {
                    continue;
                }
                self.vertical(r, y, vw, color);
            }
        }
        if shape.has_bottom() {
            self.outer_horizontal(r, false, color);
        }
    }

    fn fill_text(&mut self, r: &mut LightRenderer, text: &[u8], reset: &str) -> FillReturn {
        let mut source = text.split(|&b| b == b'\n').peekable();
        while let Some(line) = source.next() {
            let lines = wrap_line_with(
                line,
                self.posx,
                self.width,
                self.tabstop,
                self.wrap_sign_width,
                r.ambiguous,
            );
            let last_line = source.peek().is_none();
            for (i, line) in lines.iter().enumerate() {
                if self.posx < self.width {
                    r.text(&line.text, reset);
                    self.posx += line.display_width;
                }
                if i + 1 < lines.len() || !last_line {
                    if self.posy + 1 >= self.height {
                        return FillReturn::Suspend;
                    }
                    self.move_and_clear(r, self.posy, self.posx);
                    self.move_to(r, self.posy + 1, 0);
                    r.set_sgr(reset);
                    if lines.len() > 1 {
                        let mut sign = self.wrap_sign.as_bytes();
                        let mut width = self.wrap_sign_width;
                        if width > self.width {
                            (sign, width) = width::truncate(sign, self.width, r.ambiguous);
                        }
                        r.queued.extend_from_slice(DIM.as_bytes());
                        r.text(sign, reset);
                        r.invalidate_sgr();
                        r.set_sgr(reset);
                        self.move_to(r, self.posy, width);
                    }
                }
            }
        }
        if self.posx >= self.width {
            if self.posy + 1 >= self.height {
                return FillReturn::Suspend;
            }
            self.move_to(r, self.posy + 1, 0);
            r.set_sgr(reset);
            return FillReturn::NextLine;
        }
        FillReturn::Continue
    }

    fn set_bg(&self, r: &mut LightRenderer) -> String {
        // A plain reset also clears the dim attribute after ␍ in the preview.
        let code = csi_color(Color::DEFAULT, self.bg, Color::DEFAULT, Attr::REGULAR);
        r.set_sgr(&code);
        code
    }
}

impl Window for LightWindow {
    type Renderer = LightRenderer;
    fn top(&self) -> i32 {
        self.top
    }
    fn left(&self) -> i32 {
        self.left
    }
    fn width(&self) -> i32 {
        self.width
    }
    fn height(&self) -> i32 {
        self.height
    }
    fn x(&self) -> i32 {
        self.posx
    }
    fn y(&self) -> i32 {
        self.posy
    }
    fn enclose_x(&self, x: i32) -> bool {
        window_contains(self.left, self.width, x)
    }
    fn enclose_y(&self, y: i32) -> bool {
        window_contains(self.top, self.height, y)
    }
    fn draw_border(&mut self, r: &mut LightRenderer) {
        self.draw_frame(r, false);
    }
    fn draw_h_border(&mut self, r: &mut LightRenderer) {
        self.draw_frame(r, true);
    }
    fn draw_h_separator(
        &mut self,
        r: &mut LightRenderer,
        row: i32,
        window_type: WindowType,
        use_bottom: bool,
    ) {
        let b = self.border;
        if self.height == 0 || b.shape == BorderShape::None {
            return;
        }
        self.draw_h_line(
            r,
            row,
            if use_bottom { b.bottom } else { b.top },
            b.shape.has_left().then_some(b.left_mid),
            b.shape.has_right().then_some(b.right_mid),
            r.palette.border_color(window_type),
        );
    }
    fn paint_section_frame(
        &mut self,
        r: &mut LightRenderer,
        top_content: i32,
        bottom_content: i32,
        window_type: WindowType,
        edge: SectionEdge,
    ) {
        let b = self.border;
        if self.height == 0 || b.shape == BorderShape::None {
            return;
        }
        let color = r.palette.border_color(window_type);
        let width = width::rune_width(b.right, r.ambiguous);
        for row in top_content..=bottom_content {
            self.vertical(r, row, width, color);
        }
        if edge == SectionEdge::Top && b.shape.has_top() {
            self.outer_horizontal(r, true, color);
        }
        if edge == SectionEdge::Bottom && b.shape.has_bottom() {
            self.outer_horizontal(r, false, color);
        }
    }
    fn refresh(&mut self, _: &mut LightRenderer) {}
    fn finish_fill(&mut self, r: &mut LightRenderer) {
        if self.posy < self.height {
            self.move_and_clear(r, self.posy, self.posx);
        }
        for y in self.posy + 1..self.height {
            self.move_and_clear(r, y, 0);
        }
    }
    fn move_to(&mut self, r: &mut LightRenderer, y: i32, x: i32) {
        (self.posy, self.posx) = (y, x);
        r.move_to(self.top + y, self.left + x);
    }
    fn move_and_clear(&mut self, r: &mut LightRenderer, y: i32, x: i32) {
        self.move_to(r, y, x);
        if r.alt_screen
            && self.bg.is_default()
            && (0..self.width).contains(&x)
            && self.left + self.width == r.max_x()
        {
            // EL leaves the cursor in place and avoids sending a full row of
            // spaces. Do not use it across another window, on the shell's
            // screen, or when clearing requires a non-default background.
            r.set_sgr(RESET);
            r.csi("K");
            return;
        }
        self.print(r, &vec![b' '; clear_columns(self.width, x)]);
        self.move_to(r, y, x);
    }
    fn print(&mut self, r: &mut LightRenderer, text: &[u8]) {
        self.cprint(
            r,
            ColorPair::new(Color::DEFAULT, self.bg, Attr::REGULAR),
            text,
        );
    }
    fn cprint(&mut self, r: &mut LightRenderer, pair: ColorPair, text: &[u8]) {
        let code = csi_color(pair.fg(), pair.bg(), pair.ul(), pair.attr());
        r.set_sgr(&code);
        // Cleanse before decoding so bytes separated by ESC can form a rune.
        if memchr::memchr(b'\x1b', text).is_some() {
            let clean: Vec<_> = text.iter().copied().filter(|&b| b != b'\x1b').collect();
            r.text(&clean, &code);
        } else {
            r.text(text, &code);
        }
    }
    fn fill(&mut self, r: &mut LightRenderer, text: &[u8]) -> FillReturn {
        self.move_to(r, self.posy, self.posx);
        let code = self.set_bg(r);
        self.fill_text(r, text, &code)
    }
    fn cfill(
        &mut self,
        r: &mut LightRenderer,
        mut fg: Color,
        mut bg: Color,
        ul: Color,
        attr: Attr,
        text: &[u8],
    ) -> FillReturn {
        self.move_to(r, self.posy, self.posx);
        if fg.is_default() {
            fg = self.fg;
        }
        if bg.is_default() {
            bg = self.bg;
        }
        let mut reset = csi_color(fg, bg, ul, attr);
        if reset == RESET {
            reset = self.set_bg(r);
        } else {
            r.set_sgr(&reset);
        }
        self.fill_text(r, text, &reset)
    }
    fn link_begin(&mut self, r: &mut LightRenderer, uri: &[u8], params: &[u8]) {
        r.queued.extend_from_slice(b"\x1b]8;");
        r.queued.extend_from_slice(params);
        r.queued.push(b';');
        r.queued.extend_from_slice(uri);
        r.queued.extend_from_slice(b"\x1b\\");
    }
    fn link_end(&mut self, r: &mut LightRenderer) {
        r.queued.extend_from_slice(b"\x1b]8;;\x1b\\");
    }
    fn erase(&mut self, r: &mut LightRenderer) {
        self.draw_border(r);
        self.move_to(r, 0, 0);
        self.finish_fill(r);
        self.move_to(r, 0, 0);
    }
    fn erase_maybe(&mut self, _: &mut LightRenderer) -> bool {
        false
    }
    fn set_wrap_sign(&mut self, sign: String, width: i32) {
        self.wrap_sign = sign;
        self.wrap_sign_width = width;
    }
}

fn csi_color(fg: Color, bg: Color, ul: Color, attr: Attr) -> String {
    let mut code = String::from("\x1b[");
    if !attr.intersects(Attr::CLEAR) {
        if attr.intersects(Attr::BOLD | Attr::BOLD_FORCE) {
            code.push_str(";1");
        }
        if attr.intersects(Attr::DIM) {
            code.push_str(";2");
        }
        if attr.intersects(Attr::ITALIC) {
            code.push_str(";3");
        }
        if attr.intersects(Attr::UNDERLINE) {
            code.push_str(match attr.underline_style() {
                Attr::UL_STYLE_DOUBLE => ";4:2",
                Attr::UL_STYLE_CURLY => ";4:3",
                Attr::UL_STYLE_DOTTED => ";4:4",
                Attr::UL_STYLE_DASHED => ";4:5",
                _ => ";4",
            });
        }
        if attr.intersects(Attr::BLINK) {
            code.push_str(";5");
        }
        if attr.intersects(Attr::REVERSE) {
            code.push_str(";7");
        }
        if attr.intersects(Attr::STRIKE_THROUGH) {
            code.push_str(";9");
        }
    }
    for (c, primary) in [(fg, 38), (bg, 48), (ul, 58)] {
        if c.is_24() {
            let (r, g, b) = ((c.0 >> 16) & 255, (c.0 >> 8) & 255, c.0 & 255);
            write!(&mut code, ";{primary};2;{r};{g};{b}").unwrap();
        } else if primary != 58 && (0..8).contains(&c.0) {
            write!(&mut code, ";{}", c.0 + primary - 8).unwrap();
        } else if primary != 58 && (8..16).contains(&c.0) {
            write!(&mut code, ";{}", c.0 + primary + 44).unwrap();
        } else if (0..256).contains(&c.0) {
            write!(&mut code, ";{primary};5;{}", c.0).unwrap();
        }
    }
    if code.len() == 2 {
        code.push('0');
    }
    code.push('m');
    code
}

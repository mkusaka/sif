use std::{cmp::Ordering, ops::Deref, sync::Arc};

use sif_tui::{Attr, Color, ColorPair, ColorTheme};

use crate::{
    ansi::{AnsiOffset, Url},
    chunklist::Chunk,
    item::Item,
    options::Criterion,
};

pub type Offset = [i32; 2];

/// A rank contains only coordinates into the merger's snapshot and its sort key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RankedItem {
    pub chunk: u32,
    pub item: u32,
    pub points: [u16; 4],
}

const _: () = assert!(size_of::<RankedItem>() == 16);

impl RankedItem {
    pub fn resolve(self, chunks: &[std::sync::Arc<Chunk>]) -> ItemRef<'_> {
        ItemRef {
            item: &chunks[self.chunk as usize].items()[self.item as usize],
            rank: self,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ItemRef<'a> {
    pub item: &'a Item,
    pub rank: RankedItem,
}

impl RankedItem {
    pub fn sort_key(self) -> u64 {
        let [a, b, c, d] = self.points.map(u64::from);
        a | (b << 16) | (c << 32) | (d << 48)
    }

    /// Go's rank predicate treats equal keys and indices as preceding in normal order.
    pub fn precedes(self, other: Self, tac: bool) -> bool {
        match self.compare(other, tac) {
            Ordering::Less => true,
            Ordering::Equal => !tac,
            Ordering::Greater => false,
        }
    }

    pub fn compare(self, other: Self, tac: bool) -> Ordering {
        let a = (self.chunk, self.item);
        let b = (other.chunk, other.item);
        self.sort_key()
            .cmp(&other.sort_key())
            .then_with(|| if tac { b.cmp(&a) } else { a.cmp(&b) })
    }
}

#[derive(Default)]
pub(crate) struct Bounds {
    valid: bool,
    min_begin: usize,
    min_end: usize,
    max_end: usize,
}

impl Bounds {
    pub(crate) fn add(&mut self, [begin, end]: Offset) {
        if begin < end {
            if !self.valid {
                self.min_begin = usize::from(u16::MAX);
                self.min_end = usize::from(u16::MAX);
            }
            self.valid = true;
            self.min_begin = self.min_begin.min(begin as usize);
            self.min_end = self.min_end.min(end as usize);
            self.max_end = self.max_end.max(end as usize);
        }
    }

    pub(crate) fn direct(begin: usize, end: usize) -> Self {
        Self {
            valid: true,
            min_begin: begin,
            min_end: end,
            max_end: end,
        }
    }

    pub(crate) fn points(&self, item: &Item, score: i32, criteria: &[Criterion]) -> [u16; 4] {
        let mut points = [0; 4];
        let n = item.text.len();
        let sat = |n: i64| n.clamp(0, i64::from(u16::MAX)) as u16;
        for (&criterion, point) in criteria.iter().zip(points.iter_mut().rev()) {
            *point = match criterion {
                Criterion::Score => u16::MAX - sat(i64::from(score)),
                Criterion::Length => item.trim_length(),
                Criterion::Chunk if self.valid => {
                    let mut b = self.min_begin;
                    let mut e = self.max_end;
                    while b > 0 && !item.text.get(b - 1).is_whitespace() {
                        b -= 1;
                    }
                    while e < n && !item.text.get(e).is_whitespace() {
                        e += 1;
                    }
                    sat(e as i64 - b as i64)
                }
                Criterion::Pathname if self.valid => {
                    let last = (0..n)
                        .rfind(|&i| matches!(item.text.get(i), '/' | '\\'))
                        .map_or(-1, |i| i as i64);
                    if last <= self.min_begin as i64 {
                        sat(self.min_begin as i64 - last)
                    } else {
                        u16::MAX
                    }
                }
                Criterion::Begin | Criterion::End if self.valid => {
                    let white = (0..n)
                        .find(|&i| i == self.min_begin || !item.text.get(i).is_whitespace())
                        .unwrap_or(n.saturating_sub(1)) as i64;
                    if criterion == Criterion::Begin {
                        sat(self.min_end as i64 - white)
                    } else {
                        let max = i64::from(u16::MAX);
                        sat(max
                            - max * (self.max_end as i64 - white)
                                / (i64::from(item.trim_length()) + 1))
                    }
                }
                _ => u16::MAX,
            };
        }
        points
    }
}

pub fn build_points(
    item: &Item,
    offsets: &mut [Offset],
    score: i32,
    criteria: &[Criterion],
) -> [u16; 4] {
    offsets.sort_unstable();
    let mut bounds = Bounds::default();
    for &offset in offsets.iter() {
        bounds.add(offset);
    }
    bounds.points(item, score, criteria)
}

/// Stable LSD radix sort for ranks initially in input order.
pub fn radix_sort_results(items: &mut [RankedItem], tac: bool, scratch: &mut Vec<RankedItem>) {
    if items.len() < 128 {
        items.sort_unstable_by(|a, b| a.compare(*b, tac));
        return;
    }
    scratch.resize(items.len(), RankedItem::default());
    let (mut src, mut dst) = (&mut *items, scratch.as_mut_slice());
    let mut swapped = false;
    let key_or = src.iter().fold(0, |acc, r| acc | r.sort_key());
    for shift in (0..64).step_by(8) {
        if (key_or >> shift) as u8 == 0 {
            continue;
        }
        let bucket = |r: RankedItem| (r.sort_key() >> shift) as u8 as usize;
        let mut count = [0; 256];
        for &r in src.iter() {
            count[bucket(r)] += 1;
        }
        if count[bucket(src[0])] == src.len() {
            continue;
        }
        let mut offset = 0;
        for n in &mut count {
            offset += std::mem::replace(n, offset);
        }
        for &r in src.iter() {
            let index = &mut count[bucket(r)];
            dst[*index] = r;
            *index += 1;
        }
        std::mem::swap(&mut src, &mut dst);
        swapped = !swapped;
    }
    if swapped {
        dst.copy_from_slice(src);
    }
    if tac {
        for group in items.chunk_by_mut(|a, b| a.points == b.points) {
            group.reverse();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorOffset {
    pub offset: Offset,
    pub color: ColorPair,
    pub matched: bool,
    pub url: Option<Arc<Url>>,
}

impl ColorOffset {
    pub fn is_full_bg_marker(&self, at: i32) -> bool {
        self.offset == [at, at] && self.color.attr().intersects(Attr::FULL_BG)
    }
}

pub fn color_offsets(
    item: &Item,
    matches: &[Offset],
    nth: &[Offset],
    theme: &ColorTheme,
    col_base: ColorPair,
    col_match: ColorPair,
    normal_attr: Attr,
    attr_nth: Attr,
    nth_overlay: Attr,
    hidden: bool,
) -> Vec<ColorOffset> {
    let ansi = item.colors();
    if ansi.is_empty() && nth.is_empty() {
        return matches
            .iter()
            .map(|&offset| ColorOffset {
                offset,
                color: col_match,
                matched: true,
                url: None,
            })
            .collect();
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Cell {
        ansi: Option<usize>,
        matched: bool,
        nth: bool,
        bg: Color,
    }
    let max_col = matches
        .iter()
        .chain(nth)
        .chain(ansi.iter().map(|a| &a.offset))
        .map(|o| o[1])
        .max()
        .unwrap_or(0)
        .max(0) as usize;
    let empty = Cell {
        ansi: None,
        matched: false,
        nth: false,
        bg: Color::DEFAULT,
    };
    let mut cols = vec![empty; max_col + 1];
    for (i, a) in ansi.iter().enumerate() {
        let [b, e] = a.offset.map(|i| i as usize);
        if b == e && a.color.attr.intersects(Attr::FULL_BG) {
            cols[b].bg = a.color.lbg;
        } else {
            for col in &mut cols[b..e] {
                col.ansi = Some(i);
            }
        }
    }
    for &[b, e] in matches {
        for col in &mut cols[b as usize..e as usize] {
            col.matched = true;
        }
    }
    for &[b, e] in nth {
        for col in &mut cols[b as usize..e as usize] {
            col.nth = true;
        }
    }
    let ansi_pair = |a: &AnsiOffset, base: ColorPair| {
        let s = &a.color;
        if !theme.colored {
            return ColorPair::new(base.fg(), base.bg(), s.attr).merge_attr(base);
        }
        if base.should_strip_colors() {
            return base;
        }
        let fg = if s.fg.is_default() {
            col_base.fg()
        } else {
            s.fg
        };
        let bg = if s.bg.is_default() {
            col_base.bg()
        } else {
            s.bg
        };
        ColorPair::new(fg, bg, s.attr)
            .with_ul(s.ul)
            .merge_attr(base)
    };
    let nth_base = col_base.with_new_attr(normal_attr.merge(attr_nth).merge(nth_overlay));
    let mut colors = Vec::new();
    let mut start = 0;
    for group in cols.chunk_by(|a, b| a == b) {
        let curr = group[0];
        let end = (start + group.len()).min(max_col);
        if curr.bg.0 >= 0 {
            colors.push(ColorOffset {
                offset: [start as i32; 2],
                color: ColorPair::new(Color::DEFAULT, curr.bg, Attr::FULL_BG),
                matched: false,
                url: None,
            });
        }
        if end > start && (curr.matched || curr.nth || curr.ansi.is_some()) {
            let mut base = if curr.nth { nth_base } else { col_base };
            let a = curr.ansi.map(|i| &ansi[i]);
            let color = if curr.matched {
                base = base.merge(col_match);
                if let Some(a) = a {
                    let orig = ansi_pair(a, col_match);
                    if base.fg().is_default() && orig.has_bg() {
                        if curr.nth {
                            orig.with_attr((attr_nth & !Attr::REGULAR).merge(nth_overlay))
                        } else {
                            orig
                        }
                    } else {
                        orig.merge_non_default(base)
                    }
                } else {
                    base
                }
            } else {
                if hidden {
                    base = base.with_fg(theme.nomatch);
                }
                a.map_or(base, |a| ansi_pair(a, base))
            };
            colors.push(ColorOffset {
                offset: [start as i32, end as i32],
                color,
                matched: curr.matched,
                url: a.and_then(|a| a.color.url.clone()),
            });
        }
        start = end;
    }
    colors
}

impl Deref for ItemRef<'_> {
    type Target = Item;

    fn deref(&self) -> &Self::Target {
        self.item
    }
}

#[cfg(test)]
#[test]
fn matched_ansi_background_with_nth_drops_regular_and_keeps_other_attributes() {
    use crate::ansi::AnsiState;
    use sif_tui::tui::DARK256;

    let item = Item {
        colors: Some(Arc::from([
            AnsiOffset {
                offset: [0, 1],
                color: AnsiState {
                    bg: Color(6),
                    ..AnsiState::default()
                },
            },
            AnsiOffset {
                offset: [1, 1],
                color: AnsiState {
                    attr: Attr::FULL_BG,
                    lbg: Color(5),
                    ..AnsiState::default()
                },
            },
        ])),
        ..Item::new(b"x", 0)
    };
    let base = ColorPair::new(Color::DEFAULT, Color::DEFAULT, Attr::UNDEFINED);
    assert_eq!(
        color_offsets(
            &item,
            &[[0, 1]],
            &[[0, 1]],
            &DARK256,
            base,
            base,
            Attr::UNDEFINED,
            Attr::REGULAR | Attr::DIM,
            Attr::ITALIC,
            false
        ),
        [
            ColorOffset {
                offset: [0, 1],
                color: ColorPair::new(Color::DEFAULT, Color(6), Attr::DIM | Attr::ITALIC),
                matched: true,
                url: None
            },
            ColorOffset {
                offset: [1, 1],
                color: ColorPair::new(Color::DEFAULT, Color(5), Attr::FULL_BG),
                matched: false,
                url: None
            },
        ]
    );
}

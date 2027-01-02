use std::{cmp::Ordering, ops::Deref, sync::Arc};

use sif_tui::{Attr, Color, ColorPair, ColorTheme};

use crate::{
    ansi::{AnsiOffset, Url},
    chunklist::Chunk,
    item::Item,
    options::Criterion,
};

pub type Offset = [i32; 2];

// Verus reads this same type for the radix kernels.
macro_rules! shared_rank {
    ($rank:item) => {
        $rank
    };
}
include!("ranked_item.rs");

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
        crate::kernels::order_key(self)
    }

    // Unused by sif: sorting uses `compare` or the key, and merging uses the priority of the heap.
    // Kept for its Go test; see the note in `sif_util`.
    /// Go's rank predicate treats equal keys and indices as preceding in normal order.
    pub fn precedes(self, other: Self, tac: bool) -> bool {
        crate::kernels::rank_precedes(self, other, tac)
    }

    pub fn compare(self, other: Self, tac: bool) -> Ordering {
        crate::kernels::rank_compare(self, other, tac)
    }
}

pub(crate) use crate::kernels::Bounds;
use crate::kernels::{bounds_add, bounds_collect, bounds_direct, bounds_points};

impl Bounds {
    #[inline]
    pub(crate) fn add(&mut self, offset: Offset) {
        bounds_add(self, offset);
    }

    #[inline]
    pub(crate) fn direct(begin: usize, end: usize) -> Self {
        bounds_direct(begin, end)
    }

    pub(crate) fn points(&self, item: &Item, score: i32, criteria: &[Criterion]) -> [u16; 4] {
        bounds_points(
            self,
            item.text.len(),
            score,
            criteria,
            |i| item.text.get(i),
            || item.trim_length(),
        )
    }
}

pub fn build_points(
    item: &Item,
    offsets: &mut [Offset],
    score: i32,
    criteria: &[Criterion],
) -> [u16; 4] {
    offsets.sort_unstable();
    bounds_collect(offsets).points(item, score, criteria)
}

/// Stable LSD radix sort for ranks initially in input order.
pub fn radix_sort_results(items: &mut [RankedItem], tac: bool, scratch: &mut Vec<RankedItem>) {
    if items.len() < 128 {
        items.sort_unstable_by(|a, b| a.compare(*b, tac));
        return;
    }
    crate::kernels::radix_sort_large(items, tac, scratch);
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
    use crate::kernels::{ColorCell, ColorSpans, color_spans, mark_ansi, mark_match_or_nth};

    let max_col = matches
        .iter()
        .chain(nth)
        .chain(ansi.iter().map(|a| &a.offset))
        .map(|o| o[1])
        .max()
        .unwrap_or(0)
        .max(0) as usize;
    let empty = ColorCell {
        ansi: None,
        matched: false,
        nth: false,
        bg: Color::DEFAULT.0,
    };
    let mut cols = vec![empty; max_col + 1];
    for (i, a) in ansi.iter().enumerate() {
        let [b, e] = a.offset.map(|i| i as usize);
        if b == e && a.color.attr.intersects(Attr::FULL_BG) {
            cols[b].bg = a.color.lbg.0;
        } else {
            mark_ansi(&mut cols, b, e, i);
        }
    }
    mark_match_or_nth(&mut cols, matches, true);
    mark_match_or_nth(&mut cols, nth, false);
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
    struct Output<F>(F);
    impl<F: FnMut(usize, usize, ColorCell)> ColorSpans for Output<F> {
        #[inline]
        fn emit(&mut self, start: usize, end: usize, cell: ColorCell) {
            (self.0)(start, end, cell);
        }
    }
    let mut colors = Vec::new();
    let mut output = Output(|start, end, curr: ColorCell| {
        if curr.bg >= 0 {
            colors.push(ColorOffset {
                offset: [start as i32; 2],
                color: ColorPair::new(Color::DEFAULT, Color(curr.bg), Attr::FULL_BG),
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
    });
    color_spans(&mut output, &cols, max_col);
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

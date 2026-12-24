//! Converting between document positions and pixels, by measuring the DOM
//! that [`crate::view`] builds. Lines don't wrap, and text is assumed to run
//! left to right.

use embeditor_core::{Editor, EmbedId, Pos, editor::line_end};
use leptos::prelude::document;
use unicode_segmentation::UnicodeSegmentation;
use web_sys::{DomRect, Element, HtmlElement};

use crate::view::{parse_path_key, path_key};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn key(self) -> [u64; 4] {
        [self.x, self.y, self.w, self.h].map(f64::to_bits)
    }
}

/// Coordinates are relative to `content` except where they say "client".
pub struct Geometry {
    content: HtmlElement,
    origin: DomRect,
}

/// Part of a line: a run of text or a single embed.
struct Segment {
    el: Element,
    embed: Option<EmbedId>,
    /// Empty for embeds.
    text: String,
}

impl Segment {
    fn len(&self) -> usize {
        if self.embed.is_some() {
            1
        } else {
            self.text.chars().count()
        }
    }

    /// Client rect of a UTF-16 range of the text.
    fn text_rect(&self, start: usize, end: usize) -> Option<DomRect> {
        let node = self.el.first_child()?;
        let range = document().create_range().ok()?;
        range.set_start(&node, start as u32).ok()?;
        range.set_end(&node, end as u32).ok()?;
        Some(range.get_bounding_client_rect())
    }
}

fn segments(line: &Element) -> Vec<Segment> {
    children(line)
        .map(|el| {
            let embed = el
                .get_attribute("data-embed")
                .and_then(|n| EmbedId::new(n.parse().ok()?));
            let text = match embed {
                Some(_) => String::new(),
                None => el.text_content().unwrap_or_default(),
            };
            Segment { el, embed, text }
        })
        .collect()
}

fn children(el: &Element) -> impl Iterator<Item = Element> + use<> {
    let list = el.children();
    (0..list.length()).filter_map(move |i| list.item(i))
}

impl Geometry {
    pub fn new(content: HtmlElement) -> Self {
        let origin = content.get_bounding_client_rect();
        Self { content, origin }
    }

    fn local(&self, x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect {
            x: x - self.origin.left(),
            y: y - self.origin.top(),
            w,
            h,
        }
    }

    fn doc_el(&self, path: &[EmbedId]) -> Option<Element> {
        self.content
            .query_selector(&format!(".em-doc[data-path=\"{}\"]", path_key(path)))
            .ok()?
    }

    fn line_el(&self, path: &[EmbedId], line: usize) -> Option<Element> {
        self.doc_el(path)?.children().item(line as u32)
    }

    /// Where to draw the caret.
    pub fn caret(&self, ed: &Editor, pos: &Pos) -> Option<Rect> {
        let text = ed.doc_at(&pos.path)?.text();
        let line = text.char_to_line(pos.at);
        self.caret_in_line(
            &self.line_el(&pos.path, line)?,
            pos.at - text.line_to_char(line),
        )
    }

    fn caret_in_line(&self, line: &Element, col: usize) -> Option<Rect> {
        let edge = |r: DomRect, right: bool| {
            let x = if right { r.right() } else { r.left() };
            self.local(x, r.top(), 2.0, r.height())
        };
        let segments = segments(line);
        let mut start = 0;
        let mut found = None;
        for s in &segments {
            let len = s.len();
            // Prefer text to embeds where they meet, for a normal-height caret.
            if (start..=start + len).contains(&col) && (found.is_none() || s.embed.is_none()) {
                let k = col - start;
                found = if s.embed.is_some() {
                    Some(edge(s.el.get_bounding_client_rect(), k == 1))
                } else {
                    let units = |n: usize| s.text.chars().take(n).map(char::len_utf16).sum();
                    if k < len {
                        s.text_rect(units(k), units(k + 1)).map(|r| edge(r, false))
                    } else {
                        s.text_rect(units(k - 1), units(k)).map(|r| edge(r, true))
                    }
                };
            }
            start += len;
        }
        found.or_else(|| Some(edge(line.get_bounding_client_rect(), false)))
    }

    pub fn selection_rects(&self, ed: &Editor) -> Vec<Rect> {
        let sel = ed.selection();
        let (range, doc) = (sel.range(), ed.current());
        if range.is_empty() {
            return vec![];
        }
        let Some(doc_el) = self.doc_el(&sel.path) else {
            return vec![];
        };
        let text = doc.text();
        let first = text.char_to_line(range.start);
        let last = text.char_to_line(range.end);
        children(&doc_el)
            .enumerate()
            .skip(first)
            .take(last - first + 1)
            .filter_map(|(i, el)| {
                let start = text.line_to_char(i);
                let end = line_end(doc, i);
                let x = |at: usize| Some(self.caret_in_line(&el, at - start)?.x);
                let left = x(range.start.clamp(start, end))?;
                let mut right = x(range.end.clamp(start, end))?;
                if range.end > end {
                    right += 6.0; // show that the line break is included
                }
                let r = el.get_bounding_client_rect();
                Some(Rect {
                    x: left,
                    y: r.top() - self.origin.top(),
                    w: right - left,
                    h: r.height(),
                })
            })
            .filter(|r| r.w > 0.0)
            .collect()
    }

    /// The position nearest to a point in client coordinates.
    pub fn hit(&self, ed: &Editor, x: f64, y: f64) -> Option<Pos> {
        let path = document()
            .element_from_point(x as f32, y as f32)
            .filter(|el| self.content.contains(Some(el)))
            .and_then(|el| el.closest(".em-doc").ok()?)
            .and_then(|el| parse_path_key(&el.get_attribute("data-path")?))
            .unwrap_or_default();
        let lines: Vec<_> = children(&self.doc_el(&path)?).collect();
        let line = lines
            .partition_point(|el| el.get_bounding_client_rect().bottom() <= y)
            .min(lines.len().checked_sub(1)?);
        let at = ed.doc_at(&path)?.text().line_to_char(line) + column_at(&lines[line], x);
        Some(Pos::new(path, at))
    }

    /// One line up or down from `pos`, aiming for horizontal position `x`.
    /// Goes into boxes that lie there and out of boxes at their edges;
    /// when extending a selection, boxes are passed over whole.
    pub fn vertical(&self, ed: &Editor, pos: Pos, x: f64, down: bool, extend: bool) -> Pos {
        let mut at = pos;
        loop {
            let Some(doc) = ed.doc_at(&at.path) else {
                return at;
            };
            let line = doc.text().char_to_line(at.at);
            let next = if down {
                Some(line + 1).filter(|n| *n < doc.text().len_lines())
            } else {
                line.checked_sub(1)
            };
            if let Some(next) = next {
                let client_x = x + self.origin.left();
                return self
                    .land(ed, &at.path, next, client_x, down, extend)
                    .unwrap_or(at);
            }
            match ed.box_pos(&at.path) {
                Some(outer) => at = outer,
                None => {
                    at.at = if down { doc.len_chars() } else { 0 };
                    return at;
                }
            }
        }
    }

    fn land(
        &self,
        ed: &Editor,
        path: &[EmbedId],
        line: usize,
        client_x: f64,
        down: bool,
        extend: bool,
    ) -> Option<Pos> {
        let el = self.line_el(path, line)?;
        if !extend {
            for s in segments(&el) {
                let r = s.el.get_bounding_client_rect();
                if let Some(id) = s.embed
                    && (r.left()..=r.right()).contains(&client_x)
                {
                    let mut inner = path.to_vec();
                    inner.push(id);
                    if let Some(doc) = ed.doc_at(&inner) {
                        let line = if down { 0 } else { doc.text().len_lines() - 1 };
                        return self.land(ed, &inner, line, client_x, down, extend);
                    }
                }
            }
        }
        let start = ed.doc_at(path)?.text().line_to_char(line);
        Some(Pos::new(path.to_vec(), start + column_at(&el, client_x)))
    }
}

/// The column in a line nearest to a client x coordinate.
fn column_at(line: &Element, x: f64) -> usize {
    let mut col = 0;
    for s in segments(line) {
        let r = s.el.get_bounding_client_rect();
        if x >= r.right() {
            col += s.len();
            continue;
        }
        if s.embed.is_some() {
            return col + usize::from(x > (r.left() + r.right()) / 2.0);
        }
        let mut unit = 0;
        for g in s.text.graphemes(true) {
            let end = unit + g.encode_utf16().count();
            if let Some(r) = s.text_rect(unit, end)
                && x < (r.left() + r.right()) / 2.0
            {
                return col;
            }
            unit = end;
            col += g.chars().count();
        }
        return col;
    }
    col
}

/// Scroll as little as possible to show `r`, with a margin around it.
pub fn reveal(scroll: &Element, r: Rect) {
    const MARGIN: f64 = 16.0;
    let nudge = |pos: i32, size: i32, start: f64, len: f64| {
        let (pos, size) = (f64::from(pos), f64::from(size));
        let (lo, hi) = (start - MARGIN, start + len + MARGIN);
        if lo < pos || len + 2.0 * MARGIN > size {
            lo.max(0.0)
        } else if hi > pos + size {
            hi - size
        } else {
            pos
        }
        .round() as i32
    };
    scroll.set_scroll_top(nudge(scroll.scroll_top(), scroll.client_height(), r.y, r.h));
    scroll.set_scroll_left(nudge(scroll.scroll_left(), scroll.client_width(), r.x, r.w));
}

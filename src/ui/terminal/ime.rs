use std::ops::Range;

use gpui::{
    div, px, AnyElement, Bounds, Context, EntityInputHandler, IntoElement, ParentElement, Pixels,
    Point, Styled, UTF16Selection, Window,
};

use super::session::TerminalPaneView;
use crate::ui::theme::VeloTheme;

#[derive(Clone, Debug, Default)]
pub(super) struct Composition {
    pub text: String,
    /// Selection range inside `text` measured in UTF-16 code units.
    pub selected_utf16: Range<usize>,
}

impl Composition {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.selected_utf16 = 0..0;
    }

    pub fn utf16_len(&self) -> usize {
        self.text.encode_utf16().count()
    }

    pub fn replace_and_mark(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
    ) {
        let len = self.utf16_len();
        let base = range_utf16.unwrap_or_else(|| self.selected_utf16.clone());
        let start = base.start.min(len);
        let end = base.end.clamp(start, len);
        let start_byte = utf16_offset_to_byte(&self.text, start);
        let end_byte = utf16_offset_to_byte(&self.text, end);
        self.text.replace_range(start_byte..end_byte, new_text);

        let total_utf16 = self.utf16_len();
        self.selected_utf16 = match new_selected_range {
            Some(sel) => {
                let s = sel.start.min(total_utf16);
                let e = sel.end.clamp(s, total_utf16);
                s..e
            }
            None => total_utf16..total_utf16,
        };
    }

    pub fn render_overlay(
        &self,
        cursor_pos: Option<(usize, usize)>,
        cell_size: gpui::Size<Pixels>,
        t: &VeloTheme,
    ) -> Option<AnyElement> {
        if self.text.is_empty() {
            return None;
        }
        let (col, row) = cursor_pos.unwrap_or((0, 0));
        let left = cell_size.width * (col as f32);
        let top = cell_size.height * (row as f32);
        Some(
            div()
                .absolute()
                .left(left)
                .top(top)
                .px(px(4.0))
                .py(px(1.0))
                .rounded(px(3.0))
                .bg(t.panel_bg)
                .border_b_2()
                .border_color(t.accent)
                .text_color(t.text_1)
                .shadow_sm()
                .child(self.text.clone())
                .into_any_element(),
        )
    }
}

fn utf16_offset_to_byte(text: &str, utf16_offset: usize) -> usize {
    let mut seen = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if seen >= utf16_offset {
            return byte_idx;
        }
        seen += ch.len_utf16();
    }
    text.len()
}

fn byte_range_for_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = utf16_offset_to_byte(text, range.start);
    let end = utf16_offset_to_byte(text, range.end.max(range.start));
    start..end
}

impl EntityInputHandler for TerminalPaneView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let len = self.composition.utf16_len();
        let clamped = range.start.min(len)..range.end.min(len);
        *adjusted_range = Some(clamped.clone());
        let bytes = byte_range_for_utf16(&self.composition.text, clamped);
        Some(self.composition.text[bytes].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.composition.selected_utf16.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        if self.composition.is_empty() {
            None
        } else {
            Some(0..self.composition.utf16_len())
        }
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.composition.is_empty() {
            self.composition.clear();
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composition.clear();
        if !text.is_empty() {
            self.write_bytes(text.as_bytes(), cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composition
            .replace_and_mark(range, new_text, new_selected_range);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let view = self.terminal_view.as_ref()?;
        let tv = view.read(cx);
        let cell = tv.cell_size(cx);
        let (col, row) = tv
            .terminal()
            .with_grid(|g| g.cursor_in_view().unwrap_or_else(|| g.cursor()));
        let origin = Point::new(
            element_bounds.origin.x + cell.width * (col as f32),
            element_bounds.origin.y + cell.height * (row as f32),
        );
        Some(Bounds::new(origin, cell))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.composition.utf16_len())
    }
}

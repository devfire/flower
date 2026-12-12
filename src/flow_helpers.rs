//! Sub-point navigation and reply-link helpers for the flow sheet:
//! which column answers which, focus management after Enter/Backspace,
//! and the "↳ Reply" click that starts a linked answer in the next speech.

use crate::model::{Mark, Side, SpeakingOrder};
use crate::state::{ItemState, RoundState, RowState, save};
use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use wasm_bindgen::JsCast as _;
/// CSS grid row for a column in either the header row (`1`) or an argument
/// row (whose 1-based argument index is tracked reactively so keyed rows
/// reposition without remounting).
#[derive(Clone, Copy)]
pub(crate) enum GridRow {
    Header,
    Argument(Memo<usize>),
}

impl GridRow {
    pub(crate) fn get(self) -> usize {
        match self {
            Self::Header => 1,
            Self::Argument(row_index) => row_index.get() + 1,
        }
    }
}

/// Shared reactive layout/highlighting queries for a column in either
/// the header row (`GridRow::Header`) or an argument row (`GridRow::Argument`).
#[derive(Clone, Copy)]
pub(crate) struct ColLayout {
    pub(crate) side: Side,
    pub(crate) col: usize,
    pub(crate) grid_row: GridRow,
    pub(crate) speaking_order: Signal<SpeakingOrder>,
    pub(crate) current_col: Option<Signal<Option<usize>>>,
    pub(crate) focus_mode: RwSignal<bool>,
}

impl ColLayout {
    pub(crate) fn grid_style(self) -> String {
        format!(
            "grid-column: {}; grid-row: {};",
            self.speaking_order
                .get()
                .sheet_grid_column(self.side, self.col),
            self.grid_row.get(),
        )
    }

    pub(crate) fn has_arrow(self) -> bool {
        self.speaking_order
            .get()
            .sheet_position(self.side, self.col)
            .is_some_and(|pos| pos > 0)
    }

    pub(crate) fn is_hidden(self) -> bool {
        self.speaking_order
            .get()
            .sheet_position(self.side, self.col)
            .is_none()
    }

    pub(crate) fn is_now(self) -> bool {
        self.current_col
            .is_some_and(|signal| signal.get() == Some(self.col))
    }

    pub(crate) fn is_dim(self) -> bool {
        self.focus_mode.get()
            && self
                .current_col
                .is_some_and(|signal| matches!(signal.get(), Some(cur) if cur != self.col))
    }
}

/// Previous column shown on this sheet, in speaking order.
pub(crate) fn prev_visible_col(order: SpeakingOrder, sheet: Side, col: usize) -> Option<usize> {
    let visible = order.sheet_columns(sheet);
    let pos = visible.iter().position(|&c| c == col)?;
    pos.checked_sub(1)
        .and_then(|prev| visible.get(prev).copied())
}

/// Next column shown on this sheet, in speaking order.
pub(crate) fn next_visible_col(order: SpeakingOrder, sheet: Side, col: usize) -> Option<usize> {
    let visible = order.sheet_columns(sheet);
    let pos = visible.iter().position(|&c| c == col)?;
    visible.get(pos + 1).copied()
}

/// 1-based number of an item within its cell, found by scanning the row
/// (for reply chips). Tracked reads: call inside a reactive closure.
pub(crate) fn item_number(row: &RowState, item_id: u64) -> Option<usize> {
    for cell in &row.cells {
        let items = cell.items.get();
        if let Some(pos) = items.iter().position(|item| item.id == item_id) {
            return Some(pos + 1);
        }
    }
    None
}

/// Item id of the n-th (1-based) sub-point in the previous visible
/// column of this row: what "@n" in the current cell refers to.
pub(crate) fn reply_target_id(
    row: &RowState,
    order: SpeakingOrder,
    sheet: Side,
    col: usize,
    number: usize,
) -> Option<u64> {
    let prev = prev_visible_col(order, sheet, col)?;
    let cell = row.cells.get(prev)?;
    let items = cell.items.get_untracked();
    let item = items.get(number.checked_sub(1)?)?;
    (item.id != 0).then_some(item.id)
}

/// Clear reply links pointing at a removed sub-point (live state has not
/// been through normalisation yet, which would also drop them).
fn clear_replies_to(row: &RowState, removed_id: u64) {
    for cell in &row.cells {
        for item in cell.items.get_untracked() {
            if item.reply_to_id.get_untracked() == Some(removed_id) {
                item.reply_to_id.set(None);
            }
        }
    }
}

/// Remove a sub-point from its cell, unlink any replies pointing at it,
/// persist, and move focus to the neighbouring sub-point.
pub(crate) fn remove_item(
    state: &RoundState,
    row: &RowState,
    side: Side,
    col: usize,
    item_id: u64,
) {
    let Some(cell) = row.cells.get(col) else {
        return;
    };
    let was_index = cell.index_of(item_id).unwrap_or(0);
    if let Some(focus_id) = cell.remove(item_id) {
        clear_replies_to(row, item_id);
        save(state);
        let dom_id = flow_cell_id(side, row.id, col, focus_id);
        focus_item(&dom_id, was_index > 0);
    }
}

/// Focus a sub-point textarea by DOM id, caret at the end or the start.
/// Called right after the items signal changes. A brand-new sub-point's
/// node may not exist yet (the keyed list flushes after this handler), so
/// a miss retries on a timer instead of silently leaving focus behind.
pub(crate) fn focus_item(dom_id: &str, to_end: bool) {
    focus_item_attempt(dom_id, to_end, 0);
}

fn focus_item_attempt(dom_id: &str, to_end: bool, attempt: u32) {
    let found = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(dom_id))
        .and_then(|el| el.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
        .map(|el| {
            let _ = el.focus();
            if to_end {
                let len = u32::try_from(el.value().chars().map(char::len_utf16).sum::<usize>())
                    .unwrap_or(u32::MAX);
                let _ = el.set_selection_range(len, len);
            } else {
                let _ = el.set_selection_range(0, 0);
            }
        })
        .is_some();
    // attempt 0: now, 1: next tick, 2: after a paint. Bounded: three tries.
    if !found && attempt < 2 && web_sys::window().is_some() {
        let owned = dom_id.to_owned();
        let delay = if attempt == 0 { 0 } else { 50 };
        Timeout::new(delay, move || {
            focus_item_attempt(&owned, to_end, attempt + 1);
        })
        .forget();
    }
}

/// Caret/selection of a textarea event, in UTF-16 units as the DOM sees it.
pub(crate) fn selection_units(ev: &web_sys::KeyboardEvent) -> (usize, usize) {
    let Some(area) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
    else {
        return (0, 0);
    };
    let start = area.selection_start().ok().flatten().unwrap_or(0);
    let end = area.selection_end().ok().flatten().unwrap_or(0);
    (
        usize::try_from(start).unwrap_or(0),
        usize::try_from(end).unwrap_or(0),
    )
}

/// The "↳ Reply" click: link the next visible column's trailing empty
/// sub-point (or a fresh one) to the clicked item and focus it there,
/// so the judge lands already writing the answer.
pub(crate) fn reply_in_next_column(
    state: &RoundState,
    row: &RowState,
    sheet: Side,
    col: usize,
    target_id: u64,
    order: SpeakingOrder,
) {
    let Some(next_col) = next_visible_col(order, sheet, col) else {
        return;
    };
    let Some(cell) = row.cells.get(next_col) else {
        return;
    };
    let items = cell.items.get_untracked();
    let last_id = items.last().map(|item| item.id);
    let reusable = items.last().filter(|item| {
        item.text.get_untracked().trim().is_empty()
            && item.mark.get_untracked() == Mark::None
            && item.reply_to_id.get_untracked().is_none()
    });
    let dest_id = match reusable {
        Some(item) => {
            item.reply_to_id.set(Some(target_id));
            Some(item.id)
        }
        None => state
            .new_item_state("", Mark::None, None, Some(target_id))
            .map(|item| {
                let new_id = item.id;
                cell.insert_after(last_id.unwrap_or(0), item);
                new_id
            }),
    };
    save(state);
    if let Some(dest_id) = dest_id {
        let dom_id = flow_cell_id(sheet, row.id, next_col, dest_id);
        focus_item(&dom_id, false);
    }
}

/// DOM id of a sub-point textarea in the interactive sheet. Print-only
/// sheets render no ids, so focus restore cannot hit a hidden duplicate.
pub(crate) fn flow_cell_id(side: Side, row_id: u32, col: usize, item_id: u64) -> String {
    format!("flow-{}-{row_id}-{col}-{item_id}", side.slug())
}

/// DOM selection offsets count UTF-16 code units; Rust strings index by
/// byte. Convert so carets survive emoji.
pub(crate) fn utf16_to_byte(text: &str, units: usize) -> usize {
    let mut used = 0usize;
    for (idx, ch) in text.char_indices() {
        if used >= units {
            return idx;
        }
        used += ch.len_utf16();
        if used > units {
            // Offset fell inside a surrogate pair: caret before that char.
            return idx;
        }
    }
    text.len()
}

/// Toggle a mark on one sub-point.
pub(crate) fn toggle_item_mark(item: ItemState, mark: Mark) {
    item.mark.update(|current| {
        *current = if *current == mark { Mark::None } else { mark };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets_map_through_emoji() {
        let text = "a🐰b";
        // UTF-16: a=0, 🐰=1..3, b=3, end=4.
        assert_eq!(utf16_to_byte(text, 0), 0);
        assert_eq!(utf16_to_byte(text, 1), 1);
        assert_eq!(utf16_to_byte(text, 3), 5);
        assert_eq!(utf16_to_byte(text, 4), 6);
        assert_eq!(utf16_to_byte(text, 99), 6);
        // Inside the surrogate pair: caret lands before the emoji.
        assert_eq!(utf16_to_byte(text, 2), 1);
    }

    #[test]
    fn flow_cell_id_matches_dom_convention() {
        assert_eq!(flow_cell_id(Side::Con, 7, 2, 42), "flow-con-7-2-42");
    }

    #[test]
    fn grid_row_tracks_argument_index_reactively() {
        let root = Owner::new();
        root.with(|| {
            let state = RoundState::from_data(crate::model::RoundData::default());
            let rows = state.rows(Side::Pro);
            let second = rows.get_untracked()[1].clone();
            let render_key = second.render_key;
            let row_index = Memo::new(move |_| {
                rows.with(|rows| {
                    rows.iter()
                        .position(|existing| existing.render_key == render_key)
                        .map_or(1, |pos| pos + 1)
                })
            });
            let grid_row = Memo::new(move |_| GridRow::Argument(row_index).get());
            assert_eq!(GridRow::Header.get(), 1);
            assert_eq!(grid_row.get_untracked(), 3);

            // Adding a row after `second` leaves its grid row unchanged.
            let extra = state.con_rows.get_untracked()[0].clone();
            rows.update(|rows| rows.push(extra));
            assert_eq!(grid_row.get_untracked(), 3);

            // Removing the row before `second` shifts it up one grid row.
            let first_key = rows.get_untracked()[0].render_key;
            rows.update(|rows| rows.retain(|r| r.render_key != first_key));
            assert_eq!(grid_row.get_untracked(), 2);
        });
    }
}

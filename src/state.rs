//! Granular per-cell signals: each textarea owns an `RwSignal`, so typing
//! never re-creates DOM nodes or loses the caret. A plain `RoundData`
//! snapshot is rebuilt (untracked) only when saving / exporting.

use crate::analysis::{CellMarkSummary, CellPropagation, CellSummary, cell_propagations};
use crate::model::{
    ArgumentItem, CellData, DroppedArgument, ItemTag, Mark, RoundData, RowData, SPEECH_COLS, Side,
    SpeakingOrder,
};
use leptos::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Monotonic in-memory key for `RowState` instances. Persisted `RowData.id`
/// values can repeat across `RoundState::replace` (e.g. "New round" reuses
/// ids 1..4), so keying `<For>` on `render_key` keeps surviving rows mounted
/// across add/remove while still remounting rows on a full round replace.
static NEXT_ROW_KEY: AtomicU64 = AtomicU64::new(1);

pub use crate::persistence::{load_initial, save, save_progress};
pub use crate::platform::{copy_text, now_ms, print_page, timer_expired_feedback, unlock_audio};

/// One mini-block inside a cell, with its own signals so typing in one
/// sub-point never re-renders its siblings (the old per-cell textarea
/// isolation, one level down).
#[derive(Clone, Copy)]
pub struct ItemState {
    pub id: u64,
    pub text: RwSignal<String>,
    pub mark: RwSignal<Mark>,
    pub tag: RwSignal<Option<ItemTag>>,
    pub reply_to_id: RwSignal<Option<u64>>,
}

impl ItemState {
    fn from_data(item: &ArgumentItem, next_item_id: &mut u64) -> Self {
        // Legacy/placeholder items arrive with id 0 (normalisation assigns
        // real ids to persisted items, but blank cells are pruned there and
        // re-materialised here): burn the next counter value so this item
        // can be a reply target the moment text lands in it.
        let id = if item.id == 0 {
            let fresh = (*next_item_id).max(1);
            *next_item_id = fresh.saturating_add(1);
            fresh
        } else {
            item.id
        };
        Self {
            id,
            text: RwSignal::new(item.text.clone()),
            mark: RwSignal::new(item.mark),
            tag: RwSignal::new(item.tag),
            reply_to_id: RwSignal::new(item.reply_to_id),
        }
    }

    fn to_data(self, tracked: bool) -> ArgumentItem {
        ArgumentItem {
            id: self.id,
            text: read_signal(self.text, tracked),
            mark: read_signal(self.mark, tracked),
            tag: read_signal(self.tag, tracked),
            reply_to_id: read_signal(self.reply_to_id, tracked),
        }
    }
}

#[derive(Clone, Copy)]
pub struct CellState {
    pub items: RwSignal<Vec<ItemState>>,
}

impl CellState {
    fn from_data(cell: &CellData, next_item_id: &mut u64) -> Self {
        let mut items: Vec<ItemState> = cell
            .materialised_items()
            .iter()
            .map(|item| ItemState::from_data(item, next_item_id))
            .collect();
        if items.is_empty() {
            items.push(ItemState::from_data(&ArgumentItem::default(), next_item_id));
        }
        Self {
            items: RwSignal::new(items),
        }
    }

    fn to_data(self, tracked: bool) -> CellData {
        let items: Vec<ArgumentItem> = read_signal(self.items, tracked)
            .iter()
            .map(|item| item.to_data(tracked))
            .filter(|item| !item.is_placeholder())
            .collect();
        CellData::from_items(items)
    }

    /// Tracked: any sub-point carries this mark (cell tint derivation).
    #[must_use]
    pub fn has_mark_tracked(&self, mark: Mark) -> bool {
        self.items.get().iter().any(|item| item.mark.get() == mark)
    }

    /// Tracked blank/mark summary for propagation analysis: inspects
    /// text signals in place via `.with` without cloning any `String`
    /// or item `Vec`.
    #[must_use]
    pub fn summary_tracked(&self) -> CellSummary {
        self.items.with(|items| {
            let mut blank = true;
            let mut mark = CellMarkSummary::Unmarked;
            for item in items {
                if blank && !item.text.with(|text| text.trim().is_empty()) {
                    blank = false;
                }
                if mark != CellMarkSummary::Extended {
                    match item.mark.get() {
                        Mark::Extended => mark = CellMarkSummary::Extended,
                        Mark::Dropped | Mark::Key => mark = CellMarkSummary::MarkedOther,
                        Mark::None => {}
                    }
                }
            }
            CellSummary { blank, mark }
        })
    }

    /// Index of the sub-point with this id (untracked; event handlers).
    #[must_use]
    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.items
            .get_untracked()
            .iter()
            .position(|item| item.id == id)
    }

    /// Insert a new sub-point after the item with this id (at the end
    /// when absent). Returns the new item's index.
    pub fn insert_after(&self, after_id: u64, item: ItemState) -> usize {
        let mut index = self.items.get_untracked().len();
        self.items.update(|items| {
            let pos = items.iter().position(|existing| existing.id == after_id);
            index = pos.map_or(items.len(), |pos| pos + 1);
            items.insert(index, item);
        });
        index
    }

    /// Remove a sub-point; never removes the last one (a cell always shows
    /// at least its placeholder). Returns the id to focus next.
    pub fn remove(&self, id: u64) -> Option<u64> {
        let items = self.items.get_untracked();
        if items.len() <= 1 {
            return items.first().map(|item| item.id);
        }
        let index = items.iter().position(|item| item.id == id)?;
        let focus = if index == 0 {
            items.get(1).map(|item| item.id)
        } else {
            items.get(index - 1).map(|item| item.id)
        };
        self.items
            .update(|items| items.retain(|item| item.id != id));
        focus
    }
}

#[derive(Clone)]
pub struct RowState {
    pub id: u32,
    pub render_key: u64,
    pub cells: [CellState; SPEECH_COLS.len()],
}

impl RowState {
    fn from_data(data: &RowData, next_item_id: &mut u64) -> Self {
        let RowData { id, cells } = data;
        Self {
            id: *id,
            render_key: NEXT_ROW_KEY.fetch_add(1, Ordering::SeqCst),
            cells: cells
                .each_ref()
                .map(|c| CellState::from_data(c, next_item_id)),
        }
    }

    /// The single row construction list. `tracked` selects `get()`
    /// (subscribes the calling reactive scope, for derived views) over
    /// `get_untracked()` (saving/export); there is no second twin list
    /// to drift out of sync.
    fn to_data(&self, tracked: bool) -> RowData {
        RowData {
            id: self.id,
            cells: self.cells.each_ref().map(|c| c.to_data(tracked)),
        }
    }

    /// Tracked auto-propagated cell state for this row: reads only each
    /// cell's blank/mark summary without cloning sub-point text.
    #[must_use]
    pub fn cell_propagations_tracked(
        &self,
        sheet: Side,
        order: SpeakingOrder,
        current_step: Option<usize>,
    ) -> [CellPropagation; SPEECH_COLS.len()] {
        let summaries = self.cells.each_ref().map(CellState::summary_tracked);
        cell_propagations(&summaries, sheet, order, current_step)
    }
}

/// Read `signal` tracked or untracked, per `tracked`.
fn read_signal<T: Clone + Send + Sync + 'static>(signal: RwSignal<T>, tracked: bool) -> T {
    if tracked {
        signal.get()
    } else {
        signal.get_untracked()
    }
}

fn build_rows(
    pro: &[RowData],
    con: &[RowData],
    next_item_id: &mut u64,
) -> (Vec<RowState>, Vec<RowState>) {
    let pro_rows = pro
        .iter()
        .map(|row| RowState::from_data(row, next_item_id))
        .collect();
    let con_rows = con
        .iter()
        .map(|row| RowState::from_data(row, next_item_id))
        .collect();
    (pro_rows, con_rows)
}

fn read_rows(rows: RwSignal<Vec<RowState>>, tracked: bool) -> Vec<RowData> {
    read_signal(rows, tracked)
        .iter()
        .map(|row| row.to_data(tracked))
        .collect()
}

#[derive(Clone)]
pub struct RoundState {
    pub topic: RwSignal<String>,
    pub pro_team: RwSignal<String>,
    pub con_team: RwSignal<String>,
    pub speaking_order: RwSignal<SpeakingOrder>,
    pub pro_rows: RwSignal<Vec<RowState>>,
    pub con_rows: RwSignal<Vec<RowState>>,
    pub notes: RwSignal<String>,
    pub winner: RwSignal<Option<Side>>,
    pub rfd: RwSignal<String>,
    pub next_id: RwSignal<u32>,
    pub next_item_id: RwSignal<u64>,
    /// Row whose delete confirmation is open. One slot, so opening a
    /// second confirmation closes the first.
    pub deleting_row: RwSignal<Option<(Side, u32)>>,
    /// True after the last `save` failed (storage full/blocked/unavailable),
    /// so the UI can stop claiming the round is saved.
    pub save_failed: RwSignal<bool>,
    /// Set when the stored round could not be read: explains that the raw
    /// save was preserved, and blocks `save` from overwriting it until the
    /// judge dismisses it (or explicitly replaces the round).
    pub recovery_notice: RwSignal<Option<String>>,
    /// Owner every signal in this round was minted under (the root/App
    /// owner captured in `from_data`). Signals minted later (sub-point
    /// splits, replies, added rows) must be created under this owner via
    /// `with_owner`: minting under the ambient handler owner ties them
    /// to that view's scope, so disposing the view — e.g. deleting the
    /// sub-point whose Enter press created a sibling — disposes the
    /// survivor's signals and panics every later read of them.
    /// `None` only for owner-less construction (unit tests), where
    /// signals stay unowned.
    owner: Option<Owner>,
}

impl RoundState {
    pub fn from_data(data: RoundData) -> Self {
        // Mint under the current (root/App) owner when there is one, so
        // `owner` below is that owner and every signal created here (and
        // via `with_owner` later) belongs to it — never to a perishable
        // view scope. Owner-less callers (tests) keep unowned signals.
        match Owner::current() {
            Some(owner) => owner.with(|| Self::from_data_owned(data)),
            None => Self::from_data_owned(data),
        }
    }

    fn from_data_owned(data: RoundData) -> Self {
        // Defence in depth: every entry path (saved, sample, default) gets
        // the cell-count / id invariants before the UI can index by column.
        // Saved data reaches here only via `from_saved_json`, which already
        // rejected id-exhausted rounds; other callers pass default/sample
        // data. A pathological in-code round falls back to the blank
        // default rather than trapping the wasm app with duplicate ids.
        let data = data.try_normalised().unwrap_or_default();
        // Exhaustive destructure: a new `RoundData` field is a compile
        // error here until it gets a signal below.
        let RoundData {
            topic,
            pro_team,
            con_team,
            speaking_order,
            pro_rows,
            con_rows,
            notes,
            winner,
            rfd,
            next_id,
            next_item_id,
        } = data;
        let mut next_item_id = next_item_id;
        let (pro_rows, con_rows) = build_rows(&pro_rows, &con_rows, &mut next_item_id);
        Self {
            topic: RwSignal::new(topic),
            pro_team: RwSignal::new(pro_team),
            con_team: RwSignal::new(con_team),
            speaking_order: RwSignal::new(speaking_order),
            pro_rows: RwSignal::new(pro_rows),
            con_rows: RwSignal::new(con_rows),
            notes: RwSignal::new(notes),
            winner: RwSignal::new(winner),
            rfd: RwSignal::new(rfd),
            next_id: RwSignal::new(next_id),
            next_item_id: RwSignal::new(next_item_id),
            save_failed: RwSignal::new(false),
            deleting_row: RwSignal::new(None),
            recovery_notice: RwSignal::new(None),
            owner: Owner::current(),
        }
    }

    pub fn snapshot(&self) -> RoundData {
        self.snapshot_with_tracking(false)
    }

    /// True when nothing a judge typed or marked would be lost by replacing
    /// this round (untracked, zero-allocation mirror of `RoundData::is_empty`).
    #[must_use]
    pub fn is_empty_untracked(&self) -> bool {
        let Self {
            topic,
            pro_team,
            con_team,
            speaking_order: _,
            pro_rows,
            con_rows,
            notes,
            winner,
            rfd,
            next_id: _,
            next_item_id: _,
            deleting_row: _,
            save_failed: _,
            recovery_notice: _,
            owner: _,
        } = self;
        let is_blank_sig = |sig: &RwSignal<String>| sig.with_untracked(|s| s.trim().is_empty());
        let rows_blank = |rows: &RwSignal<Vec<RowState>>| {
            rows.with_untracked(|rows| {
                rows.iter().all(|row| {
                    row.cells.iter().all(|cell| {
                        cell.items.with_untracked(|items| {
                            items.iter().all(|item| {
                                item.text.with_untracked(|t| t.trim().is_empty())
                                    && item.mark.get_untracked() == Mark::None
                            })
                        })
                    })
                })
            })
        };
        is_blank_sig(topic)
            && is_blank_sig(pro_team)
            && is_blank_sig(con_team)
            && is_blank_sig(notes)
            && winner.get_untracked().is_none()
            && is_blank_sig(rfd)
            && rows_blank(pro_rows)
            && rows_blank(con_rows)
    }

    /// Tracked dropped-argument derivation for the ballot hints: reads
    /// (subscribes the caller to) only the inputs `dropped_arguments`
    /// actually uses — speaking order and the row cells — so
    /// typing in the topic, team, notes, winner, or RFD fields never
    /// re-derives hints. The other `RoundData` fields are inert defaults
    /// the derivation never reads; every field is named so a new field
    /// forces a decision here instead of silently defaulting.
    pub fn dropped_arguments_tracked(&self, guide_step: usize) -> Vec<DroppedArgument> {
        RoundData {
            topic: String::new(),
            pro_team: String::new(),
            con_team: String::new(),
            speaking_order: self.speaking_order.get(),
            pro_rows: read_rows(self.pro_rows, true),
            con_rows: read_rows(self.con_rows, true),
            notes: String::new(),
            winner: None,
            rfd: String::new(),
            next_id: 0,
            next_item_id: 0,
        }
        .dropped_arguments(guide_step)
    }

    /// The single `RoundData` construction list; `tracked` only selects
    /// how each signal is read (see `RowState::to_data`).
    fn snapshot_with_tracking(&self, tracked: bool) -> RoundData {
        RoundData {
            topic: read_signal(self.topic, tracked),
            pro_team: read_signal(self.pro_team, tracked),
            con_team: read_signal(self.con_team, tracked),
            speaking_order: read_signal(self.speaking_order, tracked),
            pro_rows: read_rows(self.pro_rows, tracked),
            con_rows: read_rows(self.con_rows, tracked),
            notes: read_signal(self.notes, tracked),
            winner: read_signal(self.winner, tracked),
            rfd: read_signal(self.rfd, tracked),
            next_id: read_signal(self.next_id, tracked),
            next_item_id: read_signal(self.next_item_id, tracked),
        }
    }

    pub fn rows(&self, side: Side) -> RwSignal<Vec<RowState>> {
        match side {
            Side::Pro => self.pro_rows,
            Side::Con => self.con_rows,
        }
    }

    pub fn replace(&self, data: RoundData) {
        // Exhaustive destructure of `self`: a new `RoundState` field is a
        // compile error here until it is updated (or deliberately kept).
        // `save_failed`/`recovery_notice` are session state, not round
        // data: a fresh round must not clear a save-failure warning, and
        // an explicit replace (example / new round) is the judge choosing
        // to discard the unreadable save, lifting the overwrite block.
        let Self {
            topic: topic_sig,
            pro_team: pro_team_sig,
            con_team: con_team_sig,
            speaking_order: speaking_order_sig,
            pro_rows: pro_rows_sig,
            con_rows: con_rows_sig,
            notes: notes_sig,
            winner: winner_sig,
            rfd: rfd_sig,
            next_id: next_id_sig,
            next_item_id: next_item_id_sig,
            save_failed: _,
            deleting_row,
            recovery_notice,
            owner: _,
        } = self;

        recovery_notice.set(None);
        deleting_row.set(None);

        let data = data.try_normalised().unwrap_or_default();
        // Exhaustive destructure of `RoundData`: a new field is a compile
        // error here until it is written into `self` below.
        let RoundData {
            topic,
            pro_team,
            con_team,
            speaking_order,
            pro_rows,
            con_rows,
            notes,
            winner,
            rfd,
            next_id,
            mut next_item_id,
        } = data;

        // Mint only the new row/cell/item signals under the round's root
        // owner — never construct a throwaway `RoundState`, which would
        // leak 14 orphaned top-level `RwSignal`s in the owner arena.
        let (pro_rows, con_rows) =
            self.with_owner(|| build_rows(&pro_rows, &con_rows, &mut next_item_id));

        topic_sig.set(topic);
        pro_team_sig.set(pro_team);
        con_team_sig.set(con_team);
        speaking_order_sig.set(speaking_order);
        pro_rows_sig.set(pro_rows);
        con_rows_sig.set(con_rows);
        notes_sig.set(notes);
        winner_sig.set(winner);
        rfd_sig.set(rfd);
        next_id_sig.set(next_id);
        next_item_id_sig.set(next_item_id);
    }

    /// Run `f` under this round's root owner (see the `owner` field),
    /// or plainly when owner-less. Every signal minted after
    /// `from_data` must go through here.
    fn with_owner<T>(&self, f: impl FnOnce() -> T) -> T {
        match &self.owner {
            Some(owner) => owner.with(f),
            None => f(),
        }
    }

    /// Fresh sub-point id, or None when the u64 space is exhausted
    /// (refusing beats wrapping onto an id a reply may still point at).
    #[must_use]
    pub fn allocate_item_id(&self) -> Option<u64> {
        let current = self.next_item_id.get_untracked().max(1);
        let next = current.checked_add(1)?;
        self.next_item_id.set(next);
        Some(current)
    }

    /// A new sub-point state with a freshly allocated id.
    #[must_use]
    pub fn new_item_state(
        &self,
        text: &str,
        mark: Mark,
        tag: Option<ItemTag>,
        reply_to_id: Option<u64>,
    ) -> Option<ItemState> {
        let id = self.allocate_item_id()?;
        // Mint under the round root, not the calling handler's scope:
        // Enter/reply handlers run under the creator item's view owner,
        // and deleting that item would dispose the new item's signals
        // with it (see the `owner` field).
        Some(self.with_owner(|| ItemState {
            id,
            text: RwSignal::new(text.to_owned()),
            mark: RwSignal::new(mark),
            tag: RwSignal::new(tag),
            reply_to_id: RwSignal::new(reply_to_id),
        }))
    }

    fn add_row_local(&self, side: Side) {
        let id = self.next_id.get_untracked();
        // `next_id == u32::MAX` (a hand-edited save may set it) has no
        // successor: adding the row would panic on `id + 1` in debug or
        // wrap to an id already in use in release. Refuse instead.
        let Some(next) = id.checked_add(1) else {
            return;
        };
        // A fresh row also burns one placeholder id per cell; refuse the
        // row (before consuming the row id) if those would exhaust u64.
        let cell_count = u64::try_from(SPEECH_COLS.len()).unwrap_or(u64::MAX);
        let item_start = self.next_item_id.get_untracked().max(1);
        let Some(item_after) = item_start.checked_add(cell_count) else {
            return;
        };
        self.next_id.set(next);
        let mut counter = item_start;
        let row = self.with_owner(|| RowState::from_data(&RowData::new(id), &mut counter));
        self.next_item_id.set(item_after.max(counter));
        self.rows(side).update(|rows| rows.push(row));
    }

    pub fn add_row(&self, side: Side) {
        self.add_row_local(side);
        save(self);
    }

    fn remove_row_local(&self, side: Side, id: u32) {
        self.rows(side).update(|rows| rows.retain(|r| r.id != id));
    }

    pub fn remove_row(&self, side: Side, id: u32) {
        self.remove_row_local(side, id);
        save(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Mark;

    fn distinctive_round() -> RoundData {
        let mut data = RoundData {
            topic: "Resolved: distinctive".to_owned(),
            pro_team: "Pro team".to_owned(),
            con_team: "Con team".to_owned(),
            speaking_order: SpeakingOrder::ConFirst,
            pro_rows: vec![RowData::new(10), RowData::new(11)],
            con_rows: vec![RowData::new(20)],
            notes: "a note".to_owned(),
            winner: Some(Side::Con),
            rfd: "Con wins on weighing".to_owned(),
            next_id: 99,
            next_item_id: 500,
        };
        data.pro_rows[0].cells[0].text = "pro cell".to_owned();
        data.pro_rows[0].cells[0].mark = Mark::Dropped;
        data.con_rows[0].cells[1].text = "con cell".to_owned();
        data.con_rows[0].cells[1].mark = Mark::Key;
        data
    }

    /// Field-by-field equality (`RoundData` has no `PartialEq`): every
    /// field is named, so a snapshot/replace that drops one fails here.
    fn assert_round_eq(actual: &RoundData, expected: &RoundData) {
        assert_eq!(actual.topic, expected.topic);
        assert_eq!(actual.pro_team, expected.pro_team);
        assert_eq!(actual.con_team, expected.con_team);
        assert_eq!(actual.speaking_order, expected.speaking_order);
        assert_eq!(actual.notes, expected.notes);
        assert_eq!(actual.winner, expected.winner);
        assert_eq!(actual.rfd, expected.rfd);
        assert_eq!(actual.next_id, expected.next_id);
        // next_item_id only grows (materialised placeholders burn ids that
        // are pruned from the snapshot), so it must stay above the fixture
        // and above every persisted item id, never exactly equal.
        assert!(actual.next_item_id >= expected.next_item_id);
        for row in actual.pro_rows.iter().chain(&actual.con_rows) {
            for cell in &row.cells {
                for item in &cell.items {
                    assert!(actual.next_item_id > item.id, "item id reused");
                }
            }
        }
        for (actual_rows, expected_rows) in [
            (&actual.pro_rows, &expected.pro_rows),
            (&actual.con_rows, &expected.con_rows),
        ] {
            assert_eq!(actual_rows.len(), expected_rows.len());
            for (actual_row, expected_row) in actual_rows.iter().zip(expected_rows) {
                assert_eq!(actual_row.id, expected_row.id);
                assert_eq!(actual_row.cells.len(), expected_row.cells.len());
                for (actual_cell, expected_cell) in actual_row.cells.iter().zip(&expected_row.cells)
                {
                    assert_eq!(actual_cell.text, expected_cell.text);
                    assert_eq!(actual_cell.mark, expected_cell.mark);
                }
            }
        }
    }

    #[test]
    fn snapshot_covers_every_field() {
        let data = distinctive_round();
        let state = RoundState::from_data(data.clone());
        assert_round_eq(&state.snapshot(), &data);
    }

    #[test]
    fn is_empty_untracked_matches_round_data_is_empty() {
        let blank = RoundState::from_data(RoundData::default());
        assert!(blank.is_empty_untracked());
        assert_eq!(blank.is_empty_untracked(), blank.snapshot().is_empty());

        blank.topic.set("   \n\t ".to_owned());
        blank.pro_rows.get_untracked()[0].cells[0]
            .items
            .get_untracked()[0]
            .text
            .set("  ".to_owned());
        assert!(blank.is_empty_untracked());

        let marked = RoundState::from_data(RoundData::default());
        marked.pro_rows.get_untracked()[0].cells[0]
            .items
            .get_untracked()[0]
            .mark
            .set(Mark::Dropped);
        assert!(!marked.is_empty_untracked());
        assert_eq!(marked.is_empty_untracked(), marked.snapshot().is_empty());

        let sample = RoundState::from_data(RoundData::sample());
        assert!(!sample.is_empty_untracked());
        assert_eq!(sample.is_empty_untracked(), sample.snapshot().is_empty());
    }

    #[test]
    fn tracked_dropped_arguments_match_full_derivation() {
        // Con-first `distinctive_round`: equality across steps proves the
        // narrow tracked derivation (speaking order + rows only) agrees
        // with the full-data derivation, speaking order included.
        let data = distinctive_round();
        let state = RoundState::from_data(data.clone());
        for step in 0..=crate::model::GUIDE.len() {
            assert_eq!(
                state.dropped_arguments_tracked(step),
                data.dropped_arguments(step),
                "step {step}"
            );
        }
    }

    #[test]
    fn replace_copies_every_round_field_but_keeps_session_state() {
        let state = RoundState::from_data(RoundData::default());
        state.save_failed.set(true);
        state
            .recovery_notice
            .set(Some("unreadable save".to_owned()));
        let data = distinctive_round();
        state.replace(data.clone());
        assert_round_eq(&state.snapshot(), &data);
        // Session state is not round data: replace clears the recovery
        // block (explicit discard) but not a save-failure warning.
        assert_eq!(state.recovery_notice.get_untracked(), None);
        assert!(state.save_failed.get_untracked());
    }

    #[test]
    fn replace_mints_rows_under_root_owner_with_fresh_render_keys() {
        let root = Owner::new();
        let state = root.with(|| RoundState::from_data(RoundData::default()));
        let old_keys: Vec<u64> = state
            .pro_rows
            .get_untracked()
            .iter()
            .map(|row| row.render_key)
            .collect();

        // Calling `replace` from a perishable scope must still mint row
        // signals under the round's root owner, and issue fresh render keys
        // so `<For>` remounts rows even when persisted `row.id`s match (1, 2).
        let caller_scope = Owner::new();
        caller_scope.with(|| state.replace(RoundData::default()));
        caller_scope.cleanup();

        let new_rows = state.pro_rows.get_untracked();
        assert_eq!(new_rows.len(), old_keys.len());
        for (row, old_key) in new_rows.iter().zip(&old_keys) {
            assert_ne!(row.render_key, *old_key);
            let item = row.cells[0].items.get_untracked()[0];
            item.text.set("alive".to_owned());
            assert_eq!(item.text.get_untracked(), "alive");
        }
    }

    #[test]
    fn add_and_remove_row_preserve_surviving_render_keys() {
        let root = Owner::new();
        let state = root.with(|| RoundState::from_data(RoundData::default()));
        let initial: Vec<(u32, u64)> = state
            .pro_rows
            .get_untracked()
            .iter()
            .map(|r| (r.id, r.render_key))
            .collect();
        assert_eq!(initial.len(), 2);

        state.add_row_local(Side::Pro);
        let after_add: Vec<(u32, u64)> = state
            .pro_rows
            .get_untracked()
            .iter()
            .map(|r| (r.id, r.render_key))
            .collect();
        assert_eq!(after_add.len(), 3);
        assert_eq!(after_add[0], initial[0]);
        assert_eq!(after_add[1], initial[1]);
        assert_ne!(after_add[2].1, initial[0].1);
        assert_ne!(after_add[2].1, initial[1].1);

        state.remove_row_local(Side::Pro, initial[0].0);
        let after_remove: Vec<(u32, u64)> = state
            .pro_rows
            .get_untracked()
            .iter()
            .map(|r| (r.id, r.render_key))
            .collect();
        assert_eq!(after_remove, vec![after_add[1], after_add[2]]);
    }

    #[test]
    fn item_minted_in_child_scope_survives_its_disposal() {
        // Regression: Enter-split and Reply mint items inside the
        // creator item's per-view scope; deleting that item disposes
        // the scope. The new item's signals must belong to the round
        // root instead, or every later read panics ("already been
        // disposed") — in the browser that froze every handler and
        // left stale sub-point numbers after a claim deletion.
        let root = Owner::new();
        let state = root.with(|| RoundState::from_data(RoundData::default()));
        let creator_scope = Owner::new();
        let Some(item) = creator_scope.with(|| state.new_item_state("c2", Mark::None, None, None))
        else {
            panic!("fresh id available");
        };
        // Disposing the creator's scope is what deleting the creator
        // sub-point does to its view subtree.
        creator_scope.cleanup();
        assert_eq!(item.text.get_untracked(), "c2");
        item.text.set("still alive".to_owned());
        assert_eq!(item.text.get_untracked(), "still alive");
        assert_eq!(item.tag.get_untracked(), None);
    }

    #[test]
    fn tracked_cell_propagations_match_full_derivation() {
        let mut data = distinctive_round();
        data.pro_rows[0].cells[3].text = "Con rebuttal attack".to_owned();
        data.pro_rows[0].cells[4].mark = Mark::Extended;
        data.pro_rows[0].cells[6].mark = Mark::Extended;
        let state = RoundState::from_data(data.clone());
        let pro_row = state.pro_rows.get_untracked()[0].clone();
        let con_row = state.con_rows.get_untracked()[0].clone();
        for order in [SpeakingOrder::ProFirst, SpeakingOrder::ConFirst] {
            for step in [None, Some(0), Some(6), Some(7), Some(10)] {
                assert_eq!(
                    pro_row.cell_propagations_tracked(Side::Pro, order, step),
                    data.pro_rows[0].cell_propagations(Side::Pro, order, step),
                    "pro row {order:?} step {step:?}"
                );
                assert_eq!(
                    con_row.cell_propagations_tracked(Side::Con, order, step),
                    data.con_rows[0].cell_propagations(Side::Con, order, step),
                    "con row {order:?} step {step:?}"
                );
            }
        }
    }

    #[test]
    fn memoized_cell_propagations_retrack_after_first_item_clears() {
        let root = Owner::new();
        root.with(|| {
            let mut data = RoundData::default();
            data.pro_rows[0].cells[0].text = "Claim".to_owned();
            data.pro_rows[0].cells[3].text = "Attack".to_owned();
            let state = RoundState::from_data(data);
            let row = state.pro_rows.get_untracked()[0].clone();
            // Add a second sub-point to Pro Summary (col 4) so cell 4 has two items.
            let first = row.cells[4].items.get_untracked()[0];
            first.text.set("Answer 1".to_owned());
            let Some(second) = state.new_item_state("Answer 2", Mark::None, None, None) else {
                panic!("fresh id available");
            };
            row.cells[4].insert_after(first.id, second);

            let prop_row = row.clone();
            let memo = Memo::new(move |_| {
                prop_row.cell_propagations_tracked(Side::Pro, SpeakingOrder::ProFirst, Some(7))
            });
            assert!(!memo.get_untracked()[4].unanswered);

            // Clearing the first item must re-track the second item: cell is still non-blank.
            first.text.set(String::new());
            assert!(!memo.get_untracked()[4].unanswered);

            // Clearing the second item now makes cell 4 blank -> unanswered.
            second.text.set(String::new());
            assert!(memo.get_untracked()[4].unanswered);

            // Marking the second item Extended starts a thread and suppresses unanswered.
            second.mark.set(Mark::Extended);
            let props = memo.get_untracked();
            assert!(!props[4].unanswered);
            assert!(props[4].thread.on_thread());
        });
    }
}

//! Dropped/marked-argument analysis and the decision summary.

use crate::guide::{SPEECH_COLS, SpeakingOrder};
use crate::model::{Mark, RoundData, RowData, Side};
/// An argument the opponent had a fair chance to answer — their rebuttal
/// speech is over — yet every opponent answer box on its row is blank,
/// or one the judge explicitly marked 💤 dropped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DroppedArgument {
    pub owner: Side,
    pub answerer: Side,
    /// The argument's own text (its Constructive cell, else first filled cell).
    pub name: String,
    /// Judge tapped 💤 on this row: surface it even if an answer box has
    /// text (the judge judged it not an answer) or rebuttal is not over.
    pub explicit: bool,
    /// Any cell on the row is marked ➜ extended.
    pub extended: bool,
    /// Any cell on the row is marked ⭐ key.
    pub key: bool,
}

/// A row carrying a judge-placed mark, for the decision summary.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MarkedArgument {
    pub owner: Side,
    /// The argument's own text (its Constructive cell, else first filled cell).
    pub name: String,
    /// Speech (`SPEECH_COLS` full name) of the first cell with the mark
    /// in the round's speaking order.
    pub speech: &'static str,
}

/// Derived (never persisted) visual state for one flow cell, so the
/// sheet can auto-propagate a judge's marks and blanks across the row
/// instead of the judge re-marking every speech by hand.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CellPropagation {
    /// Owner's Summary / Final Focus speech is over, this cell was
    /// left blank and unmarked, and the opponent already attacked
    /// this contention in an earlier speech: a potential drop.
    pub unanswered: bool,
    /// Position on the extended path, if this cell is on it.
    pub thread: ThreadPosition,
}

/// Where a cell sits on its row's extended path: the visible cells
/// from the first to the last extended-marked cell, inclusive.
/// An enum, not three bools, so a start/end flag without a thread
/// is unrepresentable.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ThreadPosition {
    #[default]
    Outside,
    Start,
    Middle,
    End,
    /// The row's only extended cell: path of one.
    Single,
}

impl ThreadPosition {
    #[must_use]
    pub fn on_thread(self) -> bool {
        self != Self::Outside
    }

    #[must_use]
    pub fn is_start(self) -> bool {
        matches!(self, Self::Start | Self::Single)
    }

    #[must_use]
    pub fn is_end(self) -> bool {
        matches!(self, Self::End | Self::Single)
    }
}

fn row_display_name(row: &RowData, origin_col: usize) -> String {
    if let Some(origin) = row.cells.get(origin_col)
        && !origin.is_blank()
    {
        return origin.first_text();
    }
    row.cells.iter().find(|c| !c.is_blank()).map_or_else(
        || "Unnamed argument".to_owned(),
        crate::model::CellData::first_text,
    )
}

/// Mark summary for a cell in propagation analysis: an enum so
/// "extended but unmarked" is unrepresentable.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CellMarkSummary {
    #[default]
    Unmarked,
    /// Marked (Dropped or Key), without Extended.
    MarkedOther,
    /// At least one sub-point is marked Extended (so also marked).
    Extended,
}

impl CellMarkSummary {
    #[must_use]
    pub fn is_marked(self) -> bool {
        self != Self::Unmarked
    }

    #[must_use]
    pub fn is_extended(self) -> bool {
        self == Self::Extended
    }
}

/// Lightweight per-cell summary for `cell_propagations`: carries only
/// the blank/mark state the derivation reads, without cloning sub-point text.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CellSummary {
    pub blank: bool,
    pub mark: CellMarkSummary,
}

#[cfg(test)]
impl CellSummary {
    #[must_use]
    pub fn from_cell_data(cell: &crate::model::CellData) -> Self {
        let mark = if cell.has_mark(Mark::Extended) {
            CellMarkSummary::Extended
        } else if cell.is_marked() {
            CellMarkSummary::MarkedOther
        } else {
            CellMarkSummary::Unmarked
        };
        Self {
            blank: cell.is_blank(),
            mark,
        }
    }
}

/// Compute auto-propagated visual state per canonical column from
/// lightweight per-cell blank/mark summaries without heap allocations.
#[must_use]
pub fn cell_propagations(
    cells: &[CellSummary; SPEECH_COLS.len()],
    sheet: Side,
    order: SpeakingOrder,
    current_step: Option<usize>,
) -> [CellPropagation; SPEECH_COLS.len()] {
    let mut props = [CellPropagation::default(); SPEECH_COLS.len()];
    let mut extended_span: Option<(usize, usize)> = None;
    for (pos, &col) in order.sheet_columns(sheet).iter().enumerate() {
        if cells.get(col).is_some_and(|cell| cell.mark.is_extended()) {
            extended_span = Some(match extended_span {
                Some((start, _)) => (start, pos),
                None => (pos, pos),
            });
        }
    }
    if let Some((start, end)) = extended_span {
        for (pos, &col) in order
            .sheet_columns(sheet)
            .iter()
            .enumerate()
            .skip(start)
            .take(end - start + 1)
        {
            if let Some(prop) = props.get_mut(col) {
                prop.thread = if pos == start && pos == end {
                    ThreadPosition::Single
                } else if pos == start {
                    ThreadPosition::Start
                } else if pos == end {
                    ThreadPosition::End
                } else {
                    ThreadPosition::Middle
                };
            }
        }
    }
    let Some(step) = current_step else {
        return props;
    };
    let guide = order.guide();
    let mut completed = [false; SPEECH_COLS.len()];
    for g in guide.iter().take(step.min(guide.len())) {
        if let Some(col) = g.flow_col
            && let Some(slot) = completed.get_mut(col)
        {
            *slot = true;
        }
    }
    let origin_col = SpeakingOrder::origin_col(sheet);
    let origin_pos = order.position_of(origin_col).unwrap_or(0);
    let has_origin = cells.get(origin_col).is_some_and(|cell| !cell.blank);
    if !has_origin {
        return props;
    }
    // The owner's speeches after Constructive + Rebuttal are its
    // Summary and Final Focus: the chances to answer an attack
    // on its own contention.
    let defending = SPEECH_COLS
        .iter()
        .enumerate()
        .filter(|(_, speech)| speech.side == sheet)
        .map(|(col, _)| col)
        .skip(2);
    for col in defending {
        let Some(cell) = cells.get(col) else {
            continue;
        };
        if !cell.blank || cell.mark.is_marked() || !completed.get(col).copied().unwrap_or(false) {
            continue;
        }
        let Some(col_pos) = order.position_of(col) else {
            continue;
        };
        let attacked = cells.iter().enumerate().any(|(a, other)| {
            !other.blank
                && SPEECH_COLS.get(a).is_some_and(|s| s.side != sheet)
                && order
                    .position_of(a)
                    .is_some_and(|pos| pos > origin_pos && pos < col_pos)
        });
        if attacked && let Some(prop) = props.get_mut(col) {
            prop.unanswered = true;
        }
    }
    props
}

#[cfg(test)]
impl RowData {
    /// Auto-propagated state per canonical column for this row as
    /// shown on sheet, at guided walk step `current_step`
    /// (None in print, where timing is unknown and no drop is
    /// inferred). Pure: the view feeds it tracked signals and reads
    /// cells back by column, so flipping the speaking order or the
    /// step restyles cells without remounting them.
    ///
    /// Unanswered: the owner's Summary or Final Focus (its last two
    /// speeches) is already over, this cell is blank and unmarked,
    /// the contention exists (Constructive text), and an
    /// opponent cell after the Constructive and before this speech
    /// has text: the attack this speech had the chance to answer.
    /// An explicit mark (dropped/extended/key) suppresses it: the
    /// judge already classified the cell.
    ///
    /// Extended thread: visible cells from the first to the last
    /// extended-marked cell in speaking order, inclusive, so a
    /// contention carried to Final Focus reads as one live path and
    /// one whose thread stops at Summary visibly stops there.
    #[must_use]
    pub fn cell_propagations(
        &self,
        sheet: Side,
        order: SpeakingOrder,
        current_step: Option<usize>,
    ) -> [CellPropagation; SPEECH_COLS.len()] {
        let summaries = self.cells.each_ref().map(CellSummary::from_cell_data);
        cell_propagations(&summaries, sheet, order, current_step)
    }
}

impl RoundData {
    /// Arguments that look dropped at guide step `guide_step` (an index
    /// into this round's `SpeakingOrder::guide`). Pure so the ballot hints can be unit-tested and the
    /// view only has to feed it the tracked row/order inputs.
    ///
    /// Inferred drop: opponent's rebuttal is already over and *every*
    /// opponent-speech box in a completed-or-current speech on the row
    /// is blank — an answer in
    /// Constructive, Summary, or Final Focus counts just as much as one
    /// in Rebuttal. Explicit drop: the judge marked a cell 💤; that is
    /// surfaced immediately, rebuttal gate and answer text notwithstanding,
    /// because the judge — not the text heuristic — decided it.
    #[must_use]
    pub fn dropped_arguments(&self, guide_step: usize) -> Vec<DroppedArgument> {
        // Guide steps that ended before the current step, in this
        // round's speaking order (issue #21).
        let order = self.speaking_order;
        let guide = order.guide();
        let completed: Vec<usize> = guide
            .iter()
            .take(guide_step.min(guide.len()))
            .filter_map(|g| g.flow_col)
            .collect();
        // Speeches completed or happening now: text in one of these can
        // be an answer, text typed ahead into a future speech cannot.
        let eligible: Vec<usize> = guide
            .iter()
            .take(guide_step.saturating_add(1).min(guide.len()))
            .filter_map(|g| g.flow_col)
            .collect();
        let mut dropped = Vec::new();
        for (rows, owner) in [(&self.pro_rows, Side::Pro), (&self.con_rows, Side::Con)] {
            let answerer = owner.other();
            // Derived, not hard-coded to Pro-first constants: the
            // owner's Constructive is its origin, and the gate is the
            // answerer's Rebuttal having ended in this order.
            let origin_col = SpeakingOrder::origin_col(owner);
            let rebuttal_col = SpeakingOrder::rebuttal_col(answerer);
            let origin_pos = order.position_of(origin_col).unwrap_or(0);
            for row in rows {
                let has_mark = |mark: Mark| row.cells.iter().any(|c| c.has_mark(mark));
                let explicit = has_mark(Mark::Dropped);
                let extended = has_mark(Mark::Extended);
                let key = has_mark(Mark::Key);
                if explicit {
                    dropped.push(DroppedArgument {
                        owner,
                        answerer,
                        name: row_display_name(row, origin_col),
                        explicit: true,
                        extended,
                        key,
                    });
                    continue;
                }
                // Inferred only: the answerer has not had its rebuttal yet.
                if !completed.contains(&rebuttal_col) {
                    continue;
                }
                let origin = row
                    .cells
                    .get(origin_col)
                    .map_or_else(String::new, crate::model::CellData::joined_text);
                if origin.trim().is_empty() {
                    continue;
                }
                // Any opponent box in a later speech counts, even in
                // the speech happening now: text there means the answer
                // was given. Text in a speech that has not happened yet
                // does not count. “Later” is speaking position, not
                // canonical column — when Con speaks first, Pro's
                // Constructive (canonical 0) answers Con's (canonical 1).
                let has_answer = row.cells.iter().enumerate().any(|(col, cell)| {
                    eligible.contains(&col)
                        && order.position_of(col).is_some_and(|pos| pos > origin_pos)
                        && SPEECH_COLS.get(col).is_some_and(|s| s.side == answerer)
                        && !cell.is_blank()
                });
                if !has_answer {
                    dropped.push(DroppedArgument {
                        owner,
                        answerer,
                        name: row_display_name(row, origin_col),
                        explicit: false,
                        extended,
                        key,
                    });
                }
            }
        }
        dropped
    }

    /// Rows carrying `mark` (💤/➜/⭐), in flow order, for the decision
    /// summary. The reported speech is the first marked cell in this
    /// round's speaking order, not canonical column order.
    /// `Mark::None` yields nothing — it is absence of a mark.
    #[must_use]
    pub fn marked_arguments(&self, mark: Mark) -> Vec<MarkedArgument> {
        if mark == Mark::None {
            return Vec::new();
        }
        let mut marked = Vec::new();
        for (rows, owner) in [(&self.pro_rows, Side::Pro), (&self.con_rows, Side::Con)] {
            let origin_col = SpeakingOrder::origin_col(owner);
            for row in rows {
                if let Some(speech) = self
                    .speaking_order
                    .column_order()
                    .into_iter()
                    .find(|&col| row.cells.get(col).is_some_and(|c| c.has_mark(mark)))
                    .and_then(|col| SPEECH_COLS.get(col))
                    .map(|s| s.full)
                {
                    marked.push(MarkedArgument {
                        owner,
                        name: row_display_name(row, origin_col),
                        speech,
                    });
                }
            }
        }
        marked
    }

    /// Plain-text decision summary copied to the clipboard: ballot fields
    /// plus the rows the judge starred, extended, or marked dropped —
    /// the basis of the decision, previously invisible to the summary.
    #[must_use]
    pub fn decision_text(&self) -> String {
        use std::fmt::Write as _;
        let winner = self.winner.map_or("—", Side::label);
        let mut text = format!(
            "Flower — PF decision\nTopic: {}\nPro: {} · Con: {}\nWinner: {}\nReason: {}",
            self.topic, self.pro_team, self.con_team, winner, self.rfd
        );
        for (mark, heading) in [
            (Mark::Key, "⭐ Key arguments:"),
            (Mark::Extended, "➜ Extended arguments:"),
            (Mark::Dropped, "💤 Marked dropped:"),
        ] {
            let rows = self.marked_arguments(mark);
            if !rows.is_empty() {
                let _ = write!(text, "\n{heading}");
                for row in rows {
                    let _ = write!(
                        text,
                        "\n- {}: “{}” ({})",
                        row.owner.label(),
                        row.name,
                        row.speech
                    );
                }
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_row(texts: &[(usize, &str)], marks: &[(usize, Mark)]) -> RowData {
        let mut row = RowData::new(1);
        for &(col, text) in texts {
            row.cells[col].text = text.to_owned();
        }
        for &(col, mark) in marks {
            row.cells[col].mark = mark;
        }
        row
    }

    // ProFirst guide steps: 6 = Pro Summary, 7 = Con Summary,
    // 10 = Con Final Focus. ConFirst swaps each pair in place.
    const PRO_SUMMARY_STEP: usize = 6;
    const CON_SUMMARY_STEP: usize = 7;
    const CON_FINAL_FOCUS_STEP: usize = 10;

    #[test]
    fn blank_summary_after_opponent_rebuttal_is_unanswered_once_summary_is_over() {
        // Requested example: Con Rebuttal (3) attacks the Pro
        // contention, Pro Summary (4) stays blank, and clicking
        // Con Summary makes the omission visible.
        let row = make_row(
            &[(0, "Plastic harms oceans"), (3, "Recycling answers it")],
            &[],
        );
        let during =
            row.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, Some(PRO_SUMMARY_STEP));
        assert!(
            !during[4].unanswered,
            "still speaking: blank is not yet a drop"
        );
        let after =
            row.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, Some(CON_SUMMARY_STEP));
        assert!(after[4].unanswered);
        assert!(!after[6].unanswered, "Final Focus has not happened yet");
        assert!(
            !after[5].unanswered,
            "Con Summary is not a Pro defence cell"
        );
    }

    #[test]
    fn unanswered_needs_a_blank_unmarked_cell_an_origin_and_an_attack() {
        let base = [(0, "Claim"), (3, "Attack")];
        let filled = make_row(&[(0, "Claim"), (3, "Attack"), (4, "Extension")], &[]);
        assert!(
            !filled.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, Some(CON_SUMMARY_STEP))
                [4]
            .unanswered
        );
        let marked = make_row(&base, &[(4, Mark::Dropped)]);
        assert!(
            !marked.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, Some(CON_SUMMARY_STEP))
                [4]
            .unanswered,
            "explicit mark already classified it"
        );
        let no_attack = make_row(&[(0, "Claim")], &[]);
        assert!(
            !no_attack.cell_propagations(
                Side::Pro,
                SpeakingOrder::ProFirst,
                Some(CON_SUMMARY_STEP)
            )[4]
            .unanswered
        );
        let no_origin = make_row(&[(3, "Attack")], &[]);
        assert!(
            !no_origin.cell_propagations(
                Side::Pro,
                SpeakingOrder::ProFirst,
                Some(CON_SUMMARY_STEP)
            )[4]
            .unanswered
        );
        // (A row with no Constructive text is not yet a contention: see
        // `no_origin` above.)
        // No guided step (print sheet): timing unknown, never inferred.
        let row = make_row(&base, &[]);
        assert!(!row.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, None)[4].unanswered);
    }

    #[test]
    fn unanswered_mirrors_when_con_speaks_first() {
        // ConFirst guide step 7 is Pro Summary; Con Summary (5) is
        // over by then, and Pro Rebuttal (2) attacked the Con row.
        let row = make_row(&[(1, "Con claim"), (2, "Pro attack")], &[]);
        let props =
            row.cell_propagations(Side::Con, SpeakingOrder::ConFirst, Some(CON_SUMMARY_STEP));
        assert!(props[5].unanswered);
        assert!(!props[7].unanswered, "Con Final Focus has not happened yet");
        assert!(!props[4].unanswered, "Pro Summary defends the other sheet");
    }

    #[test]
    fn blank_final_focus_after_opponent_summary_is_unanswered() {
        // Only Con Summary (5) attacked; Pro rebuttal/summary cells
        // are blank. By Con Final Focus, Pro Final Focus (6) is over.
        let row = make_row(&[(0, "Claim"), (5, "Con weighing")], &[]);
        let props = row.cell_propagations(
            Side::Pro,
            SpeakingOrder::ProFirst,
            Some(CON_FINAL_FOCUS_STEP),
        );
        assert!(props[6].unanswered);
    }

    #[test]
    fn extended_thread_spans_first_to_last_extended_visible_cell() {
        // ProFirst/Pro visible order: 0, 3, 4, 5, 6, 7.
        let row = make_row(&[], &[(4, Mark::Extended), (6, Mark::Extended)]);
        let props = row.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, None);
        assert_eq!(props[4].thread, ThreadPosition::Start);
        assert_eq!(
            props[5].thread,
            ThreadPosition::Middle,
            "the unmarked cell between two extensions is on the path"
        );
        assert_eq!(props[6].thread, ThreadPosition::End);
        assert!(
            props[0].thread == ThreadPosition::Outside
                && props[3].thread == ThreadPosition::Outside
                && props[7].thread == ThreadPosition::Outside
        );
    }

    #[test]
    fn extended_thread_stops_at_summary_when_final_focus_is_not_extended() {
        let row = make_row(&[], &[(4, Mark::Extended)]);
        let props = row.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, None);
        assert_eq!(props[4].thread, ThreadPosition::Single);
        assert_eq!(
            props[6].thread,
            ThreadPosition::Outside,
            "did not survive to Final Focus"
        );
        let none = make_row(&[], &[]);
        assert!(
            none.cell_propagations(Side::Pro, SpeakingOrder::ProFirst, None)
                .iter()
                .all(|p| p.thread == ThreadPosition::Outside)
        );
        // Column 2 (Pro Rebuttal) is hidden on the Pro sheet when Pro
        // speaks first, so its mark cannot start a thread there.
        let hidden = make_row(&[], &[(2, Mark::Extended)]);
        assert!(
            hidden
                .cell_propagations(Side::Pro, SpeakingOrder::ProFirst, None)
                .iter()
                .all(|p| p.thread == ThreadPosition::Outside)
        );
    }
}

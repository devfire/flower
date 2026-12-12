//! The flow sheet: one row per argument, one column per speech.

use crate::model::{Mark, SPEECH_COLS, Side, SpeakingOrder};
use crate::shorthand::{InsertCtx, TextTarget};
use crate::state::{RoundState, RowState, save};
use leptos::prelude::*;
/// Placeholder by the column's role on this sheet: a speech on its
/// speaker's own sheet is offense/defense, on the opponent's sheet it
/// is refutation. `order` distinguishes the 1st Rebuttal (the first
/// speaker's, seen only on the opponent's sheet) from the 2nd, which
/// is also frontlined on the speaker's own sheet. Hidden columns
/// (constructives on the opponent's sheet, 1st rebuttal on its own)
/// keep their role text; they never render.
fn placeholder_for(sheet: Side, col: usize, order: SpeakingOrder) -> &'static str {
    let on_own_sheet = SPEECH_COLS[col].side == sheet;
    match col {
        2 | 3 if on_own_sheet => "Frontline: answer their rebuttal attacks...",
        2 | 3 if SPEECH_COLS[col].side == order.first_speaker() => {
            "Turns, non-uniques, or defense against their contention..."
        }
        2 | 3 => "Attack their constructive case...",
        4 | 5 if on_own_sheet => "Extend contention + answer their rebuttal/summary...",
        4 | 5 => "Extend turns/defense + weigh against their case...",
        6 | 7 if on_own_sheet => "Voters: why our impact outweighs...",
        6 | 7 => "Why their argument fails / doesn't outweigh...",
        _ => "Contention claim, warrant & impact...",
    }
}
// Leptos component props are owned by design; `state` is cloned into
// the row closures rather than consumed once.
#[allow(clippy::needless_pass_by_value)]
#[component]
pub(crate) fn FlowSheet(
    state: RoundState,
    side: Side,
    speaking_order: Signal<SpeakingOrder>,
    current_col: Option<Signal<Option<usize>>>,
    guide_step: Option<Signal<usize>>,
    focus_mode: RwSignal<bool>,
    insert_ctx: Option<InsertCtx>,
    on_speech_click: Option<Callback<usize>>,
) -> impl IntoView {
    let rows = state.rows(side);
    let sheet_class = match side {
        Side::Pro => "sheet sheet-pro",
        Side::Con => "sheet sheet-con",
    };
    view! {
        <div class=sheet_class>
            <div class="flow-scroll">
                <div class="flow-grid" style=move || format!("grid-template-columns: minmax(8rem, 11rem) repeat({}, minmax(6.5rem, 1fr)) auto;", speaking_order.get().sheet_columns(side).len())>
                    <div class="fh fh-corner" style="grid-column: 1; grid-row: 1;">
                        {format!("{} arguments ↓", side.label())}
                        <span class="fh-sub">"one row = one argument"</span>
                    </div>
                    {(0..SPEECH_COLS.len()).map(|col| {
                        let sc = SPEECH_COLS[col];
                        // Canonical render + CSS grid placement (issue #26):
                        // a speaking-order flip only restyles these nodes,
                        // never remounts the textareas below them. Columns
                        // filtered out for this sheet stay mounted but
                        // hidden (see sheet_columns).
                        let grid_style = move || format!("grid-column: {}; grid-row: 1;", speaking_order.get().sheet_grid_column(side, col));
                        let has_arrow = move || speaking_order.get().sheet_position(side, col).is_some_and(|pos| pos > 0);
                        let is_hidden = move || speaking_order.get().sheet_position(side, col).is_none();
                        let is_now = move || current_col.is_some_and(|signal| signal.get() == Some(col));
                        let dim = move || {
                            focus_mode.get()
                                && current_col
                                    .is_some_and(|signal| matches!(signal.get(), Some(cur) if cur != col))
                        };
                        match on_speech_click {
                            Some(on_click) => view! {
                                <button type="button" class="fh fh-click" class:fh-pro=move || sc.side == Side::Pro class:fh-con=move || sc.side == Side::Con class:fh-now=is_now class:fh-dim=dim class:fh-hidden=is_hidden style=grid_style
                                    aria-current=move || is_now().then_some("step")
                                    title=format!("Go to {}", sc.full)
                                    on:click=move |_| on_click.run(col)>
                                    {move || has_arrow().then(|| view! { <span class="fh-arrow" aria-hidden="true">"➜"</span> })}
                                    {move || is_now().then(|| view! { <span class="fh-badge">"✏️ you are here"</span> })}
                                    <span class="fh-name">{sc.full}</span>
                                    <span class="fh-sub">{format!("{} min", sc.minutes)}</span>
                                </button>
                            }.into_any(),
                            None => view! {
                                <div class="fh" class:fh-pro=move || sc.side == Side::Pro class:fh-con=move || sc.side == Side::Con class:fh-now=is_now class:fh-dim=dim class:fh-hidden=is_hidden style=grid_style>
                                    {move || is_now().then(|| view! { <span class="fh-badge">"✏️ you are here"</span> })}
                                    <span class="fh-name">{sc.full}</span>
                                    <span class="fh-sub">{format!("{} min", sc.minutes)}</span>
                                </div>
                            }.into_any(),
                        }
                    }).collect_view()}

                    {let s = state.clone(); move || rows.get().into_iter().enumerate().map(|(idx, row)| {
                        view! { <FlowRow state=s.clone() side=side row=row row_index=idx + 1 speaking_order=speaking_order current_col=current_col guide_step=guide_step focus_mode=focus_mode insert_ctx=insert_ctx /> }
                    }).collect_view()}
                </div>
            </div>
            <button class="btn btn-main add-row no-print" on:click={let s = state.clone(); move |_| s.add_row(side)}>
                "➕ Add an argument row"
            </button>
            <p class="sheet-tip no-print">
                {match side {
                    Side::Pro => "Tip: start a new row each time Pro says “our next contention is…”. ",
                    Side::Con => "Tip: start a new row each time Con says “our next contention is…”. ",
                }}
            </p>
        </div>
    }
}

#[component]
fn FlowRow(
    state: RoundState,
    side: Side,
    row: RowState,
    row_index: usize,
    speaking_order: Signal<SpeakingOrder>,
    current_col: Option<Signal<Option<usize>>>,
    guide_step: Option<Signal<usize>>,
    focus_mode: RwSignal<bool>,
    insert_ctx: Option<InsertCtx>,
) -> impl IntoView {
    let row_id = row.id;
    let title_target = TextTarget::RowTitle { side, row_id };
    let title_id = insert_ctx.map(|_| title_target.id());
    // Inline delete confirmation, anchored to the ✕ below: the native
    // `window.confirm` dialog appears wherever the browser puts it,
    // far from the row the judge is looking at.
    let target = (side, row_id);
    let deleting_row = state.deleting_row;
    let confirming_delete = Memo::new(move |_| deleting_row.get() == Some(target));
    let close_confirm = move || {
        deleting_row.update(|open| {
            if *open == Some(target) {
                *open = None;
            }
        });
    };
    let keep_button = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| {
        let keep = confirming_delete.get().then(|| keep_button.get()).flatten();
        if let Some(button) = keep {
            let _ = button.focus();
        }
    });
    view! {
        <div class="fr-title" style=format!("grid-column: 1; grid-row: {};", row_index + 1)>
            <input type="text" id=title_id placeholder="Contention name…" aria-label=format!("{} argument {} title", side.label(), row_index)
                on:focus=move |_| if let Some(ctx) = insert_ctx { ctx.focus(title_target) }
                prop:value=move || row.title.get()
                on:input={let s = state.clone(); let r = row.clone(); move |ev| { r.title.set(event_target_value(&ev)); save(&s); }} />
            <div class="title-print" aria-hidden="true">{move || row.title.get()}</div>
        </div>
        <div class="row-del-wrap no-print" style=move || format!("grid-column: {}; grid-row: {};", speaking_order.get().sheet_columns(side).len() + 2, row_index + 1)
                on:keydown=move |ev| {
                    if ev.key() == "Escape" { close_confirm(); }
                }>
                <button class="row-del" class:row-del-armed=move || confirming_delete.get()
                    title="Delete this argument row" aria-label=format!("Delete {} argument {} row", side.label(), row_index)
                    aria-expanded=move || if confirming_delete.get() { "true" } else { "false" }
                    on:click=move |_| {
                        deleting_row.update(|open| *open = if *open == Some(target) { None } else { Some(target) });
                    }>"−"</button>
                {{let state = state.clone(); move || confirming_delete.get().then(|| {
                    let s = state.clone();
                    view! {
                        <div class="row-del-pop" role="alertdialog"
                            aria-label=format!("Confirm deleting {} argument {}", side.label(), row_index)>
                            <span class="row-del-q">"Delete this row?"</span>
                            <span class="row-del-actions">
                                <button class="row-del-confirm" on:click={let s = s.clone(); move |_| {
                                    close_confirm();
                                    s.remove_row(side, row_id);
                                }}>"Delete"</button>
                                <button class="row-del-keep" node_ref=keep_button
                                    on:click=move |_| close_confirm()>"Keep"</button>
                            </span>
                        </div>
                    }
                })}}
        </div>
        {let r = row.clone(); (0..SPEECH_COLS.len()).map(|col| {
            let cell = r.cells[col];
            let row = r.clone();
            let grid_style = move || format!("grid-column: {}; grid-row: {};", speaking_order.get().sheet_grid_column(side, col), row_index + 1);
            let has_arrow = move || speaking_order.get().sheet_position(side, col).is_some_and(|pos| pos > 0);
            let is_hidden = move || speaking_order.get().sheet_position(side, col).is_none();
            let is_now = move || current_col.is_some_and(|signal| signal.get() == Some(col));
            let dim = move || {
                focus_mode.get()
                    && current_col
                        .is_some_and(|signal| matches!(signal.get(), Some(cur) if cur != col))
            };
            let title_signal = row.title;
            let propagation = Signal::derive(move || {
                let step = guide_step.map(|s| s.get());
                row.tracked_data()
                    .cell_propagations(side, speaking_order.get(), step)
            });
            let cell_target = TextTarget::FlowCell { side, row_id, col };
            let cell_id = insert_ctx.map(|_| cell_target.id());
            view! {
                <div class="cell" class:cell-now=is_now class:cell-dim=dim class:cell-hidden=is_hidden style=grid_style
                    class:cell-dropped=move || cell.mark.get() == Mark::Dropped
                    class:cell-extended=move || cell.mark.get() == Mark::Extended
                    class:cell-key=move || cell.mark.get() == Mark::Key
                    class:cell-unanswered=move || propagation.get().get(col).is_some_and(|p| p.unanswered)
                    class:cell-thread=move || propagation.get().get(col).is_some_and(|p| p.thread.on_thread())
                    class:cell-thread-start=move || propagation.get().get(col).is_some_and(|p| p.thread.is_start())
                    class:cell-thread-end=move || propagation.get().get(col).is_some_and(|p| p.thread.is_end())>
                    {move || has_arrow().then(|| view! { <span class="cell-arrow" aria-hidden="true">"➜"</span> })}
                    <textarea rows="3" id=cell_id placeholder=move || placeholder_for(side, col, speaking_order.get()) aria-label=move || { let title = title_signal.get(); let title = title.trim(); if title.is_empty() { format!("{}, {} argument {}", SPEECH_COLS[col].full, side.label(), row_index) } else { format!("{}, {} argument {}: {}", SPEECH_COLS[col].full, side.label(), row_index, title) } }
                        prop:value=move || cell.text.get()
                        on:input={let s = state.clone(); move |ev| { cell.text.set(event_target_value(&ev)); save(&s); }}
                        on:focus=move |_| if let Some(ctx) = insert_ctx { ctx.focus(cell_target) }></textarea>
                    <div class="cell-print" aria-hidden="true">{move || cell.text.get()}</div>
                    {move || propagation.get().get(col).is_some_and(|p| p.unanswered).then(|| view! { <span class="unanswered-tag no-print">"⚠️ Unanswered?"</span> })}
                    <div class="cell-marks no-print">
                        {[(Mark::Dropped, "💤 dropped"), (Mark::Extended, "➜ extended"), (Mark::Key, "⭐ key")].into_iter().map(|(mark, label)| {
                            view! {
                                <button class="mark-btn"
                                    class:mark-on=move || cell.mark.get() == mark
                                    aria-pressed=move || if cell.mark.get() == mark { "true" } else { "false" }
                                    on:click={let s = state.clone(); move |_| {
                                        cell.mark.update(|m| *m = if *m == mark { Mark::None } else { mark });
                                        save(&s);
                                    }}>{label}</button>
                            }
                        }).collect_view()}
                    </div>
                    {move || {
                        let label = cell.mark.get().label();
                        if label.is_empty() { None } else { Some(view! { <span class="mark-print">{label}</span> }) }
                    }}
                </div>
            }
        }).collect_view()}
    }
}

#[cfg(test)]
mod tests {
    use super::placeholder_for;
    use crate::model::{Side, SpeakingOrder};

    #[test]
    #[allow(clippy::too_many_lines)]
    fn placeholder_follows_role_on_sheet() {
        let cases = [
            (
                Side::Pro,
                0,
                SpeakingOrder::ProFirst,
                "Contention claim, warrant & impact...",
            ),
            (
                Side::Con,
                1,
                SpeakingOrder::ConFirst,
                "Contention claim, warrant & impact...",
            ),
            (
                Side::Con,
                2,
                SpeakingOrder::ProFirst,
                "Turns, non-uniques, or defense against their contention...",
            ),
            (
                Side::Pro,
                3,
                SpeakingOrder::ConFirst,
                "Turns, non-uniques, or defense against their contention...",
            ),
            (
                Side::Pro,
                3,
                SpeakingOrder::ProFirst,
                "Attack their constructive case...",
            ),
            (
                Side::Con,
                2,
                SpeakingOrder::ConFirst,
                "Attack their constructive case...",
            ),
            (
                Side::Con,
                3,
                SpeakingOrder::ProFirst,
                "Frontline: answer their rebuttal attacks...",
            ),
            (
                Side::Pro,
                2,
                SpeakingOrder::ConFirst,
                "Frontline: answer their rebuttal attacks...",
            ),
            (
                Side::Pro,
                4,
                SpeakingOrder::ProFirst,
                "Extend contention + answer their rebuttal/summary...",
            ),
            (
                Side::Con,
                4,
                SpeakingOrder::ProFirst,
                "Extend turns/defense + weigh against their case...",
            ),
            (
                Side::Con,
                5,
                SpeakingOrder::ConFirst,
                "Extend contention + answer their rebuttal/summary...",
            ),
            (
                Side::Pro,
                5,
                SpeakingOrder::ConFirst,
                "Extend turns/defense + weigh against their case...",
            ),
            (
                Side::Pro,
                6,
                SpeakingOrder::ProFirst,
                "Voters: why our impact outweighs...",
            ),
            (
                Side::Con,
                6,
                SpeakingOrder::ProFirst,
                "Why their argument fails / doesn't outweigh...",
            ),
            (
                Side::Con,
                7,
                SpeakingOrder::ConFirst,
                "Voters: why our impact outweighs...",
            ),
            (
                Side::Pro,
                7,
                SpeakingOrder::ConFirst,
                "Why their argument fails / doesn't outweigh...",
            ),
        ];
        for (sheet, col, order, expected) in cases {
            assert_eq!(
                placeholder_for(sheet, col, order),
                expected,
                "{sheet:?} col {col} {order:?}"
            );
        }
    }
}

//! The flow sheet: one row per argument, one column per speech.

use crate::argument::{ItemTag, detect_tag, parse_at_reply, split_at_byte};
use crate::flow_helpers::{
    clear_replies_to, focus_item, item_number, next_visible_col, reply_in_next_column,
    reply_target_id, selection_units, toggle_item_mark,
};
use crate::model::{Mark, SPEECH_COLS, Side, SpeakingOrder};
use crate::shorthand::{InsertCtx, TextTarget, utf16_to_byte};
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
    // Hovered sub-point in this row: its reply link (and itself) tint.
    let highlighted_item = RwSignal::new(None::<u64>);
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
            let prop_row = row.clone();
            let propagation = Signal::derive(move || {
                let step = guide_step.map(|s| s.get());
                prop_row.tracked_data()
                    .cell_propagations(side, speaking_order.get(), step)
            });
            let cell_state = state.clone();
            view! {
                <div class="cell" class:cell-now=is_now class:cell-dim=dim class:cell-hidden=is_hidden style=grid_style
                    class:cell-dropped=move || cell.has_mark_tracked(Mark::Dropped)
                    class:cell-extended=move || cell.has_mark_tracked(Mark::Extended)
                    class:cell-key=move || cell.has_mark_tracked(Mark::Key)
                    class:cell-unanswered=move || propagation.get().get(col).is_some_and(|p| p.unanswered)
                    class:cell-thread=move || propagation.get().get(col).is_some_and(|p| p.thread.on_thread())
                    class:cell-thread-start=move || propagation.get().get(col).is_some_and(|p| p.thread.is_start())
                    class:cell-thread-end=move || propagation.get().get(col).is_some_and(|p| p.thread.is_end())>
                    {move || has_arrow().then(|| view! { <span class="cell-arrow" aria-hidden="true">"➜"</span> })}
                    <div class="items">
                    <For each=move || cell.items.get() key=|item| item.id let:item>
                    {
                        let item_id = item.id;
                        let cell_i = cell;
                        let row_i = row.clone();
                        let state_i = cell_state.clone();
                        let item_target = TextTarget::FlowCell { side, row_id, col, item_id };
                        let item_dom_id = insert_ctx.map(|_| item_target.id());
                        let tracked_index = move || cell_i.items.get().iter().position(|existing| existing.id == item_id).unwrap_or(0);
                        view! {
                            <div class="item"
                                class:item-linked=move || highlighted_item.get().is_some_and(|hl| hl == item_id || item.reply_to_id.get() == Some(hl))
                                class:item-dropped=move || item.mark.get() == Mark::Dropped
                                class:item-extended=move || item.mark.get() == Mark::Extended
                                class:item-key=move || item.mark.get() == Mark::Key
                                on:mouseenter=move |_| highlighted_item.set(Some(item_id))
                                on:mouseleave=move |_| {
                                    highlighted_item.update(|hl| {
                                        if *hl == Some(item_id) {
                                            *hl = None;
                                        }
                                    });
                                }>
                                <button type="button" class="item-num no-print"
                                    aria-label=move || format!("Tag for sub-point {} (number, turn, or weighing)", tracked_index() + 1)
                                    title="Tag: number / T turn / weighing (tap to cycle)"
                                    on:click={let it = item; move |_| {
                                        it.tag.update(|tag| {
                                            *tag = Some(tag.unwrap_or(ItemTag::Claim).cycle());
                                        });
                                    }}>{move || item.tag.get().map_or_else(|| format!("{}", tracked_index() + 1), |tag| tag.prefix(tracked_index() + 1))}</button>
                                <div class="item-main">
                                    <textarea rows="1" class="item-input" id=item_dom_id
                                        placeholder=move || if tracked_index() == 0 { placeholder_for(side, col, speaking_order.get()) } else { "" }
                                        aria-label=move || { let title = title_signal.get(); let title = title.trim(); let base = if title.is_empty() { format!("{}, {} argument {}", SPEECH_COLS[col].full, side.label(), row_index) } else { format!("{}, {} argument {}: {}", SPEECH_COLS[col].full, side.label(), row_index, title) }; format!("{base}, sub-point {}", tracked_index() + 1) }
                                        prop:value=move || item.text.get()
                                        on:input={let s = state_i.clone(); let r = row_i.clone(); move |ev| {
                                            let text = event_target_value(&ev);
                                            item.text.set(text.clone());
                                            if item.tag.get_untracked().is_none()
                                                && let Some(tag) = detect_tag(&text)
                                            {
                                                item.tag.set(Some(tag));
                                            }
                                            if let Some(number) = parse_at_reply(&text)
                                                && let Some(target_id) = reply_target_id(&r, speaking_order.get_untracked(), side, col, number)
                                                && item.reply_to_id.get_untracked() != Some(target_id)
                                            {
                                                item.reply_to_id.set(Some(target_id));
                                            }
                                            save(&s);
                                        }}
                                        on:focus=move |_| if let Some(ctx) = insert_ctx { ctx.focus(item_target) }
                                        on:keydown={let s = state_i.clone(); let r = row_i.clone(); move |ev| {
                                            let key = ev.key();
                                            if (ev.ctrl_key() || ev.meta_key()) && !ev.alt_key() {
                                                let mark = match key.to_ascii_lowercase().as_str() {
                                                    "d" => Some(Mark::Dropped),
                                                    "e" => Some(Mark::Extended),
                                                    "k" => Some(Mark::Key),
                                                    _ => None,
                                                };
                                                if let Some(mark) = mark {
                                                    ev.prevent_default();
                                                    toggle_item_mark(item, mark);
                                                    save(&s);
                                                    return;
                                                }
                                            }
                                            if key == "Enter" && !ev.shift_key() {
                                                ev.prevent_default();
                                                let text = item.text.get_untracked();
                                                let (start, _end) = selection_units(&ev);
                                                let (before, after) = split_at_byte(&text, utf16_to_byte(&text, start));
                                                let Some(new_item) = s.new_item_state(&after, Mark::None, detect_tag(&after), None) else {
                                                    return;
                                                };
                                                let new_id = new_item.id;
                                                item.text.set(before);
                                                cell_i.insert_after(item_id, new_item);
                                                save(&s);
                                                let dom_id = TextTarget::FlowCell { side, row_id, col, item_id: new_id }.id();
                                                focus_item(&dom_id, false);
                                                return;
                                            }
                                            if key == "Backspace" {
                                                let (start, end) = selection_units(&ev);
                                                if start == 0 && end == 0 && item.text.get_untracked().is_empty() {
                                                    ev.prevent_default();
                                                    let was_index = cell_i.index_of(item_id).unwrap_or(0);
                                                    if let Some(focus_id) = cell_i.remove(item_id) {
                                                        clear_replies_to(&r, item_id);
                                                        save(&s);
                                                        let dom_id = TextTarget::FlowCell { side, row_id, col, item_id: focus_id }.id();
                                                        focus_item(&dom_id, was_index > 0);
                                                    }
                                                }
                                            }
                                        }}></textarea>
                                    {let r = row_i.clone(); move || item.reply_to_id.get().map(|target_id| {
                                        let label = item_number(&r, target_id).map_or_else(|| "?".to_owned(), |n| n.to_string());
                                        view! {
                                            <span class="reply-chip-wrap no-print">
                                                <button type="button" class="reply-chip"
                                                    aria-label=format!("Reply to sub-point {label}; tap to unlink")
                                                    title="Answered sub-point; tap to unlink"
                                                    on:mouseenter=move |_| highlighted_item.set(Some(target_id))
                                                    on:mouseleave=move |_| highlighted_item.set(None)
                                                    on:click={let it = item; move |_| it.reply_to_id.set(None)}>{format!("↳ #{label} ✕")}</button>
                                            </span>
                                        }
                                    })}
                                    <div class="item-print" aria-hidden="true">{move || {
                                        let text = item.text.get();
                                        let mark = item.mark.get().label();
                                        if text.trim().is_empty() && mark.is_empty() {
                                            String::new()
                                        } else if mark.is_empty() {
                                            format!("{}. {}", tracked_index() + 1, text)
                                        } else {
                                            format!("{}. {} [{}]", tracked_index() + 1, text, mark)
                                        }
                                    }}</div>
                                </div>
                                <div class="item-tools no-print">
                                    <div class="item-tools-group">
                                        {[(Mark::Dropped, "💤", "dropped"), (Mark::Extended, "→", "extended"), (Mark::Key, "⭐", "key")].into_iter().map(|(mark, icon, word)| {
                                            view! {
                                                <button type="button" class="item-tool"
                                                    class:item-tool-on=move || item.mark.get() == mark
                                                    aria-pressed=move || if item.mark.get() == mark { "true" } else { "false" }
                                                    aria-label=move || format!("Mark sub-point {} as {word}", tracked_index() + 1)
                                                    title=format!("{word} (Ctrl+D/E/K)")
                                                    on:click={let s = state_i.clone(); let it = item; move |_| { toggle_item_mark(it, mark); save(&s); }}>{icon}<span class="item-tool-label">{word}</span></button>
                                            }
                                        }).collect_view()}
                                    </div>
                                    <div class="item-tools-group item-tools-right">
                                        {let r = row_i.clone(); let s = state_i.clone(); move || {
                                            next_visible_col(speaking_order.get(), side, col)
                                                .filter(|_| !item.text.get().trim().is_empty())
                                                .map(|_| view! {
                                                    <button type="button" class="item-tool reply-tool"
                                                        aria-label=move || format!("Reply to sub-point {} in the next speech", tracked_index() + 1)
                                                        title="↳ Reply: start the answer in the next speech, linked to this sub-point"
                                                        on:click={let r = r.clone(); let s = s.clone(); move |_| reply_in_next_column(&s, &r, side, col, item_id, speaking_order.get_untracked())}>"↳"<span class="item-tool-label">reply</span></button>
                                                })
                                        }}
                                        <button type="button" class="item-tool item-tool-delete"
                                            disabled=move || cell_i.items.get().len() <= 1
                                            aria-label=move || format!("Remove sub-point {}", tracked_index() + 1)
                                            title="Remove this sub-point (or Backspace on empty)"
                                            on:click={let s = state_i.clone(); let r = row_i.clone(); move |_| {
                                                let was_index = cell_i.index_of(item_id).unwrap_or(0);
                                                if let Some(focus_id) = cell_i.remove(item_id) {
                                                    clear_replies_to(&r, item_id);
                                                    save(&s);
                                                    let dom_id = TextTarget::FlowCell { side, row_id, col, item_id: focus_id }.id();
                                                    focus_item(&dom_id, was_index > 0);
                                                }
                                            }}>"✕"</button>
                                    </div>
                                </div>
                            </div>
                        }
                    }
                    </For>
                    </div>
                    {move || propagation.get().get(col).is_some_and(|p| p.unanswered).then(|| view! { <span class="unanswered-tag no-print">"⚠️ Unanswered?"</span> })}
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

//! Ballot helpers: dropped-argument hints for the decision section.

use crate::markdown::{plain_text, render_markdown};
use crate::model::{DroppedArgument, Side};
use crate::openrouter::{self, ApiKey, FeedbackKind, Summary};
use crate::state::{RoundState, copy_text, print_page, save};
use leptos::prelude::*;
use leptos::task::spawn_local;
/// Clipboard text for the decision-summary button: raw plain text,
/// never Markdown — markup typed into the topic/ballot fields
/// (e.g. `**bold**`, `# heading`) is stripped before copying.
pub(crate) fn decision_text(state: &RoundState) -> String {
    plain_text(&state.snapshot().decision_text())
}

fn dropped_hint(d: &DroppedArgument) -> String {
    let mut hint = if d.explicit {
        format!(
            "💤 {}'s “{}” — you marked this dropped; no {} answer counts against it.",
            d.owner.label(),
            d.name,
            d.answerer.label()
        )
    } else {
        format!(
            "💤 {}'s “{}” got no {} answer in any speech so far",
            d.owner.label(),
            d.name,
            d.answerer.label()
        )
    };
    if d.extended {
        hint.push_str(" ➜ It was extended — that can decide the round.");
    } else if !d.explicit {
        hint.push_str(" — if it was extended, it may decide the round.");
    }
    if d.key {
        hint.push_str(" ⭐ You starred it as key.");
    }
    hint
}

#[component]
pub(crate) fn DroppedHints(state: RoundState, step: RwSignal<usize>) -> impl IntoView {
    // Memo over only the real inputs (speaking order, row cells,
    // guide step): typing in the topic, notes, or RFD boxes never
    // re-derives hints, and the `Eq` hint list suppresses the downstream
    // DOM rebuild whenever the computed hints are unchanged.
    let hints = Memo::new(move |_| {
        state
            .dropped_arguments_tracked(step.get())
            .iter()
            .map(dropped_hint)
            .collect::<Vec<String>>()
    });
    move || {
        let hints = hints.get();
        if hints.is_empty() {
            view! { <p class="dropped-none">"✨ No clearly dropped arguments spotted yet — check for blank answer boxes on each row."</p> }.into_any()
        } else {
            view! {
                <div class="dropped-box">
                    <p class="dropped-title">"🔎 Arguments that look dropped (blank answer box or 💤 mark):"</p>
                    <ul>{hints.into_iter().map(|h| view! { <li>{h}</li> }).collect_view()}</ul>
                </div>
            }.into_any()
        }
    }
}

/// Monotonic token identifying one in-flight AI summary request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "pass this token to AiSummaryState::finish so stale completions are ignored"]
pub(crate) struct SummaryRequest(u64);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum AiSummaryPhase {
    #[default]
    Idle,
    Busy,
    Ready(Summary),
}

/// Lifecycle of the ballot's AI summary panel.
///
/// Lifting this state into `App` and advancing `generation` on every
/// round replacement or `OpenRouter` disconnect guarantees two things:
/// 1. The previous round's summary never stays visible on a new round.
/// 2. An in-flight `openrouter::summarize` future whose token no longer
///    matches is discarded instead of overwriting the new round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AiSummaryState {
    generation: u64,
    phase: AiSummaryPhase,
}

impl AiSummaryState {
    /// Start a new summary request, clearing any previous result and
    /// returning a token that must still match when the request settles.
    pub(crate) fn start(&mut self) -> SummaryRequest {
        self.generation = self.generation.wrapping_add(1);
        self.phase = AiSummaryPhase::Busy;
        SummaryRequest(self.generation)
    }

    /// Whether `request` is still the active in-flight request.
    #[must_use]
    pub(crate) fn is_current(&self, request: SummaryRequest) -> bool {
        self.generation == request.0 && matches!(self.phase, AiSummaryPhase::Busy)
    }

    /// Record the result of `request` if it is still the active in-flight
    /// request. Returns `true` when applied, `false` when discarded as stale.
    pub(crate) fn finish(&mut self, request: SummaryRequest, summary: Summary) -> bool {
        if !self.is_current(request) {
            return false;
        }
        self.phase = AiSummaryPhase::Ready(summary);
        true
    }

    /// Clear any displayed summary, clear busy state, and invalidate any
    /// in-flight request so its late completion is ignored.
    pub(crate) fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.phase = AiSummaryPhase::Idle;
    }

    #[must_use]
    pub(crate) fn is_busy(&self) -> bool {
        matches!(self.phase, AiSummaryPhase::Busy)
    }

    #[must_use]
    pub(crate) fn summary(&self) -> Option<&Summary> {
        match &self.phase {
            AiSummaryPhase::Ready(summary) => Some(summary),
            AiSummaryPhase::Idle | AiSummaryPhase::Busy => None,
        }
    }
}

pub(crate) struct BallotProps {
    pub(crate) state: RoundState,
    pub(crate) step: RwSignal<usize>,
    pub(crate) copy_feedback: RwSignal<Option<&'static str>>,
    pub(crate) openrouter_key: RwSignal<Option<ApiKey>>,
    pub(crate) ai_summary: RwSignal<AiSummaryState>,
}

fn ai_summary_button(
    state: RoundState,
    openrouter_key: RwSignal<Option<ApiKey>>,
    ai_summary: RwSignal<AiSummaryState>,
) -> impl IntoView {
    let st_click = state;
    view! {
            <button class="btn btn-soft" aria-describedby="ai-summary-note" disabled=move || ai_summary.with(AiSummaryState::is_busy) || openrouter_key.get().is_none()
                on:click=move |_| {
                    let Some(key) = openrouter_key.get_untracked() else { return };
                    let round = st_click.snapshot();
                    let Some(request) = ai_summary.try_update(AiSummaryState::start) else { return };
                    spawn_local(async move {
                        let summary = openrouter::summarize(&key, &round).await;
                        if ai_summary.with_untracked(|slot| slot.is_current(request)) {
                            ai_summary.update(|slot| {
                                slot.finish(request, summary);
                            });
                        }
                    });
                }>
                {move || if ai_summary.with(AiSummaryState::is_busy) { "✨ Asking OpenRouter…" } else { "✨ AI summary of this round" }}
            </button>
    }
}

fn feedback_text(summary: &Summary, kind: Option<FeedbackKind>) -> String {
    let mut text = String::new();
    for (section_kind, result) in summary {
        if kind.is_some_and(|target| target != *section_kind) {
            continue;
        }
        if let Ok(markdown) = result {
            let section = plain_text(markdown);
            // The RFD heading is display-only: copied RFD text goes into
            // Tabroom's dedicated RFD box, which needs no heading.
            let section = match *section_kind {
                FeedbackKind::Rfd => section
                    .strip_prefix("Reason for decision\n")
                    .unwrap_or(&section)
                    .to_owned(),
                FeedbackKind::Pro | FeedbackKind::Con => section,
            };
            if text.is_empty() {
                text = section;
            } else {
                text.push_str("\n\n");
                text.push_str(&section);
            }
        }
    }
    text
}

fn feedback_copy_button(
    ai_summary: RwSignal<AiSummaryState>,
    kind: Option<FeedbackKind>,
    status: RwSignal<Option<&'static str>>,
) -> impl IntoView {
    let (label, copied) = match kind {
        Some(FeedbackKind::Rfd) => ("Copy RFD", "RFD copied"),
        Some(FeedbackKind::Pro) => ("Copy Pro feedback", "Pro feedback copied"),
        Some(FeedbackKind::Con) => ("Copy Con feedback", "Con feedback copied"),
        None => ("Copy all", "All copied"),
    };
    view! {
        <button class="btn btn-soft" on:click=move |_| {
            let Some(text) = ai_summary.with_untracked(|slot| slot.summary().map(|s| feedback_text(s, kind))) else { return };
            spawn_local(async move {
                status.set(Some(if copy_text(&text).await { copied } else { "Copy failed — clipboard blocked by the browser" }));
            });
        }>{label}</button>
    }
}

fn ai_summary_output(
    openrouter_key: RwSignal<Option<ApiKey>>,
    copy_feedback: RwSignal<Option<&'static str>>,
    ai_summary: RwSignal<AiSummaryState>,
) -> impl IntoView {
    view! {
        <div class="ai-summary no-print">
            {move || if openrouter_key.get().is_none() {
                view! { <span class="ai-hint" id="ai-summary-note">"Connect to OpenRouter at the top of the page. Each summary uses three requests on your account: one for your Reason for Decision, one per team."</span> }.into_any()
            } else {
                view! { <span class="ai-hint" id="ai-summary-note">"Sends the full flow to OpenRouter three times: once for your Reason for Decision and once for each team. All three requests can use credits."</span> }.into_any()
            }}
            {move || ai_summary.with(|slot| slot.summary().map(|summary| {
                let sections = summary.iter().map(|(kind, result)| match result {
                    Ok(text) => view! {
                        <div class="ai-summary-box">
                            <div class="ai-summary-body" inner_html=render_markdown(text)></div>
                            <div class="ballot-actions">
                                {feedback_copy_button(ai_summary, Some(*kind), copy_feedback)}
                            </div>
                        </div>
                    }.into_any(),
                    Err(error) => view! {
                        <p class="ai-error" role="alert">{format!("{}: {error}", kind.heading())}</p>
                    }.into_any(),
                }).collect_view();
                let both = summary.iter().all(|(_, result)| result.is_ok());
                view! {
                    {sections}
                    {both.then(|| feedback_copy_button(ai_summary, None, copy_feedback))}
                }
            }))}
        </div>
    }
}

pub(crate) fn ballot_card(props: BallotProps) -> impl IntoView {
    let BallotProps {
        state,
        step,
        copy_feedback,
        openrouter_key,
        ai_summary,
    } = props;
    let st_export = state.clone();
    view! {
            <section class="card ballot-card">
                <h2>"3 · Your decision" </h2>
                <p class="ballot-intro">"No perfect flow required. Ask three questions:"</p>
                <ol class="ballot-qs">
                    <li>"Which arguments were " <b>"answered the least"</b> " (💤 dropped or weakly answered)?"</li>
                    <li>"Which side " <b>"extended"</b> " ➜ their arguments into Summary & Final Focus?"</li>
                    <li>"In Final Focus, who gave the better " <b>"weighing"</b> " ⚖️ — bigger, sooner, or more likely impact?"</li>
                </ol>
                <DroppedHints state=state.clone() step=step />
                <div class="winner-row no-print">
                    <span>"I vote for:"</span>
                    <button class="btn winner-btn btn-pro" class:winner-on=move || state.winner.get() == Some(Side::Pro) aria-pressed=move || if state.winner.get() == Some(Side::Pro) { "true" } else { "false" }
                        on:click={let s = state.clone(); move |_| { s.winner.set(Some(Side::Pro)); save(&s); }}>"Pro"</button>
                    <button class="btn winner-btn btn-con" class:winner-on=move || state.winner.get() == Some(Side::Con) aria-pressed=move || if state.winner.get() == Some(Side::Con) { "true" } else { "false" }
                        on:click={let s = state.clone(); move |_| { s.winner.set(Some(Side::Con)); save(&s); }}>"Con"</button>
                </div>
                <p class="winner-print">{move || match state.winner.get() {
                    None => "Winner: __________".to_string(),
                    Some(w) => format!("Winner: {}", w.label()),
                }}</p>
                <label class="field">
                    <span>"Reason for decision (say it in plain words — debaters learn from this!) 🗣️"</span>
                    <textarea class="big-notes" rows="4" aria-label="Reason for decision"
                        placeholder="“I voted ___ because the ___ argument was dropped / extended / weighed better when…”"
                        prop:value=move || state.rfd.get()
                        on:input={let s = state.clone(); move |ev| { s.rfd.set(event_target_value(&ev)); save(&s); }}></textarea>
                    <div class="notes-print" aria-hidden="true">{move || state.rfd.get()}</div>
                </label>
                <div class="ballot-actions no-print">
                    <button class="btn btn-soft" on:click=move |_| {
                        let text = decision_text(&st_export);
                        spawn_local(async move {
                            copy_feedback.set(Some(if copy_text(&text).await {
                                "Copied ✓"
                            } else {
                                "⚠️ Copy failed — clipboard blocked by the browser"
                            }));
                        });
                    }>"📋 Copy decision summary"</button>
                    <span class="copy-feedback" role="status" aria-live="polite">{move || copy_feedback.get().unwrap_or("")}</span>
                    <button class="btn btn-soft" on:click=move |_| print_page()>"🖨️ Print flow + ballot"</button>
                    {ai_summary_button(state.clone(), openrouter_key, ai_summary)}
                </div>
                {ai_summary_output(openrouter_key, copy_feedback, ai_summary)}
            </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RoundData;

    #[test]
    fn section_copy_uses_response_boundaries_and_rfd_copy_drops_its_heading() {
        let summary = [
            (
                FeedbackKind::Rfd,
                Ok("## Reason for decision\n\nPro won on weighing.".into()),
            ),
            (
                FeedbackKind::Pro,
                Ok("## For Pro\n\n**Extend**\n\n## For Con\n\nRebuttal".into()),
            ),
            (FeedbackKind::Con, Ok("## For Con\n\nWeigh `costs`".into())),
        ];
        assert_eq!(
            feedback_text(&summary, Some(FeedbackKind::Rfd)),
            "Pro won on weighing."
        );
        assert_eq!(
            feedback_text(&summary, Some(FeedbackKind::Pro)),
            "For Pro\nExtend\nFor Con\nRebuttal"
        );
        assert_eq!(
            feedback_text(&summary, Some(FeedbackKind::Con)),
            "For Con\nWeigh costs"
        );
        assert_eq!(
            feedback_text(&summary, None),
            "Pro won on weighing.\n\nFor Pro\nExtend\nFor Con\nRebuttal\n\nFor Con\nWeigh costs"
        );
    }

    #[test]
    fn copied_decision_text_is_plain_not_markdown() {
        let data = RoundData {
            topic: "**Bold** topic".to_owned(),
            rfd: "**Verdict**\n\n# Reason\n\nPro dropped **hard** on `- warming`".to_owned(),
            ..RoundData::default()
        };
        let state = RoundState::from_data(data);
        let text = decision_text(&state);
        assert!(!text.contains("**"), "{text}");
        assert!(!text.contains('#'), "{text}");
        assert!(!text.contains('`'), "{text}");
        assert!(text.contains("Bold topic"), "{text}");
        assert!(text.contains("Reason"), "{text}");
        assert!(text.contains("Pro dropped hard on - warming"), "{text}");
        assert!(text.contains("Winner:"), "{text}");
    }

    fn sample_summary(label: &str) -> Summary {
        [
            (FeedbackKind::Rfd, Ok(format!("RFD {label}"))),
            (FeedbackKind::Pro, Ok(format!("Pro {label}"))),
            (FeedbackKind::Con, Ok(format!("Con {label}"))),
        ]
    }

    #[test]
    fn reset_clears_previous_round_summary() {
        let mut slot = AiSummaryState::default();
        let req = slot.start();
        assert!(slot.is_busy());
        assert!(slot.summary().is_none());
        assert!(slot.finish(req, sample_summary("round 1")));
        assert!(!slot.is_busy());
        assert_eq!(slot.summary(), Some(&sample_summary("round 1")));

        slot.reset();
        assert!(!slot.is_busy());
        assert!(slot.summary().is_none());
    }

    #[test]
    fn stale_in_flight_completion_after_reset_is_ignored() {
        let mut slot = AiSummaryState::default();
        let stale_req = slot.start();
        assert!(slot.is_busy());
        assert!(slot.is_current(stale_req));

        // Judge starts a new round or disconnects OpenRouter while request is in flight.
        slot.reset();
        assert!(!slot.is_busy());
        assert!(!slot.is_current(stale_req));

        // Late completion from the previous round must not populate the new ballot.
        assert!(!slot.finish(stale_req, sample_summary("stale round")));
        assert!(!slot.is_busy());
        assert!(slot.summary().is_none());
    }

    #[test]
    fn stale_completion_does_not_overwrite_newer_in_flight_request() {
        let mut slot = AiSummaryState::default();
        let first_req = slot.start();
        slot.reset();
        let second_req = slot.start();

        // First request resolves while second request is still in flight.
        assert!(!slot.finish(first_req, sample_summary("round 1")));
        assert!(slot.is_busy());
        assert!(slot.summary().is_none());

        // Second request resolves and populates the ballot.
        assert!(slot.finish(second_req, sample_summary("round 2")));
        assert!(!slot.is_busy());
        assert_eq!(slot.summary(), Some(&sample_summary("round 2")));
    }
}

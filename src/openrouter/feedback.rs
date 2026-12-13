//! Independent sections of the same round: a Reason for Decision draft
//! for the ballot's RFD box, plus one critique per team.

use futures_util::future::join;
use serde::Deserialize;
use serde_json::Value;

use super::{ApiKey, CHAT_TIMEOUT_MS, CHAT_URL, post_json, summary_prompt};
use crate::model::{RoundData, Side};

const SUMMARY_MODEL: &str = "openai/gpt-6-luna";

#[derive(Deserialize)]
struct ChatReply {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
}

/// Which kind of AI feedback a section is. `Rfd` is not a team: it is
/// the judge's Reason for Decision, drafted for the ballot's dedicated
/// RFD box (Tabroom has one alongside the per-team feedback).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FeedbackKind {
    Rfd,
    Pro,
    Con,
}

impl FeedbackKind {
    /// Heading prefixed to the section's Markdown and shown above it.
    #[must_use]
    pub const fn heading(self) -> &'static str {
        match self {
            Self::Rfd => "Reason for decision",
            Self::Pro => "For Pro",
            Self::Con => "For Con",
        }
    }
}

/// Independent results in display order (RFD first), including failures.
pub type Summary = [(FeedbackKind, Result<String, String>); 3];

pub async fn summarize(key: &ApiKey, round: &RoundData) -> Summary {
    generate(&summary_prompt(round), async |body| {
        post_json(CHAT_URL, Some(key), body, CHAT_TIMEOUT_MS).await
    })
    .await
}

fn team_prompt(side: Side, round: &str) -> String {
    format!(
        include_str!("../../prompts/summary.md"),
        side = side.label(),
        round = round,
    )
}

async fn generate(round: &str, send: impl AsyncFn(&Value) -> Result<String, String>) -> Summary {
    let critique = async |kind: FeedbackKind| {
        let prompt = match kind {
            FeedbackKind::Rfd => format!(include_str!("../../prompts/rfd.md"), round = round),
            FeedbackKind::Pro => team_prompt(Side::Pro, round),
            FeedbackKind::Con => team_prompt(Side::Con, round),
        };
        let body = serde_json::json!({
            "model": SUMMARY_MODEL,
            "messages": [{"role": "user", "content": prompt}],
        });
        let text = send(&body).await?;
        let reply: ChatReply = serde_json::from_str(&text)
            .map_err(|_| "OpenRouter sent an unreadable reply — try again.".to_owned())?;
        reply
            .choices
            .into_iter()
            .next()
            .and_then(|choice| choice.message.content)
            .filter(|content| !content.trim().is_empty())
            .map(|content| format!("## {}\n\n{}", kind.heading(), content.trim()))
            .ok_or_else(|| "OpenRouter returned empty feedback — try again.".to_owned())
    };

    let ((rfd, pro), con) = join(
        join(critique(FeedbackKind::Rfd), critique(FeedbackKind::Pro)),
        critique(FeedbackKind::Con),
    )
    .await;
    [
        (FeedbackKind::Rfd, rfd),
        (FeedbackKind::Pro, pro),
        (FeedbackKind::Con, con),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use std::cell::Cell;

    #[test]
    fn each_section_gets_the_full_flow_without_reinterpreting_notes_as_placeholders() {
        let mut round = RoundData::sample();
        round.notes = "Keep {side} and {round} literal".to_owned();
        let flow = summary_prompt(&round);
        let result = generate(&flow, async |body| {
            let prompt = body["messages"][0]["content"].as_str().unwrap_or_default();
            let (instructions, _) = prompt.split_once(&flow).unwrap_or_default();
            let feedback = if instructions.contains("Reason for Decision") {
                "Pro won because oceans were extended."
            } else if instructions.contains(" Pro ") {
                "Extend oceans."
            } else if instructions.contains(" Con ") {
                "Weigh costs."
            } else {
                panic!("missing kind or full flow");
            };
            Ok(serde_json::json!({"choices":[{"message":{"content":feedback}}]}).to_string())
        })
        .now_or_never();
        assert_eq!(
            result,
            Some([
                (
                    FeedbackKind::Rfd,
                    Ok("## Reason for decision\n\nPro won because oceans were extended.".into()),
                ),
                (FeedbackKind::Pro, Ok("## For Pro\n\nExtend oceans.".into())),
                (FeedbackKind::Con, Ok("## For Con\n\nWeigh costs.".into())),
            ])
        );
    }

    #[test]
    fn a_pending_request_does_not_block_the_other_team() {
        let calls = Cell::new(0);
        let result = generate("flow", async |_| {
            calls.set(calls.get() + 1);
            std::future::pending().await
        })
        .now_or_never();
        assert_eq!(result, None);
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn a_failed_request_does_not_replace_the_other_critique_with_an_error() {
        let result = generate("flow", async |body| {
            if body["messages"][0]["content"]
                .as_str()
                .unwrap_or_default()
                .contains(" Pro ")
            {
                Err("No credits".into())
            } else {
                Ok(r#"{"choices":[{"message":{"content":"Weigh costs."}}]}"#.into())
            }
        })
        .now_or_never();
        assert_eq!(
            result,
            Some([
                (
                    FeedbackKind::Rfd,
                    Ok("## Reason for decision\n\nWeigh costs.".into()),
                ),
                (FeedbackKind::Pro, Err("No credits".into())),
                (FeedbackKind::Con, Ok("## For Con\n\nWeigh costs.".into())),
            ])
        );
    }
}

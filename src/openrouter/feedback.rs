//! Independent critiques of the same round, one per team.

use futures_util::future::join;
use serde::Deserialize;
use serde_json::Value;

use super::{ApiKey, CHAT_URL, post_json, summary_prompt};
use crate::model::{RoundData, Side};

const SUMMARY_MODEL: &str = "openai/gpt-6.2-sol";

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

/// Independent results in ballot order, including any per-team failures.
pub type Summary = [(Side, Result<String, String>); 2];

pub async fn summarize(key: &ApiKey, round: &RoundData) -> Summary {
    generate(&summary_prompt(round), async |body| {
        post_json(CHAT_URL, Some(key), body).await
    })
    .await
}

async fn generate(round: &str, send: impl AsyncFn(&Value) -> Result<String, String>) -> Summary {
    let critique = async |side: Side| {
        let prompt = format!(
            include_str!("../../prompts/summary.md"),
            side = side.label(),
            round = round,
        );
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
            .map(|content| format!("## For {}\n\n{}", side.label(), content.trim()))
            .ok_or_else(|| "OpenRouter returned empty feedback — try again.".to_owned())
    };

    let (pro, con) = join(critique(Side::Pro), critique(Side::Con)).await;
    [(Side::Pro, pro), (Side::Con, con)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use std::cell::Cell;

    #[test]
    fn each_team_gets_the_full_flow_without_reinterpreting_notes_as_placeholders() {
        let mut round = RoundData::sample();
        round.notes = "Keep {side} and {round} literal".to_owned();
        let flow = summary_prompt(&round);
        let result = generate(&flow, async |body| {
            let prompt = body["messages"][0]["content"].as_str().unwrap_or_default();
            let (instructions, _) = prompt.split_once(&flow).unwrap_or_default();
            let feedback = if instructions.contains(" Pro ") {
                "Extend oceans."
            } else if instructions.contains(" Con ") {
                "Weigh costs."
            } else {
                panic!("missing side or full flow");
            };
            Ok(serde_json::json!({"choices":[{"message":{"content":feedback}}]}).to_string())
        })
        .now_or_never();
        assert_eq!(
            result,
            Some([
                (Side::Pro, Ok("## For Pro\n\nExtend oceans.".into())),
                (Side::Con, Ok("## For Con\n\nWeigh costs.".into())),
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
        assert_eq!(calls.get(), 2);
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
                (Side::Pro, Err("No credits".into())),
                (Side::Con, Ok("## For Con\n\nWeigh costs.".into())),
            ])
        );
    }
}

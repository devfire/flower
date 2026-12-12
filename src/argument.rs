//! Discrete sub-points ("mini-blocks") inside a flow cell: one contention
//! often draws several separate attacks, each with its own survival path,
//! so a cell holds an ordered list of items instead of one blob of text.

use crate::model::Mark;
use serde::{Deserialize, Serialize};

/// What kind of sub-point this is, shown as the chip prefix instead of a
/// plain number. Optional and cosmetic: the text is what matters.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ItemTag {
    Claim,
    Response,
    Turn,
    Weighing,
}

impl ItemTag {
    /// Chip prefix for this tag; Claim/Response keep the plain number.
    #[must_use]
    pub fn prefix(self, number: usize) -> String {
        match self {
            Self::Turn => "T".to_owned(),
            Self::Weighing => "⚖".to_owned(),
            Self::Claim | Self::Response => format!("{number}"),
        }
    }

    /// Next tag when the chip is tapped: number -> turn -> weighing -> number.
    #[must_use]
    pub fn cycle(self) -> Self {
        match self {
            Self::Claim | Self::Response => Self::Turn,
            Self::Turn => Self::Weighing,
            Self::Weighing => Self::Claim,
        }
    }
}

/// Case-insensitive ASCII prefix match without allocating a lowercased copy.
fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Tag implied by how the text starts ("Turn: …", "T: …", "⚖️ …"), so a
/// judge typing fast gets the chip for free. An explicit chip tap wins.
#[must_use]
pub fn detect_tag(text: &str) -> Option<ItemTag> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('⚖') || starts_with_ignore_ascii_case(trimmed, "weigh") {
        Some(ItemTag::Weighing)
    } else if starts_with_ignore_ascii_case(trimmed, "turn")
        || starts_with_ignore_ascii_case(trimmed, "t:")
    {
        Some(ItemTag::Turn)
    } else {
        None
    }
}

/// The "@2" reply shorthand: the number after an @ at the start of the
/// text or after whitespace. Returns the 1-based sub-point number in the
/// previous column of the same row. Not an email/handle: the @ must
/// follow whitespace (or the start) and be followed by digits.
#[must_use]
pub fn parse_at_reply(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@'
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
            && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
        {
            let mut value: usize = 0;
            let mut j = i + 1;
            while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                value = value
                    .checked_mul(10)?
                    .checked_add(usize::from(bytes[j] - b'0'))?;
                j += 1;
            }
            return (value > 0).then_some(value);
        }
        i += 1;
    }
    None
}

/// Split text at byte (floored to a char boundary): Enter in the
/// middle of a sub-point starts the next sub-point with the remainder.
#[must_use]
pub fn split_at_byte(text: &str, byte: usize) -> (String, String) {
    let at = text.floor_char_boundary(byte);
    let (before, after) = text.split_at(at);
    (before.to_owned(), after.to_owned())
}

/// One mini-block inside a speech cell.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ArgumentItem {
    /// Stable within the round; 0 means "not yet assigned" (legacy saves
    /// materialise one item per cell and normalisation assigns the id).
    pub id: u64,
    pub text: String,
    /// Per-item status, replacing the old whole-cell mark.
    pub mark: Mark,
    pub tag: Option<ItemTag>,
    /// Id of the item in an earlier column of the same row this answers.
    pub reply_to_id: Option<u64>,
}

impl ArgumentItem {
    #[must_use]
    pub fn new(id: u64, text: &str) -> Self {
        Self {
            id,
            text: text.to_owned(),
            mark: Mark::None,
            tag: detect_tag(text),
            reply_to_id: None,
        }
    }

    /// True when nothing a judge typed or marked is lost by dropping this
    /// item (the trailing empty sub-point after Enter, before typing).
    #[must_use]
    pub fn is_placeholder(&self) -> bool {
        self.text.trim().is_empty()
            && self.mark == Mark::None
            && self.tag.is_none()
            && self.reply_to_id.is_none()
    }
}

impl Default for ArgumentItem {
    fn default() -> Self {
        Self {
            id: 0,
            text: String::new(),
            mark: Mark::None,
            tag: None,
            reply_to_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_tag_reads_common_prefixes_only_at_the_start() {
        assert_eq!(detect_tag("Turn: deterrence holds"), Some(ItemTag::Turn));
        assert_eq!(detect_tag("t: no link"), Some(ItemTag::Turn));
        assert_eq!(detect_tag("⚖️ FF: outweighs"), Some(ItemTag::Weighing));
        assert_eq!(
            detect_tag("Weighing: the impact is bigger"),
            Some(ItemTag::Weighing)
        );
        assert_eq!(detect_tag("No brinkmanship link"), None);
        assert_eq!(detect_tag("Terry said turn the page"), None);
        assert_eq!(detect_tag("é"), None);
        assert_eq!(detect_tag("  T: uppercase"), Some(ItemTag::Turn));
    }

    #[test]
    fn at_reply_needs_at_after_whitespace() {
        assert_eq!(parse_at_reply("@2 answers deterrence"), Some(2));
        assert_eq!(parse_at_reply("↳ @10 done"), Some(10));
        assert_eq!(parse_at_reply("mail me@example.com"), None);
        assert_eq!(parse_at_reply("@0 nothing"), None);
        assert_eq!(parse_at_reply("plain text"), None);
    }

    #[test]
    fn split_at_byte_floors_to_a_char_boundary() {
        assert_eq!(
            split_at_byte("héllo", 2),
            ("h".to_owned(), "éllo".to_owned())
        );
        assert_eq!(split_at_byte("abc", 99), ("abc".to_owned(), String::new()));
        assert_eq!(split_at_byte("abc", 0), (String::new(), "abc".to_owned()));
    }

    #[test]
    fn legacy_item_json_loads_with_defaults() {
        let item: ArgumentItem =
            serde_json::from_str(r#"{"text":"kept","mark":"Key"}"#).unwrap_or_default();
        assert_eq!(item.text, "kept");
        assert_eq!(item.mark, Mark::Key);
        assert_eq!(item.id, 0);
        assert_eq!(item.reply_to_id, None);
    }

    #[test]
    fn legacy_cell_fallback_and_sync_agree() {
        use crate::model::{CellData, aggregate_mark};
        // Pre-sub-point cell: helpers read the legacy box.
        let legacy = CellData {
            text: "one box".to_owned(),
            mark: Mark::Extended,
            ..CellData::default()
        };
        assert_eq!(legacy.joined_text(), "one box");
        assert!(legacy.has_mark(Mark::Extended));
        assert!(!legacy.is_blank());
        let materialised = legacy.materialised_items();
        assert_eq!(materialised[0].text, "one box");
        assert_eq!(materialised[0].mark, Mark::Extended);
        // Items win once present, and the legacy fields sync from them.
        let mut key_item = ArgumentItem::new(9, "kill them");
        key_item.mark = Mark::Key;
        let mut drop_item = ArgumentItem::new(10, "gone");
        drop_item.mark = Mark::Dropped;
        let cell = CellData::from_items(vec![key_item, drop_item]);
        assert_eq!(cell.text, "kill them\ngone");
        assert_eq!(cell.mark, Mark::Key, "key wins the legacy aggregate");
        assert!(cell.has_mark(Mark::Dropped));
        assert_eq!(
            aggregate_mark([Mark::Dropped, Mark::Extended].into_iter()),
            Mark::Extended
        );
        assert_eq!(aggregate_mark([Mark::None].into_iter()), Mark::None);
    }

    #[test]
    fn placeholder_is_only_the_untouched_empty_item() {
        assert!(ArgumentItem::default().is_placeholder());
        let mut marked = ArgumentItem {
            mark: Mark::Dropped,
            ..ArgumentItem::default()
        };
        assert!(!marked.is_placeholder());
        marked.mark = Mark::Key;
        assert_eq!(marked.mark, Mark::Key);
    }
}

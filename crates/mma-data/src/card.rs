/// Parses the card number out of a numbered UFC title.
///
/// `"UFC 311"` and `"UFC 331: Van vs. Pantoja 2"` yield `Some(311)` and
/// `Some(331)`. Non-numbered titles such as `"UFC Fight Night"` or
/// `"UFC on ESPN 42"` yield `None`: only a title whose first token after
/// `"UFC "` is digits (optionally followed by punctuation) counts.
pub fn parse_card_number(title: &str) -> Option<u32> {
    let rest = title.strip_prefix("UFC ")?;
    let token = rest.split_whitespace().next()?;
    let digits_end = token
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(token.len());
    let (digits, tail) = token.split_at(digits_end);
    if tail.chars().any(char::is_alphanumeric) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::parse_card_number;

    #[test]
    fn extracts_numbered_cards() {
        assert_eq!(parse_card_number("UFC 311"), Some(311));
        assert_eq!(parse_card_number("UFC 1"), Some(1));
        assert_eq!(parse_card_number("UFC 331: Van vs. Pantoja 2"), Some(331));
        assert_eq!(parse_card_number("UFC 300: Pereira vs. Hill"), Some(300));
    }

    #[test]
    fn rejects_non_numbered_titles() {
        for title in [
            "UFC Fight Night",
            "UFC on ESPN 42",
            "UFC Fight Night: Smith vs Jones",
            "PFL 5",
            "UFC",
            "UFC 2B",
            "UFC :",
        ] {
            assert_eq!(parse_card_number(title), None, "{title}");
        }
    }
}

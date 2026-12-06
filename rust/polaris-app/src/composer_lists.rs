//! Lists in the composer: Shift+Enter on a "- item" line starts the next "- ".

#[derive(Debug, PartialEq, Eq)]
pub enum NewLine {
    /// Not in a list: a plain new line.
    Plain,
    /// Next line starts with this prefix (indent and marker), e.g. "  - " or "3. ".
    Continue(String),
    /// The item is empty: drop its marker and leave the list.
    EndList,
}

pub fn on_new_line(line: &str) -> NewLine {
    let indent_len = line.len() - line.trim_start().len();
    let (indent, rest) = line.split_at(indent_len);
    for marker in ["- [ ] ", "- [x] ", "- ", "* ", "+ "] {
        if let Some(after) = rest.strip_prefix(marker) {
            let next = if marker.starts_with("- [") { "- [ ] " } else { marker };
            return if after.trim().is_empty() { NewLine::EndList } else { NewLine::Continue(format!("{indent}{next}")) };
        }
    }
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        if let Some(after) = rest[digits.len()..].strip_prefix(". ") {
            if after.trim().is_empty() {
                return NewLine::EndList;
            }
            let n: u64 = digits.parse().unwrap_or(0);
            return NewLine::Continue(format!("{indent}{}. ", n + 1));
        }
    }
    NewLine::Plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continues_lists() {
        assert_eq!(on_new_line("- buy milk"), NewLine::Continue("- ".into()));
        assert_eq!(on_new_line("  * nested"), NewLine::Continue("  * ".into()));
        assert_eq!(on_new_line("9. ninth"), NewLine::Continue("10. ".into()));
        assert_eq!(on_new_line("- [x] done"), NewLine::Continue("- [ ] ".into()));
        assert_eq!(on_new_line("- "), NewLine::EndList);
        assert_eq!(on_new_line("2. "), NewLine::EndList);
        assert_eq!(on_new_line("plain text"), NewLine::Plain);
        assert_eq!(on_new_line("-not a list"), NewLine::Plain);
        assert_eq!(on_new_line("2024. was a year"), NewLine::Continue("2025. ".into()));
    }
}

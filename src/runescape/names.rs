const MAX_NAME_CHARS: usize = 12;

/// Turns text into a RuneScape display name in the form the bot stores, or explains why it
/// cannot be one.
///
/// RuneScape treats a space and an underscore as the same character and ignores case, so
/// underscores become spaces, runs of whitespace collapse to one space, and the ends are
/// trimmed. The result is 1 to 12 characters of ASCII letters, digits, spaces and hyphens. This
/// only rules out text that can never be a name; whether the name belongs to a real player is
/// for the API to say.
///
/// # Errors
/// Returns a message written for the user when the text is empty, too long or has characters a
/// name cannot contain.
pub fn clean_display_name(input: &str) -> Result<String, String> {
    let name = input
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    if name.is_empty() {
        return Err("The RuneScape name is empty.".to_string());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "`{name}` is longer than {MAX_NAME_CHARS} characters, the most a RuneScape name can have."
        ));
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || *c == ' ' || *c == '-'))
    {
        return Err(format!(
            "`{name}` contains `{bad}`, which a RuneScape name cannot contain."
        ));
    }

    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_name_is_kept_as_typed() {
        assert_eq!(clean_display_name("Test Player").unwrap(), "Test Player");
        assert_eq!(clean_display_name("Example").unwrap(), "Example");
        assert_eq!(clean_display_name("Mr-Example 1").unwrap(), "Mr-Example 1");
    }

    #[test]
    fn underscores_become_spaces_and_whitespace_is_tidied() {
        assert_eq!(clean_display_name("test_player").unwrap(), "test player");
        assert_eq!(
            clean_display_name("  Test   Player ").unwrap(),
            "Test Player"
        );
        assert_eq!(clean_display_name("_Test_").unwrap(), "Test");
    }

    #[test]
    fn empty_text_is_rejected() {
        assert!(clean_display_name("").is_err());
        assert!(clean_display_name("  _ _ ").is_err());
    }

    #[test]
    fn twelve_characters_fit_and_thirteen_do_not() {
        assert!(clean_display_name("abcdefghijkl").is_ok());
        let message = clean_display_name("abcdefghijklm").unwrap_err();
        assert!(message.contains("12"));
    }

    #[test]
    fn characters_a_name_cannot_hold_are_rejected() {
        assert!(clean_display_name("Test!").unwrap_err().contains('!'));
        assert!(clean_display_name("Téstér").is_err());
        assert!(clean_display_name("Test 😀").is_err());
        assert!(clean_display_name("a/b").is_err());
    }
}

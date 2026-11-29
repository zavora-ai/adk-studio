//! Ported verbatim from `adk-studio/src/codegen/escape.rs`.
//!
//! Security-critical and deliberately not re-derived: `is_valid_identifier`
//! is Unicode-correct rather than ASCII-only, and `raw_string_literal` widens
//! its fence past any `"#` run in the value. Re-implementing either from
//! memory is how project data becomes code.

//! Emitting project data into generated Rust safely.
//!
//! Code generation builds Rust source by interpolating project values into
//! format strings. A value that reaches a string literal unescaped can close
//! that literal and have the remainder read as code, so every such value passes
//! through [`escape_rust_string`].
//!
//! Values that become Rust *identifiers* rather than data — an agent id used as
//! a variable name — cannot be escaped, because an escape sequence is not a
//! legal identifier. Those are rejected instead, by [`is_valid_identifier`].
//!
//! Note that neither guard makes generated code safe to run: Studio also emits
//! author-supplied Rust verbatim from Code nodes and function tools, which is a
//! deliberate feature. Containment is the build gate and process sandbox, not
//! this module.

/// Escape a value for emission inside a Rust string literal.
///
/// Handles the backslash first so the escapes introduced for the other
/// characters are not themselves re-escaped.
pub fn escape_rust_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// Render a value as a complete Rust raw string literal, fence included.
///
/// A raw string performs no escape processing, so escaping its contents both
/// fails to protect the fence and corrupts the value — JSON emitted that way
/// arrives at `serde_json::from_str` with literal backslashes in it. The fence
/// is instead widened past the longest `"#…` run the value contains, which no
/// content can then terminate.
pub fn raw_string_literal(value: &str) -> String {
    let characters: Vec<char> = value.chars().collect();
    let mut required = 1;
    for (index, character) in characters.iter().enumerate() {
        if *character != '"' {
            continue;
        }
        let mut run = 0;
        let mut next = index + 1;
        while next < characters.len() && characters[next] == '#' {
            run += 1;
            next += 1;
        }
        required = required.max(run + 1);
    }
    let fence = "#".repeat(required);
    format!("r{fence}\"{value}\"{fence}")
}

/// Flatten a value for emission inside a single-line Rust comment.
///
/// A comment runs to the end of the line, so an embedded newline puts whatever
/// follows it into code position. Carriage returns are folded too, since a lone
/// `\r` also ends the line in some editors and tools.
pub fn escape_rust_comment(value: &str) -> String {
    value.replace(['\n', '\r'], " ")
}

/// Whether a value can be emitted as a Rust identifier.
///
/// Accepts letters, digits and underscore, with no leading digit. Non-ASCII
/// letters are allowed because Rust accepts them in identifiers and Studio lets
/// a user rename a node to one, so rejecting them here would refuse projects
/// that build today.
///
/// The security property is narrower than "is a valid Rust identifier": no
/// accepted character can end an identifier and start a new token, because
/// every one of them is a letter, a digit, or an underscore. A value that is
/// accepted here but is not a legal identifier — an unusual Unicode mark, say —
/// fails at `rustc` with a syntax error, which is where a malformed name
/// already failed before this check existed.
pub fn is_valid_identifier(value: &str) -> bool {
    let mut characters = value.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    if !(first.is_alphabetic() || first == '_') {
        return false;
    }
    characters.all(|character| character.is_alphanumeric() || character == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_with_nothing_to_escape_is_returned_unchanged() {
        assert_eq!(escape_rust_string(""), "");
        assert_eq!(escape_rust_string("npx"), "npx");
        assert_eq!(
            escape_rust_string("Answer clearly and concisely."),
            "Answer clearly and concisely."
        );
    }

    #[test]
    fn a_quote_cannot_close_the_literal_it_sits_in() {
        assert_eq!(escape_rust_string("say \"hi\""), "say \\\"hi\\\"");
    }

    /// The backslash must be escaped before the characters whose escapes
    /// introduce backslashes, or `\` followed by `n` would become a newline.
    #[test]
    fn a_backslash_is_escaped_before_the_sequences_it_would_corrupt() {
        assert_eq!(escape_rust_string("C:\\path"), "C:\\\\path");
        assert_eq!(escape_rust_string("\\n"), "\\\\n");
        assert_eq!(escape_rust_string("\\\""), "\\\\\\\"");
    }

    #[test]
    fn whitespace_becomes_escape_sequences() {
        assert_eq!(escape_rust_string("a\nb"), "a\\nb");
        assert_eq!(escape_rust_string("a\rb"), "a\\rb");
        assert_eq!(escape_rust_string("a\tb"), "a\\tb");
    }

    /// Escaping is not idempotent by design: it is applied exactly once, at the
    /// emission site. This records that so a second application is recognised
    /// as a bug rather than assumed harmless.
    #[test]
    fn escaping_twice_double_escapes() {
        assert_eq!(escape_rust_string(&escape_rust_string("\"")), "\\\\\\\"");
    }

    #[test]
    fn a_raw_string_fence_clears_the_content() {
        assert_eq!(raw_string_literal("plain"), "r#\"plain\"#");
        // Contents may hold quotes and hashes independently.
        assert_eq!(raw_string_literal("{\"a\":1}"), "r#\"{\"a\":1}\"#");
        assert_eq!(raw_string_literal("a#b"), "r#\"a#b\"#");
    }

    /// `"#` is the terminator for a one-hash fence, so content containing it
    /// must widen the fence rather than be escaped.
    #[test]
    fn content_that_would_terminate_the_fence_widens_it() {
        assert_eq!(raw_string_literal("a\"#b"), "r##\"a\"#b\"##");
        assert_eq!(raw_string_literal("a\"##b"), "r###\"a\"##b\"###");
    }

    /// A raw string performs no escape processing, so the value must survive
    /// byte for byte between the fences.
    #[test]
    fn the_value_is_never_altered() {
        for value in ["{\"k\":\"v\"}", "C:\\path\\file", "line\nline", "a\"#b"] {
            let literal = raw_string_literal(value);
            let fence = literal.split('"').next().unwrap().trim_start_matches('r');
            let inner = literal
                .trim_start_matches(&format!("r{fence}\""))
                .trim_end_matches(&format!("\"{fence}"));
            assert_eq!(inner, value, "value was altered for {value:?}");
        }
    }

    /// A newline in a comment would put the rest of the value into code
    /// position, which is the same escape as a quote in a string literal.
    #[test]
    fn a_comment_cannot_be_broken_out_of_with_a_newline() {
        assert_eq!(
            escape_rust_comment("harmless\nfn injected() {}"),
            "harmless fn injected() {}"
        );
        assert_eq!(escape_rust_comment("a\r\nb"), "a  b");
        assert_eq!(escape_rust_comment("plain text"), "plain text");
    }

    #[test]
    fn ordinary_identifiers_are_accepted() {
        for value in ["agent", "main_agent", "_private", "a1", "A", "llm_1"] {
            assert!(is_valid_identifier(value), "{value} should be valid");
        }
    }

    /// Studio lets a user rename a node, and only collapses whitespace while
    /// doing so. A non-ASCII name is a legal Rust identifier and builds today,
    /// so this check must not be the thing that breaks it.
    #[test]
    fn non_ascii_letters_are_accepted_because_rust_accepts_them() {
        for value in ["café", "агент", "エージェント"] {
            assert!(is_valid_identifier(value), "{value} should be valid");
        }
    }

    #[test]
    fn anything_that_could_escape_an_identifier_position_is_rejected() {
        for value in [
            "",
            "1agent",
            "my agent",
            "agent-1",
            "agent\"; std::process::exit(1); let b = \"",
            "agent{}",
            "agent.name",
            "agent;",
            "agent\n",
        ] {
            assert!(!is_valid_identifier(value), "{value:?} should be rejected");
        }
    }
}

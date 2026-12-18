//! Untrusted text as it may appear in a message: one printable line, bounded (layout: rust-control-plane.md section
//! 3.2). Here, at the bottom of the workspace, so every reader of untrusted input cleans a name the same way before
//! it reaches a diagnostic: the node's uv output and check line, the safetensors header check's tensor names, the
//! model commands' cache names.

/// The most characters of untrusted text a progress message or a diagnostic carries.
pub const MESSAGE_MAX_CHARACTERS: usize = 200;
const ESCAPE: char = '\u{1b}';
/// Invisible format characters (Unicode category Cf) that change how the text around them is shown: zero-width
/// characters, the Arabic letter mark, bidi embeddings, overrides and isolates, and the byte-order mark. A message
/// drops them, so untrusted text can't reorder or hide what a user reads.
const HIDDEN_CHARACTER_RANGES: &[(char, char)] = &[
    ('\u{00AD}', '\u{00AD}'),
    ('\u{061C}', '\u{061C}'),
    ('\u{180E}', '\u{180E}'),
    ('\u{200B}', '\u{200F}'),
    ('\u{202A}', '\u{202E}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{2066}', '\u{206F}'),
    ('\u{FEFF}', '\u{FEFF}'),
];

/// Untrusted bytes as one line of printable text: invalid UTF-8 replaced, terminal escape sequences and hidden format
/// characters (bidi controls, zero-width characters) dropped, other control characters made spaces, runs of spaces
/// folded, cut to `MESSAGE_MAX_CHARACTERS`.
pub fn printable_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut cleaned = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == ESCAPE {
            skip_escape_sequence(&mut characters);
            continue;
        }
        if is_hidden_character(character) {
            continue;
        }
        let shown = if character.is_control() { ' ' } else { character };
        cleaned.push(shown);
    }
    let folded = cleaned.split_whitespace().collect::<Vec<&str>>().join(" ");
    folded.chars().take(MESSAGE_MAX_CHARACTERS).collect()
}

/// A character `printable_line` drops because it changes how the text around it is shown.
pub fn is_hidden_character(character: char) -> bool {
    HIDDEN_CHARACTER_RANGES
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&character))
}

/// Drops the rest of an ANSI escape: `ESC [` parameters and one final letter, or the one character after `ESC`.
fn skip_escape_sequence(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if characters.peek() != Some(&'[') {
        characters.next();
        return;
    }
    characters.next();
    for character in characters.by_ref() {
        if character.is_ascii_alphabetic() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untrusted_text_becomes_one_bounded_printable_line() {
        assert_eq!(printable_line(b"\x1b[31mred\x1b[0m text\r\n"), "red text");
        assert_eq!(printable_line(b"a\x07b\tc\x00d"), "a b c d");
        assert_eq!(printable_line(&[0xff, b'o', b'k']), "\u{fffd}ok");
        assert_eq!(
            printable_line("x".repeat(5000).as_bytes()).chars().count(),
            MESSAGE_MAX_CHARACTERS
        );
    }

    // Bidi overrides and zero-width characters (category Cf) would reorder or hide what a user reads.
    #[test]
    fn hidden_format_characters_never_reach_a_message() {
        assert_eq!(
            printable_line("Installed \u{202E}cpt.exe\u{202C}".as_bytes()),
            "Installed cpt.exe"
        );
        assert_eq!(printable_line("to\u{200B}rch \u{FEFF}2.14".as_bytes()), "torch 2.14");
        assert_eq!(printable_line("\u{2066}a\u{2069}\u{061C}b".as_bytes()), "ab");
        assert!(is_hidden_character('\u{202E}') && !is_hidden_character('a'));
    }
}

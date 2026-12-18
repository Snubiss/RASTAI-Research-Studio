//! The support bundle's text rules (contracts 6.7 "The text rules"; support_bundle.rs). Every entry of a
//! `system.bundle` zip goes through some of them, in the order its row of the entry table lists:
//!
//! 1. *Characters* (`clean_characters`): bytes that aren't UTF-8 become U+FFFD; control characters other than tab and
//!    line feed, DEL, the C1 controls and the bidirectional overrides are removed.
//! 2. *Log lines* (`clean_log`): each line must be one JSON object, or it is dropped and counted; the fields
//!    `DROPPED_LOG_FIELDS` are removed wherever they are.
//! 3. *Field names* (`redact_secret_fields`): any field whose name contains one of `SECRET_FIELD_WORDS` gets the value
//!    `"<redacted>"`.
//! 4. *Shapes* (`redact_shapes`): tokens, keys, long hex runs, the word after `Bearer `/`Basic `, a URL's user and
//!    password and its query string become `<redacted>`.
//! 5. *Home folder* (`replace_home_folder`): written as `~`.
//! 6. *Tracebacks* (`reduce_traceback`): a `stderr.txt` keeps only the traceback header, frame lines and the
//!    exception's type.
//!
//! The rules read bytes a job or a user wrote, so they are written for any input: nothing here panics or allocates
//! more than a small multiple of its input, and the `bundle_text` fuzz target holds them to that (contracts 12.5). Every
//! pattern is ASCII and matched by hand, so a replacement never splits a UTF-8 character.

use serde_json::{Map, Value};

/// What every redacted value and shape becomes.
pub const REDACTED: &str = "<redacted>";
/// The home folder's replacement (rule 5).
const HOME_REPLACEMENT: &str = "~";
/// Rule 2's fields: text a user or a model wrote, never needed to read a log.
pub const DROPPED_LOG_FIELDS: &[&str] = &["text", "prompt", "content", "parts_json", "arguments_json"];
/// Rule 3: a field whose lowercased name contains one of these holds a secret, or might.
pub const SECRET_FIELD_WORDS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "cookie",
    "authorization",
    "credential",
];
/// Rule 6's one line of a `stderr.txt` in which nothing survived.
pub const NO_TRACEBACK_LINE: &str = "no traceback lines in the end of stderr.log";
const TRACEBACK_HEADER: &str = "Traceback (most recent call last):";
const FRAME_PREFIX: &str = "  File \"";
const FRAME_LINE_WORD: &str = "\", line ";
const FRAME_IN_WORD: &str = ", in ";
/// The frame names rule 6 keeps besides an identifier.
const SPECIAL_FRAME_NAMES: &[&str] = &[
    "<module>",
    "<lambda>",
    "<listcomp>",
    "<dictcomp>",
    "<setcomp>",
    "<genexpr>",
];

/// Rule 4's prefixed tokens: the prefix, the fewest characters after it, and which characters count.
struct TokenShape {
    prefix: &'static str,
    min_length: usize,
    allowed: fn(u8) -> bool,
}

const TOKEN_SHAPES: &[TokenShape] = &[
    TokenShape {
        prefix: "hf_",
        min_length: 30,
        allowed: is_letter_or_digit,
    },
    TokenShape {
        prefix: "sk-",
        min_length: 20,
        allowed: is_key_character,
    },
    TokenShape {
        prefix: "github_pat_",
        min_length: 20,
        allowed: is_identifier_character,
    },
    TokenShape {
        prefix: "ghp_",
        min_length: 20,
        allowed: is_identifier_character,
    },
    TokenShape {
        prefix: "gho_",
        min_length: 20,
        allowed: is_identifier_character,
    },
    TokenShape {
        prefix: "ghu_",
        min_length: 20,
        allowed: is_identifier_character,
    },
    TokenShape {
        prefix: "ghs_",
        min_length: 20,
        allowed: is_identifier_character,
    },
    TokenShape {
        prefix: "ghr_",
        min_length: 20,
        allowed: is_identifier_character,
    },
    TokenShape {
        prefix: "AKIA",
        min_length: 16,
        allowed: is_capital_or_digit,
    },
    TokenShape {
        prefix: "ASIA",
        min_length: 16,
        allowed: is_capital_or_digit,
    },
];
/// The fewest hex digits in a row that rule 4 hides (a 256-bit key or digest).
const MIN_HEX_RUN: usize = 64;
/// A BLAKE3 content hash is an id, not a secret: its hex stays.
const BLAKE3_PREFIX: &str = "blake3:";
/// The words whose next word is a credential.
const AUTH_SCHEMES: &[&str] = &["Bearer ", "Basic "];
const URL_SCHEME_SEPARATOR: &str = "://";

/// What a rule did to an entry: its text, and how many lines it dropped (the manifest's `lines_dropped`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanText {
    pub text: String,
    pub lines_dropped: u64,
}

// ---- Rule 1: characters ----

/// Bytes as text: invalid UTF-8 becomes U+FFFD, and the characters a terminal or an editor could be tricked by are
/// removed (C0 controls but tab and line feed, DEL, C1 controls, the bidirectional overrides).
pub fn clean_characters(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|character| !is_removed_character(*character))
        .collect()
}

fn is_removed_character(character: char) -> bool {
    let code = character as u32;
    let c0_control = code < 0x20 && character != '\t' && character != '\n';
    let delete_or_c1 = (0x7F..=0x9F).contains(&code);
    let bidirectional = (0x202A..=0x202E).contains(&code) || (0x2066..=0x2069).contains(&code);
    c0_control || delete_or_c1 || bidirectional
}

// ---- Rules 2 to 5 on a JSON Lines log ----

/// A `.jsonl` log through rules 1 to 5: each line is one JSON object, cleaned, written back on one line. A line that
/// isn't an object is dropped and counted. An empty last line (the file's final newline) isn't a line.
pub fn clean_log(bytes: &[u8], home_folder: &str) -> CleanText {
    let text = clean_characters(bytes);
    let mut kept = String::new();
    let mut lines_dropped = 0;
    for line in text.split('\n') {
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(object)) => {
                let mut value = Value::Object(object);
                // Rule 1 again inside the JSON first: an escape (`te\u0007xt`) could otherwise hide a name from
                // rules 2 and 3 that becomes `text` once its control character goes.
                clean_characters_in_value(&mut value);
                drop_log_fields(&mut value);
                clean_json_value(&mut value, home_folder);
                kept.push_str(&value.to_string());
                kept.push('\n');
            }
            _ => lines_dropped += 1,
        }
    }
    CleanText {
        text: kept,
        lines_dropped,
    }
}

/// Rule 2's fields, removed at every depth.
fn drop_log_fields(value: &mut Value) {
    match value {
        Value::Object(object) => {
            object.retain(|name, _| !DROPPED_LOG_FIELDS.contains(&name.as_str()));
            for child in object.values_mut() {
                drop_log_fields(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(drop_log_fields),
        _ => {}
    }
}

// ---- Rules 3 to 5 on a JSON entry ----

/// A JSON entry through rules 3, 4 and 5 (rule 1 is the caller's, on the text it parsed): written back pretty.
pub fn clean_json_entry(mut value: Value, home_folder: &str) -> String {
    clean_characters_in_value(&mut value);
    clean_json_value(&mut value, home_folder);
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
    text.push('\n');
    text
}

/// Rule 1 on every string and field name of a parsed value, whose escapes the byte-level rule never saw.
fn clean_characters_in_value(value: &mut Value) {
    match value {
        Value::String(text) => *text = without_removed_characters(text),
        Value::Array(items) => items.iter_mut().for_each(clean_characters_in_value),
        Value::Object(object) => {
            let mut cleaned = Map::new();
            for (name, mut child) in std::mem::take(object) {
                clean_characters_in_value(&mut child);
                cleaned.insert(without_removed_characters(&name), child);
            }
            *object = cleaned;
        }
        _ => {}
    }
}

fn without_removed_characters(text: &str) -> String {
    text.chars()
        .filter(|character| !is_removed_character(*character))
        .collect()
}

/// Rules 3, 4 and 5 over a value: secret-named fields first, then every string (names included) for shapes and the
/// home folder.
fn clean_json_value(value: &mut Value, home_folder: &str) {
    redact_secret_fields(value);
    clean_strings(value, home_folder);
}

/// Rule 3: the value of any field whose name holds a secret word becomes `"<redacted>"`, at every depth.
pub fn redact_secret_fields(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (name, child) in object.iter_mut() {
                if is_secret_field_name(name) {
                    *child = Value::String(REDACTED.to_string());
                } else {
                    redact_secret_fields(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_secret_fields),
        _ => {}
    }
}

pub fn is_secret_field_name(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();
    SECRET_FIELD_WORDS.iter().any(|word| lowered.contains(word))
}

/// Rules 4 and 5 on every string of a value, its field names included.
fn clean_strings(value: &mut Value, home_folder: &str) {
    match value {
        Value::String(text) => *text = clean_string(text, home_folder),
        Value::Array(items) => {
            for item in items.iter_mut() {
                clean_strings(item, home_folder);
            }
        }
        Value::Object(object) => {
            let mut cleaned = Map::new();
            for (name, mut child) in std::mem::take(object) {
                clean_strings(&mut child, home_folder);
                cleaned.insert(clean_string(&name, home_folder), child);
            }
            *object = cleaned;
        }
        _ => {}
    }
}

/// Rules 4 and 5 on one string (rule 1 already ran on it).
fn clean_string(text: &str, home_folder: &str) -> String {
    replace_home_folder(&redact_shapes(text), home_folder)
}

// ---- Rule 4: shapes ----

/// Every secret shape of rule 4 in `text` becomes `<redacted>`. Shapes that touch (a key whose last characters are
/// hex digits, then more hex) are hidden as one: a redaction runs on through any shape its end cuts in two.
///
/// Linear in the text's length: each byte is looked at a bounded number of times. What rule 4 needs to know about the
/// text already written (its last word) is carried forward in `Written`, never found by looking back over it.
pub fn redact_shapes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Written::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if let Some(end) = token_end(bytes, at).or_else(|| hex_run_end(bytes, at, &output)) {
            output.push_all(REDACTED.as_bytes());
            at = through_touching_shapes(bytes, at, end);
        } else if let Some((kept_end, end)) = auth_word(bytes, at).or_else(|| url_secrets(bytes, at, &output)) {
            output.push_all(&bytes[at..kept_end]);
            output.push_all(REDACTED.as_bytes());
            at = through_touching_shapes(bytes, kept_end, end);
        } else {
            output.push(bytes[at]);
            at += 1;
        }
    }
    // Only whole ASCII runs were replaced, each by ASCII, so the bytes are still UTF-8.
    String::from_utf8(output.bytes).unwrap_or_default()
}

/// The text rule 4 has written so far, with what it needs to know about the last word: how long it is and whether it
/// has held `://` (so a `?` in it starts a URL's query string). A word ends at a byte that isn't visible ASCII or is a
/// quote; the angle brackets of an earlier `<redacted>` stay inside it.
struct Written {
    bytes: Vec<u8>,
    word_length: usize,
    word_holds_scheme: bool,
}

impl Written {
    fn with_capacity(capacity: usize) -> Written {
        Written {
            bytes: Vec::with_capacity(capacity),
            word_length: 0,
            word_holds_scheme: false,
        }
    }

    fn push(&mut self, byte: u8) {
        self.bytes.push(byte);
        if ends_a_word(byte) {
            self.word_length = 0;
            self.word_holds_scheme = false;
            return;
        }
        self.word_length += 1;
        let separator = URL_SCHEME_SEPARATOR.as_bytes();
        if self.word_length >= separator.len() && self.bytes.ends_with(separator) {
            self.word_holds_scheme = true;
        }
    }

    fn push_all(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.push(*byte);
        }
    }

    fn last_is_hex_digit(&self) -> bool {
        self.bytes.last().is_some_and(|byte| byte.is_ascii_hexdigit())
    }

    fn ends_with(&self, text: &str) -> bool {
        self.bytes.ends_with(text.as_bytes())
    }
}

fn ends_a_word(byte: u8) -> bool {
    !byte.is_ascii_graphic() || matches!(byte, b'"' | b'\'' | b'`')
}

/// Where a redaction of `start..end` really ends: past any token or `Bearer`/`Basic` word that starts inside its last
/// characters and runs on, and past any run of hex digits its end cuts in two that is a shape as a whole. Repeated
/// until nothing more touches the end.
fn through_touching_shapes(bytes: &[u8], start: usize, end: usize) -> usize {
    let longest_prefix = TOKEN_SHAPES
        .iter()
        .map(|shape| shape.prefix.len())
        .chain(AUTH_SCHEMES.iter().map(|scheme| scheme.len()))
        .max()
        .unwrap_or(0);
    let mut end = end;
    loop {
        let mut next_end = end;
        for inside in end.saturating_sub(longest_prefix).max(start)..end {
            if let Some(token_end) = token_end(bytes, inside) {
                next_end = next_end.max(token_end);
            }
            if let Some((_, word_end)) = auth_word(bytes, inside) {
                next_end = next_end.max(word_end);
            }
        }
        if let Some(run_end) = hex_run_across(bytes, end) {
            next_end = next_end.max(run_end);
        }
        if next_end == end {
            return end;
        }
        end = next_end;
    }
}

/// When hex digits sit on both sides of `at`, the end of the whole run they belong to, if that run is a shape. It
/// looks back at most `MIN_HEX_RUN` digits: a run that long before `at` is a shape whatever lies further back (it
/// sits inside a redaction, so it can't follow `blake3:`).
fn hex_run_across(bytes: &[u8], at: usize) -> Option<usize> {
    if at == 0 || at >= bytes.len() || !bytes[at - 1].is_ascii_hexdigit() || !bytes[at].is_ascii_hexdigit() {
        return None;
    }
    let mut run_start = at;
    while run_start > 0 && at - run_start < MIN_HEX_RUN && bytes[run_start - 1].is_ascii_hexdigit() {
        run_start -= 1;
    }
    let whole_run_seen = run_start == 0 || !bytes[run_start - 1].is_ascii_hexdigit();
    if whole_run_seen && bytes[..run_start].ends_with(BLAKE3_PREFIX.as_bytes()) {
        return None;
    }
    let run_end = run_end(bytes, at, |byte| byte.is_ascii_hexdigit());
    (run_end - run_start >= MIN_HEX_RUN).then_some(run_end)
}

/// Where a prefixed token starting at `at` ends, when one does.
fn token_end(bytes: &[u8], at: usize) -> Option<usize> {
    for shape in TOKEN_SHAPES {
        if !bytes[at..].starts_with(shape.prefix.as_bytes()) {
            continue;
        }
        let body_start = at + shape.prefix.len();
        let body_end = run_end(bytes, body_start, shape.allowed);
        if body_end - body_start >= shape.min_length {
            return Some(body_end);
        }
    }
    None
}

/// Where a run of at least `MIN_HEX_RUN` hex digits starting at `at` ends. What was already written decides whether
/// a run starts here: not right after a hex digit that was kept, and not right after `blake3:` (a content hash, which
/// stays). A digit a redaction took doesn't count, so hex right after a hidden key still starts a run.
fn hex_run_end(bytes: &[u8], at: usize, written: &Written) -> Option<usize> {
    if written.last_is_hex_digit() || written.ends_with(BLAKE3_PREFIX) {
        return None;
    }
    let end = run_end(bytes, at, |byte| byte.is_ascii_hexdigit());
    if end - at >= MIN_HEX_RUN {
        return Some(end);
    }
    None
}

/// Whether `text` still holds a rule 4 shape: a prefixed token, a run of `MIN_HEX_RUN` hex digits not right after
/// `blake3:`, a `Bearer`/`Basic` word, a URL's user or query string. Written apart from `redact_shapes`, so the fuzz
/// target and the tests can check its output with it. Linear, like `redact_shapes`: a scan that finds nothing ends
/// at a byte the next scan starts after, or within a few bytes.
pub fn holds_a_secret_shape(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut written = Written::with_capacity(bytes.len());
    for at in 0..bytes.len() {
        let found = token_end(bytes, at).is_some()
            || starts_a_secret_hex_run(bytes, at)
            || auth_word(bytes, at).is_some()
            || starts_a_url_secret(bytes, at, written.word_holds_scheme);
        if found {
            return true;
        }
        written.push(bytes[at]);
    }
    false
}

fn starts_a_secret_hex_run(bytes: &[u8], at: usize) -> bool {
    let starts_a_run = at == 0 || !bytes[at - 1].is_ascii_hexdigit();
    starts_a_run
        && !bytes[..at].ends_with(BLAKE3_PREFIX.as_bytes())
        && run_end(bytes, at, |byte| byte.is_ascii_hexdigit()) - at >= MIN_HEX_RUN
}

fn starts_a_url_secret(bytes: &[u8], at: usize, inside_url: bool) -> bool {
    if bytes[at..].starts_with(URL_SCHEME_SEPARATOR.as_bytes()) {
        let authority_start = at + URL_SCHEME_SEPARATOR.len();
        let authority_end = run_end(bytes, authority_start, is_authority_character);
        return bytes[authority_start..authority_end].contains(&b'@');
    }
    let query_follows = bytes
        .get(at + 1)
        .is_some_and(|byte| is_url_character(*byte) && *byte != b'#');
    bytes[at] == b'?' && query_follows && inside_url
}

/// `Bearer <word>` or `Basic <word>`: keeps the scheme, hides the word (everything up to the next space or quote).
fn auth_word(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    for scheme in AUTH_SCHEMES {
        if !bytes[at..].starts_with(scheme.as_bytes()) {
            continue;
        }
        let word_start = at + scheme.len();
        let word_end = run_end(bytes, word_start, is_url_character);
        if word_end > word_start {
            return Some((word_start, word_end));
        }
    }
    None
}

/// At a URL's `://`: its user and password (`scheme://<redacted>@host`) or, at a `?` inside a URL, its query string
/// (`?<redacted>`). Answers what to keep before the redaction and where the hidden part ends.
fn url_secrets(bytes: &[u8], at: usize, written: &Written) -> Option<(usize, usize)> {
    if bytes[at..].starts_with(URL_SCHEME_SEPARATOR.as_bytes()) {
        let authority_start = at + URL_SCHEME_SEPARATOR.len();
        let authority_end = run_end(bytes, authority_start, is_authority_character);
        let user_end = bytes[authority_start..authority_end]
            .iter()
            .rposition(|byte| *byte == b'@')
            .map(|offset| authority_start + offset)?;
        return Some((authority_start, user_end));
    }
    if bytes[at] == b'?' && written.word_holds_scheme {
        let query_end = run_end(bytes, at + 1, |byte| is_url_character(byte) && byte != b'#');
        if query_end > at + 1 {
            return Some((at + 1, query_end));
        }
    }
    None
}

fn run_end(bytes: &[u8], start: usize, allowed: impl Fn(u8) -> bool) -> usize {
    let mut end = start;
    while end < bytes.len() && allowed(bytes[end]) {
        end += 1;
    }
    end
}

fn is_letter_or_digit(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

fn is_key_character(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

fn is_identifier_character(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_capital_or_digit(byte: u8) -> bool {
    byte.is_ascii_uppercase() || byte.is_ascii_digit()
}

/// A character that can be part of a URL or a credential word: any visible ASCII but quotes and angle brackets.
fn is_url_character(byte: u8) -> bool {
    byte.is_ascii_graphic() && !matches!(byte, b'"' | b'\'' | b'<' | b'>' | b'`')
}

/// The authority of a URL ends at its path, query or fragment.
fn is_authority_character(byte: u8) -> bool {
    is_url_character(byte) && !matches!(byte, b'/' | b'?' | b'#')
}

// ---- Rule 5: the home folder ----

/// The home folder written as `~` wherever it starts a path: followed by a separator or by the end of the path. An
/// empty or root home folder changes nothing.
pub fn replace_home_folder(text: &str, home_folder: &str) -> String {
    let home = home_folder.trim_end_matches(['/', '\\']);
    if home.is_empty() {
        return text.to_string();
    }
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(found) = rest.find(home) {
        let after = &rest[found + home.len()..];
        output.push_str(&rest[..found]);
        if ends_a_path_part(after) {
            output.push_str(HOME_REPLACEMENT);
        } else {
            output.push_str(home);
        }
        rest = after;
    }
    output.push_str(rest);
    output
}

/// `/home/al` is the home folder in `/home/al/x`, `/home/al"` and at a sentence's end (`/home/al.`), never in
/// `/home/alice` or `/home/al.bak`.
fn ends_a_path_part(after: &str) -> bool {
    let mut next = after.bytes();
    match next.next() {
        None => true,
        Some(b'.') => !next.next().is_some_and(is_name_character),
        Some(byte) => !is_name_character(byte),
    }
}

fn is_name_character(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

// ---- Rule 6: tracebacks ----

/// A `stderr.log`'s end through rules 1 and 6, then 4 and 5 on what is kept: only traceback headers, frame lines and
/// exception types, the last `kept_lines` of them; the fixed line when none is kept.
pub fn clean_stderr(bytes: &[u8], home_folder: &str, kept_lines: usize) -> CleanText {
    let reduced = reduce_traceback(&clean_characters(bytes));
    let start = reduced.lines.len().saturating_sub(kept_lines);
    let mut text = String::new();
    for line in &reduced.lines[start..] {
        text.push_str(&clean_string(line, home_folder));
        text.push('\n');
    }
    if text.is_empty() {
        text.push_str(NO_TRACEBACK_LINE);
        text.push('\n');
    }
    CleanText {
        text,
        lines_dropped: reduced.lines_dropped,
    }
}

/// The lines rule 6 keeps, in order, and how many it dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReducedTraceback {
    pub lines: Vec<String>,
    pub lines_dropped: u64,
}

/// Rule 6: the header line, frame lines, and the type of the exception line that ends a traceback (the first line
/// after its frames that isn't indented). Everything else is dropped: source lines, messages, printed rows.
pub fn reduce_traceback(text: &str) -> ReducedTraceback {
    let mut lines = Vec::new();
    let mut lines_dropped = 0;
    let mut in_traceback = false;
    for line in text.split('\n') {
        if line.is_empty() {
            continue;
        }
        if line == TRACEBACK_HEADER {
            lines.push(line.to_string());
            in_traceback = true;
        } else if is_frame_line(line) {
            lines.push(line.to_string());
        } else if in_traceback && !line.starts_with([' ', '\t']) {
            in_traceback = false;
            match exception_type(line) {
                Some(kept) => lines.push(kept.to_string()),
                None => lines_dropped += 1,
            }
        } else {
            lines_dropped += 1;
        }
    }
    ReducedTraceback { lines, lines_dropped }
}

/// `  File "<path>", line <digits>, in <name>`, the whole line, the name an ASCII identifier or one of
/// `SPECIAL_FRAME_NAMES`.
pub fn is_frame_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix(FRAME_PREFIX) else {
        return false;
    };
    // The path holds no quote, so the first `", line ` ends it.
    let Some(path_end) = rest.find(FRAME_LINE_WORD) else {
        return false;
    };
    if rest[..path_end].contains('"') {
        return false;
    }
    let after_path = &rest[path_end + FRAME_LINE_WORD.len()..];
    let Some((number, name)) = after_path.split_once(FRAME_IN_WORD) else {
        return false;
    };
    let number_ok = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    number_ok && (is_identifier(name) || SPECIAL_FRAME_NAMES.contains(&name))
}

/// The exception's type: the text before the first `:` (or the whole line), when it is a dotted ASCII identifier.
pub fn exception_type(line: &str) -> Option<&str> {
    let candidate = match line.split_once(':') {
        Some((before, _)) => before,
        None => line,
    };
    if candidate.split('.').all(is_identifier) {
        return Some(candidate);
    }
    None
}

/// `[A-Za-z_][A-Za-z0-9_]*`.
fn is_identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() || first == b'_' => bytes.all(is_identifier_character),
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    const HOME: &str = "/home/alice";
    /// The linear-time test: 64 KiB and 1 MiB inputs, 1 MiB at most 32 times as slow plus the slack (16 is linear),
    /// the fastest of a few tries.
    const LINEAR_SMALL_BYTES: usize = 64 * 1024;
    const LINEAR_LARGE_BYTES: usize = 1024 * 1024;
    const LINEAR_RATIO_LIMIT: u32 = 32;
    const LINEAR_SLACK: Duration = Duration::from_millis(50);
    const LINEAR_TRIES: usize = 2;
    /// The longest the 1 MiB runs are waited for, whatever the 64 KiB run took: far above a linear run (about a second
    /// in a debug build), far below a quadratic one, so a rule that isn't linear fails instead of running for hours.
    const LINEAR_LARGE_WAIT_LIMIT: Duration = Duration::from_secs(120);

    fn redacted(text: &str) -> bool {
        redact_shapes(text).contains(REDACTED)
    }

    #[test]
    fn rule_1_removes_controls_and_overrides_and_replaces_bad_bytes() {
        let input = b"a\tb\nc\x00d\x1be\x7ff\xc2\x85g\xe2\x80\xaeh\xe2\x81\xa6i\xffj\r";
        assert_eq!(clean_characters(input), "a\tb\ncdefghi\u{FFFD}j");
        // Ordinary text and non-ASCII letters stay.
        assert_eq!(clean_characters("Grüße, 日本".as_bytes()), "Grüße, 日本");
    }

    #[test]
    fn rule_2_drops_lines_that_arent_objects_and_the_user_text_fields() {
        let log = b"{\"level\":\"info\",\"text\":\"hi\",\"inner\":{\"prompt\":\"p\",\"ok\":1}}\nnot json\n[1,2]\n\
                    {\"content\":\"c\",\"parts_json\":\"x\",\"arguments_json\":\"{}\",\"kept\":true}\n";
        let cleaned = clean_log(log, HOME);
        assert_eq!(cleaned.lines_dropped, 2);
        assert_eq!(
            cleaned.text,
            "{\"inner\":{\"ok\":1},\"level\":\"info\"}\n{\"kept\":true}\n"
        );
    }

    #[test]
    fn an_escaped_control_character_cannot_hide_a_field_name() {
        let log = b"{\"te\\u0007xt\":\"user text\",\"tok\\u0001en\":\"abc\",\"ok\":1}\n";
        let cleaned = clean_log(log, HOME);
        assert_eq!(cleaned.text, "{\"ok\":1,\"token\":\"<redacted>\"}\n");
    }

    #[test]
    fn rule_3_redacts_every_secret_field_name_and_nothing_else() {
        for name in [
            "token",
            "hf_token",
            "client_secret",
            "Password",
            "passwd",
            "api_key",
            "OpenAIApiKey",
            "set_cookie",
            "Authorization",
            "credentials",
            "tokens_per_second",
        ] {
            let mut value = serde_json::json!({ name: "value", "nested": [{ name: 1 }] });
            redact_secret_fields(&mut value);
            assert_eq!(value[name], REDACTED, "{name}");
            assert_eq!(value["nested"][0][name], REDACTED, "{name}");
        }
        for name in ["tok", "secre", "pass", "api", "key", "cook", "author", "credit"] {
            let mut value = serde_json::json!({ name: "value" });
            redact_secret_fields(&mut value);
            assert_eq!(value[name], "value", "{name}");
        }
    }

    #[test]
    fn rule_4_redacts_each_shape_and_not_its_near_miss() {
        let thirty = "a".repeat(30);
        let twenty = "B".repeat(20);
        let cases = [
            (format!("hf_{thirty}"), format!("hf_{}", "a".repeat(29))),
            (format!("sk-{}-_x", "a".repeat(17)), format!("sk-{}", "a".repeat(19))),
            (format!("ghp_{twenty}"), format!("ghp_{}", "B".repeat(19))),
            (format!("gho_{twenty}"), format!("gho-{twenty}")),
            (format!("ghu_{twenty}"), format!("ghu_{}", "B".repeat(19))),
            (format!("ghs_{twenty}"), format!("ghs_{}", "B".repeat(19))),
            (format!("ghr_{twenty}"), format!("ghr_{}", "B".repeat(19))),
            (format!("github_pat_{twenty}"), format!("github_pat_{}", "B".repeat(19))),
            ("AKIAABCDEFGHIJ012345".to_string(), "AKIAabcdefghij012345".to_string()),
            ("ASIA0123456789ABCDEF".to_string(), "ASIA0123456789ABCDE".to_string()),
            ("f".repeat(64), "f".repeat(63)),
            ("Bearer abc.def".to_string(), "bearer abc.def".to_string()),
            ("Basic dXNlcjpwYXNz".to_string(), "Basic  ".to_string()),
            (
                "https://user:pass@example.com/x".to_string(),
                "https://example.com/x".to_string(),
            ),
            (
                "https://example.com/file?X-Amz-Signature=abc".to_string(),
                "what? https://example.com/".to_string(),
            ),
        ];
        for (secret, near_miss) in cases {
            assert!(redacted(&secret), "{secret} was kept");
            assert!(
                !redacted(&near_miss),
                "{near_miss} was redacted: {}",
                redact_shapes(&near_miss)
            );
        }
    }

    #[test]
    fn rule_4_keeps_what_surrounds_a_shape() {
        assert_eq!(
            redact_shapes(&format!("key=hf_{} next", "x".repeat(34))),
            "key=<redacted> next"
        );
        assert_eq!(
            redact_shapes("Authorization: Bearer abc123 ok"),
            "Authorization: Bearer <redacted> ok"
        );
        assert_eq!(
            redact_shapes("see https://u:p@host.example/path?sig=1#frag and more"),
            "see https://<redacted>@host.example/path?<redacted>#frag and more"
        );
        let hash = format!("blake3:{}", "a".repeat(64));
        assert_eq!(redact_shapes(&hash), hash);
        assert_eq!(
            redact_shapes(&format!("sha256:{}", "a".repeat(64))),
            "sha256:<redacted>"
        );
    }

    #[test]
    fn rule_5_writes_the_home_folder_as_a_tilde() {
        assert_eq!(replace_home_folder("/home/alice/x and /home/alice", HOME), "~/x and ~");
        assert_eq!(replace_home_folder("\"/home/alice\"", "/home/alice/"), "\"~\"");
        assert_eq!(replace_home_folder("/home/alicex/y", HOME), "/home/alicex/y");
        assert_eq!(replace_home_folder("/x", "/"), "/x");
        // A sentence's full stop ends the path; a name's dot doesn't.
        assert_eq!(
            replace_home_folder("could not write /home/alice.", HOME),
            "could not write ~."
        );
        assert_eq!(
            replace_home_folder("/home/alice. Then /home/alice.\n", HOME),
            "~. Then ~.\n"
        );
        assert_eq!(
            replace_home_folder("/home/alice.bak and /home/alice..x", HOME),
            "/home/alice.bak and /home/alice..x"
        );
    }

    #[test]
    fn json_entries_go_through_rules_3_4_and_5_on_names_and_values() {
        let value = serde_json::json!({
            "api_key": "k",
            "path": "/home/alice/data",
            "/home/alice/key": format!("hf_{}", "z".repeat(31)),
        });
        let text = clean_json_entry(value, HOME);
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back["api_key"], REDACTED);
        assert_eq!(back["path"], "~/data");
        assert_eq!(back["~/key"], REDACTED);
        assert!(!text.contains("alice"));
    }

    #[test]
    fn rule_2_is_never_run_on_a_json_entry() {
        let value = serde_json::json!({
            "content": "a setting's value",
            "nested": [{"text": "kept", "prompt": "kept too"}],
        });
        let back: Value = serde_json::from_str(&clean_json_entry(value.clone(), HOME)).unwrap();
        assert_eq!(back, value);
    }

    /// Review round 1, B1: a key whose last characters are hex digits, then more hex. The run must be hidden whole,
    /// whichever shape comes first.
    #[test]
    fn rule_4_hides_shapes_that_touch_as_one() {
        let hex = "0123456789abcdef".repeat(4);
        let cases = [
            // The reviewer's case: an AWS key ending in a hex capital, then 64 lowercase hex.
            format!("AKIAPROBE0123456789F{hex}"),
            format!("ASIAPROBE0123456789F{hex}"),
            // The key takes hex capitals that belong to a run going on in lowercase.
            format!("AKIA0000000000000000ABCDEF{}", &hex[..60]),
            // A run whose last digit is the start of a key.
            format!("{}AKIAABCDEFGHIJKLMNOP", &hex[..63]),
            format!("{}ASIAABCDEFGHIJKLMNOP", &hex[..63]),
            // A run whose end takes the start of a `Bearer` word.
            format!("{hex}Bearer abc"),
            // A key, a token and a run back to back.
            format!("hf_{}{hex}AKIA{}", "Z".repeat(30), "Q".repeat(16)),
            format!("sk-{}AKIA{}{hex}", "a".repeat(20), "B".repeat(16)),
            format!("ghp_{}_{hex}", "a".repeat(20)),
            // A token that takes `blake3` leaves its hex without the exemption.
            format!("hf_{}blake3:{hex}", "a".repeat(30)),
        ];
        for case in &cases {
            let out = redact_shapes(case);
            assert!(!out.contains("0123456789"), "{case} -> {out}");
            assert!(
                !out.contains("QQQQ") && !out.contains("BBBB") && !out.contains("ZZZZ"),
                "{case} -> {out}"
            );
            assert!(!out.contains("abc") || !case.contains("Bearer"), "{case} -> {out}");
            assert!(!holds_a_secret_shape(&out), "{case} -> {out}");
            assert_eq!(redact_shapes(&out), out, "{case}");
        }
        assert_eq!(redact_shapes(&cases[0]), REDACTED);
        // In a log line too.
        let line = format!("{{\"msg\":\"key {}\"}}\n", cases[0]);
        assert_eq!(clean_log(line.as_bytes(), HOME).text, "{\"msg\":\"key <redacted>\"}\n");
        // A content hash still stays, also right after a key or a kept hex digit's neighbour.
        assert_eq!(redact_shapes(&format!("blake3:{hex}")), format!("blake3:{hex}"));
        assert_eq!(redact_shapes(&format!("x blake3:{hex} y")), format!("x blake3:{hex} y"));
    }

    /// Rule 4 against itself, over strings made of shape pieces: its output holds no shape and is a fixed point.
    #[test]
    fn rule_4_output_holds_no_shape_and_is_its_own_fixed_point() {
        let pieces = [
            "AKIA",
            "ASIA",
            "hf_",
            "sk-",
            "ghp_",
            "github_pat_",
            "Bearer ",
            "Basic ",
            "blake3:",
            "://",
            "@",
            "?",
            "#",
            "/",
            ":",
            " ",
            "\"",
            "<",
            ">",
            "0123456789abcdef",
            "ABCDEF",
            "F",
            "a",
            "Z",
            "Q9",
            "_",
            "-",
            "user:pw",
            "https://",
            "\n",
        ];
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..(state % 24) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let piece = pieces[(state % pieces.len() as u64) as usize];
                let times = 1 + (state >> 40) % 9;
                for _ in 0..times {
                    text.push_str(piece);
                }
            }
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let out = redact_shapes(&text);
            assert!(!holds_a_secret_shape(&out), "{text:?} -> {out:?}");
            assert_eq!(redact_shapes(&out), out, "{text:?}");
        }
    }

    /// Review round 2, B3: every rule, and the whole log-line and JSON-entry paths, take time linear in the input.
    /// Each input is one character or short piece repeated, the kinds that made a rule look back over what it wrote
    /// or ahead over the rest of the text at every byte. 1 MiB may take at most 32 times what 64 KiB takes (16 times
    /// is linear), plus a little, so the test doesn't depend on the machine's speed.
    #[test]
    fn every_rule_takes_time_linear_in_its_input() {
        let pieces = [
            "?",
            ":",
            "/",
            "://",
            "a",
            "A",
            "B",
            "f0",
            "AKIA",
            "AKIAF",
            "ASIA0",
            "hf_",
            "sk-",
            "ghp_",
            "Bearer ",
            "Basic ",
            "Ba",
            "a@",
            "https://x/?",
            "?a",
            "blake3:",
            "x",
            "a ",
            "/home/alice.",
            "/home/alicex",
            "<redacted>",
            "\"",
            "\u{7}",
            "\u{FFFD}",
            "  File \"a?b\", line 1, in f\n",
            "Traceback (most recent call last):\n",
            "{\"text\":\"?\",\"token\":\"x\"}\n",
        ];
        for piece in pieces {
            let small = fastest_run(piece, LINEAR_SMALL_BYTES);
            let limit = small * LINEAR_RATIO_LIMIT + LINEAR_SLACK;
            // On its own thread, so a rule that isn't linear fails here instead of running for hours.
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || sender.send(fastest_run(piece, LINEAR_LARGE_BYTES)));
            let waited = (limit * (LINEAR_TRIES as u32 + 1)).min(LINEAR_LARGE_WAIT_LIMIT);
            let large = receiver
                .recv_timeout(waited)
                .unwrap_or_else(|_| panic!("{piece:?}: {small:?} for 64 KiB, and 1 MiB not done after {waited:?}"));
            assert!(
                large <= limit,
                "{piece:?}: {small:?} for 64 KiB but {large:?} for 1 MiB"
            );
        }
    }

    /// The fastest of a few runs of every rule and path over `piece` repeated to about `size` bytes.
    fn fastest_run(piece: &str, size: usize) -> Duration {
        let text = piece.repeat(size / piece.len());
        let line = format!("{{\"msg\":{}}}\n", serde_json::to_string(&text).unwrap());
        let mut object = Map::new();
        object.insert(text.clone(), Value::String(text.clone()));
        let entry = Value::Object(object);
        (0..LINEAR_TRIES)
            .map(|_| {
                let started = Instant::now();
                let _ = clean_characters(text.as_bytes());
                let _ = redact_shapes(&text);
                let _ = holds_a_secret_shape(&text);
                let _ = replace_home_folder(&text, HOME);
                let _ = reduce_traceback(&text);
                let _ = clean_stderr(text.as_bytes(), HOME, 50);
                let _ = clean_log(text.as_bytes(), HOME);
                let _ = clean_log(line.as_bytes(), HOME);
                let _ = clean_json_entry(entry.clone(), HOME);
                started.elapsed()
            })
            .min()
            .unwrap_or_default()
    }

    #[test]
    fn the_shape_check_finds_each_shape_and_not_its_near_miss() {
        let hex = "ab".repeat(32);
        for shape in [
            format!("x hf_{} y", "a".repeat(30)),
            format!("AKIA{}", "A".repeat(16)),
            format!("x{hex}"),
            "Bearer abc".to_string(),
            "https://u:p@h".to_string(),
            "https://h/p?q=1".to_string(),
        ] {
            assert!(holds_a_secret_shape(&shape), "{shape}");
        }
        for near_miss in [
            format!("hf_{}", "a".repeat(29)),
            format!("blake3:{hex}"),
            hex[..63].to_string(),
            "Bearer <redacted>".to_string(),
            "https://<redacted>@h/p?<redacted>".to_string(),
            "https://h/p?#f".to_string(),
            "a?b".to_string(),
        ] {
            assert!(!holds_a_secret_shape(&near_miss), "{near_miss}");
        }
    }

    #[test]
    fn rule_6_keeps_frames_header_and_exception_type_only() {
        let stderr = "loading data row 7: secret text\n\
            Traceback (most recent call last):\n\
            \x20 File \"/home/alice/.local/share/rastai/envs/cpu/lib/python3.12/site-packages/torch/nn/modules/module.py\", line 1736, in _call_impl\n\
            \x20   return forward_call(*args, **kwargs)\n\
            \x20 File \"/home/alice/x.py\", line 3, in <module>\n\
            \x20 File \"/x.py\", line 4, in naïve\n\
            torch.OutOfMemoryError: CUDA out of memory. Tried to allocate 2 GiB for row 'my data'\n\
            terminate called after throwing an instance of 'c10::Error'\n";
        let cleaned = clean_stderr(stderr.as_bytes(), HOME, 50);
        assert_eq!(
            cleaned.text,
            "Traceback (most recent call last):\n\
             \x20 File \"~/.local/share/rastai/envs/cpu/lib/python3.12/site-packages/torch/nn/modules/module.py\", line 1736, in _call_impl\n\
             \x20 File \"~/x.py\", line 3, in <module>\n\
             torch.OutOfMemoryError\n"
        );
        assert_eq!(cleaned.lines_dropped, 4);
    }

    #[test]
    fn rule_6_drops_an_exception_line_whose_type_isnt_an_identifier() {
        let stderr = "Traceback (most recent call last):\n  File \"a.py\", line 1, in f\nmy error: x\n";
        let reduced = reduce_traceback(stderr);
        assert_eq!(reduced.lines.len(), 2);
        assert_eq!(exception_type("ValueError"), Some("ValueError"));
        assert_eq!(exception_type("a.b.C: msg"), Some("a.b.C"));
        assert_eq!(exception_type("1abc: x"), None);
        assert_eq!(exception_type("a..b: x"), None);
        assert!(!is_frame_line("  File \"a.py\", line x, in f"));
        assert!(!is_frame_line("  File \"a.py\", line 1, in f extra"));
        assert!(!is_frame_line(" File \"a.py\", line 1, in f"));
        assert!(is_frame_line("  File \"a.py\", line 12, in <genexpr>"));
    }

    #[test]
    fn rule_6_writes_the_fixed_line_when_nothing_survives_and_keeps_the_last_lines() {
        let cleaned = clean_stderr(b"just some output\nmore output\n", HOME, 50);
        assert_eq!(cleaned.text, format!("{NO_TRACEBACK_LINE}\n"));
        assert_eq!(cleaned.lines_dropped, 2);
        let many: String = (0..60)
            .map(|line| format!("  File \"f.py\", line {line}, in f\n"))
            .collect();
        let kept = clean_stderr(many.as_bytes(), HOME, 50);
        assert_eq!(kept.text.lines().count(), 50);
        assert!(kept.text.starts_with("  File \"f.py\", line 10, in f\n"));
    }

    /// A seeded mutation run over the rules (ADR-0037; the `bundle_text` fuzz target runs the same checks on the
    /// nightly fuzzer): any bytes give text with no removed character, no planted secret, and a bounded size.
    #[test]
    fn any_bytes_pass_through_every_rule_without_a_panic() {
        let seeds: [&[u8]; 6] = [
            b"{\"token\":\"x\",\"text\":\"y\"}\nTraceback (most recent call last):\n",
            b"https://u:p@h/x?q=1 Bearer abc hf_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "  File \"/home/alice/a.py\", line 1, in f\n\u{202E}x".as_bytes(),
            b"\xff\xfe\x00\x01blake3:",
            b"{\"a\":\"\\u202e\\u0001x\"}\n",
            b"{\"te\\u0007xt\":\"x\",\"pass\\u0001word\":\"y\"}\n",
        ];
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        for round in 0..2000 {
            let mut input = seeds[round % seeds.len()].to_vec();
            for _ in 0..(round % 7) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let at = (state as usize) % (input.len() + 1);
                input.insert(at, (state >> 32) as u8);
            }
            check_rules_hold(&input);
        }
    }

    fn check_rules_hold(input: &[u8]) {
        let log = clean_log(input, HOME);
        let stderr = clean_stderr(input, HOME, 50);
        let shapes = redact_shapes(&clean_characters(input));
        for text in [&log.text, &stderr.text] {
            assert!(!text.contains("/home/alice/"), "{text:?}");
        }
        for line in log.text.lines() {
            let value: Value = serde_json::from_str(line).unwrap();
            check_log_value(&value, line);
        }
        for text in stderr.text.lines().chain([shapes.as_str()]) {
            assert!(!holds_a_secret_shape(text), "{text:?}");
            assert_eq!(redact_shapes(text), text);
        }
        for text in [&log.text, &stderr.text, &shapes] {
            assert!(!text.chars().any(is_removed_character), "{text:?}");
            assert!(text.len() <= input.len() * 12 + REDACTED.len() * 4 + 64, "{text:?}");
        }
    }

    /// Every depth of a cleaned log line: no dropped field, no string or name that holds a shape.
    fn check_log_value(value: &Value, line: &str) {
        match value {
            Value::Object(object) => {
                for (name, child) in object {
                    assert!(!DROPPED_LOG_FIELDS.contains(&name.as_str()), "{line}");
                    assert!(!holds_a_secret_shape(name), "{line}");
                    check_log_value(child, line);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| check_log_value(item, line)),
            Value::String(text) => assert!(!holds_a_secret_shape(text), "{line}"),
            _ => {}
        }
    }
}

//! Fuzz target for the support bundle's text rules (contracts 6.7 rules 1 to 6, 12.5, ADR-0037): a log line or a
//! run's `stderr.log` holds whatever a job, a plugin or a user wrote, so arbitrary bytes must never panic a rule, and
//! what comes out must keep the rules' promises:
//!
//! - the first byte picks the log rules (1 to 5), the stderr rules (1, 6, 4, 5) or rule 4 alone; the rest is the
//!   input;
//! - no output holds a control character other than tab and line feed, DEL, a C1 control or a bidirectional override;
//! - every log line out is one JSON object, with none of the dropped fields at any depth;
//! - no string out (a log line's strings and field names, a stderr line, rule 4's output) holds a rule 4 shape
//!   (`holds_a_secret_shape`), and rule 4 changes none of them again;
//! - every stderr line out is the traceback header, a frame line, an exception type, or the one fixed line, and at
//!   most the kept number of lines comes out;
//! - the home folder never survives as a whole path part.

#![no_main]

use libfuzzer_sys::fuzz_target;
use rastai_formats::json::reader::read_json;
use rastai_formats::limits::ImportLimits;
use rastai_server::bundle_text::{
    DROPPED_LOG_FIELDS, NO_TRACEBACK_LINE, REDACTED, clean_characters, clean_log, clean_stderr, exception_type,
    holds_a_secret_shape, is_frame_line, redact_shapes,
};
use serde_json::Value;

const HOME_FOLDER: &str = "/home/fuzz-user";
const KEPT_LINES: usize = 50;
const TRACEBACK_HEADER: &str = "Traceback (most recent call last):";
const MODES: u8 = 3;

fuzz_target!(|bytes: &[u8]| {
    let Some((first_byte, body)) = bytes.split_first() else {
        return;
    };
    match first_byte % MODES {
        0 => check_log(body),
        1 => check_stderr(body),
        _ => check_shapes(body),
    }
});

fn check_log(body: &[u8]) {
    let cleaned = clean_log(body, HOME_FOLDER);
    check_characters(&cleaned.text);
    check_no_home(&cleaned.text);
    for line in cleaned.text.lines() {
        // The strict in-house reader, as the bundle's own reader of a log line.
        let value = match read_json(line.as_bytes(), &ImportLimits::default()) {
            Ok(parsed) => parsed.value,
            Err(error) => panic!("a log line out isn't JSON ({}): {line}", error.code()),
        };
        assert!(value.is_object(), "a log line out isn't an object: {line}");
        check_log_value(&value, line);
    }
}

/// Every depth: no dropped field, and no string or field name that still holds a shape.
fn check_log_value(value: &Value, line: &str) {
    match value {
        Value::Object(object) => {
            for (name, child) in object {
                assert!(!DROPPED_LOG_FIELDS.contains(&name.as_str()), "{name} survived: {line}");
                check_no_shape(name);
                check_log_value(child, line);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| check_log_value(item, line)),
        Value::String(text) => check_no_shape(text),
        _ => {}
    }
}

fn check_shapes(body: &[u8]) {
    let redacted = redact_shapes(&clean_characters(body));
    check_no_shape(&redacted);
}

/// Rule 4's output is a fixed point of rule 4 and holds no shape.
fn check_no_shape(text: &str) {
    assert_eq!(redact_shapes(text), text, "rule 4 changes its own output");
    assert!(!holds_a_secret_shape(text), "a shape survived: {text}");
}

fn check_stderr(body: &[u8]) {
    let cleaned = clean_stderr(body, HOME_FOLDER, KEPT_LINES);
    check_characters(&cleaned.text);
    check_no_home(&cleaned.text);
    let lines: Vec<&str> = cleaned.text.lines().collect();
    assert!(lines.len() <= KEPT_LINES + 1, "{} lines", lines.len());
    for line in lines {
        // Rule 4 runs on the kept lines, so a type that was a token shape is `<redacted>` now.
        check_no_shape(line);
        let unredacted = line.replace(REDACTED, "x");
        let kept = line == TRACEBACK_HEADER
            || line == NO_TRACEBACK_LINE
            || is_frame_line(line)
            || exception_type(&unredacted) == Some(unredacted.as_str());
        assert!(kept, "a line the reduction must drop survived: {line}");
    }
}

fn check_characters(text: &str) {
    for character in text.chars() {
        let control = character.is_control() && character != '\t' && character != '\n';
        let bidirectional = ('\u{202A}'..='\u{202E}').contains(&character) || ('\u{2066}'..='\u{2069}').contains(&character);
        assert!(!control && !bidirectional, "{:?} survived", character);
    }
}

/// The home folder as a whole path part: followed by `/`, a quote, a space or the end.
fn check_no_home(text: &str) {
    for (at, _) in text.match_indices(HOME_FOLDER) {
        let next = text[at + HOME_FOLDER.len()..].chars().next();
        let boundary = matches!(next, None | Some('/') | Some('"') | Some(' ') | Some('\n') | Some('\t'));
        assert!(!boundary, "the home folder survived: {text}");
    }
}

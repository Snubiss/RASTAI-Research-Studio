//! `rastai doctor --bundle [<path>]` (contracts 15.4, 6.7; M2-20): the line is `system.bundle` with an absolute
//! `path`. The CLI talks to a local daemon over its socket, so a relative path is made absolute against the CLI's own
//! working folder, and no path at all is `<working folder>/rastai-bundle-<yyyymmdd>T<hhmmss>Z.zip` (UTC). A daemon
//! reached by URL (M9, `rastai tunnel`) would have to refuse both, because this working folder means nothing there;
//! the CLI has no such client yet.

use std::path::Path;

use rastai_core::time::format_rfc3339;

use crate::arguments::{CommandLineItem, ParsedArguments};
use crate::error::{CliError, usage_error};

pub const BUNDLE_FLAG: &str = "--bundle";
const DOCTOR_WORD: &str = "doctor";
const BUNDLE_COMMAND_WORDS: [&str; 2] = ["system", "bundle"];
const PATH_FLAG: &str = "--path";
const BUNDLE_FILE_PREFIX: &str = "rastai-bundle-";
const BUNDLE_FILE_EXTENSION: &str = ".zip";
const EXPECTED_ONE_PATH: &str = "at most one path after --bundle and no other words or flags";

/// The verb's words and arguments with `doctor --bundle` turned into `system bundle --path <absolute path>`, or the
/// ones given when the line isn't `doctor --bundle`.
pub fn rewrite_doctor_bundle(
    words: &[String],
    arguments: &ParsedArguments,
    working_folder: &Path,
    now_unix_ms: i64,
) -> Result<(Vec<String>, ParsedArguments), CliError> {
    let Some(given_path) = bundle_path_given(arguments)? else {
        return Ok((words.to_vec(), arguments.clone()));
    };
    let path = match given_path {
        Some(text) if Path::new(&text).is_absolute() => text,
        Some(text) => working_folder.join(text).to_string_lossy().into_owned(),
        None => working_folder
            .join(bundle_file_name(now_unix_ms))
            .to_string_lossy()
            .into_owned(),
    };
    let rewritten = ParsedArguments {
        items: vec![
            CommandLineItem::Word(BUNDLE_COMMAND_WORDS[0].to_string()),
            CommandLineItem::Word(BUNDLE_COMMAND_WORDS[1].to_string()),
            CommandLineItem::Flag {
                name: PATH_FLAG.to_string(),
                inline_value: Some(path),
            },
        ],
        words_after_flags: Vec::new(),
        global: arguments.global.clone(),
    };
    let rewritten_words = BUNDLE_COMMAND_WORDS.iter().map(|word| word.to_string()).collect();
    Ok((rewritten_words, rewritten))
}

/// `rastai-bundle-20261218T093005Z.zip` for that time, in UTC.
pub fn bundle_file_name(now_unix_ms: i64) -> String {
    // format_rfc3339 gives `2026-12-18T09:30:05Z` or `...05.123Z`; the name keeps the digits to the second.
    let stamp: String = format_rfc3339(now_unix_ms)
        .split(['.', 'Z'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|character| *character != '-' && *character != ':')
        .collect();
    format!("{BUNDLE_FILE_PREFIX}{stamp}Z{BUNDLE_FILE_EXTENSION}")
}

/// `None` when the line isn't `doctor` with `--bundle`; otherwise the path given, if any. Anything else on the line
/// is a usage error, so no word is silently dropped.
fn bundle_path_given(arguments: &ParsedArguments) -> Result<Option<Option<String>>, CliError> {
    let items = &arguments.items;
    let is_doctor = matches!(items.first(), Some(CommandLineItem::Word(word)) if word == DOCTOR_WORD);
    let flag_at = items.iter().position(is_bundle_flag);
    let (true, Some(flag_at)) = (is_doctor, flag_at) else {
        return Ok(None);
    };
    let inline_value = match &items[flag_at] {
        CommandLineItem::Flag { inline_value, .. } => inline_value.clone(),
        CommandLineItem::Word(_) => None,
    };
    let mut others: Vec<&CommandLineItem> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if index != 0 && index != flag_at {
            others.push(item);
        }
    }
    let path = match (inline_value, others.as_slice()) {
        (Some(value), []) => Some(value),
        (None, []) => None,
        (None, [CommandLineItem::Word(value)]) if flag_at == 1 && arguments.words_after_flags.is_empty() => {
            Some(value.clone())
        }
        _ => return Err(usage_error(BUNDLE_FLAG, EXPECTED_ONE_PATH)),
    };
    if !arguments.words_after_flags.is_empty() {
        return Err(usage_error(BUNDLE_FLAG, EXPECTED_ONE_PATH));
    }
    Ok(Some(path))
}

fn is_bundle_flag(item: &CommandLineItem) -> bool {
    matches!(item, CommandLineItem::Flag { name, .. } if name == BUNDLE_FLAG)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::arguments::parse_command_line;

    /// 2026-12-18T09:30:05.123Z.
    const NOW_MS: i64 = 1_797_586_205_123;

    fn rewrite(line: &[&str]) -> Result<(Vec<String>, ParsedArguments), CliError> {
        let parsed = parse_command_line(line.iter().map(|word| word.to_string()).collect()).unwrap();
        let words: Vec<String> = parsed
            .items
            .iter()
            .filter_map(|item| match item {
                CommandLineItem::Word(word) => Some(word.clone()),
                CommandLineItem::Flag { .. } => None,
            })
            .collect();
        rewrite_doctor_bundle(&words, &parsed, Path::new("/work/here"), NOW_MS)
    }

    fn path_of(rewritten: &(Vec<String>, ParsedArguments)) -> String {
        assert_eq!(rewritten.0, ["system", "bundle"]);
        match &rewritten.1.items[2] {
            CommandLineItem::Flag { name, inline_value } => {
                assert_eq!(name, PATH_FLAG);
                inline_value.clone().unwrap()
            }
            CommandLineItem::Word(_) => panic!("no --path"),
        }
    }

    #[test]
    fn the_file_name_is_the_utc_second() {
        assert_eq!(bundle_file_name(NOW_MS), "rastai-bundle-20261218T093005Z.zip");
        assert_eq!(
            bundle_file_name(1_797_586_205_000),
            "rastai-bundle-20261218T093005Z.zip"
        );
    }

    #[test]
    fn each_form_of_the_flag_gives_an_absolute_path() {
        assert_eq!(
            path_of(&rewrite(&["doctor", "--bundle"]).unwrap()),
            "/work/here/rastai-bundle-20261218T093005Z.zip"
        );
        assert_eq!(
            path_of(&rewrite(&["doctor", "--bundle", "out.zip"]).unwrap()),
            "/work/here/out.zip"
        );
        assert_eq!(
            path_of(&rewrite(&["doctor", "--bundle=sub/out.zip"]).unwrap()),
            "/work/here/sub/out.zip"
        );
        assert_eq!(
            path_of(&rewrite(&["doctor", "--bundle", "/tmp/out.zip"]).unwrap()),
            "/tmp/out.zip"
        );
    }

    #[test]
    fn global_flags_stay_and_other_lines_pass_through() {
        let rewritten = rewrite(&["doctor", "--bundle", "--json", "--dry-run"]).unwrap();
        assert!(rewritten.1.global.json && rewritten.1.global.dry_run);
        let (words, arguments) = rewrite(&["doctor"]).unwrap();
        assert_eq!(words, ["doctor"]);
        assert_eq!(arguments.items.len(), 1);
        let (words, _) = rewrite(&["system", "status"]).unwrap();
        assert_eq!(words, ["system", "status"]);
    }

    #[test]
    fn extra_words_or_flags_are_refused() {
        for line in [
            &["doctor", "--bundle", "a.zip", "b.zip"][..],
            &["doctor", "--bundle=a.zip", "b.zip"][..],
            &["doctor", "--bundle", "a.zip", "--path", "b.zip"][..],
            &["doctor", "extra", "--bundle", "a.zip"][..],
        ] {
            let refused = rewrite(line).unwrap_err();
            assert_eq!(refused.diagnostics()[0].code, "RRS-C0002", "{line:?}");
        }
    }
}

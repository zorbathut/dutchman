//! Why a result never reached its comparison, in one short line for a report: Dutchman could
//! not write the design for the check, or SolidCraft could not rebuild it.
use dutchman_core::Error;

const RESULT: &str = "the result could not be prepared for verification";

/// How much of a cause a reason quotes, in characters.
const MAX_CAUSE: usize = 300;

/// The rebuilt result could not be written for the check.
pub(crate) fn result(err: Error) -> String {
    unwritten(RESULT, &err)
}

/// The source's finished shape could not be written for the check.
pub(crate) fn original(err: Error) -> String {
    unwritten("the final solid could not be prepared for comparison", &err)
}

/// The kept steps could not be written for the check.
pub(crate) fn steps(err: Error) -> String {
    unwritten("the steps could not be prepared for the comparison", &err)
}

/// SolidCraft's replay of the result gave no bodies to compare, for the reason `why`.
pub(crate) fn replayed(why: &str) -> String {
    let cause = plain(&dutchman_core::clean_refusal(why));
    if cause.to_ascii_lowercase().contains("solidcraft") {
        format!("{RESULT}: {cause}")
    } else {
        format!("{RESULT}: SolidCraft could not check it: {cause}")
    }
}

fn unwritten(start: &str, err: &Error) -> String {
    let message = match err {
        Error::Encode(message) | Error::Restate(message) | Error::NoGeometry(message) => {
            message.clone()
        }
        other => other.to_string(),
    };
    // The guard names a field of the design file, which says nothing to a user.
    let cause = if message.contains("numeric-range guard") {
        "it holds a number that is not finite or is too large".to_owned()
    } else {
        plain(&message)
    };
    format!("{start}: Dutchman could not write the design for the check: {cause}")
}

/// `text` on one line, without paths, and cut after [`MAX_CAUSE`] characters.
fn plain(text: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    // A path can hold spaces: it runs to the next word that ends in punctuation.
    let mut in_path = false;
    for word in text.split_whitespace() {
        if !in_path {
            if !is_path(word) {
                words.push(word.chars().filter(|c| !c.is_control()).collect());
                continue;
            }
            words.push("a file".to_owned());
        }
        let end = word
            .chars()
            .next_back()
            .filter(|c| matches!(c, ':' | ';' | ',' | ')' | '"' | '\''));
        in_path = end.is_none();
        if let (Some(mark @ (':' | ';' | ',')), Some(last)) = (end, words.last_mut()) {
            last.push(mark);
        }
    }
    let line = words.join(" ");
    if line.chars().count() <= MAX_CAUSE {
        return line;
    }
    let kept: String = line.chars().take(MAX_CAUSE).collect();
    format!("{}...", kept.trim_end())
}

/// Whether `word` starts a path. One slash inside a word, as in `1/2`, is no path.
fn is_path(word: &str) -> bool {
    let word = word.trim_start_matches(['"', '\'', '(', '[']);
    word.contains('\\')
        || ["/", "~/", "./", "../"]
            .iter()
            .any(|start| word.starts_with(start) && word.len() > start.len())
        || word.matches('/').count() > 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_design_that_was_not_written_says_why() {
        assert_eq!(
            result(Error::Encode(
                "cannot build the design container: too many import features".to_owned()
            )),
            "the result could not be prepared for verification: Dutchman could not write the \
             design for the check: cannot build the design container: too many import features"
        );
        let guard = "cannot save the design: numeric-range guard at document/features/2/depth; \
                     use finite values within the supported numeric range";
        assert_eq!(
            original(Error::Encode(guard.to_owned())),
            "the final solid could not be prepared for comparison: Dutchman could not write the \
             design for the check: it holds a number that is not finite or is too large"
        );
        assert!(steps(Error::Restate("no shape".to_owned())).ends_with("for the check: no shape"));
    }

    #[test]
    fn a_failed_replay_names_the_feature_solidcraft_refused() {
        let why = replayed("feature \"Combine 1\" failed: the Boolean failed (site 12)");
        assert_eq!(
            why,
            "the result could not be prepared for verification: SolidCraft refused feature \
             \"Combine 1\": the Boolean failed"
        );
        // The JSON report shows only the refusal of a reason it can classify.
        assert_eq!(dutchman_core::classify_refusal(&why), None);
    }

    #[test]
    fn a_cause_has_no_paths_or_line_breaks_and_is_cut() {
        let start = "the result could not be prepared for verification: SolidCraft could not \
                     check it: ";
        for (why, shown) in [
            (
                "cannot run /opt/My Apps/cli: Permission denied (os error 13)",
                "cannot run a file: Permission denied (os error 13)",
            ),
            (
                "cannot wait for C:\\Program Files\\cli.exe: gone",
                "cannot wait for a file: gone",
            ),
            (
                "no scratch folder: denied at path \"/tmp/.tmpAbC\"",
                "no scratch folder: denied at path a file",
            ),
            ("one\n  two 1/2\r\nthree", "one two 1/2 three"),
        ] {
            assert_eq!(replayed(why), format!("{start}{shown}"));
        }
        let long = replayed(&"ä".repeat(MAX_CAUSE * 2));
        assert_eq!(long, format!("{start}{}...", "ä".repeat(MAX_CAUSE)));
    }
}

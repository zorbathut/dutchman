//! Rebuilding a part on the body it copies from a linked file.
//!
//! The linked file may have changed since the copy. So the body, placed and mirrored as the copy
//! states, is only tried: the whole history is rebuilt on it in SolidCraft, and it is kept only
//! when the final solid matches the one the part's own file stores.

use dutchman_core::{LinkedCopy, Loss, Model, Progress, Report, Severity};

use crate::history::{self, Linked};
use crate::{verify, DesignStates, Error, Live, Measuring, SolidCraftWriter, HISTORY};

/// Loss code of a history whose first body came from a linked file.
const LINKED_BODY: &str = "history/linked-body";

/// What came of rebuilding a part on the bodies of its linked files.
pub(crate) enum Trial {
    /// The part needs no body of a linked file, or has none to try.
    NotNeeded,
    /// The rebuilt part matches the stored one: its mapping, and what to report with it.
    Confirmed(Box<(history::Mapping, Report)>),
    /// The bodies are not used, for this reason.
    Refused(String),
}

impl Trial {
    /// How the ordinary mapping treats the linked bodies after this trial.
    pub(crate) fn refusal(&self) -> Linked<'_> {
        match self {
            Trial::Refused(why) => Linked::Refused(why),
            _ => Linked::Planned,
        }
    }
}

impl SolidCraftWriter {
    /// Rebuilds `model` on the bodies its part copies take from linked files, and checks the
    /// result against the geometry the file stores, `step`.
    pub(crate) fn try_linked_copies(
        &self,
        model: &Model,
        step: &str,
        progress: Option<&Progress<'_>>,
        stored: &DesignStates<'_>,
        source_losses: &[Loss],
    ) -> Result<Trial, Error> {
        let found = |copy: &LinkedCopy| matches!(copy, LinkedCopy::Found(_));
        if !model.linked_copies.values().any(found) {
            return Ok(Trial::NotNeeded);
        }
        if !model.linked_copies.values().all(found) {
            return Ok(Trial::Refused(
                "this part copies bodies from several files, and one of them gives no body to start from"
                    .to_owned(),
            ));
        }
        let mut notes = Report::default();
        let mut mapping = history::map_with_source_profile_check(
            model,
            &mut notes,
            self.resolved_version(),
            self.sketches,
            &mut Measuring {
                writer: self,
                model,
                step,
                progress,
                stored,
                search: None,
                rejected: None,
                choices: Default::default(),
                clock: Default::default(),
            },
            progress,
            source_losses,
            Linked::Trial,
        );
        if let Ok(history) = &mut mapping.result {
            if let Err(why) = history::base::restate(history, model) {
                mapping.result = Err(why);
            }
        }
        if let Some(why) = unfinished(&mapping) {
            return Ok(Trial::Refused(why));
        }
        self.prove_blends(model, &mut mapping, step, progress)?;
        if let Some(why) = unfinished(&mapping) {
            return Ok(Trial::Refused(why));
        }
        let Ok(history) = &mapping.result else {
            return Ok(Trial::NotNeeded);
        };
        let written = self.history_design(model, history, step, Live::History, false)?;
        match self.check(model, history, step, &written, progress, &mut notes)? {
            verify::Outcome::Matches => {}
            verify::Outcome::Differs(why) => {
                return Ok(Trial::Refused(format!(
                    "rebuilt on the body in its linked file, the part does not match the stored one ({why}); the linked file may have changed since the copy"
                )));
            }
            verify::Outcome::Unverified(why) => {
                return Ok(Trial::Refused(format!(
                    "its body is in a linked file, and SolidCraft could not check the part rebuilt on it: {why}"
                )));
            }
        }
        let mirrored = model
            .linked_copies
            .values()
            .any(|copy| matches!(copy, LinkedCopy::Found(body) if body.mirror.is_some()));
        let placement = if mirrored {
            " A mirrored copy is written as the linked body, a Mirror about the plane the copy states, and a Remove of the body it mirrors."
        } else {
            ""
        };
        notes.push_coded(
            Severity::Info,
            HISTORY,
            LINKED_BODY,
            format!(
                "The first body came from the linked file it was copied from, and the rebuilt part matches the stored one.{placement} Later edits of the linked file are not followed."
            ),
        );
        Ok(Trial::Confirmed(Box::new((mapping, notes))))
    }
}

/// Why `mapping` does not rebuild the whole part; `None` when it does.
fn unfinished(mapping: &history::Mapping) -> Option<String> {
    let why = match &mapping.result {
        Ok(history) => history.stop.as_ref()?,
        Err(why) => why,
    };
    Some(format!(
        "its body is in a linked file, which is used only when the whole part rebuilds on it: {why}"
    ))
}

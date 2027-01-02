//! What cadmpeg says it assumed about the stored states of a Fusion design. A state is evidence
//! against a rebuilt history only where cadmpeg read it as the file states it. Where it placed,
//! filled in or gave away something itself it says so in a loss, and only there: CADIR has no
//! mark for it. [`Qualifiers`] is the one place that reads those losses.
//!
//! cadmpeg keeps its codes stable, not its texts. [`reading`] says what each code means here and
//! uses the text only where the code can't say which steps or bodies are meant. A text that no
//! longer reads, or a code of the same families that isn't listed, makes the states it is about
//! unusable rather than trusted.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::CadIr;

use crate::Loss;

/// What a loss of one form says about the features or bodies it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Names {
    /// Features whose state cadmpeg inferred.
    Inferred,
    /// The same for features that change no body, so that only their state's place is assumed.
    Held,
    /// Features with no state, though they may change bodies.
    Missing,
    /// Features before which a stored history holds a body that no step accounts for.
    Unborn,
    /// The feature named after ` of feature `, whose state may lack its last changes: its history
    /// stores later states that no step accounts for.
    Short,
    /// Bodies the states hold on an assumption: a body may not exist yet at a step, no longer
    /// exist, or belong to another component.
    Bodies,
    /// As [`Names::Bodies`], followed by ` of ` and the stream that holds them.
    BodiesOfStream,
    /// Nothing usable: the states hold too few bodies.
    TooFew,
    /// Nothing: the scope has no states to use.
    NoStates,
}

/// One form of text: what leads the ids it names, after `scope <definition>: `, and what
/// follows them.
struct Form {
    lead: &'static str,
    until: &'static str,
    names: Names,
}

const fn form(lead: &'static str, until: &'static str, names: Names) -> Form {
    Form { lead, until, names }
}

/// How the losses of one code are read.
enum Reading {
    /// It takes nothing from the measures made here, for the reason given beside it.
    Harmless,
    /// The code says it all: no state of the document is evidence.
    Document,
    /// No state of the scope with the timeline it names is evidence.
    Timeline,
    /// Which component owns a body is not known for certain.
    Owners,
    /// The text says which features or bodies are meant.
    Named(&'static [Form]),
    /// The same in a loss about the states. The code has other texts, which are read as
    /// [`Reading::Owners`].
    NamedOrOwners(&'static [Form]),
}

/// The families of codes that can qualify a state. One of them that [`reading`] doesn't list
/// is new, and what it takes away is not known.
const FAMILIES: [&str; 4] = [
    "f3d/history.state",
    "f3d/history.rollback",
    "f3d/history.record-",
    "f3d/assembly.component-body-owner",
];

/// cadmpeg took a derived base's history by a guess, so the states it gives that step can be
/// another history's. The loss names the step by its source record and no design scope.
const DERIVED_BASE: &str = "f3d/history.derived-base-history-assumed";

/// Every code of those families that cadmpeg 0.7.11 has (`cadmpeg-codec-f3d`, `loss.rs`; the
/// texts are in `design_v11/states.rs`, `design_v11/mod.rs` and `f3z.rs`).
fn reading(code: &str) -> Option<Reading> {
    use Names::{Bodies, BodiesOfStream, Held, Inferred, Missing, NoStates, Short, TooFew, Unborn};
    const HELD: &str = "the states after its timeline items hold the current bodies ";
    Some(match code {
        // Only names of entities, which nothing here reads.
        "f3d/history.state-name-inherited" => Reading::Harmless,
        // Only occurrence poses and membership, which nothing here reads: a body is measured in
        // its own records. The states also give each body its final owner, and an item that
        // could have moved a body to another component is found in the timeline itself, whether
        // or not this loss is there (`measures::gives_bodies`).
        "f3d/history.state-poses-assumed" => Reading::Harmless,
        // Every candidate owner places the body alike.
        "f3d/assembly.component-body-owner-placement-agreed" => Reading::Harmless,

        "f3d/history.record-framing-failed" => Reading::Document,
        "f3d/history.rollback-unread" | "f3d/history.rollback-bound-unread" => Reading::Timeline,
        // The second counts bodies whose owner is assumed from a component's roster; it names no
        // scope and no body.
        "f3d/assembly.component-body-owner-unresolved"
        | "f3d/assembly.component-body-owner-roster-assumed" => Reading::Owners,

        "f3d/history.state-tail-assumed" => {
            Reading::Named(const { &[form("no timeline position joins the states ", ". ", Short)] })
        }
        "f3d/history.state-inferred" => Reading::Named(
            const {
                &[
                    form(
                        "the state after feature ",
                        " is taken to be state ",
                        Inferred,
                    ),
                    form("the states after features ", " are inferred: ", Inferred),
                ]
            },
        ),
        "f3d/history.state-held" => {
            Reading::Named(const { &[form("features ", " store no history state: ", Held)] })
        }
        "f3d/history.state-unread" => Reading::Named(
            const {
                &[
                    form("the states after features ", " are not stated: ", Missing),
                    form("the state after feature ", " is not stated: ", Missing),
                    form("the state before feature ", " is not stated: ", Unborn),
                ]
            },
        ),
        "f3d/history.states-unread" => Reading::Named(
            const {
                &[
                    form(
                        "the states after its timeline items are not stated: ",
                        "",
                        NoStates,
                    ),
                    form("its document has no history sources", "", NoStates),
                    form("its stored states are not read: ", "", NoStates),
                    form(
                        "the stored states do not establish production of bodies ",
                        "",
                        TooFew,
                    ),
                ]
            },
        ),
        "f3d/history.state-body-inherited" | "f3d/history.state-member-body-inherited" => {
            Reading::Named(const { &[form(HELD, " as the current geometry does", Bodies)] })
        }
        // Newer than 0.7.11: a removed body may still be in the states after its removal.
        "f3d/history.state-body-consumer-unresolved" => Reading::Named(
            const {
                &[form(
                    "the states after its timeline items keep the bodies ",
                    " whose removal has no one known timeline item: ",
                    Bodies,
                )]
            },
        ),
        "f3d/history.state-owner-assumed" => Reading::Named(
            const {
                &[form(
                    "the states after its timeline items give the bodies ",
                    " the owner ",
                    BodiesOfStream,
                )]
            },
        ),
        "f3d/assembly.component-body-owner-fallback" => Reading::NamedOrOwners(
            const {
                &[form(
                    "the states after its timeline items give the consumed bodies ",
                    " the owner ",
                    BodiesOfStream,
                )]
            },
        ),
        "f3d/history.state-body-omitted" => Reading::Named(
            const {
                &[
                    form(
                        "the states after its timeline items omit the bodies ",
                        "",
                        TooFew,
                    ),
                    // Newer than 0.7.11: a stopped history whose bodies aren't known.
                    form(
                        "the states after its timeline items omit the states of ",
                        "",
                        TooFew,
                    ),
                    form(
                        "the states after its timeline items join no body to ",
                        "",
                        TooFew,
                    ),
                ]
            },
        ),
        _ => return None,
    })
}

/// A feature and the stored history of a loss that is about that history alone, as the ids of
/// its bodies name it. `None` when the loss can't be tied to one: any body may then be meant.
pub(super) type At = (String, Option<String>);

/// The stored history a body belongs to. cadmpeg names it in the ids of a design that stores
/// several.
pub(super) fn history_of(body: &str) -> Option<&str> {
    body.strip_prefix("f3d:brep/")?
        .split_once('/')
        .map(|(name, _)| name)
}

/// The history stored in the stream `text` names after ` of `, up to `until`: a stream
/// `<folder>/BREP.<name>` holds the bodies `f3d:brep/<name>/`.
fn stream_history(text: &str, until: &str) -> Option<String> {
    let (_, stream) = text.split_once(until)?.0.split_once(" of ")?;
    let (_, file) = stream.rsplit_once('/')?;
    file.strip_prefix("BREP.").map(str::to_owned)
}

/// The history a loss about inferred states is about, in either of its forms.
fn inferred_history(text: &str) -> Option<String> {
    stream_history(text, " after state").or_else(|| {
        let (_, state) = text.split_once(" is taken to be state ")?;
        stream_history(state, ": ")
    })
}

/// What is assumed about the states of one scope.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Assumed {
    /// The features after which the state of a history is inferred.
    pub inferred: BTreeSet<At>,
    /// Some features that may change bodies have no state.
    pub missing: bool,
    /// The features before which a history holds a body that no step accounts for.
    pub unborn: BTreeSet<At>,
    /// The bodies whose presence or owner is assumed, in every state.
    pub bodies: BTreeSet<String>,
    /// The states leave bodies out, so their number is no evidence.
    pub too_few: bool,
    /// The features whose state may be short of a history's last changes, which are in the
    /// current state and in no step's.
    pub short: BTreeSet<At>,
    /// The features after which the state of a history may hold a change of another step.
    pub filled: BTreeSet<At>,
    /// The features that may change bodies and have no state.
    pub unread: BTreeSet<String>,
    /// None of the scope's states is evidence.
    pub unusable: bool,
}

/// What the reader only assumed of the stored states of a document, for the readers that have the
/// document and not its losses: the bodies a comparison of two states can't rest on, and the
/// steps and scopes whose states show no body as the steps up to there left it. Also the bodies
/// whose component is only assumed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Doubts {
    /// Held as the current geometry holds them, where no history gives them.
    inherited: BTreeSet<String>,
    /// Removed at no one known step, so that later states can still hold them.
    lingering: BTreeSet<String>,
    /// A loss about such bodies did not read: any body can be meant.
    unread: bool,
    /// The bodies whose component the reader only assumed.
    owners: BTreeSet<String>,
    /// The steps whose own state is not known.
    unread_steps: BTreeSet<String>,
    /// The steps whose state of a history was inferred, and may hold a change of another step.
    filled: BTreeSet<At>,
    /// The steps before which a history already holds a body, though no step made it.
    unborn: BTreeSet<At>,
    /// The scopes none of whose states is evidence.
    unusable: BTreeSet<String>,
    /// No state of the document is evidence.
    nothing_usable: bool,
    /// Where a timeline's rollback marker stands is not known, nor then which of its last steps
    /// the current state holds. The state stored after a step is that step's all the same.
    marker_unread: bool,
    /// What else is not certain of the design itself, and of the designs merged into it.
    own: Unproven,
    merged: Unproven,
}

/// What the reader says of the states of a design as a whole. The steps are told apart by their
/// ids alone: a step whose state is not certain in one history can hide a change in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Unproven {
    /// No state is certain.
    pub(super) all: bool,
    /// The timelines none of whose states is certain.
    pub(super) timelines: BTreeSet<String>,
    /// The features after which the state is only inferred.
    pub(super) inferred: BTreeSet<String>,
    /// The features from which on the states can lack changes that no step accounts for.
    pub(super) short: BTreeSet<String>,
    /// Any body can be one whose component is only assumed.
    owners_unsure: bool,
}

impl Unproven {
    /// Notes what a loss with this code and text, without what it is addressed to, says. A step
    /// that stores no state (`f3d/history.state-held`) changes no body, so the state it is given
    /// is no assumption about one.
    fn take(&mut self, code: &str, text: &str) {
        match reading(code) {
            Some(Reading::Document) => self.all = true,
            Some(Reading::Timeline) => {
                let timeline = text
                    .strip_prefix("timeline ")
                    .and_then(|text| text.split_once(": "));
                match timeline {
                    Some((id, _)) => {
                        self.timelines.insert(id.to_owned());
                    }
                    None => self.all = true,
                }
            }
            Some(Reading::Named(forms))
                if matches!(
                    code,
                    "f3d/history.state-inferred" | "f3d/history.state-tail-assumed"
                ) =>
            {
                let found =
                    scoped(text).and_then(|text| forms.iter().find_map(|form| named(form, text)));
                let ids = |ids: Vec<&str>| ids.into_iter().map(str::to_owned).collect::<Vec<_>>();
                match found {
                    Some((Names::Inferred, steps)) => self.inferred.extend(ids(steps)),
                    Some((Names::Short, steps)) => self.short.extend(ids(steps)),
                    _ => self.all = true,
                }
            }
            None if FAMILIES.iter().any(|family| code.starts_with(family)) => self.all = true,
            _ => {}
        }
    }

    fn add(&mut self, other: Self) {
        self.all |= other.all;
        self.timelines.extend(other.timelines);
        self.inferred.extend(other.inferred);
        self.short.extend(other.short);
        self.owners_unsure |= other.owners_unsure;
    }
}

/// What a loss about one scope says of it.
fn scoped(text: &str) -> Option<&str> {
    text.strip_prefix("scope ")?
        .split_once(": ")
        .map(|(_, text)| text)
}

/// The step a [`DERIVED_BASE`] loss with this text names by its source record, among those that
/// `may_be` it.
fn derived_base_step<'a>(
    text: &str,
    ir: &'a CadIr,
    may_be: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    let (record, _) = text
        .strip_prefix("scope ")?
        .split_once(": it is taken to commit ")?;
    ir.design
        .features
        .iter()
        .filter(|feature| may_be(feature.id.as_str()))
        .find(|feature| feature.native_ref.as_ref().map(|id| id.as_str()) == Some(record))
        .map(|feature| feature.id.as_str())
}

/// Whether the record `id` came from a design that was merged into another: cadmpeg then writes
/// `f3d:<its place>@` before the rest of the id.
fn of_merged_design(id: &str) -> bool {
    id.strip_prefix("f3d:")
        .and_then(|rest| rest.split(':').next())
        .is_some_and(|scope| scope.contains('@'))
}

impl Doubts {
    /// Reads `losses`, which the reader of the document `ir` reported.
    pub(crate) fn read(losses: &[Loss], ir: &CadIr) -> Self {
        let mut read = Self::default();
        let (markers, losses_of_states): (Vec<&Loss>, Vec<&Loss>) =
            losses.iter().partition(|loss| {
                let how = loss.code.as_deref().and_then(reading);
                matches!(how, Some(Reading::Timeline))
            });
        let markers = Qualifiers::read(markers, ir, "", true);
        read.marker_unread =
            markers.unusable || markers.scopes.values().any(|scope| scope.unusable);
        read.take_steps(Qualifiers::read(losses_of_states, ir, "", true), ir);
        for loss in losses {
            let Some(code) = loss.code.as_deref() else {
                continue;
            };
            let (from, text) = addressed(&loss.detail);
            let unproven = if from.is_some() {
                &mut read.merged
            } else {
                &mut read.own
            };
            unproven.take(code, text);
            if code == DERIVED_BASE {
                let merged = from.is_some();
                match derived_base_step(text, ir, |step| of_merged_design(step) == merged) {
                    Some(step) => {
                        unproven.inferred.insert(step.to_owned());
                    }
                    None => unproven.all = true,
                }
                continue;
            }
            let of_owners = matches!(
                code,
                "f3d/history.state-owner-assumed"
                    | "f3d/assembly.component-body-owner-fallback"
                    | "f3d/assembly.component-body-owner-unresolved"
                    | "f3d/assembly.component-body-owner-roster-assumed"
            );
            let bodies = match code {
                _ if of_owners => &mut read.owners,
                "f3d/history.state-body-inherited" | "f3d/history.state-member-body-inherited" => {
                    &mut read.inherited
                }
                "f3d/history.state-body-consumer-unresolved" => &mut read.lingering,
                _ => continue,
            };
            let ids = match (reading(code), scoped(text)) {
                (Some(Reading::Named(forms) | Reading::NamedOrOwners(forms)), Some(text)) => {
                    forms.iter().find_map(|form| named(form, text))
                }
                _ => None,
            };
            match ids {
                Some((_, ids)) => bodies.extend(ids.into_iter().map(str::to_owned)),
                None if of_owners => unproven.owners_unsure = true,
                None => read.unread = true,
            }
        }
        read
    }

    pub(crate) fn add(&mut self, other: Self) {
        self.inherited.extend(other.inherited);
        self.lingering.extend(other.lingering);
        self.unread |= other.unread;
        self.owners.extend(other.owners);
        self.own.add(other.own);
        self.merged.add(other.merged);
        self.unread_steps.extend(other.unread_steps);
        self.filled.extend(other.filled);
        self.unborn.extend(other.unborn);
        self.unusable.extend(other.unusable);
        self.nothing_usable |= other.nothing_usable;
        self.marker_unread |= other.marker_unread;
    }

    /// What is not certain of the states around `feature`, for a use that needs them proven.
    /// [`Self::is_empty`] does not count it.
    pub(super) fn unproven(&self, feature: &str) -> &Unproven {
        if of_merged_design(feature) {
            &self.merged
        } else {
            &self.own
        }
    }

    /// Whether the reader only assumed which component owns `body` around `feature`.
    pub(super) fn owner_assumed(&self, feature: &str, body: &str) -> bool {
        self.unproven(feature).owners_unsure || self.owners.contains(body)
    }

    /// The same around any step, whichever design it came from.
    pub(super) fn owner_assumed_anywhere(&self, body: &str) -> bool {
        self.own.owners_unsure || self.merged.owners_unsure || self.owners.contains(body)
    }

    /// Takes what `read` says of the steps and scopes of `ir`.
    fn take_steps(&mut self, read: Qualifiers, ir: &CadIr) {
        self.nothing_usable |= read.unusable;
        if read.scopes.is_empty() {
            return;
        }
        let states = ir
            .design
            .evaluations
            .iter()
            .filter_map(|evaluation| Some(&evaluation.content.as_ref()?.delta.records));
        let known: BTreeSet<&str> = std::iter::once(&ir.geometry)
            .chain(states)
            .flat_map(|topology| &topology.bodies)
            .filter_map(|body| history_of(body.id.as_str()))
            .collect();
        // A history no body names can be that of any.
        let at = |(step, history): At| {
            let history = history.filter(|history| known.contains(history.as_str()));
            (step, history)
        };
        for (scope, assumed) in read.scopes {
            if assumed.unusable {
                self.unusable.insert(scope);
            }
            self.unread_steps.extend(assumed.unread);
            self.filled.extend(assumed.filled.into_iter().map(at));
            self.unborn.extend(assumed.unborn.into_iter().map(at));
        }
    }

    /// Whether the states of `scope` are evidence at all.
    pub(super) fn usable(&self, scope: &str) -> bool {
        !self.nothing_usable && !self.unusable.contains(scope)
    }

    /// Whether every state may hold `body` as the design ends with it, whatever a step did to it.
    pub(super) fn inherits(&self, body: &str) -> bool {
        self.unread || self.inherited.contains(body)
    }

    /// Whether the state after `step` may hold a change that another step made to `body`.
    pub(super) fn filled(&self, step: &str, body: &str) -> bool {
        concerns(&self.filled, step, body)
    }

    /// Whether the state before `step` holds `body` although no step is known to have made it.
    pub(super) fn unborn(&self, step: &str, body: &str) -> bool {
        concerns(&self.unborn, step, body)
    }

    /// Whether the state after `step` is not known, so that it may have changed any body.
    pub(crate) fn step_unread(&self, step: &str) -> bool {
        self.nothing_usable
            || self.marker_unread
            || !self.unusable.is_empty()
            || self.unread_steps.contains(step)
    }

    /// Whether no body is held on an assumption that a comparison of two states can't rest on.
    /// What is said of owners does not count.
    pub(super) fn doubts_no_body(&self) -> bool {
        !self.unread && self.inherited.is_empty() && self.lingering.is_empty()
    }

    pub(super) fn unread(&self) -> bool {
        self.unread
    }

    /// Whether a stored state that holds `body` as `held` says nothing of its shape there.
    /// `ends` is how the current geometry holds it.
    pub(super) fn hides<T: PartialEq>(&self, body: &str, held: &T, ends: Option<&T>) -> bool {
        match ends {
            Some(ends) => self.inherited.contains(body) && ends == held,
            None => self.lingering.contains(body),
        }
    }
}

/// The assumptions cadmpeg reports about the stored states of one document, by scope.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Qualifiers {
    scopes: BTreeMap<String, Assumed>,
    /// No state of the document is evidence.
    unusable: bool,
    /// Which component owns a body is not known for certain, in any state.
    pub(super) owners_unsure: bool,
    /// The losses that were not understood, which made states unusable for that reason alone.
    unreadable: Vec<String>,
}

/// Whom a loss is about: the design it names after `xref `, if it does, and its text.
fn addressed(detail: &str) -> (Option<&str>, &str) {
    let Some(rest) = detail.strip_prefix("xref ") else {
        return (None, detail);
    };
    let marked = [": scope ", ": timeline "]
        .iter()
        .filter_map(|marker| rest.find(marker))
        .min()
        .or_else(|| rest.find(": "));
    match marked.and_then(|at| Some((rest.get(..at)?, rest.get(at.checked_add(2)?..)?))) {
        Some((from, text)) => (Some(from), text),
        None => (Some(rest), ""),
    }
}

/// Whether a loss addressed to `from` is about the document `name`, which is the one read first
/// when it is on `top`. Newer cadmpeg versions quote the name.
fn addressed_to(from: Option<&str>, name: &str, top: bool) -> bool {
    from.map_or(top, |from| from == name || from == format!("{name:?}"))
}

impl Qualifiers {
    /// Reads `losses` for the document `ir`, which was read as `name`. `top` when it is the
    /// converted design itself: a loss about a design it references carries `xref <name>: `.
    pub(super) fn read<'l>(
        losses: impl IntoIterator<Item = &'l Loss>,
        ir: &CadIr,
        name: &str,
        top: bool,
    ) -> Self {
        let features: BTreeSet<&str> = ir
            .design
            .features
            .iter()
            .map(|feature| feature.id.as_str())
            .collect();
        let mut read = Self::default();
        for loss in losses {
            let Some(code) = loss.code.as_deref() else {
                continue;
            };
            if code == DERIVED_BASE {
                read.derived_base(&loss.detail, ir, name, top);
                continue;
            }
            let how = reading(code);
            if how.is_none() && !FAMILIES.iter().any(|family| code.starts_with(family)) {
                continue;
            }
            let (from, text) = addressed(&loss.detail);
            // Another document's loss, unless it can only be this one's.
            let ours = addressed_to(from, name, top);
            let scoped = text
                .strip_prefix("scope ")
                .and_then(|text| text.split_once(": "))
                .filter(|(id, _)| {
                    ir.design
                        .scopes
                        .iter()
                        .any(|scope| scope.definition.as_str() == *id)
                });
            let mut unreadable = false;
            match (how, scoped) {
                (Some(Reading::Harmless), _) => {}
                (Some(Reading::Document), _) => read.unusable |= ours,
                (Some(Reading::Owners), _) => read.owners_unsure |= ours,
                (Some(Reading::Timeline), _) => {
                    let scope =
                        text.strip_prefix("timeline ")
                            .and_then(|text| text.split_once(": "))
                            .and_then(|(id, _)| {
                                ir.design.scopes.iter().find(|scope| {
                                    scope.roots.iter().any(|root| root.as_str() == id)
                                })
                            });
                    match scope {
                        Some(scope) => read.scope(scope.definition.as_str()).unusable = true,
                        None => unreadable = ours,
                    }
                }
                (Some(Reading::NamedOrOwners(_)), None) => read.owners_unsure |= ours,
                (_, None) => unreadable = ours,
                (Some(Reading::NamedOrOwners(forms)), Some((scope, text))) => {
                    if !read.scope(scope).take(forms, text, &features) {
                        read.owners_unsure = true;
                    }
                }
                (Some(Reading::Named(forms)), Some((scope, text))) => {
                    if !read.scope(scope).take(forms, text, &features) {
                        read.scope(scope).unusable = true;
                        read.unreadable.push(format!("{code}: {}", loss.detail));
                    }
                }
                (None, Some((scope, _))) => {
                    read.scope(scope).unusable = true;
                    read.unreadable.push(format!("{code}: {}", loss.detail));
                }
            }
            if unreadable {
                read.unusable = true;
                read.unreadable.push(format!("{code}: {}", loss.detail));
            }
        }
        read
    }

    /// Marks the state after the step a [`DERIVED_BASE`] loss names as inferred, in every body.
    fn derived_base(&mut self, detail: &str, ir: &CadIr, name: &str, top: bool) {
        let (from, text) = addressed(detail);
        if !addressed_to(from, name, top) {
            return;
        }
        let Some(step) = derived_base_step(text, ir, |_| true) else {
            self.unusable = true;
            self.unreadable.push(format!("{DERIVED_BASE}: {detail}"));
            return;
        };
        for scope in &ir.design.scopes {
            let at = (step.to_owned(), None);
            self.scope(scope.definition.as_str()).inferred.insert(at);
        }
    }

    fn scope(&mut self, scope: &str) -> &mut Assumed {
        self.scopes.entry(scope.to_owned()).or_default()
    }

    /// Whether a history of some scope may lack its last changes.
    pub(super) fn short(&self) -> bool {
        self.scopes.values().any(|scope| !scope.short.is_empty())
    }

    /// What is assumed about the states of `scope`. `None` when none of them is evidence.
    /// `held` says whether a body is one the document holds, now or in a state: a loss naming
    /// any other body was not understood.
    pub(super) fn of(&self, scope: &str, held: impl Fn(&str) -> bool) -> Option<Assumed> {
        if self.unusable {
            return None;
        }
        let assumed = self.scopes.get(scope).cloned().unwrap_or_default();
        (!assumed.unusable && assumed.bodies.iter().all(|body| held(body))).then_some(assumed)
    }

    /// The losses about the states that were not understood. A pin whose texts moved, or that
    /// has a new code, shows here.
    #[cfg(test)]
    pub(super) fn unreadable(&self) -> &[String] {
        &self.unreadable
    }
}

impl Assumed {
    /// Notes what `text` says in the first of `forms` that fits it. False when none does, or it
    /// names a feature the design doesn't have.
    fn take(&mut self, forms: &[Form], text: &str, features: &BTreeSet<&str>) -> bool {
        let Some((names, ids)) = forms.iter().find_map(|form| named(form, text)) else {
            return false;
        };
        let owned = |ids: Vec<&str>| ids.into_iter().map(str::to_owned).collect::<Vec<_>>();
        if matches!(
            names,
            Names::Inferred | Names::Held | Names::Missing | Names::Unborn | Names::Short
        ) && !ids.iter().all(|id| features.contains(id))
        {
            return false;
        }
        match names {
            Names::Inferred | Names::Held => {
                if names == Names::Inferred {
                    let history = inferred_history(text);
                    let at = ids.iter().map(|id| ((*id).to_owned(), history.clone()));
                    self.filled.extend(at);
                }
                let history = stream_history(text, " after state");
                let at = owned(ids).into_iter().map(|id| (id, history.clone()));
                self.inferred.extend(at);
            }
            Names::Missing => {
                self.missing = true;
                self.unread.extend(owned(ids));
            }
            Names::Unborn => {
                let history = stream_history(text, " holds a body");
                let at = owned(ids).into_iter().map(|id| (id, history.clone()));
                self.unborn.extend(at);
            }
            Names::Short => {
                let history = stream_history(text, ", which it stores");
                let at = owned(ids).into_iter().map(|id| (id, history.clone()));
                self.short.extend(at);
            }
            Names::Bodies | Names::BodiesOfStream => self.bodies.extend(owned(ids)),
            Names::TooFew => self.too_few = true,
            Names::NoStates => self.unusable = true,
        }
        true
    }
}

/// Whether one of `losses` is about `step` and the history of `body`, or one that isn't known.
fn concerns(losses: &BTreeSet<At>, step: &str, body: &str) -> bool {
    losses.iter().any(|(at, history)| {
        at == step
            && history
                .as_deref()
                .zip(history_of(body))
                .is_none_or(|(history, own)| history == own)
    })
}

/// The ids `text` names in `form`, or `None` when it has another form.
fn named<'t>(form: &Form, text: &'t str) -> Option<(Names, Vec<&'t str>)> {
    let rest = text.strip_prefix(form.lead)?;
    if matches!(form.names, Names::TooFew | Names::NoStates) {
        return Some((form.names, Vec::new()));
    }
    let rest = match form.names {
        Names::Short => rest.split_once(" of feature ")?.1,
        _ => rest,
    };
    let (mut ids, _) = rest.split_once(form.until)?;
    if form.names == Names::BodiesOfStream {
        ids = ids.rsplit_once(" of ")?.0;
    }
    let ids: Vec<&str> = ids.split(", ").collect();
    ids.iter()
        .all(|id| !id.is_empty())
        .then_some((form.names, ids))
}

#[cfg(test)]
#[path = "qualified/tests.rs"]
mod tests;

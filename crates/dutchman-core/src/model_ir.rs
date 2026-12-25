//! A model's CADIR document together with the history rows projected from it.
//!
//! Projecting the design layer reads the whole history, which takes a large share of a big
//! assembly's conversion. The rows and their messages are therefore kept beside the document
//! they came from and handed to every later reader. They cannot go stale: the document is
//! reachable for writing only through `DerefMut`, and that drops them first. Only the display
//! records, which the projection does not read, can be released without that.

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cadmpeg_ir::CadIr;
use serde_json::Value;

use crate::assembly::consumed::StepBodies;
use crate::design_history::states::Doubts;
use crate::design_history::StatedFeature;
use crate::Report;

/// The arenas of the model-history view that mapping a reference sketch reads.
pub const SKETCH_ARENAS: &[&str] = &[
    "features",
    "parameters",
    "sketch_constraints",
    "sketch_entities",
    "sketches",
];

/// One projection of a document: its rows, and what it reported.
#[derive(Clone, Debug, Default)]
pub struct History {
    rows: Option<Value>,
    notes: Report,
    stated: BTreeMap<String, StatedFeature>,
}

impl History {
    fn of(ir: &CadIr, doubts: &Doubts) -> Self {
        let mut notes = Report::default();
        let (rows, stated) = match crate::design_history::project_doubting(ir, doubts, &mut notes) {
            Some((rows, projected)) => (Some(rows), projected.stated),
            None => (None, BTreeMap::new()),
        };
        Self {
            rows,
            notes,
            stated,
        }
    }

    /// What the design states about each feature with an operand that was not read, by
    /// feature id.
    #[must_use]
    pub fn stated(&self) -> &BTreeMap<String, StatedFeature> {
        &self.stated
    }

    /// Records the messages of the projection, in the order it gave them.
    pub fn tell(&self, report: &mut Report) {
        report.append(self.notes.clone());
    }

    /// The projected arenas by name, or `None` when the design layer projects no history.
    #[must_use]
    pub fn rows(&self) -> Option<&Value> {
        self.rows.as_ref()
    }

    /// [`History::rows`], handed over.
    #[must_use]
    pub fn into_rows(self) -> Option<Value> {
        self.rows
    }
}

/// What is held of the last projection.
#[derive(Clone, Default)]
enum Rows {
    #[default]
    None,
    /// The whole projection.
    Whole(Arc<History>),
    /// The arenas in [`SKETCH_ARENAS`] only, parameters included.
    Sketches(Arc<Value>),
}

/// The feature rows of a projection, shared with the document that keeps them.
#[derive(Clone, Default)]
pub struct FeatureRows(Rows);

impl Deref for FeatureRows {
    type Target = [Value];

    fn deref(&self) -> &[Value] {
        let rows = match &self.0 {
            Rows::None => None,
            Rows::Whole(history) => history.rows(),
            Rows::Sketches(rows) => Some(rows.as_ref()),
        };
        rows.and_then(|rows| rows.get("features"))
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Default)]
struct Kept {
    rows: Rows,
    /// Whether the projection gave no rows. Known once it ran, and kept when its rows go.
    empty: Option<bool>,
    step_bodies: Option<Arc<StepBodies>>,
}

/// A CADIR document and the history rows projected from it.
///
/// It reads as the document it holds. Every mutable access drops the kept rows, so rows that
/// are there always belong to the document as it is. Releasing display records keeps them.
pub struct ModelIr {
    document: CadIr,
    kept: Mutex<Kept>,
    /// What the reader reported as assumed in the stored states. A change of the document keeps
    /// it: it names bodies, not rows.
    doubts: Arc<Doubts>,
}

impl ModelIr {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The document alone.
    #[must_use]
    pub fn into_inner(self) -> CadIr {
        self.document
    }

    /// The projected history: the kept one, else a new one that is not kept.
    #[must_use]
    pub fn history(&self) -> Arc<History> {
        let mut kept = self.kept();
        if let Rows::Whole(history) = &kept.rows {
            return Arc::clone(history);
        }
        let history = Arc::new(History::of(&self.document, &self.doubts));
        kept.empty = Some(history.rows().is_none());
        history
    }

    /// The projected feature rows, none when the design layer projects no history. Rows
    /// reduced to those of the sketches still hold every one of them.
    #[must_use]
    pub fn feature_rows(&self) -> FeatureRows {
        let kept = self.kept().rows.clone();
        FeatureRows(match kept {
            Rows::None => Rows::Whole(self.history()),
            rows => rows,
        })
    }

    /// [`ModelIr::history`], kept for the readers after this one.
    pub(crate) fn keep_history(&self) -> Arc<History> {
        let history = self.history();
        self.kept().rows = Rows::Whole(Arc::clone(&history));
        history
    }

    /// [`ModelIr::history`] for a reader that needs rows of its own: kept rows are handed over
    /// rather than copied, and are not kept any longer.
    #[must_use]
    pub fn take_history(&self) -> History {
        let history = self.history();
        if history.rows().is_some() {
            // Dropped first, so that this is the only holder unless a copy of the model shares it.
            self.release_history();
        }
        Arc::try_unwrap(history).unwrap_or_else(|shared| (*shared).clone())
    }

    /// Takes what the reader of the document reported as assumed in its stored states.
    pub(crate) fn doubt(&mut self, doubts: Arc<Doubts>) {
        self.kept = Mutex::default();
        self.doubts = doubts;
    }

    /// `document`, a slice of the same source, with what its reader reported as assumed.
    #[must_use]
    pub fn beside(&self, document: CadIr) -> Self {
        let mut ir = Self::from(document);
        ir.doubt(Arc::clone(&self.doubts));
        ir
    }

    /// What [`ModelIr::doubt`] took.
    pub(crate) fn doubts(&self) -> &Arc<Doubts> {
        &self.doubts
    }

    /// Keeps what the stored states show of the bodies each step changes. Finding it composes
    /// every state of the history.
    pub(crate) fn keep_step_bodies(&self, found: StepBodies) {
        self.kept().step_bodies = Some(Arc::new(found));
    }

    /// What [`ModelIr::keep_step_bodies`] kept of the document as it is.
    pub(crate) fn step_bodies(&self) -> Option<Arc<StepBodies>> {
        self.kept().step_bodies.clone()
    }

    /// Drops the kept rows, for a model that is set aside while others are read.
    pub(crate) fn release_history(&self) {
        self.kept().rows = Rows::None;
    }

    /// Drops the display meshes. The projection reads the design layer, which states a mesh by
    /// its id only, so the kept rows stay.
    pub(crate) fn release_meshes(&mut self) {
        self.document.model.tessellations = Vec::new();
    }

    /// Keeps the appearance bindings that `keep` accepts. The projection reads none of them, so
    /// the kept rows stay.
    pub(crate) fn retain_appearance_bindings(
        &mut self,
        keep: impl FnMut(&cadmpeg_ir::appearance::AppearanceBinding) -> bool,
    ) {
        self.document.model.appearance_bindings.retain(keep);
    }

    /// Whether the design layer projects no history at all.
    #[must_use]
    pub fn projects_nothing(&self) -> bool {
        let known = self.kept().empty;
        known.unwrap_or_else(|| self.history().rows().is_none())
    }

    /// The arenas in [`SKETCH_ARENAS`] of the document's JSON view, as one object.
    ///
    /// # Errors
    /// Returns an error if the document cannot be serialized.
    pub fn sketch_rows(&self) -> Result<Arc<Value>, serde_json::Error> {
        // The Onshape reader's own rows stand in the place of projected ones in that view.
        if self.document.native.namespace_any("onshape").is_some() {
            let mut view = crate::ir_wire::to_value(&self.document)?;
            let rows = view.get_mut("model").map(Value::take);
            return Ok(Arc::new(sketch_arenas(rows)));
        }
        if let Rows::Sketches(rows) = &self.kept().rows {
            return Ok(Arc::clone(rows));
        }
        let history = self.history();
        let rows = match Arc::try_unwrap(history) {
            Ok(own) => sketch_arenas(own.into_rows()),
            // Copy only the arenas asked for: the others can be many times their size.
            Err(shared) => Value::Object(
                SKETCH_ARENAS
                    .iter()
                    .filter_map(|name| {
                        let rows = shared.rows()?.get(*name)?;
                        Some(((*name).to_owned(), rows.clone()))
                    })
                    .collect(),
            ),
        };
        self.with_parameters(rows).map(Arc::new)
    }

    /// Reduces kept rows to what [`ModelIr::sketch_rows`] reads: once a design is split into
    /// its components, nothing else of its own history is mapped.
    pub(crate) fn keep_sketch_rows(&self) {
        if self.document.native.namespace_any("onshape").is_some() {
            self.release_history();
            return;
        }
        let mut kept = self.kept();
        kept.rows = match std::mem::take(&mut kept.rows) {
            Rows::Whole(history) => {
                let rows = Arc::try_unwrap(history).unwrap_or_else(|shared| (*shared).clone());
                match self.with_parameters(sketch_arenas(rows.into_rows())) {
                    Ok(rows) => Rows::Sketches(Arc::new(rows)),
                    // The next reader projects again and says what is wrong.
                    Err(_) => Rows::None,
                }
            }
            rows => rows,
        };
    }

    fn with_parameters(&self, mut rows: Value) -> Result<Value, serde_json::Error> {
        if let (Some(parameters), Some(fields)) = (
            crate::ir_wire::parameters(&self.document)?,
            rows.as_object_mut(),
        ) {
            fields.insert("parameters".to_owned(), Value::Array(parameters));
        }
        Ok(rows)
    }
}

/// The arenas in [`SKETCH_ARENAS`] of `model`, moved out of it.
fn sketch_arenas(model: Option<Value>) -> Value {
    let Some(Value::Object(mut model)) = model else {
        return Value::Object(serde_json::Map::new());
    };
    Value::Object(
        SKETCH_ARENAS
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), model.remove(*name)?)))
            .collect(),
    )
}

impl From<CadIr> for ModelIr {
    fn from(document: CadIr) -> Self {
        Self {
            document,
            kept: Mutex::default(),
            doubts: Arc::default(),
        }
    }
}

impl Deref for ModelIr {
    type Target = CadIr;

    fn deref(&self) -> &CadIr {
        &self.document
    }
}

impl DerefMut for ModelIr {
    fn deref_mut(&mut self) -> &mut CadIr {
        *self.kept.get_mut().unwrap_or_else(PoisonError::into_inner) = Kept::default();
        &mut self.document
    }
}

impl Clone for ModelIr {
    /// The copy holds the same document, so it shares the kept rows.
    fn clone(&self) -> Self {
        Self {
            document: self.document.clone(),
            kept: Mutex::new(self.kept().clone()),
            doubts: Arc::clone(&self.doubts),
        }
    }
}

impl std::fmt::Debug for ModelIr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.document.fmt(f)
    }
}

impl PartialEq for ModelIr {
    fn eq(&self, other: &Self) -> bool {
        self.document == other.document
    }
}

impl PartialEq<CadIr> for ModelIr {
    fn eq(&self, other: &CadIr) -> bool {
        self.document == *other
    }
}

impl PartialEq<ModelIr> for CadIr {
    fn eq(&self, other: &ModelIr) -> bool {
        *self == other.document
    }
}

impl serde::Serialize for ModelIr {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.document.serialize(serializer)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;

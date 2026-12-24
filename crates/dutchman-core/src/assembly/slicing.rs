//! One shared row index for component extraction. The index borrows every row: geometry from
//! the document's JSON view, history from the projection kept with the model.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::{History, ModelIr};

/// The arena of history bodies: bodies only an earlier history state holds.
const HISTORY_BODIES: &str = "history_bodies";

/// The rows component slices are taken from: the document's own, and the history rows projected
/// from it, which stay shared with the model.
pub(super) struct Source {
    geometry: Map<String, Value>,
    model: Map<String, Value>,
    history: Arc<History>,
}

impl Source {
    /// The rows of `ir`, and the document the assembly algorithms inspect and edit: the arenas
    /// they read and the native placement records. Extracted parts retain every header field
    /// and omit native records.
    pub fn of(ir: &ModelIr) -> Result<(Self, Value), String> {
        let history = ir.keep_history();
        // The history rows stay out of the view, so that they are not copied into it.
        let view = crate::ir_wire::with_rows(ir, None).map_err(|err| err.to_string())?;
        let Value::Object(mut fields) = view else {
            return Err("the document is malformed".to_owned());
        };
        let mut home = |name: &str| match fields.remove(name) {
            Some(Value::Object(rows)) => Ok(rows),
            _ => Err(format!("the {name} is malformed")),
        };
        let source = Self {
            geometry: home("geometry")?,
            model: home("model")?,
            history,
        };
        let native = fields.remove("native");
        let mut model = Map::new();
        for name in [
            "product_definitions",
            "occurrences",
            "assembly_joints",
            "features",
            "parameters",
            "appearance_bindings",
        ] {
            if let Some(rows) = source.model_arena(name) {
                model.insert(name.to_owned(), Value::Array(rows.to_vec()));
            }
        }
        let bodies = source
            .geometry
            .get("bodies")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        fields.insert(
            "geometry".to_owned(),
            serde_json::json!({ "bodies": bodies }),
        );
        fields.insert("model".to_owned(), Value::Object(model));
        if let Some(Value::Object(mut native)) = native {
            if let Some(Value::Object(mut arenas)) = native.remove("f3d") {
                let selected: Map<String, Value> = [
                    "xref_designs",
                    "xref_references",
                    "design_component_occurrences",
                    "display_poses",
                ]
                .into_iter()
                .filter_map(|name| Some((name.to_owned(), arenas.remove(name)?)))
                .collect();
                fields.insert("native".to_owned(), serde_json::json!({ "f3d": selected }));
            }
        }
        Ok((source, Value::Object(fields)))
    }

    /// The rows of one arena of the model's view. The document's own stand before projected
    /// ones, as in `ir_wire::to_value`.
    fn model_arena(&self, name: &str) -> Option<&[Value]> {
        self.model
            .get(name)
            .or_else(|| self.history.rows()?.get(name))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
    }

    /// Every arena of the geometry, then every arena of the model's view, by name.
    fn arenas(&self) -> impl Iterator<Item = (&str, &[Value])> {
        let model: BTreeSet<&str> = self
            .model
            .keys()
            .chain(
                self.history
                    .rows()
                    .and_then(Value::as_object)
                    .into_iter()
                    .flat_map(Map::keys),
            )
            .map(String::as_str)
            .collect();
        let geometry: BTreeMap<&str, &Value> = self
            .geometry
            .iter()
            .map(|(name, rows)| (name.as_str(), rows))
            .collect();
        geometry
            .into_iter()
            .filter_map(|(name, rows)| Some((name, rows.as_array()?.as_slice())))
            .chain(
                model
                    .into_iter()
                    .filter_map(move |name| Some((name, self.model_arena(name)?))),
            )
    }

    pub fn sketch_profile_counts(&self) -> Result<BTreeMap<String, usize>, String> {
        self.model_arena("sketches")
            .into_iter()
            .flatten()
            .map(|row| {
                let id = row
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("a sketch has no id")?;
                let profiles = match row.get("profiles") {
                    None => 0,
                    Some(profiles) => profiles
                        .as_array()
                        .ok_or("a sketch's profiles are not a list")?
                        .len(),
                };
                Ok((id.to_owned(), profiles))
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    pub arena: &'a str,
    pub row: &'a Value,
}

/// A component whose history could not be sliced out of the design. Ordered by name for the report.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Refused {
    /// The component's name, as the report shows it; empty until the note names a definition.
    pub name: String,
    /// The definition id; empty for the design's own bodies.
    pub id: String,
    pub why: String,
}

pub(super) struct Index<'a> {
    pub document: &'a Value,
    /// A model holding only the entries the topology rows share, for reading a row whole.
    shared: Value,
    pub rows: BTreeMap<String, Entry<'a>>,
    /// Unordered children whose v11 wire stores only the parent pointer.
    pub children: BTreeMap<String, Vec<String>>,
    /// Reverse presentation edges, shared by all component slices. Ids are
    /// complete identities, including instance scope; suffixes are not aliases.
    pub bindings: BTreeMap<&'a str, Vec<&'a Value>>,
    /// History bodies by the feature that produces or consumes them. A slice keeping
    /// either feature carries the complete nested body with it.
    pub nests: BTreeMap<String, Vec<String>>,
    /// The records of the stored history states, read when the first slice with a history asks.
    states: std::sync::OnceLock<Result<super::stored_states::Index, String>>,
    /// What the reader reported as assumed in those states.
    pub doubts: std::sync::Arc<crate::design_history::states::Doubts>,
    /// What the references of the design's steps are looked up in, read when a slice asks.
    lookup: std::sync::OnceLock<Result<super::foreign::Lookup, String>>,
    /// What the report says of sketches taken over from another component.
    pub notes: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// What the report says of sketches and planes of other components whose place is not certain.
    pub unsure: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// The components whose history could not be sliced out and which came across as geometry
    /// alone, each with why. Slicing runs on several threads, so the list is shared.
    pub refused: std::sync::Mutex<Vec<Refused>>,
    /// The steps of other components that change a part's bodies but could not be put into it:
    /// the component, the step, and why.
    pub declined: std::sync::Mutex<BTreeSet<(String, String, &'static str)>>,
}

impl<'a> Index<'a> {
    fn empty(document: &'a Value) -> Self {
        let mut bindings: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
        for binding in document
            .pointer("/model/appearance_bindings")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            // Parts are shared by every placement of their definition. Scoped
            // assignments cannot be copied into that shared definition.
            if ["path", "state"].iter().any(|key| {
                binding
                    .get("target")
                    .and_then(|target| target.get(key))
                    .is_some_and(|value| !value.is_null())
            }) {
                continue;
            }
            if let Some(target) = binding
                .pointer("/target/entity/value")
                .and_then(Value::as_str)
            {
                bindings.entry(target).or_default().push(binding);
            }
        }
        Self {
            document,
            shared: Value::Null,
            rows: BTreeMap::new(),
            children: BTreeMap::new(),
            bindings,
            nests: BTreeMap::new(),
            states: std::sync::OnceLock::new(),
            doubts: std::sync::Arc::default(),
            lookup: std::sync::OnceLock::new(),
            notes: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            unsure: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            refused: std::sync::Mutex::new(Vec::new()),
            declined: std::sync::Mutex::new(BTreeSet::new()),
        }
    }

    /// The stored history states of `ir`, the document this index was made from.
    pub fn states(&self, ir: &cadmpeg_ir::CadIr) -> Result<&super::stored_states::Index, String> {
        self.states
            .get_or_init(|| super::stored_states::Index::doubting(ir, &self.doubts))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// [`Self::states`], when a slice asked for them.
    pub fn read_states(&self) -> Option<&super::stored_states::Index> {
        self.states.get()?.as_ref().ok()
    }

    /// The references of `ir`, the document this index was made from.
    pub fn lookup(&self, ir: &cadmpeg_ir::CadIr) -> Result<&super::foreign::Lookup, String> {
        self.lookup
            .get_or_init(|| super::foreign::Lookup::new(ir))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn decline(&self, definition: &str, step: &str, why: &'static str) {
        if let Ok(mut declined) = self.declined.lock() {
            declined.insert((definition.to_owned(), step.to_owned(), why));
        }
    }

    fn share(&mut self, entries: Vec<Value>) {
        self.shared = Value::Object(serde_json::Map::from_iter([(
            crate::state_parts::ARENA.to_owned(),
            Value::Array(entries),
        )]));
    }

    /// `row` with the lists a topology row shares in place, so a walk sees every id it names.
    pub fn whole<'v>(&self, row: &'v Value) -> Cow<'v, Value> {
        crate::state_parts::whole(&self.shared, row)
    }

    /// Every row of `source`, with the features of `document` in the place of its own:
    /// assembly preparation may restore decoded sketch selections before slicing.
    pub fn new(source: &'a Source, document: &'a Value) -> Self {
        let mut index = Self::empty(document);
        if let Some(entries) = source.model_arena(crate::state_parts::ARENA) {
            index.share(entries.to_vec());
        }
        for (arena, rows) in source.arenas().filter(|(arena, _)| *arena != "features") {
            index.arena(arena, rows);
        }
        if let Some(rows) = document
            .pointer("/model/features")
            .and_then(Value::as_array)
        {
            index.arena("features", rows);
        }
        index
    }

    pub fn value(document: &'a Value) -> Result<Self, String> {
        let model = document
            .get("model")
            .and_then(Value::as_object)
            .ok_or("the model is malformed")?;
        let geometry = document
            .get("geometry")
            .and_then(Value::as_object)
            .ok_or("the geometry is malformed")?;
        let mut index = Self::empty(document);
        if let Some(entries) = model
            .get(crate::state_parts::ARENA)
            .and_then(Value::as_array)
        {
            index.share(entries.clone());
        }
        for (arena, values) in geometry.iter().chain(model) {
            if let Some(rows) = values.as_array() {
                index.arena(arena, rows);
            }
        }
        Ok(index)
    }

    fn arena(&mut self, arena: &'a str, rows: &'a [Value]) {
        for row in rows {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            if arena == HISTORY_BODIES {
                for field in ["produced_by", "consumed_by"] {
                    if let Some(feature) = row.get(field).and_then(Value::as_str) {
                        self.nests
                            .entry(feature.to_owned())
                            .or_default()
                            .push(id.to_owned());
                    }
                }
            }
            let parent = match arena {
                "regions" => row.get("body"),
                "shells" => row.get("region"),
                "faces" => row.get("shell"),
                "feature_input_topologies" => row.get("input_of"),
                "feature_result_topologies" => row.get("output_of"),
                _ => None,
            };
            if let Some(parent) = parent.and_then(Value::as_str) {
                self.children
                    .entry(parent.to_owned())
                    .or_default()
                    .push(id.to_owned());
            }
            self.rows.insert(id.to_owned(), Entry { arena, row });
        }
    }
}

//! What Dutchman can map of each source feature, found without SolidCraft and without writing:
//! the history mapping alone, with every step that only SolidCraft can confirm named as such
//! instead of being run.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use dutchman_core::{FeatureOutcome, FeatureStatus, Model, Report};
use serde_json::Value;

use crate::{history, repeats, SolidCraftWriter};

/// Why a feature that maps is kept only when SolidCraft confirms it while converting.
const INFERRED: &str = "its profile region is inferred from the sketch selection; SolidCraft's \
                        body check confirms it while converting";
const WHOLE_SKETCH: &str = "it takes the whole of a sketch with several profiles; SolidCraft's \
                            check confirms the result while converting";
const UNSIDED: &str = "the file does not state on which side of its sketch the sheet lies; \
                       SolidCraft's check confirms the result while converting";
const FLANGE_EDGE: &str = "its edge was not read from the file; it is found by comparing with \
                           the original shape while converting";
const BLEND: &str = "its input edges are found on SolidCraft's replay of the history before it, \
                     while converting";
const NEXT_END: &str = "it ends at the next face and is written as a cut through everything; \
                        SolidCraft's check confirms the result while converting";
const SHELL_DIRECTION: &str = "its direction is not stated in the file; SolidCraft's check picks \
                               it while converting";
const PROFILE: &str = "its profile region is not checked against the source; SolidCraft's check \
                       of the converted history compares the result";

/// What mapping says of one source feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It maps to SolidCraft features as it is.
    Mapped,
    /// It maps, but is kept only when SolidCraft confirms it while converting; the text says
    /// what SolidCraft checks.
    NeedsCheck(&'static str),
    /// SolidCraft needs no feature for it (a principal datum plane, a component insert).
    NotNeeded,
    /// It is left out: suppressed in the source, or it changes no geometry there.
    LeftOut,
    /// Dutchman cannot map it yet; the outcome's reason says why.
    NotSupported,
    /// It is not looked at because an earlier feature blocks the history.
    AfterBlocker,
}

/// One source feature: what mapping made of it and the verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureVerdict {
    pub outcome: FeatureOutcome,
    pub verdict: Verdict,
}

/// The verdicts of one part's features.
#[derive(Debug)]
pub struct PartVerdicts<'a> {
    /// The part's file inside an assembly, or its name when it comes from the assembly's own
    /// file; `None` for a single part.
    pub part: Option<String>,
    /// The part's model, or a container's own records after removing child slices.
    pub model: Cow<'a, Model>,
    /// Its source features, in timeline order.
    pub features: Vec<FeatureVerdict>,
    /// Why none of its history maps, when none does and the features don't say.
    pub history: Option<String>,
}

/// Lists every feature whose profile region, blend edges or shell direction would be inferred: each
/// candidate is taken as matching, as the source body check would take a match, so later features
/// map as a conversion maps them. Nothing is measured; the ids say which features were inferred.
#[derive(Default)]
struct AcceptEvery {
    inferred: Vec<u64>,
    shells: Vec<u64>,
}

impl history::infer::Host for AcceptEvery {
    fn assumes_match(&self) -> bool {
        true
    }

    fn recorded_fit(
        &mut self,
        prefix: &history::History,
        _: &dutchman_core::Model,
    ) -> history::infer::Fit {
        self.fit(prefix, None, false, false)
    }

    fn fit(
        &mut self,
        prefix: &history::History,
        _: Option<&[crate::verify::StoredBody]>,
        _: bool,
        _: bool,
    ) -> history::infer::Fit {
        let last = prefix.features.last();
        let text = |key: &str| last.and_then(|f| f.get(key)).and_then(Value::as_str);
        let id = last.and_then(|f| f.get("id")).and_then(Value::as_u64);
        if text("type") == Some("shell") {
            // Only one direction may match, so stand in for it with inward.
            if text("direction") == Some("outside") {
                return history::infer::Fit::Differs("planned as inward".to_owned());
            }
            self.shells.extend(id);
        } else {
            self.inferred.extend(id);
        }
        history::infer::Fit::Matches(history::infer::Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: None,
        })
    }
}

impl SolidCraftWriter {
    /// What mapping says of each source feature of `model`, part by part, without running
    /// SolidCraft or writing anything. Parts an assembly repeats are listed once, as
    /// conversion writes them once. Without an explicit target version, use the newest
    /// release known at build time, without discovering an installed CLI.
    pub fn verdicts<'a>(&self, model: &'a Model) -> Vec<PartVerdicts<'a>> {
        let Some(assembly) = &model.assembly else {
            return vec![self.part_verdicts(model, model, None)];
        };
        if let Some(flat) = crate::flattened_assembly(model) {
            return vec![self.part_verdicts(&flat, model, None)];
        }
        let repeated = repeats::find(assembly);
        let mut parts = Vec::new();
        repeats::leaves(assembly, &repeated, &mut Vec::new(), &mut parts);
        let mut listed: Vec<_> = parts
            .into_iter()
            .map(|part| {
                // A part read from the assembly's own file (a FreeCAD or multi-component
                // Fusion document) is named by its component, not by that shared file.
                let label = match &part.source_file {
                    Some(file) if part.source_file != model.source_file => file.clone(),
                    _ => part.name.clone(),
                };
                self.part_verdicts(part, part, Some(label))
            })
            .collect();
        self.container_verdicts(
            model,
            &format!("/{}", model.name),
            &repeated,
            &mut Vec::new(),
            &mut listed,
        );
        listed
    }

    // Containers retain the complete source CADIR, including records copied into component
    // slices. Only list records not already held below this container in the same file.
    fn container_verdicts<'a>(
        &self,
        model: &'a Model,
        path: &str,
        repeated: &BTreeMap<repeats::PartPath, repeats::PartPath>,
        indices: &mut repeats::PartPath,
        listed: &mut Vec<PartVerdicts<'a>>,
    ) {
        let Some(assembly) = &model.assembly else {
            return;
        };
        for (index, part) in assembly.parts.iter().enumerate() {
            indices.push(index);
            if !repeated.contains_key(indices) {
                self.container_verdicts(
                    part,
                    &format!("{path}/{}[{}]", part.name, index + 1),
                    repeated,
                    indices,
                    listed,
                );
            }
            indices.pop();
        }
        let mut features = BTreeSet::new();
        let mut parameters = BTreeSet::new();
        descendant_records(model, model, &mut features, &mut parameters);
        let mut ir = model.ir.clone();
        ir.design
            .features
            .retain(|row| !features.contains(row.id.as_str()));
        ir.design
            .parameters
            .retain(|row| !parameters.contains(row.id.as_str()));
        if ir.design.features.is_empty() && ir.design.parameters.is_empty() {
            return;
        }
        // The container's timeline still lists the records its sub-assemblies own; drop them
        // too, or the timeline names features that are no longer there and nothing reads.
        if let Ok(mut wire) = dutchman_core::ir_wire::to_value(&ir) {
            for container in wire
                .pointer_mut("/design/containers")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                if let Some(members) = container
                    .pointer_mut("/value/members")
                    .and_then(Value::as_array_mut)
                {
                    members.retain(|member| {
                        member["kind"] != "feature"
                            || !member["value"]
                                .as_str()
                                .is_some_and(|id| features.contains(id))
                    });
                }
            }
            if let Ok(pruned) = dutchman_core::ir_wire::from_value(wire) {
                *ir = pruned;
            }
        }
        let mut own = Model {
            ir,
            fidelity: None,
            name: model.name.clone(),
            source_file: model.source_file.clone(),
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        };
        let mut verdicts = self.part_verdicts(&own, model, Some(format!("assembly: {path}")));
        // Map against the source geometry, but do not inventory aggregate bodies again.
        own.ir.geometry.bodies.clear();
        verdicts.model = Cow::Owned(own);
        listed.push(verdicts);
    }

    fn part_verdicts<'a>(
        &self,
        mapped: &Model,
        shown: &'a Model,
        part: Option<String>,
    ) -> PartVerdicts<'a> {
        // Each inferred profile candidate is accepted as SolidCraft's check would accept it,
        // so later features are mapped as converting maps them; the ids say which ones.
        let mut host = AcceptEvery::default();
        let mapping = history::map_with_profile_check(
            mapped,
            &mut Report::default(),
            self.target_version.unwrap_or_default(),
            self.sketches,
            &mut host,
            None,
        );
        let (inferred, shells) = (host.inferred, host.shells);
        let mut checks: BTreeMap<usize, &'static str> = BTreeMap::new();
        if let Ok(history) = &mapping.result {
            for pending in &history.blends {
                checks.insert(pending.outcome, BLEND);
            }
            for id in &history.unconfirmed {
                if let Some(&row) = history.sources.get(id) {
                    checks.insert(row, WHOLE_SKETCH);
                }
            }
            for id in history.unsided.keys() {
                if let Some(&row) = history.sources.get(id) {
                    checks.insert(row, UNSIDED);
                }
            }
            for id in history.next_ends.keys() {
                if let Some(&row) = history.sources.get(id) {
                    checks.insert(row, NEXT_END);
                }
            }
            for id in &shells {
                if let Some(&row) = history.sources.get(id) {
                    checks.insert(row, SHELL_DIRECTION);
                }
            }
            for id in &inferred {
                if let Some(&row) = history.sources.get(id) {
                    let flange = history.features.iter().any(|feature| {
                        feature.get("id").and_then(Value::as_u64) == Some(*id)
                            && feature.get("type").and_then(Value::as_str) == Some("sheet_flange")
                    });
                    checks.insert(row, if flange { FLANGE_EDGE } else { INFERRED });
                }
            }
        }
        let features: Vec<FeatureVerdict> = mapping
            .features
            .into_iter()
            .enumerate()
            .map(|(row, outcome)| {
                let verdict = match outcome.status {
                    FeatureStatus::Mapped => match checks.get(&row) {
                        Some(&why) => Verdict::NeedsCheck(why),
                        None if outcome.profile_unverified => Verdict::NeedsCheck(PROFILE),
                        None => Verdict::Mapped,
                    },
                    FeatureStatus::NotNeeded => Verdict::NotNeeded,
                    FeatureStatus::LeftOut => Verdict::LeftOut,
                    FeatureStatus::Blocked
                        if outcome.reason.as_deref() == Some(history::AFTER_BLOCKER) =>
                    {
                        Verdict::AfterBlocker
                    }
                    FeatureStatus::Blocked | FeatureStatus::Frozen => Verdict::NotSupported,
                };
                FeatureVerdict { outcome, verdict }
            })
            .collect();
        PartVerdicts {
            part,
            model: Cow::Borrowed(shown),
            history: mapping.result.err(),
            features,
        }
    }
}

fn descendant_records<'a>(
    root: &Model,
    model: &'a Model,
    features: &mut BTreeSet<&'a str>,
    parameters: &mut BTreeSet<&'a str>,
) {
    if let Some(assembly) = &model.assembly {
        for part in &assembly.parts {
            if part.source_file == root.source_file {
                features.extend(part.ir.design.features.iter().map(|row| row.id.as_str()));
                parameters.extend(part.ir.design.parameters.iter().map(|row| row.id.as_str()));
            }
            descendant_records(root, part, features, parameters);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::design::{datum, lit, native};
    use crate::testing::{cube, design_with as with};

    #[test]
    fn a_design_without_history_has_one_part_and_says_why_nothing_maps() {
        let model = cube();
        let writer = SolidCraftWriter::new();
        let parts = writer.verdicts(&model);
        assert!(writer.detected_version.get().is_none());
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].part, None);
        assert!(parts[0].features.is_empty());
        assert_eq!(
            parts[0].history.as_deref(),
            Some("the design carries no feature history")
        );
    }

    #[test]
    fn each_feature_gets_the_mappers_verdict() {
        let mut suppressed = native(2, "Hidden", "X");
        suppressed["suppressed"] = lit(json!(true));
        let model = with(
            cube(),
            vec![
                datum(1, "XY"),
                suppressed,
                native(3, "Odd", "X"),
                native(4, "Later", "X"),
            ],
            vec![],
        );
        let parts = SolidCraftWriter::new().verdicts(&model);
        let verdicts: Vec<(Option<&str>, Verdict)> = parts[0]
            .features
            .iter()
            .map(|f| (f.outcome.name.as_deref(), f.verdict))
            .collect();
        assert_eq!(
            verdicts,
            [
                (Some("XY"), Verdict::NotNeeded),
                (Some("Hidden"), Verdict::LeftOut),
                (Some("Odd"), Verdict::NotSupported),
                (Some("Later"), Verdict::AfterBlocker),
            ]
        );
        assert!(parts[0].features[2].outcome.reason.is_some());
    }

    #[test]
    fn a_flat_sheet_without_a_stated_side_needs_the_check() {
        use crate::testing::design::legacy;

        let mut model = cube();
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let sketch = "synthetic:model:sketch#plate";
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let entity = |i: usize| format!("synthetic:model:sketch-entity#side{i}");
        let ring: Vec<_> = (0..4)
            .map(|i| json!({"entity": entity(i), "reversed": false}))
            .collect();
        wire["model"]["sketches"] = json!([{"id": sketch, "placement": {"kind": "resolved",
            "frame": {"origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                "normal": {"x": 0.0, "y": 0.0, "z": 1.0},
                "u_axis": {"x": 1.0, "y": 0.0, "z": 0.0}}},
            "profiles": [ring]}]);
        wire["model"]["sketch_entities"] = json!(corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(
                |(i, (a, b))| json!({"id": entity(i), "sketch": sketch, "construction": false,
                "geometry": {"kind": "line", "start": {"u": a[0], "v": a[1]},
                    "end": {"u": b[0], "v": b[1]}}, "endpoint_refs": []})
            )
            .collect::<Vec<_>>());
        wire["model"]["sketch_constraints"] = json!([]);
        wire["model"]["parameters"] = json!([]);
        wire["model"]["features"] = json!([
            crate::testing::feature(
                1,
                0,
                "Outline",
                json!({"kind": "sketch", "value": {"sketch": {"kind": "planar", "sketch": sketch}}})
            ),
            crate::testing::feature(
                2,
                1,
                "Wall",
                json!({"kind": "sheet_metal_base_flange", "value": {
                    "profile": {"kind": "sketch_regions", "value": {"sketch": sketch}},
                    "thickness": 2.0}})
            ),
        ]);
        let ir = legacy::from_value(wire).unwrap();
        // The older wire form reads an unstated side as forward; the design leaves it out.
        let mut design = dutchman_core::ir_wire::to_value(&ir).unwrap();
        let wall = design["design"]["features"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|feature| feature["definition"]["operation"]["kind"] == "sheet_metal")
            .unwrap();
        wall["definition"]["operation"]["value"]["kind"]["value"]
            .as_object_mut()
            .unwrap()
            .remove("side");
        *model.ir = dutchman_core::ir_wire::from_value(design).unwrap();

        let parts = SolidCraftWriter::new().verdicts(&model);
        let wall = parts[0]
            .features
            .iter()
            .find(|f| f.outcome.name.as_deref() == Some("Wall"))
            .unwrap();
        assert_eq!(wall.verdict, Verdict::NeedsCheck(UNSIDED));
    }
}

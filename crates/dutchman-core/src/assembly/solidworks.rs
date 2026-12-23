//! Resolve SolidWorks references without interpreting native format records.
use super::*;

type LoadedPart = Result<(usize, std::rc::Rc<Model>), (Stage, String)>;

/// Select resolved occurrence geometry before constructing the component tree.
pub(super) fn select_configuration(
    model: &Model,
    requested: &str,
    report: &mut Report,
) -> Option<Model> {
    let selected = model.configuration_geometry.get(requested)?;
    let mut selected = selected.as_ref().clone();
    let requested_id = selected
        .design
        .configurations
        .iter()
        .find(|configuration| {
            configuration.name.as_ref().map(|name| name.as_str()) == Some(requested)
        })
        .map(|configuration| configuration.id.clone())?;
    // The history writer does not accept configuration feature/parameter overrides yet.
    // Preserve saved history only when this is already the saved active state.
    let saved = crate::decode::active_configuration(&selected)
        .is_some_and(|configuration| configuration.id == requested_id);
    if !saved {
        let design = std::mem::take(&mut selected.design);
        crate::decode::geometry_only(&mut selected);
        // The part keeps which configuration it holds, and nothing of the history it left out.
        selected.design.configurations = design.configurations;
        selected.design.scopes = design
            .scopes
            .into_iter()
            .map(|mut scope| {
                scope.roots = Vec::new();
                scope.current = Vec::new();
                scope.unproduced = Default::default();
                scope.active_configuration = Some(requested_id.clone());
                scope
            })
            .collect();
        report.push_at(Stage::Project, Severity::Degraded, "history", format!("configuration \"{requested}\" uses its resolved geometry without history; configuration-specific feature states and parameter values are not supported yet by the history writer"));
    }
    let selected = crate::ModelIr::from(selected);
    if saved {
        selected.keep_history().tell(report);
    }
    Some(Model {
        ir: selected,
        name: format!("{} [{requested}]", model.name),
        fidelity: model.fidelity.clone(),
        source_file: model.source_file.clone(),
        assembly: model.assembly.clone(),
        source_step: model.source_step.clone(),
        merge_bodies: model.merge_bodies,
        openscad: model.openscad.clone(),
        // The mesh shows the saved configuration.
        preview: model.preview.filter(|_| saved),
        configuration_geometry: model.configuration_geometry.clone(),
        linked_copies: model.linked_copies.clone(),
    })
}

/// A scope names one active configuration; that proves identity only when exactly one scope does.
fn report_configuration_fallback(
    model: &Model,
    requested: &str,
    occurrence: Option<&str>,
    report: &mut Report,
) {
    let active = crate::decode::active_configuration(&model.ir);
    let name = active.and_then(|configuration| configuration.name.as_ref().map(|n| n.as_str()));
    if name == Some(requested) {
        return;
    }
    let available = name
        .map(|name| format!("configuration \"{name}\""))
        .unwrap_or_else(|| "configuration whose identity could not be confirmed".to_owned());
    report.push_at(
        Stage::Map,
        Severity::Degraded,
        format!("occurrence \"{}\"", occurrence.unwrap_or("unnamed")),
        format!("configuration \"{requested}\" could not be selected; placed the file's available {available}; the requested body membership could not be resolved"),
    );
}

/// The bodies an assembly file holds itself, as its only part, when it places no component
/// that can be written; `None` when it holds none.
fn own_bodies(model: &Model) -> Result<Option<Assembly>, String> {
    let bodies: Vec<&str> = model
        .ir
        .geometry
        .bodies
        .iter()
        .map(|body| body.id.as_str())
        .collect();
    if bodies.is_empty() {
        return Ok(None);
    }
    let document = crate::ir_wire::to_value(&model.ir).map_err(|err| err.to_string())?;
    let part = only(
        model,
        &document,
        &bodies,
        HistoryOwner::Root,
        model.name.clone(),
    )?;
    let hidden = all_hidden(&part);
    let mut assembly = Assembly {
        own_part: Some(0),
        parts: vec![part].into(),
        placements: vec![Placement {
            unproven: false,
            hidden,
            name: None,
            part: 0,
            transform: IDENTITY,
        }],
        joints: Vec::new(),
        left_out: Vec::new(),
        held: Vec::new(),
        joint_notes: Vec::new(),
        stored_placements: Vec::new(),
        identities: vec![None],
        definitions: vec![None],
    };
    assembly.remember_placements();
    Ok(Some(assembly))
}

pub(super) fn resolve(
    model: &Model,
    input: &Path,
    report: &mut Report,
    decode: &Decode,
    finder: &Finder,
    open: &mut Vec<PathBuf>,
    reads: &mut SolidWorksReads,
) -> Result<Option<Assembly>, Error> {
    let wire = products::occurrences(&model.ir.model).map_err(Error::Assembly)?;
    let rows = wire.as_array().map_or(&[][..], Vec::as_slice);
    if rows.len() > MAX_PLACEMENTS {
        return Err(Error::Assembly(format!(
            "the assembly places over {MAX_PLACEMENTS} components"
        )));
    }
    let folder = input_folder(input);
    let mut external = ExternalParts::new();
    let mut files: BTreeMap<(PathBuf, Option<String>), LoadedPart> = BTreeMap::new();
    let mut unresolved = Vec::new();
    for row in rows {
        if scope(row) == Some("local") {
            continue;
        }
        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
        let name = row.get("name").and_then(Value::as_str).map(str::to_owned);
        let stored = row
            .pointer("/prototype/document/path")
            .and_then(Value::as_str);
        let file = stored.map(file_name);
        let configuration = row.pointer("/prototype/object").and_then(Value::as_str);
        let result = (|| {
            let stored = stored.ok_or((
                Stage::Input,
                "its part is not in a separate file Dutchman can find".to_owned(),
            ))?;
            let format = match Format::from_path(Path::new(file_name(stored))) {
                Some(format @ (Format::SolidWorksPart | Format::SolidWorksAssembly)) => format,
                _ => return Err((Stage::Input, "not a SolidWorks part or assembly".to_owned())),
            };
            let found = finder.sibling_first(stored, folder).map_err(|err| {
                (
                    Stage::Input,
                    format!(
                        "{stored}: {err}; also looked beside the assembly in {}; \
                         add the missing part file \"{}\" to the assembly's folder and convert again, \
                         or zip the project with its parts and convert the ZIP",
                        folder.display(),
                        file.unwrap_or(stored)
                    ),
                )
            })?;
            crate::names::saw_path(&found.path, report);
            if let Some((count, used)) = &found.ambiguous {
                crate::names::saw_stored(used, report);
                report.push_at(
                    Stage::Input,
                    Severity::Info,
                    file.unwrap_or(stored),
                    format!("{count} files in the project have this name; used \"{used}\""),
                );
            }
            let count = files.len();
            let loaded =
                match files.entry((found.path.clone(), configuration.map(str::to_owned))) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let loaded = if count >= MAX_PARTS {
                            Err((
                                Stage::Input,
                                format!("over Dutchman's limit of {MAX_PARTS} part files"),
                            ))
                        } else {
                            let key = found
                                .path
                                .canonicalize()
                                .unwrap_or_else(|_| found.path.clone());
                            let cache_key = (key.clone(), configuration.map(str::to_owned));
                            if open.contains(&key) {
                                Err((
                                    Stage::Input,
                                    "the assembly places itself through its sub-assemblies"
                                        .to_owned(),
                                ))
                            } else if let Some(Err(error)) = reads.get(&cache_key) {
                                Err(error.clone())
                            } else if !reads.keys().any(|(path, _)| path == &key)
                                && reads
                                    .keys()
                                    .map(|(path, _)| path)
                                    .collect::<std::collections::BTreeSet<_>>()
                                    .len()
                                    >= MAX_PARTS
                            {
                                Err((
                                    Stage::Input,
                                    format!("over Dutchman's limit of {MAX_PARTS} part files"),
                                ))
                            } else {
                                let mut part_report = Report::default();
                                let loaded = read_cached(
                                    format,
                                    &found.path,
                                    &mut part_report,
                                    decode,
                                    finder,
                                    open,
                                    reads,
                                    configuration,
                                )
                                .map_err(|err| (err.stage(), err.to_string()));
                                report.append_prefixed(part_report, file.unwrap_or(stored));
                                if let Err(error) = &loaded {
                                    reads.entry(cache_key).or_insert_with(|| Err(error.clone()));
                                }
                                loaded.map(|part| (count, part))
                            }
                        };
                        entry.insert(loaded)
                    }
                }
                .as_ref()
                .map_err(Clone::clone)?;
            // A resolved membership selects the requested state; otherwise report the fallback.
            if let Some(requested) = row.pointer("/prototype/object").and_then(Value::as_str) {
                report_configuration_fallback(&loaded.1, requested, name.as_deref(), report);
            }
            Ok(loaded.clone())
        })();
        let result = result.map_err(|(stage, reason)| {
            let subject = format!("occurrence \"{}\"", name.as_deref().unwrap_or("unnamed"));
            report.push_at(stage, Severity::Dropped, subject, reason.clone());
            LeftOut {
                name,
                file: file.map(str::to_owned),
                reason,
                stage,
            }
        });
        if scope(row) == Some("external") {
            external.insert(id.to_owned(), result);
        } else if let Err(left) = result {
            unresolved.push(left);
        }
    }
    // Every referenced part file was left out and the assembly holds no bodies of its own:
    // say that the parts were not found, rather than letting the writer report parts
    // without geometry.
    if !external.is_empty()
        && external.values().all(Result::is_err)
        && model.ir.geometry.bodies.is_empty()
    {
        let missing_files: BTreeSet<&str> = external
            .values()
            .filter_map(|part| part.as_ref().err())
            .map(|part| {
                part.file
                    .as_deref()
                    .or(part.name.as_deref())
                    .unwrap_or("unnamed part")
            })
            .collect();
        let missing: Vec<&str> = missing_files.iter().copied().take(3).collect();
        return Err(Error::Assembly(format!(
            "none of the assembly's parts could be found or read ({}{}); if they are elsewhere, \
             give the project folder that holds them",
            missing.join(", "),
            if missing_files.len() > missing.len() {
                ", ..."
            } else {
                ""
            }
        )));
    }
    let components = local_components_with_threads(
        model,
        &external,
        finder.threads,
        finder.part_positions,
        report,
    )
    .map_err(Error::Assembly)?;
    let mut assembly = match components {
        Some((assembly, _)) => assembly,
        None => own_bodies(model).map_err(Error::Assembly)?.ok_or_else(|| {
            Error::Assembly("no component placements could be read from the assembly".to_owned())
        })?,
    };
    // Layout numbers are local to this component-tree build. Distinct assembly files
    // must not make unrelated leaf parts share a writer definition just because both
    // were assigned layout 0. Already resolved external trees keep their own namespace.
    fn namespace(assembly: &mut Assembly, source: &str) {
        for identity in assembly.identities.iter_mut().flatten() {
            if identity.starts_with("layout ") {
                *identity = format!("SolidWorks {source}: {identity}");
            }
        }
        for part in &mut assembly.parts {
            if let Some(sub) = &mut part.assembly {
                namespace(sub, source);
            }
        }
    }
    let source = input.canonicalize().unwrap_or_else(|_| input.to_path_buf());
    namespace(&mut assembly, &source.to_string_lossy());
    assembly.left_out.extend(unresolved);
    Ok(Some(assembly))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    fn cube() -> Model {
        crate::read(
            Format::SolidWorksPart,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/solidworks_cube.sldprt"),
            &mut Report::default(),
        )
        .unwrap()
    }

    fn occurrence(key: usize, path: &str, parent: Value) -> Value {
        json!({"id": format!("synthetic:assembly:occurrence#{key}"), "ordinal": key,
            "prototype": {"kind": "external", "document": {"kind": "path", "path": path}, "object": "Default"},
            "parent": parent, "name": format!("Part {key}"),
            "transform": [[1,0,0,30 * key],[0,1,0,0],[0,0,1,0]], "scale": [1,1,1]})
    }

    fn assembly_wire(cube: &Model, rows: Vec<Value>) -> Value {
        let mut wire = crate::ir_wire::to_value(&cube.ir).unwrap();
        wire["geometry"]["bodies"] = json!([]);
        wire["model"]["product_definitions"] = json!([]);
        wire["model"]["occurrences"] = json!(rows);
        wire
    }

    fn assembly(cube: &Model, rows: Vec<Value>) -> Model {
        Model {
            ir: crate::test_products::read(&assembly_wire(cube, rows)).into(),
            ..cube.clone()
        }
    }

    /// Gives `part` the saved configuration `name` and, when `stored` is given, the states
    /// the design stores for the others: `(name, the id of the one body that state holds)`.
    fn configured(part: &mut Model, name: &str, stored: &[(&str, &str)], unresolved: &[&str]) {
        use cadmpeg_core::text::NonBlankString;
        use cadmpeg_ir::design::configuration::{DesignConfiguration, Overrides};
        use cadmpeg_ir::design::evaluation::{
            Evaluation, EvaluationStatus, StateBase, StateContent, StateDelta,
        };
        use cadmpeg_ir::design::ids::{ConfigurationId, ContainerId, EvaluationId};
        use cadmpeg_ir::design::refs::{Evaluated, Position};
        use cadmpeg_ir::design::scope::DesignScope;
        let definition = part.ir.model.product_definitions[0].id.clone();
        let id = |ordinal: usize| {
            ConfigurationId::try_from(format!("synthetic:design:configuration#{ordinal}")).unwrap()
        };
        let names: Vec<&str> = std::iter::once(name)
            .chain(stored.iter().map(|(name, _)| *name))
            .chain(unresolved.iter().copied())
            .collect();
        part.ir.design.configurations = names
            .iter()
            .enumerate()
            .map(|(ordinal, name)| DesignConfiguration {
                id: id(ordinal),
                scope: definition.clone(),
                name: NonBlankString::new((*name).to_owned()),
                position: u32::try_from(ordinal).ok(),
                parent: None,
                comment: None,
                overrides: Overrides::default(),
                active_arrangements: Default::default(),
                materials: Vec::new(),
                unstated: None,
                native_ref: None,
            })
            .collect();
        part.ir.design.scopes = vec![DesignScope {
            definition: definition.clone(),
            roots: Vec::new(),
            active_configuration: Some(id(0)),
            active_arrangements: Default::default(),
            occurrences: Default::default(),
            current: Vec::new(),
            unproduced: Default::default(),
            unstated: None,
        }];
        part.ir.design.evaluations = stored
            .iter()
            .enumerate()
            .map(|(at, (_, body_id))| {
                let mut body = part.ir.geometry.bodies[0].clone();
                body.id = (*body_id).try_into().unwrap();
                Evaluation {
                    id: EvaluationId::try_from(format!("synthetic:design:evaluation#{at}"))
                        .unwrap(),
                    scope: definition.clone(),
                    configuration: Some(id(at + 1)),
                    of: Evaluated::State(Position::Start(
                        ContainerId::try_from("synthetic:design:container#1").unwrap(),
                    )),
                    status: EvaluationStatus::Current,
                    content: Some(StateContent {
                        base: StateBase::Empty,
                        delta: StateDelta {
                            owners: std::collections::BTreeMap::from([(
                                body.id.clone(),
                                Some(definition.clone()),
                            )]),
                            records: cadmpeg_ir::document::Topology {
                                bodies: vec![body],
                                ..Default::default()
                            },
                            ..StateDelta::default()
                        },
                    }),
                    native_ref: None,
                }
            })
            .collect();
    }

    #[test]
    fn missing_part_names_the_file_to_add_in_a_nine_part_assembly() {
        let dir = tempfile::tempdir().unwrap();
        let cube = cube();
        // Nine distinct synthetic part references, plus a repeat of the missing ninth.
        for i in 0..8 {
            std::fs::write(dir.path().join(format!("Part{i}.SLDPRT")), []).unwrap();
        }
        let rows = (0..10)
            .map(|i| {
                occurrence(
                    i,
                    &format!(r"C:\Synthetic\part{}.sldprt", i.min(8)),
                    json!({"kind":"root"}),
                )
            })
            .collect();
        let source = assembly(&cube, rows);
        let decode = |_: Format, _: &Path, _: &mut Report| Ok(cube.clone());
        let mut report = Report::default();
        let result = resolve(
            &source,
            &dir.path().join("Top.sldasm"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::project(dir.path())),
            &mut Vec::new(),
            &mut SolidWorksReads::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.completeness().placed, 8);
        assert_eq!(result.completeness().placements(), 10);
        assert_eq!(result.left_out.len(), 2);
        for left in &result.left_out {
            assert_eq!(left.file.as_deref(), Some("part8.sldprt"));
            assert!(left.reason.contains("not found"));
            assert!(left
                .reason
                .contains("add the missing part file \"part8.sldprt\""));
        }
    }

    #[test]
    fn selecting_a_configuration_keeps_the_cached_source_unchanged() {
        let mut part = cube();
        configured(
            &mut part,
            "Short",
            &[("Tall", "synthetic:model:body#alternate")],
            &[],
        );
        part.configuration_geometry = crate::decode::retain_configuration_geometry(&part.ir);
        let original_name = part.name.clone();
        let original_body = part.ir.geometry.bodies[0].id.clone();
        let mut reads = SolidWorksReads::new();
        let decode = |_, _: &Path, _: &mut Report| Ok(part.clone());
        let finder = Finder::new(&PartSearch::default());
        let mut load = |configuration| {
            read_cached(
                Format::SolidWorksPart,
                Path::new("synthetic-cache.sldprt"),
                &mut Report::default(),
                &decode,
                &finder,
                &mut Vec::new(),
                &mut reads,
                configuration,
            )
            .unwrap()
        };
        let base = load(None);
        let selected = load(Some("Tall"));
        assert_ne!(selected.ir.geometry.bodies[0].id, original_body);
        assert_eq!(base.ir.geometry.bodies[0].id, original_body);
        assert_eq!(base.name, original_name);
        assert!(std::rc::Rc::ptr_eq(&base, &load(None)));
        assert!(std::rc::Rc::ptr_eq(&selected, &load(Some("Tall"))));
    }

    #[test]
    fn an_assembly_that_places_nothing_keeps_the_bodies_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        let cube = cube();
        let mut suppressed = occurrence(1, "Pin.SLDPRT", json!({"kind":"root"}));
        suppressed["suppressed"] = json!(true);
        for own in [true, false] {
            let mut wire = assembly_wire(&cube, vec![suppressed.clone()]);
            if own {
                wire["geometry"]["bodies"] =
                    crate::ir_wire::to_value(&cube.ir).unwrap()["geometry"]["bodies"].clone();
            }
            let source = Model {
                ir: crate::test_products::read(&wire).into(),
                ..cube.clone()
            };
            std::fs::write(dir.path().join("Pin.SLDPRT"), b"").unwrap();
            let decode = |_: Format, _: &Path, _: &mut Report| Ok(cube.clone());
            let result = resolve(
                &source,
                &dir.path().join("Top.SLDASM"),
                &mut Report::default(),
                &decode,
                &Finder::new(&PartSearch::project(dir.path())),
                &mut Vec::new(),
                &mut SolidWorksReads::new(),
            );
            if own {
                let assembly = result.unwrap().unwrap();
                assert_eq!(assembly.own_part, Some(0));
                assert_eq!(assembly.placements.len(), 1);
                assert_eq!(
                    assembly.parts[0].ir.geometry.bodies.len(),
                    cube.ir.geometry.bodies.len()
                );
            } else {
                let error = result.unwrap_err().to_string();
                assert!(error.contains("no component placements"), "{error}");
            }
        }
    }

    #[test]
    fn resolved_configurations_place_distinct_bodies_and_components() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("part.sldprt"), []).unwrap();
        let mut part = cube();
        let first = part.ir.geometry.bodies[0].id.clone();
        configured(
            &mut part,
            "Short",
            &[("Tall", "synthetic:model:body#alternate")],
            &["Unresolved"],
        );
        part.configuration_geometry = crate::decode::retain_configuration_geometry(&part.ir);
        assert!(!part.configuration_geometry.contains_key("Unresolved"));
        let alternate: cadmpeg_ir::ids::BodyId =
            "synthetic:model:body#alternate".try_into().unwrap();
        let expected = [first.clone(), alternate, first];
        let mut rows = Vec::new();
        for (i, name) in ["Short", "Tall", "Unresolved"].iter().enumerate() {
            let mut row = occurrence(i, "part.sldprt", json!({"kind":"root"}));
            row["prototype"]["object"] = json!(name);
            rows.push(row);
        }
        let source = assembly(&cube(), rows);
        let reads = Cell::new(0);
        let decode = |_: Format, _: &Path, _: &mut Report| {
            reads.set(reads.get() + 1);
            Ok(part.clone())
        };
        let mut report = Report::default();
        let result = resolve(
            &source,
            &dir.path().join("top.sldasm"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::project(dir.path())),
            &mut Vec::new(),
            &mut SolidWorksReads::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            reads.get(),
            1,
            "configuration selections share one native decode"
        );
        assert_eq!(result.parts.len(), 3);
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("Tall") && loss.detail.contains("without history")));
        for (i, expected) in expected.iter().enumerate() {
            let model = &result.parts[result.placements[i].part];
            assert_eq!(model.ir.geometry.bodies.len(), 1);
            assert_eq!(&model.ir.geometry.bodies[0].id, expected);
        }
        assert_ne!(result.identities[0], result.identities[1]);
        assert!(
            report
                .losses()
                .iter()
                .any(|l| l.detail.contains("Unresolved")
                    && l.detail.contains("could not be selected"))
        );
    }

    // Minimal synthetic references and placeholder files; the decoder supplies the
    // existing encoder-generated cube rather than reading a native assembly.
    #[test]
    fn missing_parts_report_names_search_and_recovery_while_present_parts_convert() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Present.sldprt"), []).unwrap();
        let cube = cube();
        let source = assembly(
            &cube,
            vec![
                occurrence(1, "Present.sldprt", json!({"kind":"root"})),
                occurrence(2, "Missing-a.sldprt", json!({"kind":"root"})),
                occurrence(3, r"C:\old\Missing-b.SLDPRT", json!({"kind":"root"})),
            ],
        );
        let reads = Cell::new(0);
        let decode = |_: Format, path: &Path, _: &mut Report| {
            assert_eq!(path.file_name().unwrap(), "Present.sldprt");
            reads.set(reads.get() + 1);
            Ok(cube.clone())
        };
        let mut report = Report::default();
        let result = resolve(
            &source,
            &dir.path().join("Top.sldasm"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::default()),
            &mut Vec::new(),
            &mut SolidWorksReads::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(reads.get(), 1);
        assert_eq!(result.placements.len(), 1);
        assert_eq!(result.parts.len(), 1);
        assert_eq!(result.parts[0].ir.geometry.bodies, cube.ir.geometry.bodies);
        assert_eq!(result.left_out.len(), 2);
        for name in ["Missing-a.sldprt", "Missing-b.SLDPRT"] {
            let loss = report
                .losses()
                .iter()
                .find(|loss| loss.detail.contains(name))
                .unwrap();
            assert_eq!(loss.stage, Stage::Input);
            assert_eq!(loss.severity, Severity::Dropped);
            assert!(loss.detail.contains(&dir.path().display().to_string()));
            assert!(loss.detail.contains("looked beside the assembly"));
            assert!(loss
                .detail
                .contains(&format!("add the missing part file \"{name}\"")));
            assert!(loss.detail.contains("zip the project with its parts"));
            assert!(result
                .left_out
                .iter()
                .any(|part| { part.file.as_deref() == Some(name) && part.reason == loss.detail }));
        }
    }

    #[test]
    fn only_the_saved_configuration_keeps_the_measures_of_the_display_mesh() {
        let preview = crate::Preview {
            size: [1.0; 3],
            area: 6.0,
            corners: [1.0; 3],
            apart: 0.0,
        };
        let mut part = cube();
        configured(
            &mut part,
            "Short",
            &[("Tall", "synthetic:model:body#alternate")],
            &[],
        );
        part.configuration_geometry = crate::decode::retain_configuration_geometry(&part.ir);
        part.preview = Some(preview);
        for (requested, expected) in [("Short", Some(preview)), ("Tall", None)] {
            let selected = select_configuration(&part, requested, &mut Report::default()).unwrap();
            assert!(selected.name.ends_with(&format!("[{requested}]")));
            assert_eq!(selected.display_preview(), expected, "{requested}");
        }
    }

    #[test]
    fn configuration_fallback_names_both_states_for_each_occurrence() {
        let mut part = cube();
        configured(&mut part, "Saved", &[], &[]);
        let mut report = Report::default();
        report_configuration_fallback(&part, "Saved", Some("matching"), &mut report);
        assert!(report.losses().is_empty());
        for occurrence in ["first", "second"] {
            report_configuration_fallback(&part, "Alternate", Some(occurrence), &mut report);
        }
        assert_eq!(report.losses().len(), 2);
        for loss in report.losses() {
            assert_eq!(loss.severity, Severity::Degraded);
            assert!(loss.detail.contains("configuration \"Alternate\""));
            assert!(loss.detail.contains("available configuration \"Saved\""));
        }
        let other = part.ir.design.scopes[0].clone();
        part.ir.design.scopes.push(other);
        report_configuration_fallback(&part, "Saved", None, &mut report);
        assert_eq!(report.losses().len(), 3);
        assert!(report.losses()[2]
            .detail
            .contains("identity could not be confirmed"));
    }

    #[test]
    fn windows_paths_search_repeats_failures_and_configuration_losses() {
        let dir = tempfile::tempdir().unwrap();
        let search = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Pin.SLDPRT"), b"").unwrap();
        std::fs::write(dir.path().join("Bad.sldprt"), b"").unwrap();
        std::fs::write(search.path().join("Other.SLDPRT"), b"").unwrap();
        let cube = cube();
        let mut source = assembly(
            &cube,
            vec![
                occurrence(1, r"C:\old\PIN.sldprt", json!({"kind":"root"})),
                occurrence(2, r"C:\old\pin.SLDPRT", json!({"kind":"root"})),
                occurrence(3, r"C:\old\other.sldprt", json!({"kind":"root"})),
                occurrence(4, "missing.sldprt", json!({"kind":"root"})),
                occurrence(5, "bad.sldprt", json!({"kind":"root"})),
            ],
        );
        let mut wire = crate::ir_wire::to_value(&source.ir).unwrap();
        let prototype = wire["model"]["occurrences"][1]["prototype"].clone();
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|definition| definition["id"] == prototype)
            .unwrap()["storage"]["object"] = json!("Long");
        *source.ir = crate::test_products::read(&wire);
        let mut part = cube.clone();
        configured(&mut part, "Default", &[], &[]);
        let reads = Cell::new(0);
        let decode = |_: Format, path: &Path, _: &mut Report| {
            reads.set(reads.get() + 1);
            if path.file_name().unwrap() == "Bad.sldprt" {
                Err(Error::Decode("no geometry could be read".to_owned()))
            } else {
                Ok(part.clone())
            }
        };
        let mut report = Report::default();
        let mut settings = PartSearch::project(dir.path());
        settings.also.push(search.path().to_path_buf());
        let resolved = resolve(
            &source,
            &dir.path().join("Top.SLDASM"),
            &mut report,
            &decode,
            &Finder::new(&settings),
            &mut Vec::new(),
            &mut SolidWorksReads::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(reads.get(), 3);
        // Configuration requests have distinct writer identities, including named fallbacks.
        assert_eq!(resolved.parts.len(), 3);
        assert_eq!(resolved.placements.len(), 3);
        assert_ne!(resolved.placements[0].part, resolved.placements[1].part);
        assert_eq!(resolved.placements[1].transform[0][3], 60.0);
        assert_eq!(resolved.left_out.len(), 2);
        let losses: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| loss.detail.contains("could not be selected"))
            .collect();
        assert_eq!(losses.len(), 1);
        assert!(losses[0].detail.contains("Long"));
    }

    /// A mate's name, its kind, and the axis or plane it picks on each part, in the assembly.
    type StatedMate = (&'static str, &'static str, &'static str, [f64; 3], [f64; 3]);

    /// `mates` as the design joints cadmpeg states between the first two occurrences of `source`.
    fn mated(source: &Model, mates: &[StatedMate]) -> Model {
        let mut wire = crate::ir_wire::to_value(&source.ir).unwrap();
        let root = wire["model"]["product_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["storage"]["kind"] == "file" && row["storage"].get("source").is_none())
            .unwrap()["id"]
            .clone();
        let placed: Vec<(Value, f64)> = wire["model"]["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["id"].clone(), row["transform"][0][3].as_f64().unwrap()))
            .collect();
        let xyz = |[x, y, z]: [f64; 3]| json!({"x": x, "y": y, "z": z});
        let features: Vec<Value> = mates
            .iter()
            .enumerate()
            .map(|(index, (name, kind, on, at, along))| {
                let side = |(id, x): &(Value, f64)| {
                    let mut resolved = json!({"origin": xyz([at[0] - x, at[1], at[2]])});
                    if *on == "plane" {
                        resolved["normal"] = xyz(*along);
                        resolved["x_axis"] = xyz([along[2], along[0], along[1]]);
                    } else {
                        resolved["direction"] = xyz(*along);
                    }
                    json!({"kind": on, "after": [], "resolved_in": {}, "resolved": resolved,
                        "inputs": [{"reference": {"kind": "picks", "value": {
                            "at": {"kind": "current"}, "picks": {"kind": "named", "value": [{
                                "target": {"kind": "native", "value": {}},
                                "native": {"codec": "sldprt",
                                    "value": {"kind": "text", "value": "face"}},
                                "context": {"kind": "occurrence", "value": [{"occurrence":
                                    {"kind": "occurrence", "value": id}}]}}]}}}}]})
                };
                let free = json!({"kind": "literal", "value": false});
                let (kind, options) = if *kind == "concentric" {
                    (
                        json!({"kind": kind}),
                        json!({"sldprt:lock_rotation": {"kind": "bool", "value": free}}),
                    )
                } else {
                    (json!({"kind": kind, "value": {}}), json!({}))
                };
                json!({"id": format!("sldprt:model:feature#mate-0-{index}"), "name": name,
                    "suppressed": free, "definition": {"operation": {"kind": "joint", "value": {
                        "connectors": [side(&placed[0]), side(&placed[1])], "kind": kind,
                        "native_options": options, "source_settings": {}}}}})
            })
            .collect();
        let members: Vec<Value> = features
            .iter()
            .map(|feature| json!({"kind": "feature", "value": feature["id"]}))
            .collect();
        let design = &mut wire["design"];
        design["scopes"] = json!([{"definition": root, "roots": ["sldprt:model:container#mates"],
            "active_arrangements": [], "occurrences": {}, "current": [], "unproduced": []}]);
        design["containers"] = json!([{"kind": "ordered", "value": {
            "id": "sldprt:model:container#mates", "kind": "timeline", "members": members,
            "folders": [], "rollback": {"kind": "end"}}}]);
        design["features"] = json!(features);
        Model {
            ir: crate::ir_wire::from_value(wire).unwrap().into(),
            ..source.clone()
        }
    }

    #[test]
    fn mates_between_parts_in_their_own_files_become_a_joint_and_move_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Block.sldprt"), b"").unwrap();
        let cube = cube();
        let root = json!({"kind":"root"});
        let source = assembly(
            &cube,
            vec![
                occurrence(1, "Block.sldprt", root.clone()),
                occurrence(2, "Block.sldprt", root),
            ],
        );
        let resolved = |source: &Model| {
            let decode = |_: Format, _: &Path, _: &mut Report| Ok(cube.clone());
            resolve(
                source,
                &dir.path().join("Top.sldasm"),
                &mut Report::default(),
                &decode,
                &Finder::new(&PartSearch::default()),
                &mut Vec::new(),
                &mut SolidWorksReads::new(),
            )
            .unwrap()
            .unwrap()
        };
        let poses = |assembly: &Assembly| -> Vec<Placement3x4> {
            assembly.placements.iter().map(|p| p.transform).collect()
        };
        let up = [0.0, 0.0, 1.0];
        let pin = ("Concentric1", "concentric", "axis", [45.0, 5.0, 2.0], up);
        let face = ("Coincident1", "coincident", "plane", [0.0, 0.0, 10.0], up);

        let hinge = resolved(&mated(&source, &[pin, face]));
        assert_eq!(poses(&hinge), poses(&resolved(&source)));
        assert_eq!(hinge.joint_notes, []);
        let [joint] = hinge.joints.as_slice() else {
            panic!("not one joint: {:?}", hinge.joints);
        };
        assert_eq!((&joint.a, &joint.b), (&vec![0], &vec![1]));
        assert!(!joint.suppressed);
        let Motion::Revolute { angle, limits } = joint.motion else {
            panic!("not revolute: {:?}", joint.motion);
        };
        assert!(angle.abs() < 1e-12 && limits.is_none());
        // The hinge, at (45, 5, 10) in the assembly, from parts at x = 30 and 60.
        assert_eq!(joint.frame_a.map(|row| row[3]), [15.0, 5.0, 10.0]);
        assert_eq!(joint.frame_b.map(|row| row[3]), [-15.0, 5.0, 10.0]);

        let loose = resolved(&mated(&source, &[pin]));
        assert_eq!(poses(&loose), poses(&hinge));
        assert!(loose.joints.is_empty());
        assert_eq!(loose.joint_notes.len(), 1);
        assert!(loose.joint_notes[0]
            .text
            .starts_with("joint 1: mate \"Concentric1\" is left out: "));
    }

    #[test]
    fn an_assembly_whose_parts_are_all_missing_says_they_were_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let cube = cube();
        let source = assembly(
            &cube,
            vec![
                occurrence(1, "renamed-a.sldprt", json!({"kind":"root"})),
                occurrence(2, r"C:\old\renamed-b.SLDPRT", json!({"kind":"root"})),
            ],
        );
        let decode = |_: Format, _: &Path, _: &mut Report| Ok(cube.clone());
        let mut report = Report::default();
        let settings = PartSearch::project(dir.path());
        let error = resolve(
            &source,
            &dir.path().join("Top.SLDASM"),
            &mut report,
            &decode,
            &Finder::new(&settings),
            &mut Vec::new(),
            &mut SolidWorksReads::new(),
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("none of the assembly's parts could be found or read"),
            "{error}"
        );
        let message = error.to_string();
        assert!(message.contains("renamed-a.sldprt"), "{message}");
        assert!(message.contains("renamed-b.SLDPRT"), "{message}");
        assert!(
            !message.contains("synthetic:assembly:occurrence"),
            "{message}"
        );
        // Each missing part is still reported, so the user sees which files to look for.
        assert_eq!(
            report
                .losses()
                .iter()
                .filter(|loss| loss.subject.starts_with("occurrence"))
                .count(),
            2
        );
    }

    #[test]
    fn missing_parts_summary_counts_distinct_files_instead_of_occurrences() {
        let dir = tempfile::tempdir().unwrap();
        let cube = cube();
        for (paths, expected) in [
            (
                vec!["a.sldprt", "a.sldprt", "a.sldprt", "b.sldprt"],
                "(a.sldprt, b.sldprt)",
            ),
            (
                vec!["a.sldprt", "a.sldprt", "b.sldprt", "c.sldprt", "d.sldprt"],
                "(a.sldprt, b.sldprt, c.sldprt, ...)",
            ),
        ] {
            let rows = paths
                .into_iter()
                .enumerate()
                .map(|(id, path)| occurrence(id, path, json!({"kind":"root"})))
                .collect();
            let source = assembly(&cube, rows);
            let decode = |_: Format, _: &Path, _: &mut Report| Ok(cube.clone());
            let settings = PartSearch::project(dir.path());
            let error = resolve(
                &source,
                &dir.path().join("Top.SLDASM"),
                &mut Report::default(),
                &decode,
                &Finder::new(&settings),
                &mut Vec::new(),
                &mut SolidWorksReads::new(),
            )
            .unwrap_err();
            let message = error.to_string();
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn scoped_display_appearances_are_reported_before_their_meshes_are_released() {
        for (key, value, reason) in [
            (
                "path",
                json!([{"occurrence": {"kind": "occurrence", "value": "synthetic:display:occurrence#one"}}]),
                "appearance bindings for one placed instance are not supported yet",
            ),
            (
                "state",
                json!({"of": {"kind": "tool", "value": "synthetic:display:feature#earlier"}}),
                "appearance bindings for an evaluation state are not supported yet",
            ),
        ] {
            let mut source = cube();
            let mut target = json!({"entity": {"kind": "tessellation", "value": "synthetic:display:tessellation#triangle"}});
            target[key] = value;
            source.ir.model.appearance_bindings.push(
                serde_json::from_value(json!({
                    "id": "synthetic:display:binding#scoped", "target": target,
                    "appearance": "synthetic:display:appearance#paint", "channels": {}
                }))
                .unwrap(),
            );
            let mut report = Report::default();
            release_solidworks_display(&mut source, &mut report);
            assert!(source.ir.model.appearance_bindings.is_empty());
            assert_eq!(report.losses().len(), 1);
            assert!(report.losses()[0].detail.ends_with(reason));
        }
    }

    #[test]
    fn releasing_display_meshes_keeps_the_projected_history() {
        use crate::design_history::{tests as design, PROJECTION_CALLS};
        let mut source = cube();
        source.ir = design::with_final_cube(design::block(Some(design::blind(5.0)))).into();
        let target = "synthetic:display:tessellation#triangle";
        source.ir.model.tessellations.push(
            cadmpeg_ir::tessellation::Tessellation::new(
                target.try_into().unwrap(),
                cadmpeg_ir::tessellation::TessellationMesh::List {
                    vertices: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]
                        .map(|[x, y]| cadmpeg_ir::math::Point3::new(x, y, 0.0))
                        .to_vec(),
                    triangles: vec![[0, 1, 2]],
                },
                Vec::new(),
            )
            .unwrap(),
        );
        source.ir.model.appearance_bindings.push(
            serde_json::from_value(json!({
                "id": "synthetic:display:binding#mesh",
                "target": {"entity": {"kind": "tessellation", "value": target}},
                "appearance": "synthetic:display:appearance#paint", "channels": {}
            }))
            .unwrap(),
        );
        let calls = || PROJECTION_CALLS.with(Cell::get);
        let before = calls();
        let kept = source.ir.keep_history();
        assert!(kept.rows().is_some());
        // A part is released while it is decoded and again when it is read as a part.
        for _ in 0..2 {
            release_solidworks_display(&mut source, &mut Report::default());
            assert!(source.ir.model.tessellations.is_empty());
            assert!(source.ir.model.appearance_bindings.is_empty());
            assert_eq!(source.ir.history().rows(), kept.rows());
        }
        assert_eq!(calls(), before + 1);
        // A projection of the document without the meshes gives the same rows.
        source.ir.release_history();
        assert_eq!(source.ir.history().rows(), kept.rows());
        assert_eq!(calls(), before + 2);
    }

    #[test]
    fn display_meshes_are_released_without_changing_exact_geometry_or_history() {
        use cadmpeg_ir::math::Point3;
        use cadmpeg_ir::tessellation::{Tessellation, TessellationMesh};
        let mut source = cube();
        source.ir.model.tessellations.push(
            Tessellation::new(
                "synthetic:display:tessellation#triangle"
                    .try_into()
                    .unwrap(),
                TessellationMesh::List {
                    vertices: vec![
                        Point3::new(0.0, 0.0, 0.0),
                        Point3::new(1.0, 0.0, 0.0),
                        Point3::new(0.0, 1.0, 0.0),
                    ],
                    triangles: vec![[0, 1, 2]],
                },
                Vec::new(),
            )
            .unwrap()
            .with_source_object(Some(
                serde_json::from_value(json!({
                    "format":"sldprt", "object_id":"synthetic-object",
                    "instance_path":["Synthetic Folder/Synthetic Part"]
                }))
                .unwrap(),
            )),
        );
        for (key, target) in [
            (
                "mesh",
                json!({"kind":"tessellation", "value":"synthetic:display:tessellation#triangle"}),
            ),
            (
                "group",
                json!({"kind":"triangle_group", "value":{"tessellation":"synthetic:display:tessellation#triangle", "group":"front"}}),
            ),
            (
                "body",
                json!({"kind":"body", "value":source.ir.geometry.bodies[0].id}),
            ),
        ] {
            source.ir.model.appearance_bindings.push(
                serde_json::from_value(json!({"id": format!("synthetic:display:binding#{key}"), "target": {"entity": target}, "appearance": "synthetic:display:appearance#paint", "channels": {}}))
                .unwrap(),
            );
        }
        let decode = |_: Format, _: &Path, _: &mut Report| Ok(source.clone());
        let mut report = Report::default();
        let result = read(
            Format::SolidWorksPart,
            Path::new("Synthetic.sldprt"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::default()),
            &mut Vec::new(),
        )
        .unwrap();
        assert!(report.names().contains("Synthetic Part"));
        assert!(result.ir.model.tessellations.is_empty());
        assert_eq!(result.ir.model.appearance_bindings.len(), 1);
        source.ir.model.tessellations.clear();
        source.ir.model.appearance_bindings.retain(|binding| {
            matches!(
                binding.target.entity,
                cadmpeg_ir::appearance::AppearanceTarget::Body(_)
            )
        });
        assert_eq!(result.ir, source.ir);
        assert_eq!(result.fidelity, source.fidelity);
    }

    // Entirely synthetic CADIR and empty placeholder paths: no external design is
    // copied or used to derive this graph. Sibling assemblies share one part.
    #[test]
    fn sibling_assemblies_read_a_repeated_part_once() {
        let dir = tempfile::tempdir().unwrap();
        let cube = cube();
        let mut reads = BTreeMap::new();
        let rows: Vec<_> = (1..=12)
            .map(|key| {
                let file = format!("Sub{key}.sldasm");
                std::fs::write(dir.path().join(&file), b"").unwrap();
                occurrence(key, &file, json!({"kind":"root"}))
            })
            .collect();
        std::fs::write(dir.path().join("Pin.sldprt"), b"").unwrap();
        std::fs::write(dir.path().join("Bad.sldprt"), b"").unwrap();
        let top = assembly(&cube, rows);
        let sub = assembly(
            &cube,
            (1..=40)
                .map(|key| {
                    occurrence(
                        key,
                        if key == 40 {
                            "Bad.sldprt"
                        } else {
                            "Pin.sldprt"
                        },
                        json!({"kind":"root"}),
                    )
                })
                .collect(),
        );
        let calls = std::cell::RefCell::new(&mut reads);
        let decode = |format: Format, path: &Path, _: &mut Report| {
            *calls.borrow_mut().entry(path.to_path_buf()).or_insert(0) += 1;
            if path.file_name().unwrap() == "Bad.sldprt" {
                return Err(Error::Decode("synthetic unreadable part".to_owned()));
            }
            Ok(if format == Format::SolidWorksPart {
                cube.clone()
            } else if path.file_name().unwrap() == "Top.sldasm" {
                top.clone()
            } else {
                sub.clone()
            })
        };
        let model = read(
            Format::SolidWorksAssembly,
            &dir.path().join("Top.sldasm"),
            &mut Report::default(),
            &decode,
            &Finder::new(&PartSearch::project(dir.path())),
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(reads.len(), 15);
        assert!(reads.values().all(|count| *count == 1));
        let assembly = model.assembly.unwrap();
        assert_eq!(assembly.placements.len(), 12);
        for part in &assembly.parts {
            let sub = part.assembly.as_ref().unwrap();
            assert_eq!(sub.parts.len(), 1);
            assert_eq!(sub.placements.len(), 39);
            assert_eq!(sub.left_out.len(), 1);
        }
    }

    #[test]
    fn cached_assemblies_check_cycles_in_each_ancestor_context() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["Left.sldasm", "Right.sldasm", "Pin.sldprt"] {
            std::fs::write(dir.path().join(file), b"").unwrap();
        }
        let cube = cube();
        let top = assembly(
            &cube,
            vec![
                occurrence(1, "Left.sldasm", json!({"kind":"root"})),
                occurrence(2, "Right.sldasm", json!({"kind":"root"})),
            ],
        );
        let left = assembly(
            &cube,
            vec![
                occurrence(1, "Right.sldasm", json!({"kind":"root"})),
                occurrence(2, "Pin.sldprt", json!({"kind":"root"})),
            ],
        );
        let right = assembly(
            &cube,
            vec![
                occurrence(1, "Left.sldasm", json!({"kind":"root"})),
                occurrence(2, "Pin.sldprt", json!({"kind":"root"})),
            ],
        );
        let calls = Cell::new(0);
        let decode = |_: Format, path: &Path, _: &mut Report| {
            calls.set(calls.get() + 1);
            Ok(match path.file_name().unwrap().to_str().unwrap() {
                "Left.sldasm" => left.clone(),
                "Right.sldasm" => right.clone(),
                "Pin.sldprt" => cube.clone(),
                _ => top.clone(),
            })
        };
        let model = read(
            Format::SolidWorksAssembly,
            &dir.path().join("Top.sldasm"),
            &mut Report::default(),
            &decode,
            &Finder::new(&PartSearch::project(dir.path())),
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(calls.get(), 4);
        let top = model.assembly.unwrap();
        for part in &top.parts {
            let sub = part.assembly.as_ref().unwrap();
            assert_eq!(sub.placements.len(), 2);
            assert!(sub.left_out.is_empty());
            let inner = sub.parts[0].assembly.as_ref().unwrap();
            assert_eq!(inner.placements.len(), 1);
            assert_eq!(inner.left_out.len(), 1);
            assert!(inner.left_out[0].reason.contains("places itself"));
        }
    }

    #[test]
    fn external_subassemblies_keep_parts_when_a_cycle_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Top.SLDASM", "Sub.SLDASM", "Pin.SLDPRT"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        let cube = cube();
        let top = assembly(
            &cube,
            vec![occurrence(1, "Sub.SLDASM", json!({"kind":"root"}))],
        );
        let sub = assembly(
            &cube,
            vec![
                occurrence(2, "Pin.SLDPRT", json!({"kind":"root"})),
                occurrence(3, "Top.SLDASM", json!({"kind":"root"})),
            ],
        );
        let decode = |format: Format, path: &Path, _: &mut Report| {
            Ok(if format == Format::SolidWorksPart {
                cube.clone()
            } else if path.file_name().unwrap() == "Sub.SLDASM" {
                sub.clone()
            } else {
                top.clone()
            })
        };
        let mut report = Report::default();
        let model = read(
            Format::SolidWorksAssembly,
            &dir.path().join("Top.SLDASM"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::project(dir.path())),
            &mut Vec::new(),
        )
        .unwrap();
        let top = model.assembly.unwrap();
        let sub = top.parts[0].assembly.as_ref().unwrap();
        assert_ne!(top.identities[0], sub.identities[0]);
        assert_eq!(sub.placements.len(), 1);
        assert_eq!(sub.left_out.len(), 1);
        assert!(sub.left_out[0].reason.contains("places itself"));
        assert_eq!(top.completeness().placed, 2);
    }

    #[test]
    fn local_subassembly_and_unresolved_virtual_component_are_accounted_for() {
        let cube = cube();
        let mut local = occurrence(1, "unused", json!({"kind":"root"}));
        local["prototype"] =
            json!({"kind":"local", "definition":"synthetic:assembly:component#holder"});
        let mut wire = assembly_wire(
            &cube,
            vec![
                local,
                occurrence(
                    2,
                    "Pin.SLDPRT",
                    json!({"kind":"occurrence", "occurrence":"synthetic:assembly:occurrence#1"}),
                ),
                json!({"id":"synthetic:assembly:occurrence#3", "ordinal":3, "parent":{"kind":"root"},
                "prototype":{"kind":"unresolved"}, "transform":IDENTITY, "scale":[1,1,1]}),
            ],
        );
        wire["model"]["product_definitions"] = json!([{"id": "synthetic:assembly:component#holder", "kind": "part", "source_name": "Holder", "bodies": [], "bom_properties": {}}]);
        let source = Model {
            ir: crate::test_products::read(&wire).into(),
            ..cube.clone()
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Pin.SLDPRT"), b"").unwrap();
        let decode = |_: Format, _: &Path, _: &mut Report| Ok(cube.clone());
        let mut report = Report::default();
        let result = resolve(
            &source,
            &dir.path().join("Top.SLDASM"),
            &mut report,
            &decode,
            &Finder::new(&PartSearch::project(dir.path())),
            &mut Vec::new(),
            &mut SolidWorksReads::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.placements.len(), 1);
        assert_eq!(
            result.parts[0].assembly.as_ref().unwrap().placements.len(),
            1
        );
        assert_eq!(result.left_out.len(), 1);
    }
}

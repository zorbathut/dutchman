//! Adapt cadmpeg's decoded product graph to Dutchman's placed Part Studio models.
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use cadmpeg_ir::ids::Identity;
use cadmpeg_ir::products::{
    ProductDefinitionKind, RepresentationContent, RepresentationRef, Storage,
};
use serde_json::{json, Value};

use super::{archive::Bundle, read_studio, rows, text};
use crate::assembly::{
    Assembly, ExternalParts, HistoryOwner, LeftOut, Placement, MAX_DEPTH, MAX_PARTS, MAX_PLACEMENTS,
};
use crate::placement::{compose, Placement3x4, IDENTITY};
use crate::{Error, Model, Progress, Report, Severity, Stage};

pub(crate) mod mates;

#[allow(clippy::too_many_arguments)]
pub(super) fn read(
    ctx: &cadmpeg_core::decode::DecodeContext<'_>,
    path: &Path,
    bytes: &[u8],
    bundle: &Bundle,
    manifest: &Value,
    report: &mut Report,
    progress: Option<&Progress<'_>>,
) -> Result<Model, Error> {
    let ir = crate::decode::onshape_structure(ctx, bytes, report)?;
    let mut studios = Studios::default();
    let mut budget = 256 << 20;
    for element in rows(manifest, "elements").map_err(Error::Decode)? {
        if element.get("type").and_then(Value::as_str) != Some("PARTSTUDIO") {
            continue;
        }
        if studios.parts.len() >= MAX_PARTS {
            return Err(Error::Decode("Onshape assembly exceeds the supported Part Studio limit; fetch a smaller assembly".into()));
        }
        let eid = text(element, "id").map_err(Error::Decode)?;
        let mut selected = manifest.clone();
        let fields = selected.as_object_mut().ok_or_else(|| {
            Error::Decode("the Onshape bundle manifest is not a JSON object".into())
        })?;
        fields.insert("elements".into(), json!([element]));
        fields.insert("root_element".into(), json!(eid));
        let studio = match read_studio(
            ctx,
            path,
            bundle,
            &selected,
            "",
            0,
            &mut budget,
            report,
            progress,
        ) {
            Ok(studio) => studio,
            Err(error) => {
                if ctx.resource_refusal().is_some() {
                    return Err(error);
                }
                studio_not_converted(report, eid, &error);
                continue;
            }
        };
        studios.add(element, eid, studio)?;
    }
    let template = Model {
        ir: ir.clone().into(),
        fidelity: None,
        name: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Onshape assembly")
            .into(),
        source_file: path.file_name().map(|s| s.to_string_lossy().into_owned()),
        assembly: None,
        source_step: None,
        preview: None,
        merge_bodies: false,
        openscad: None,
        configuration_geometry: Default::default(),
        linked_copies: Default::default(),
    };
    let mut adapter = Adapter {
        ir: &ir,
        studios: &studios,
        template: &template,
        assembly: Assembly {
            own_part: None,
            parts: Default::default(),
            definitions: Vec::new(),
            identities: Vec::new(),
            placements: Vec::new(),
            joints: Vec::new(),
            left_out: Vec::new(),
            held: Vec::new(),
            joint_notes: Vec::new(),
            stored_placements: Vec::new(),
        },
        selected: BTreeMap::new(),
        sites: mates::Sites::new(),
        visited: 0,
        report,
    };
    let roots: Vec<_> = ir
        .model
        .product_definitions
        .iter()
        .filter(|d| d.is_root() && d.kind == Some(ProductDefinitionKind::Assembly))
        .collect();
    if roots.is_empty() {
        return Err(Error::Decode(
            "The Onshape assembly definition is not available; fetch a new assembly bundle".into(),
        ));
    }
    for root in &roots {
        adapter.walk(root.id.as_str(), IDENTITY, false, 0, None)?;
    }
    let roots: Vec<&str> = roots.iter().map(|root| root.id.as_str()).collect();
    let Adapter {
        mut assembly,
        sites,
        report,
        ..
    } = adapter;
    let mates = mates::read(&ir, &roots, &sites);
    mates.report_left_out(report);
    assembly.joints = mates.joints;
    assembly.joint_notes = mates.notes;
    let mut model = template;
    // The holder must not write cadmpeg's geometry/history a second time.
    *model.ir = cadmpeg_ir::CadIr::empty();
    model.assembly = Some(assembly);
    Ok(model)
}

/// A part built once: its number and its model, or why it has none.
type BuiltPart = Result<(usize, Rc<Model>), String>;

/// What each occurrence of `ir` that places a part holds, for the shared assembly route: the
/// part built from its Part Studio, or why it is left out. Occurrences of one part share it.
pub(crate) fn placed_parts(
    ir: &cadmpeg_ir::CadIr,
    studios: &Studios,
    template: &Model,
    report: &mut Report,
) -> Result<ExternalParts, Error> {
    if !ir
        .model
        .product_definitions
        .iter()
        .any(|d| d.is_root() && d.kind == Some(ProductDefinitionKind::Assembly))
    {
        return Err(Error::Decode(
            "The Onshape assembly definition is not available; fetch a new assembly bundle".into(),
        ));
    }
    let definitions: BTreeMap<&str, _> = ir
        .model
        .product_definitions
        .iter()
        .map(|definition| (definition.id.as_str(), definition))
        .collect();
    let mut out = ExternalParts::new();
    let mut built: BTreeMap<(&str, Option<&str>), BuiltPart> = BTreeMap::new();
    for occurrence in &ir.model.occurrences {
        let definition = occurrence.prototype.as_str();
        let product = definitions.get(definition).copied();
        if product.is_some_and(|p| p.kind == Some(ProductDefinitionKind::Assembly)) {
            continue;
        }
        // An instance of one part of a studio with several names it as a representation.
        let representation = match &occurrence.representation {
            Some(RepresentationRef::Named(name)) => Some(name.as_str()),
            _ => None,
        };
        let part = if occurrence.transform.is_none() {
            Err("The saved placement is not available; fetch a new bundle".to_owned())
        } else {
            let next = built.len();
            built
                .entry((definition, representation))
                .or_insert_with(|| {
                    let product = product.ok_or(
                        "The decoded part definition is missing; fetch a new bundle",
                    )?;
                    let (bodies, label): (Vec<&str>, Option<&str>) = match representation {
                        None => (
                            product.bodies.iter().map(|body| body.as_str()).collect(),
                            product.label.as_deref(),
                        ),
                        Some(name) => {
                            let listed = product
                                .representations
                                .iter()
                                .flatten()
                                .find(|r| r.name.as_str() == name)
                                .and_then(|r| match &r.content {
                                    Some(RepresentationContent::Listed(listed)) => Some(listed),
                                    _ => None,
                                })
                                .ok_or("The instance's part is not stated; fetch a new bundle")?;
                            let label = listed.bodies.first().and_then(|first| {
                                ir.geometry
                                    .bodies
                                    .iter()
                                    .find(|body| body.id == *first)
                                    .and_then(|body| body.name.as_deref())
                            });
                            (
                                listed.bodies.iter().map(|body| body.as_str()).collect(),
                                label,
                            )
                        }
                    };
                    if bodies.is_empty() {
                        return Err("No body in this bundle could be matched to the part; if the bundle lacks its Part Studio, fetch it again".to_owned());
                    }
                    studios
                        .part(ir, template, definition, &bodies, label)
                        .map(|model| (next, Rc::new(model)))
                })
                .clone()
        };
        let part = part.map_err(|reason| {
            report.push_coded(
                Severity::Degraded,
                occurrence.name.as_deref().unwrap_or("Onshape instance"),
                "onshape/assembly.part-not-supported",
                &reason,
            );
            LeftOut {
                name: occurrence.name.clone(),
                file: None,
                reason,
                stage: Stage::Map,
            }
        });
        out.insert(occurrence.id.as_str().to_owned(), part);
    }
    Ok(out)
}

/// Says that a Part Studio's parts are left out because it could not be read.
pub(crate) fn studio_not_converted(report: &mut Report, eid: &str, error: &Error) {
    report.push_coded(
        Severity::Degraded,
        eid,
        "onshape/assembly.part-not-supported",
        format!("Part Studio could not be converted: {error}; continued with the other parts"),
    );
}

/// The Part Studios of an assembly bundle, each read on its own, and which of them holds each
/// body of the assembly cadmpeg decodes.
#[derive(Default)]
pub(crate) struct Studios {
    parts: Vec<Model>,
    bodies: BTreeMap<String, (usize, String)>,
    /// The Part Studio exports of the assembly, read the first time a referenced part needs one.
    steps: std::cell::OnceCell<crate::decode::StudioSteps>,
}

impl Studios {
    /// Adds the Part Studio `element`, read on its own as `studio`. cadmpeg scopes body
    /// identities to their Part Studio file, so each is mapped to the same STEP member's
    /// identity; body order and names are not keys.
    pub(crate) fn add(
        &mut self,
        element: &Value,
        eid: &str,
        mut studio: Model,
    ) -> Result<(), Error> {
        studio.name = element
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(eid)
            .to_owned();
        // It tells the Part Studios of one bundle apart, and names each step's part in the report.
        let mut file = format!("{} (Part Studio)", studio.name);
        if self
            .parts
            .iter()
            .any(|part| part.source_file.as_deref() == Some(file.as_str()))
        {
            file = format!("{} (Part Studio {eid})", studio.name);
        }
        studio.source_file = Some(file);
        let tail = cadmpeg_ir::ids::IdentityKeyTail::try_new(format!(
            "/{}",
            cadmpeg_ir::ids::IdentityKey::encode_key_text(eid)
        ))
        .map_err(|error| Error::Decode(error.to_string()))?;
        let roots: Vec<_> = studio
            .ir
            .model
            .product_definitions
            .iter()
            .filter(|d| d.is_root())
            .collect();
        let file_key = if studio.ir.source.is_some() && roots.len() == 1 {
            roots
                .first()
                .and_then(|root| Identity::new(root.id.as_str().to_owned()).ok())
                .map(|id| id.with_key_tail(&tail).key().as_str().to_owned())
        } else {
            None
        };
        let index = self.parts.len();
        for body in &studio.ir.geometry.bodies {
            let scoped = if let Some(key) = &file_key {
                let (format, rest) =
                    body.id.as_str().split_once(':').ok_or_else(|| {
                        Error::Decode("the decoded body has no CADIR scope".into())
                    })?;
                format!("{format}:{key}@{rest}")
            } else {
                Identity::new(body.id.as_str().to_owned())
                    .map_err(|error| Error::Decode(error.to_string()))?
                    .with_key_tail(&tail)
                    .as_str()
                    .to_owned()
            };
            self.bodies
                .insert(scoped, (index, body.id.as_str().to_owned()));
        }
        self.parts.push(studio);
        Ok(())
    }

    /// The part that holds `bodies` of the assembly's definition `definition`: the whole Part
    /// Studio they come from when they are all of it, else that studio cut down to them.
    /// `ir` is the assembly as cadmpeg decodes it and `template` a model of it, for the parts
    /// of referenced documents, which have no studio of their own here.
    pub(crate) fn part(
        &self,
        ir: &cadmpeg_ir::CadIr,
        template: &Model,
        definition: &str,
        bodies: &[&str],
        label: Option<&str>,
    ) -> Result<Model, String> {
        let matched: Vec<_> = bodies
            .iter()
            .filter_map(|body| self.bodies.get(*body))
            .collect();
        if matched.len() == bodies.len() {
            let studio_index = matched.first().ok_or("The part has no body")?.0;
            if !matched.iter().all(|entry| entry.0 == studio_index) {
                return Err(
                    "The part spans several Part Studios; this is not supported yet".into(),
                );
            }
            let studio = self
                .parts
                .get(studio_index)
                .ok_or("The Part Studio is missing")?;
            if matched.len() == studio.ir.geometry.bodies.len() {
                return Ok(studio.clone());
            }
            let wire = crate::ir_wire::to_value(&studio.ir).map_err(|error| error.to_string())?;
            let ids: Vec<_> = matched.iter().map(|entry| entry.1.as_str()).collect();
            return crate::assembly::only(
                studio,
                &wire,
                &ids,
                HistoryOwner::Root,
                label.map_or_else(|| studio.name.clone(), str::to_owned),
            );
        }
        let referenced = ir.model.product_definitions.iter().any(|d| {
            matches!(&d.storage, Storage::File { document, .. } if document.path.as_ref().is_some_and(|path| path.as_str().starts_with("external/")))
                && Identity::new(d.id.as_str().to_owned()).ok().is_some_and(|root| {
                    bodies.iter().all(|body| {
                        Identity::new((*body).to_owned()).ok().is_some_and(|body| {
                            body.as_str().split(':').nth(1).is_some_and(|scope| scope.starts_with(&format!("{}@", root.key().as_str())))
                        })
                    })
                })
        });
        if !referenced {
            return Err("The decoded part could not be matched to its converted Part Studio; retained the other instances".into());
        }
        let wire = crate::ir_wire::to_value(ir).map_err(|error| error.to_string())?;
        let mut part = crate::assembly::only(
            template,
            &wire,
            bodies,
            HistoryOwner::Definition(definition),
            label.unwrap_or("Onshape part").to_owned(),
        )?;
        part.source_step = self
            .steps
            .get_or_init(|| crate::decode::StudioSteps::of(ir))
            .for_whole_studio(bodies);
        Ok(part)
    }
}

struct Adapter<'a> {
    ir: &'a cadmpeg_ir::CadIr,
    studios: &'a Studios,
    template: &'a Model,
    assembly: Assembly,
    selected: BTreeMap<String, usize>,
    sites: mates::Sites,
    visited: usize,
    report: &'a mut Report,
}

impl Adapter<'_> {
    fn left_out(&mut self, name: Option<String>, reason: String) {
        self.report.push_coded(
            Severity::Degraded,
            name.as_deref().unwrap_or("Onshape instance"),
            "onshape/assembly.part-not-supported",
            &reason,
        );
        self.assembly.left_out.push(LeftOut {
            name,
            file: None,
            reason,
            stage: Stage::Map,
        });
    }

    fn walk(
        &mut self,
        definition: &str,
        transform: Placement3x4,
        hidden: bool,
        depth: usize,
        occurrence: Option<&str>,
    ) -> Result<(), Error> {
        if depth >= MAX_DEPTH || self.visited >= MAX_PLACEMENTS {
            return Err(Error::Decode("Onshape assembly exceeds the supported placement or nesting limit; fetch a smaller assembly".into()));
        }
        self.visited = self.visited.saturating_add(1);
        let ir = self.ir;
        let Some(product) = ir
            .model
            .product_definitions
            .iter()
            .find(|p| p.id.as_str() == definition)
        else {
            self.left_out(
                None,
                "The decoded part definition is missing; fetch a new bundle".into(),
            );
            return Ok(());
        };
        if product.kind == Some(ProductDefinitionKind::Assembly) {
            for oid in &product.occurrences {
                let Some(occurrence) = ir.model.occurrences.iter().find(|o| o.id == *oid) else {
                    self.left_out(
                        None,
                        "The decoded occurrence is missing; fetch a new bundle".into(),
                    );
                    continue;
                };
                let Some(local) = occurrence.transform else {
                    self.left_out(
                        occurrence.name.clone(),
                        "The saved placement is not available; fetch a new bundle".into(),
                    );
                    continue;
                };
                // cadmpeg has already converted the source meters to millimeters.
                let world = compose(&transform, &local.affine_rows());
                let before = self.assembly.placements.len();
                self.walk(
                    occurrence.prototype.as_str(),
                    world,
                    hidden
                        || occurrence.visible == Some(false)
                        || occurrence.suppressed == Some(true),
                    depth + 1,
                    Some(oid.as_str()),
                )?;
                if self.assembly.placements.len() == before.saturating_add(1) {
                    if let Some(placement) = self.assembly.placements.get_mut(before) {
                        placement.name.clone_from(&occurrence.name);
                    }
                }
            }
            return Ok(());
        }
        if product.bodies.is_empty() {
            self.left_out(product.label.clone(), "No body in this bundle could be matched to the part; if the bundle lacks its Part Studio, fetch it again".into());
            return Ok(());
        }
        let part = if let Some(index) = self.selected.get(definition) {
            *index
        } else {
            if self.assembly.parts.len() >= MAX_PARTS {
                return Err(Error::Decode(
                    "Onshape assembly exceeds the supported part limit; fetch a smaller assembly"
                        .into(),
                ));
            }
            let bodies: Vec<_> = product.bodies.iter().map(|body| body.as_str()).collect();
            let selection = self.studios.part(
                self.ir,
                self.template,
                definition,
                &bodies,
                product.label.as_deref(),
            );
            let model = match selection {
                Ok(model) => model,
                Err(reason) => {
                    self.left_out(product.label.clone(), reason);
                    return Ok(());
                }
            };
            let index = self.assembly.parts.len();
            self.assembly.parts.push(model);
            self.assembly.identities.push(Some(definition.into()));
            self.assembly.definitions.push(Some(definition.into()));
            self.selected.insert(definition.into(), index);
            index
        };
        if let Some(occurrence) = occurrence {
            let index = self.assembly.placements.len();
            self.sites
                .entry(occurrence.to_owned())
                .and_modify(|site| *site = None)
                .or_insert(Some(mates::Site {
                    path: vec![index],
                    world: transform,
                }));
        }
        self.assembly.stored_placements.push(transform);
        self.assembly.placements.push(Placement {
            part,
            name: product.label.clone(),
            transform,
            hidden,
            unproven: false,
        });
        Ok(())
    }
}

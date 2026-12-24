//! Mesh bodies: a Fusion mesh body (an imported STL, OBJ or 3MF, or a scan) is written as a
//! SolidCraft Mesh feature (`mesh_import`), the way SolidCraft itself keeps an imported mesh.
//!
//! cadmpeg projects each decoded mesh body as a CADIR tessellation in model millimeters with
//! the occurrence placement applied, so the triangles go in as they are. SolidCraft holds them in
//! the coordinates of the component that owns the feature; that component gets one occurrence
//! carrying the same stand-up as the converted solids, so meshes and solids share one frame.

use std::collections::{BTreeSet, HashMap};
use std::io::{Cursor, Read};

use cadmpeg_ir::tessellation::Meshed;
use dutchman_core::{Error, Model, Report, Severity};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{SolidCraftVersion, GEOMETRY};

/// The first SolidCraft in the supported window that gets a mesh's shading normals (`corner_normals`; older targets get the mesh without them). Mesh bodies
/// themselves (`mesh_import`) predate every release Dutchman writes for (0.18.2 and newer).
const NORMALS_FROM: SolidCraftVersion = SolidCraftVersion::V0_45_0;

/// One mesh body, ready for a Mesh feature.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MeshBody {
    pub(crate) source_id: String,
    pub(crate) name: String,
    /// x, y, z per vertex, millimeters.
    pub(crate) positions: Vec<f64>,
    /// Three vertex indices per triangle.
    pub(crate) triangles: Vec<u32>,
    /// Unit shading normals, x/y/z for each triangle corner; empty for flat shading.
    pub(crate) corner_normals: Vec<f64>,
    /// Display color, red, green, blue.
    pub(crate) color: Option<[f32; 3]>,
    /// Whether the source hides the mesh body.
    pub(crate) hidden: bool,
}

/// The mesh bodies of `model`. A design with solids keeps the meshes the source stores as mesh
/// bodies; the display meshes of its solids are not bodies. A single-part design with no solids has only
/// mesh bodies, whatever role cadmpeg gave them. A mesh of a suppressed mesh-import feature, and
/// a mesh of a past state, is not a body.
pub(crate) fn bodies(model: &Model, version: SolidCraftVersion) -> Vec<MeshBody> {
    let ir = &model.ir;
    // An assembly can have no root bodies while placing solid parts. Its display
    // meshes must not become extra bodies alongside those placed solids.
    let only_meshes = ir.geometry.bodies.is_empty() && model.assembly.is_none();
    let mut suppressed = BTreeSet::new();
    for feature in &ir.design.features {
        let Ok(row) = serde_json::to_value(feature) else {
            continue;
        };
        if row.pointer("/suppressed/kind").and_then(Value::as_str) != Some("literal")
            || row.pointer("/suppressed/value").and_then(Value::as_bool) != Some(true)
            || row
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                != Some("stored")
        {
            continue;
        }
        for id in row
            .pointer("/definition/operation/value/tessellations")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            suppressed.insert(id.to_owned());
        }
    }
    let mut bodies = Vec::new();
    for tessellation in &ir.model.tessellations {
        if tessellation.state.is_some() || suppressed.contains(tessellation.id.as_str()) {
            continue;
        }
        let (name, color, visible) = match &tessellation.of {
            Meshed::Definition {
                name,
                color,
                visible,
                ..
            } => (
                name.as_ref().map(|name| name.as_str().to_owned()),
                *color,
                *visible,
            ),
            Meshed::Display { .. } | Meshed::Unresolved if only_meshes => (None, None, None),
            _ => continue,
        };
        let vertices = tessellation.vertices();
        let triangles = tessellation.triangles();
        let (positions, triangles, corners) = weld(&vertices, &triangles);
        if triangles.is_empty() {
            continue;
        }
        let corner_normals = if version >= NORMALS_FROM {
            normals(
                &tessellation.per_corner_normals(),
                &corners,
                triangles.len(),
            )
        } else {
            Vec::new()
        };
        bodies.push(MeshBody {
            source_id: tessellation.id.as_str().to_owned(),
            name: name.unwrap_or_else(|| format!("Mesh {}", bodies.len() + 1)),
            positions,
            triangles,
            corner_normals,
            color: color.map(|c| [c.r.get() as f32, c.g.get() as f32, c.b.get() as f32]),
            hidden: visible == Some(false),
        });
    }
    bodies
}

/// Merges vertices at the same coordinates, so a closed mesh stays closed; returns the vertex
/// positions, the triangles over them (degenerate and out-of-range ones dropped), and for each
/// kept triangle the index it had in the source.
fn weld(
    vertices: &[cadmpeg_ir::units::FinitePoint3],
    triangles: &[[u32; 3]],
) -> (Vec<f64>, Vec<u32>, Vec<usize>) {
    let mut index: HashMap<[u64; 3], u32> = HashMap::new();
    let mut positions = Vec::new();
    let mut map = Vec::with_capacity(vertices.len());
    for vertex in vertices {
        let p = vertex.get();
        // -0.0 and 0.0 are one coordinate.
        let key = [p.x, p.y, p.z].map(|c| (c + 0.0).to_bits());
        let next = (positions.len() / 3) as u32;
        let id = *index.entry(key).or_insert_with(|| {
            positions.extend_from_slice(&[p.x, p.y, p.z]);
            next
        });
        map.push(id);
    }
    let mut kept = Vec::with_capacity(triangles.len() * 3);
    let mut origin = Vec::with_capacity(triangles.len());
    for (ordinal, triangle) in triangles.iter().enumerate() {
        let [Some(a), Some(b), Some(c)] = triangle.map(|i| map.get(i as usize).copied()) else {
            continue;
        };
        if a == b || b == c || a == c {
            continue;
        }
        kept.extend_from_slice(&[a, b, c]);
        origin.push(ordinal);
    }
    (positions, kept, origin)
}

/// The shading normals of the kept triangles' corners, or none when the source states a normal
/// for no corner, for too few, or an unusable one.
fn normals(
    source: &[cadmpeg_ir::units::FiniteVector3],
    kept: &[usize],
    indices: usize,
) -> Vec<f64> {
    let triangles = indices / 3;
    if source.is_empty() || kept.len() != triangles {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(triangles * 9);
    for &ordinal in kept {
        for corner in 0..3 {
            let Some(normal) = source.get(ordinal * 3 + corner).map(|n| n.get()) else {
                return Vec::new();
            };
            let length = (normal.x * normal.x + normal.y * normal.y + normal.z * normal.z).sqrt();
            if !(length.is_finite() && length > 1e-12) {
                return Vec::new();
            }
            out.extend_from_slice(&[normal.x / length, normal.y / length, normal.z / length]);
        }
    }
    out
}

/// Whether `model` holds mesh bodies and no solid: a design SolidCraft takes as its meshes alone.
pub(crate) fn only(model: &Model, version: SolidCraftVersion) -> bool {
    model.assembly.is_none()
        && model.ir.geometry.bodies.is_empty()
        && model.ir.model.occurrences.is_empty()
        && !bodies(model, version).is_empty()
}

/// The container part holding a mesh body's numbers and its name, `blobs/<sha256>.mesh`: SolidCraft's
/// own layout, a magic (`SCMESH01`, or `SCMESH02` with shading normals), the counts of positions,
/// triangle indices and (`SCMESH02`) normals as u64, then the positions (f64), the triangle
/// indices (u32) and the normals (f64), all little-endian.
pub(crate) fn blob(body: &MeshBody) -> (String, Vec<u8>) {
    let shaded = !body.corner_normals.is_empty();
    let mut bytes = Vec::with_capacity(
        32 + body.positions.len() * 8 + body.triangles.len() * 4 + body.corner_normals.len() * 8,
    );
    bytes.extend_from_slice(if shaded { b"SCMESH02" } else { b"SCMESH01" });
    bytes.extend_from_slice(&(body.positions.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(body.triangles.len() as u64).to_le_bytes());
    if shaded {
        bytes.extend_from_slice(&(body.corner_normals.len() as u64).to_le_bytes());
    }
    for value in &body.positions {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in &body.triangles {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in &body.corner_normals {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let name = format!(
        "blobs/{}.mesh",
        crate::container::hex(&Sha256::digest(&bytes))
    );
    (name, bytes)
}

/// The Mesh feature for `bodies`, in `component`.
fn feature(model: &Model, id: u64, component: u64, bodies: &[MeshBody]) -> Value {
    let meshes: Vec<Value> = bodies
        .iter()
        .map(|body| {
            // SolidCraft keeps a mesh's numbers in a part of the container, not in the document.
            let mut mesh = json!({
                "name": body.name,
                "positions": [],
                "triangles": [],
                "corner_normals": [],
                "mesh_blob": blob(body).0,
            });
            if let Some(fields) = mesh.as_object_mut() {
                if let Some(color) = body.color {
                    fields.insert("color".to_owned(), json!(color));
                }
            }
            mesh
        })
        .collect();
    json!({
        "id": id,
        "name": crate::document::component_name(&model.name),
        "type": "mesh_import",
        "suppressed": false,
        "file": model
            .source_file
            .clone()
            .unwrap_or_else(|| format!("{}.mesh", model.name)),
        "component": component,
        "meshes": meshes,
    })
}

/// Refuses mesh numbers SolidCraft cannot hold.
pub(crate) fn check_range(bodies: &[MeshBody]) -> Result<(), Error> {
    for body in bodies {
        if body
            .positions
            .iter()
            .any(|n| !n.is_finite() || n.abs() > 1e9)
            || body
                .corner_normals
                .iter()
                .any(|n| !n.is_finite() || n.abs() > 1.0)
        {
            return Err(Error::Encode("cannot save the design: numeric-range guard in mesh coordinates; use finite coordinates within the supported length range".to_owned()));
        }
    }
    Ok(())
}

/// Adds `bodies` to `doc` as one Mesh feature in a component of their own, whose occurrence is
/// stood up like the solids'. The ids come from the document's own counter.
pub(crate) fn add_to_design(
    doc: &mut Value,
    model: &Model,
    bodies: &[MeshBody],
    stand_up: bool,
    report: &mut Report,
) -> Result<(), Error> {
    check_range(bodies)?;
    let bad =
        || Error::Encode("cannot add the mesh bodies: the design document is malformed".to_owned());
    let fields = doc.as_object_mut().ok_or_else(bad)?;
    let used = |name: &str| -> u64 {
        fields
            .get(name)
            .and_then(Value::as_array)
            .map_or(0, |rows| {
                rows.iter()
                    .filter_map(|row| row.get("id").and_then(Value::as_u64))
                    .max()
                    .unwrap_or(0)
            })
    };
    let floor = [used("components"), used("occurrences"), used("features")]
        .into_iter()
        .max()
        .unwrap_or(0);
    let next = fields
        .get("next_id")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .max(floor + 1);
    let (component, occurrence, feature_id) = (next, next + 1, next + 2);
    let name = crate::document::component_name(&model.name);
    let name = if fields
        .get("components")
        .and_then(Value::as_array)
        .is_some_and(|rows| rows.iter().any(|row| row.get("name") == Some(&json!(name))))
    {
        format!("{name} (meshes)")
    } else {
        name
    };
    let transform = if stand_up {
        crate::document::STAND_UP_Y_TO_Z
    } else {
        crate::document::IDENTITY
    };
    let push = |fields: &mut serde_json::Map<String, Value>, key: &str, row: Value| {
        if let Some(rows) = fields.get_mut(key).and_then(Value::as_array_mut) {
            rows.push(row);
        } else {
            fields.insert(key.to_owned(), json!([row]));
        }
    };
    push(
        fields,
        "components",
        json!({"id": component, "name": name, "parent": 0}),
    );
    push(
        fields,
        "occurrences",
        json!({
            "id": occurrence,
            "name": format!("{name}:1"),
            "component": component,
            "parent": 0,
            "grounded": false,
            "transform": transform,
        }),
    );
    push(
        fields,
        "features",
        feature(model, feature_id, component, bodies),
    );
    fields.insert("next_id".to_owned(), json!(feature_id + 1));
    for body in bodies {
        report.push(
            Severity::Info,
            GEOMETRY,
            format!(
                "mesh kept as a mesh body ({} triangles)",
                body.triangles.len() / 3
            ),
        );
        if body.hidden {
            report.push(
                Severity::Info,
                GEOMETRY,
                "a mesh body hidden in the source is shown: SolidCraft's mesh bodies have no hidden state in the file",
            );
        }
    }
    Ok(())
}

/// Moves the numbers of every mesh `doc` still spells out into parts of the container, and returns
/// those parts. A saved design holds a mesh only as a part: SolidCraft refuses to open the whole
/// file over one mesh whose numbers stand in the document.
fn stow(doc: &mut Value) -> Result<Vec<(String, Vec<u8>)>, Error> {
    fn numbers<T: serde::de::DeserializeOwned>(mesh: &Value, key: &str) -> Result<Vec<T>, Error> {
        match mesh.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(rows) => <Vec<T> as serde::Deserialize>::deserialize(rows)
                .map_err(|err| Error::Encode(format!("cannot save the mesh's {key}: {err}"))),
        }
    }
    let mut parts = Vec::new();
    let meshes = doc
        .get_mut("features")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter(|feature| feature.get("type").and_then(Value::as_str) == Some("mesh_import"))
        .filter_map(|feature| feature.get_mut("meshes").and_then(Value::as_array_mut))
        .flatten();
    for mesh in meshes {
        if mesh.get("mesh_blob").is_some() {
            continue;
        }
        let (name, bytes) = blob(&MeshBody {
            source_id: String::new(),
            name: String::new(),
            positions: numbers(mesh, "positions")?,
            triangles: numbers(mesh, "triangles")?,
            corner_normals: numbers(mesh, "corner_normals")?,
            color: None,
            hidden: false,
        });
        if let Some(fields) = mesh.as_object_mut() {
            for key in ["positions", "triangles", "corner_normals"] {
                fields.insert(key.to_owned(), json!([]));
            }
            fields.insert("mesh_blob".to_owned(), json!(name));
        }
        parts.push((name, bytes));
    }
    Ok(parts)
}

/// What tells a mesh of a document apart, beside its numbers. A color is compared as the `f32`
/// the source gives, which reading the document back need not keep to the last bit of an `f64`.
fn identity(mesh: &Value) -> Value {
    let color = mesh.get("color").and_then(Value::as_array).map(|rgb| {
        rgb.iter()
            .map(|c| c.as_f64().map(|c| (c as f32).to_bits()))
            .collect::<Vec<_>>()
    });
    json!([mesh.get("name"), color])
}

/// The [`identity`] the mesh of `body` has.
fn expected_identity(body: &MeshBody) -> Value {
    json!([body.name, body.color.map(|rgb| rgb.map(f32::to_bits))])
}

/// Whether the design in `bytes` shows each of `bodies` once and no other mesh.
pub(crate) fn shows_each_once(bytes: &[u8], bodies: &[MeshBody]) -> Result<bool, Error> {
    let encode = |err: &dyn std::fmt::Display| {
        Error::Encode(format!("cannot read the design's meshes: {err}"))
    };
    let mut source = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| encode(&e))?;
    let file = source.by_name("document.json").map_err(|e| encode(&e))?;
    let doc: Value =
        serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| encode(&e))?;
    let mut shown: Vec<String> = doc
        .get("features")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|feature| feature.get("type").and_then(Value::as_str) == Some("mesh_import"))
        .filter_map(|feature| feature.get("meshes").and_then(Value::as_array))
        .flatten()
        .map(|mesh| json!([identity(mesh), mesh.get("mesh_blob")]).to_string())
        .collect();
    let mut expected: Vec<String> = bodies
        .iter()
        .map(|body| json!([expected_identity(body), blob(body).0]).to_string())
        .collect();
    shown.sort_unstable();
    expected.sort_unstable();
    Ok(shown == expected)
}

/// A finished design container with `bodies` added to its document. Every other part of the
/// container is copied as it is.
pub(crate) fn add_to_container(
    bytes: &[u8],
    model: &Model,
    bodies: &[MeshBody],
    stand_up: bool,
    report: &mut Report,
) -> Result<Vec<u8>, Error> {
    use std::io::Write;
    let encode = |err: &dyn std::fmt::Display| {
        Error::Encode(format!(
            "cannot add the mesh bodies to the design container: {err}"
        ))
    };
    let mut source = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| encode(&e))?;
    let mut doc: Value = {
        let mut file = source.by_name("document.json").map_err(|e| encode(&e))?;
        let mut text = Vec::new();
        file.read_to_end(&mut text).map_err(|e| encode(&e))?;
        serde_json::from_slice(&text).map_err(|e| encode(&e))?
    };
    // Timeline imports already carry their mesh data, in the document or, once SolidCraft saved
    // it, in a part. Only append meshes that are absent from the retained timeline.
    let mut retained: Vec<Value> = doc
        .get("features")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|feature| feature.get("type").and_then(Value::as_str) == Some("mesh_import"))
        .filter_map(|feature| feature.get("meshes").and_then(Value::as_array))
        .flatten()
        .cloned()
        .collect();
    let parts: Vec<String> = bodies.iter().map(|body| blob(body).0).collect();
    let mut found = vec![false; bodies.len()];
    // Exact matches first: a body must not take the step of another with the same shape but a
    // different name, color or shading.
    for exact in [true, false] {
        for ((body, part), found) in bodies.iter().zip(&parts).zip(&mut found) {
            if *found {
                continue;
            }
            let position = retained.iter().position(|mesh| {
                let in_part = mesh.get("mesh_blob").and_then(Value::as_str) == Some(part.as_str());
                let same_shape = in_part
                    || (mesh.get("positions") == Some(&json!(body.positions))
                        && mesh.get("triangles") == Some(&json!(body.triangles)));
                same_shape
                    && (!exact
                        || (identity(mesh) == expected_identity(body)
                            && (in_part
                                || mesh.get("corner_normals")
                                    == Some(&json!(body.corner_normals)))))
            });
            if let Some(index) = position {
                retained.remove(index);
                *found = true;
            }
        }
    }
    let remaining: Vec<MeshBody> = bodies
        .iter()
        .zip(&found)
        .filter(|(_, found)| !**found)
        .map(|(body, _)| body.clone())
        .collect();
    if !remaining.is_empty() {
        add_to_design(&mut doc, model, &remaining, stand_up, report)?;
    }
    let mut parts = stow(&mut doc)?;
    parts.extend(bodies.iter().map(blob));
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..source.len() {
        let file = source.by_index_raw(index).map_err(|e| encode(&e))?;
        if file.name_raw() == b"document.json" {
            continue;
        }
        out.raw_copy_file(file).map_err(|e| encode(&e))?;
    }
    let mut written = BTreeSet::new();
    for (name, bytes) in parts {
        if !written.insert(name.clone()) || source.by_name(&name).is_ok() {
            continue;
        }
        out.start_file(
            &name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .compression_level(Some(1)),
        )
        .map_err(|e| encode(&e))?;
        out.write_all(&bytes).map_err(|e| encode(&e))?;
    }
    out.start_file(
        "document.json",
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .compression_level(Some(1)),
    )
    .map_err(|e| encode(&e))?;
    crate::container::validate_numbers(&doc, "document", "")?;
    out.write_all(&serde_json::to_vec(&doc).map_err(|e| encode(&e))?)
        .map_err(|e| encode(&e))?;
    Ok(out.finish().map_err(|e| encode(&e))?.into_inner())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use cadmpeg_ir::math::Point3;
    use cadmpeg_ir::tessellation::{Tessellation, TessellationId, TessellationMesh};

    fn tetrahedron(id: &str) -> Tessellation {
        let point = |x: f64, y: f64, z: f64| Point3 { x, y, z };
        let mesh = TessellationMesh::List {
            vertices: vec![
                point(0.0, 0.0, 0.0),
                point(10.0, 0.0, 0.0),
                point(0.0, 10.0, 0.0),
                point(0.0, 0.0, 10.0),
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        Tessellation::new(TessellationId::mint(id).unwrap(), mesh, Vec::new()).unwrap()
    }

    fn model(tessellations: Vec<Tessellation>) -> Model {
        let mut ir = cadmpeg_ir::CadIr::empty();
        ir.model.tessellations = tessellations;
        Model {
            ir: ir.into(),
            fidelity: None,
            name: "Scan".to_owned(),
            source_file: Some("scan.f3d".to_owned()),
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        }
    }

    #[test]
    fn mesh_import_replays_in_order_without_appending_a_duplicate() {
        let mut model = model(vec![tetrahedron("test:model:tessellation#mesh")]);
        use crate::testing::{design_feature, designed};
        let mut definition = cadmpeg_ir::examples::unit_cube()
            .unwrap()
            .model
            .product_definitions[0]
            .clone();
        definition.bodies.clear();
        definition.occurrences.clear();
        model.ir.model.product_definitions.push(definition);
        let mesh = design_feature(
            1,
            "Base mesh",
            json!({"kind":"stored","value":{
            "bodies":[], "tessellations":["test:model:tessellation#mesh"], "origin":{"kind":"base"},
            "native_options":{}, "source_settings":{}}}),
        );
        let later = design_feature(
            2,
            "Later",
            json!({"kind":"native","value":{
            "kind":"test:tree_node", "native_options":{}, "source_settings":{}}}),
        );
        model = designed(model, vec![mesh.clone(), later.clone()], vec![], vec![]);
        for version in ["0.18.2".parse().unwrap(), SolidCraftVersion::default()] {
            let mut report = Report::default();
            let mapping = crate::history::map(&model, &mut report, version);
            let history = mapping.result.unwrap();
            assert_eq!(history.mapped, 2);
            assert!(history.stop.is_none());
            assert_eq!(history.features[0]["type"], "mesh_import");
            assert_eq!(
                history.features[0]["meshes"][0]["triangles"]
                    .as_array()
                    .unwrap()
                    .len(),
                12
            );
            let doc = json!({"features": history.features, "next_id": history.next_id});
            let bytes = crate::container::Container::empty().finish(&doc).unwrap();
            let bytes =
                add_to_container(&bytes, &model, &bodies(&model, version), false, &mut report)
                    .unwrap();
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            let doc: Value =
                serde_json::from_reader(zip.by_name("document.json").unwrap()).unwrap();
            assert_eq!(
                doc["features"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|feature| feature["type"] == "mesh_import")
                    .count(),
                1
            );
            // SolidCraft opens a saved mesh only from its part.
            let expected = blob(&bodies(&model, version)[0]);
            let mesh = &doc["features"][0]["meshes"][0];
            assert_eq!(mesh["mesh_blob"], json!(expected.0));
            for key in ["positions", "triangles", "corner_normals"] {
                assert_eq!(mesh[key], json!([]), "{key}");
            }
            let mut part = Vec::new();
            zip.by_name(&expected.0)
                .unwrap()
                .read_to_end(&mut part)
                .unwrap();
            assert_eq!(part, expected.1);
            // Adding the bodies to the saved design again finds the mesh in its part.
            let saved = zip.into_inner().into_inner();
            let again =
                add_to_container(&saved, &model, &bodies(&model, version), false, &mut report)
                    .unwrap();
            let mut zip = zip::ZipArchive::new(Cursor::new(again)).unwrap();
            let again: Value =
                serde_json::from_reader(zip.by_name("document.json").unwrap()).unwrap();
            assert_eq!(again["features"], doc["features"]);
        }
        // A history consisting entirely of the base mesh also retains one import.
        let single = designed(model.clone(), vec![mesh.clone()], vec![], vec![]);
        let history = crate::history::map(
            &single,
            &mut Report::default(),
            SolidCraftVersion::default(),
        )
        .result
        .unwrap();
        assert_eq!(history.mapped, 1);
        assert!(history.stop.is_none());
        assert_eq!(
            history
                .features
                .iter()
                .filter(|row| row["type"] == "mesh_import")
                .count(),
            1
        );

        let mut incomplete = mesh.clone();
        incomplete["unstated"] = json!("members");
        let incomplete = designed(model.clone(), vec![incomplete], vec![], vec![]);
        let mapping = crate::history::map(
            &incomplete,
            &mut Report::default(),
            SolidCraftVersion::default(),
        );
        assert!(mapping.result.err().unwrap().contains("Base mesh"));

        let mut suppressed = mesh;
        suppressed["suppressed"] = json!({"kind":"literal","value":true});
        model = designed(model, vec![suppressed, later], vec![], vec![]);
        assert!(bodies(&model, SolidCraftVersion::default()).is_empty());
    }

    /// A mesh-only design whose design history is `steps`.
    fn mesh_design(steps: Vec<Value>) -> Model {
        let mut model = model(vec![tetrahedron("test:model:tessellation#mesh")]);
        let mut definition = cadmpeg_ir::examples::unit_cube()
            .unwrap()
            .model
            .product_definitions[0]
            .clone();
        definition.bodies.clear();
        definition.occurrences.clear();
        model.ir.model.product_definitions.push(definition);
        crate::testing::designed(model, steps, vec![], vec![])
    }

    fn mesh_step() -> Value {
        crate::testing::design_feature(
            1,
            "Base mesh",
            json!({"kind":"stored","value":{
            "bodies":[], "tessellations":["test:model:tessellation#mesh"], "origin":{"kind":"base"},
            "native_options":{}, "source_settings":{}}}),
        )
    }

    /// The written document, its mesh parts by name with their bytes, and the report.
    fn written(model: &Model) -> (Value, Vec<(String, Vec<u8>)>, Report) {
        use dutchman_core::Writer;
        let mut out = Vec::new();
        let mut report = Report::default();
        crate::SolidCraftWriter::default()
            .write(model, &mut out, &mut report)
            .unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(out)).unwrap();
        let names: Vec<String> = zip
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .filter(|name| name.ends_with(".mesh"))
            .collect();
        let parts = names
            .into_iter()
            .map(|name| {
                let mut bytes = Vec::new();
                zip.by_name(&name).unwrap().read_to_end(&mut bytes).unwrap();
                (name, bytes)
            })
            .collect();
        let doc = serde_json::from_reader(zip.by_name("document.json").unwrap()).unwrap();
        (doc, parts, report)
    }

    #[test]
    fn a_mesh_only_design_keeps_its_mesh_import_step_and_one_copy_of_the_mesh() {
        let model = mesh_design(vec![mesh_step()]);
        let (expected, bytes) = blob(&bodies(&model, SolidCraftVersion::default())[0]);
        let (doc, parts, report) = written(&model);
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 1);
        assert_eq!(features[0]["type"], "mesh_import");
        assert_eq!(features[0]["name"], "Base mesh");
        assert_eq!(features[0]["meshes"].as_array().unwrap().len(), 1);
        assert_eq!(features[0]["meshes"][0]["mesh_blob"], json!(expected));
        for key in ["positions", "triangles", "corner_normals"] {
            assert_eq!(features[0]["meshes"][0][key], json!([]), "{key}");
        }
        assert_eq!(parts, vec![(expected, bytes)]);
        assert!(!report
            .losses()
            .iter()
            .any(|row| row.to_string().contains("not mapped")));
    }

    #[test]
    fn a_mesh_only_design_with_a_step_that_does_not_map_imports_the_mesh_and_names_it() {
        let later = crate::testing::design_feature(
            2,
            "Later",
            json!({"kind":"native","value":{
            "kind":"test:unknown_operation", "native_options":{}, "source_settings":{}}}),
        );
        let (doc, parts, report) = written(&mesh_design(vec![mesh_step(), later]));
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 1);
        assert_eq!(features[0]["type"], "mesh_import");
        assert_eq!(features[0]["name"], "Scan");
        assert_eq!(parts.len(), 1);
        assert!(report
            .losses()
            .iter()
            .any(|row| row.to_string().contains("step \"Later\" not mapped: ")));
    }

    fn reports(report: &Report, text: &str) -> bool {
        report
            .losses()
            .iter()
            .any(|row| row.to_string().contains(text))
    }

    #[test]
    fn a_mapped_solid_step_keeps_a_mesh_only_design_out_of_the_timeline() {
        use crate::testing::design;
        let profile = design::feature(
            1,
            "Profile",
            json!({"kind": "sketch", "value": {"sketch":
                {"kind": "planar", "sketch": design::sketch_id(1)}}}),
        );
        let block = design::feature(
            2,
            "Block",
            design::extrude(1, Some(design::blind(5.0)), design::new_body()),
        );
        let model = design::with_design(
            model(vec![tetrahedron("test:model:tessellation#mesh")]),
            vec![mesh_step(), profile, block],
            vec![design::square_sketch(1, 1, 10.0)],
            Vec::new(),
        );
        let (doc, parts, report) = written(&model);
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 1);
        assert_eq!(features[0]["type"], "mesh_import");
        assert_eq!(parts.len(), 1);
        assert!(reports(&report, "step \"Block\" builds a solid"));
    }

    #[test]
    fn two_steps_naming_one_mesh_import_it_once() {
        let mut again = mesh_step();
        again["id"] = json!("test:design:feature#2");
        again["name"] = json!("Again");
        let (doc, parts, report) = written(&mesh_design(vec![mesh_step(), again]));
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 1);
        assert_eq!(features[0]["meshes"].as_array().unwrap().len(), 1);
        assert_eq!(parts.len(), 1);
        assert!(reports(
            &report,
            "a mesh is in more than one mesh import step"
        ));
    }

    #[test]
    fn two_equal_mesh_bodies_both_stay_visible() {
        let mut model = mesh_design(vec![mesh_step()]);
        // The step names the second body.
        model
            .ir
            .model
            .tessellations
            .insert(0, tetrahedron("test:model:tessellation#copy"));
        let (doc, parts, _) = written(&model);
        let mut names: Vec<&str> = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|feature| feature["type"] == "mesh_import")
            .flat_map(|feature| feature["meshes"].as_array().unwrap())
            .map(|mesh| mesh["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["Mesh 1", "Mesh 2"]);
        assert_eq!(parts.len(), 1);
    }

    #[test]
    fn equal_shapes_keep_their_own_names_and_colors() {
        let mut model = mesh_design(vec![mesh_step()]);
        // The step names the second body.
        model
            .ir
            .model
            .tessellations
            .insert(0, tetrahedron("test:model:tessellation#copy"));
        let definition = model.ir.model.product_definitions[0].id.clone();
        let given = [("Copy", [0.9, 0.2, 0.4]), ("Scanned", [0.1, 0.3, 0.7])];
        for (mesh, (name, [r, g, b])) in model.ir.model.tessellations.iter_mut().zip(given) {
            mesh.of = serde_json::from_value(json!({"kind": "definition",
                "definition": definition, "name": name,
                "color": {"r": r, "g": g, "b": b, "a": 1.0}}))
            .unwrap();
        }
        let (doc, _, _) = written(&model);
        let mut shown: Vec<(String, [f32; 3])> = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|feature| feature["type"] == "mesh_import")
            .flat_map(|feature| feature["meshes"].as_array().unwrap())
            .map(|mesh| {
                let color = [0, 1, 2].map(|i| mesh["color"][i].as_f64().unwrap() as f32);
                (mesh["name"].as_str().unwrap().to_owned(), color)
            })
            .collect();
        shown.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = given.map(|(name, color)| (name.to_owned(), color.map(|c| c as f32)));
        assert_eq!(shown, expected);
    }

    #[test]
    fn numeric_mesh_guard_refuses_nan_before_serializing() {
        let body = MeshBody {
            source_id: String::new(),
            name: "Synthetic mesh".to_owned(),
            positions: vec![f64::NAN, 0.0, 0.0],
            triangles: vec![],
            corner_normals: vec![],
            color: None,
            hidden: false,
        };
        let mut doc = serde_json::json!({});
        let model = crate::testing::cube();
        let error =
            add_to_design(&mut doc, &model, &[body], false, &mut Report::default()).unwrap_err();
        assert!(error.to_string().contains("numeric-range guard"));
    }

    #[test]
    fn a_tessellation_is_a_mesh_body() {
        let model = model(vec![tetrahedron("f3d:model:tessellation#1")]);
        let found = bodies(&model, SolidCraftVersion::default());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].positions.len(), 12);
        assert_eq!(found[0].triangles.len(), 12);
        assert_eq!(found[0].name, "Mesh 1");
        assert!(only(&model, SolidCraftVersion::default()));
    }

    #[test]
    fn the_design_holds_the_mesh_in_a_standing_component() {
        let model = model(vec![tetrahedron("f3d:model:tessellation#1")]);
        let found = bodies(&model, SolidCraftVersion::default());
        let mut doc = json!({"format": crate::FORMAT, "next_id": 1, "components": [],
            "occurrences": [], "features": []});
        let mut report = Report::default();
        add_to_design(&mut doc, &model, &found, true, &mut report).unwrap();
        assert_eq!(doc["components"][0]["id"], 1);
        assert_eq!(doc["occurrences"][0]["component"], 1);
        assert_eq!(
            doc["occurrences"][0]["transform"],
            json!(crate::document::STAND_UP_Y_TO_Z)
        );
        let feature = &doc["features"][0];
        assert_eq!(feature["type"], "mesh_import");
        assert_eq!(feature["component"], 1);
        let (name, bytes) = blob(&found[0]);
        assert_eq!(feature["meshes"][0]["mesh_blob"], json!(name));
        assert_eq!(feature["meshes"][0]["positions"], json!([]));
        // The part: magic, 12 positions, 12 triangle indices, then the numbers.
        assert_eq!(&bytes[..8], b"SCMESH01");
        assert_eq!(bytes.len(), 24 + 12 * 8 + 12 * 4);
        assert_eq!(doc["next_id"], 4);
        assert!(report
            .losses()
            .iter()
            .any(|row| row.to_string().contains("mesh kept as a mesh body")));
    }

    #[test]
    fn equal_corners_are_welded_and_degenerate_triangles_dropped() {
        let point = |x: f64| Point3 { x, y: 0.0, z: 0.0 };
        let mesh = TessellationMesh::List {
            vertices: vec![point(0.0), point(0.0), point(1.0), point(2.0)],
            triangles: vec![[0, 1, 2], [1, 2, 3], [0, 2, 3]],
        };
        let tessellation = Tessellation::new(
            TessellationId::mint("f3d:model:tessellation#2").unwrap(),
            mesh,
            Vec::new(),
        )
        .unwrap();
        let found = bodies(&model(vec![tessellation]), SolidCraftVersion::default());
        // Vertex 1 is vertex 0: the first triangle collapses.
        assert_eq!(found[0].positions.len() / 3, 3);
        assert_eq!(found[0].triangles, vec![0, 1, 2, 0, 1, 2]);
    }

    #[test]
    fn meshes_join_a_finished_design_beside_its_solids() {
        let model = model(vec![tetrahedron("f3d:model:tessellation#1")]);
        let found = bodies(&model, SolidCraftVersion::default());
        let solids = json!({"format": crate::FORMAT, "next_id": 4,
            "components": [{"id": 1, "name": "Scan", "parent": 0}],
            "occurrences": [{"id": 2, "name": "Scan:1", "component": 1, "parent": 0}],
            "features": [{"id": 3, "name": "Scan", "type": "import", "component": 1}]});
        let bytes = crate::container::Container::empty()
            .finish(&solids)
            .unwrap();
        let mut report = Report::default();
        let joined = add_to_container(&bytes, &model, &found, false, &mut report).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(joined)).unwrap();
        assert!(archive.by_name("container.json").is_ok());
        let document: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        assert_eq!(document["features"].as_array().unwrap().len(), 2);
        assert_eq!(document["features"][0]["type"], "import");
        assert_eq!(document["features"][1]["type"], "mesh_import");
        // Its own component, beside the solids' of the same name.
        assert_eq!(document["components"][1]["id"], 4);
        assert_eq!(document["components"][1]["name"], "Scan (meshes)");
        assert_eq!(document["features"][1]["component"], 4);
        assert_eq!(document["next_id"], 7);
        let (name, bytes) = blob(&found[0]);
        let mut part = Vec::new();
        archive
            .by_name(&name)
            .unwrap()
            .read_to_end(&mut part)
            .unwrap();
        assert_eq!(part, bytes);
    }

    #[test]
    fn shading_normals_make_a_shaded_part() {
        let body = MeshBody {
            source_id: String::new(),
            name: "n".to_owned(),
            positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            triangles: vec![0, 1, 2],
            corner_normals: [0.0, 0.0, 1.0].repeat(3),
            color: None,
            hidden: false,
        };
        let (name, bytes) = blob(&body);
        assert!(name.starts_with("blobs/") && name.ends_with(".mesh"));
        assert_eq!(&bytes[..8], b"SCMESH02");
        assert_eq!(u64::from_le_bytes(bytes[24..32].try_into().unwrap()), 9);
        assert_eq!(bytes.len(), 32 + 9 * 8 + 3 * 4 + 9 * 8);
    }

    #[test]
    fn display_meshes_of_solids_are_not_mesh_bodies() {
        let mut model = model(vec![tetrahedron("f3d:model:tessellation#1")]);
        // A solid in the design: its tessellation of unresolved role is only a display mesh.
        model.ir.geometry.bodies.push(
            serde_json::from_value(json!({"id": "f3d:model:body#1", "kind": "solid"})).unwrap(),
        );
        assert!(bodies(&model, SolidCraftVersion::default()).is_empty());
    }
}

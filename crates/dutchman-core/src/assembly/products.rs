//! Project definition-owned CADIR products into the placed tree used by the assembly builder.
//! This is an internal view only; component slices keep the original CADIR records.
use super::*;
use serde_json::json;

pub(crate) fn occurrences(model: &cadmpeg_ir::document::Model) -> Result<Value, String> {
    let definitions =
        serde_json::to_value(&model.product_definitions).map_err(|err| err.to_string())?;
    let occurrences = serde_json::to_value(&model.occurrences).map_err(|err| err.to_string())?;
    let mut view = json!({"product_definitions": definitions, "occurrences": occurrences});
    project(&mut view)?;
    Ok(view
        .as_object_mut()
        .and_then(|fields| fields.remove("occurrences"))
        .unwrap_or_else(|| json!([])))
}

pub(crate) fn project(model: &mut Value) -> Result<(), String> {
    file_containers(model)?;
    let rows = model
        .get("occurrences")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if rows.len() > MAX_PLACEMENTS {
        return Err(format!("it places over {MAX_PLACEMENTS} components"));
    }
    let definition_rows = model
        .get("product_definitions")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let definitions: BTreeMap<&str, &Value> = definition_rows
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let rows: BTreeMap<&str, &Value> = rows
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let roots: Vec<_> = definition_rows
        .iter()
        .filter(|row| {
            row.pointer("/storage/kind").and_then(Value::as_str) == Some("file")
                && row.pointer("/storage/source").is_none()
        })
        .collect();
    let mut overrides = BTreeMap::new();
    let mut override_count = 0usize;
    for (id, row) in &rows {
        let mut entries = BTreeMap::new();
        for entry in row
            .get("overrides")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            override_count = override_count.saturating_add(1);
            if override_count > MAX_PLACEMENTS {
                return Err(format!(
                    "it states over {MAX_PLACEMENTS} component overrides"
                ));
            }
            let Some(path) = entry.get("path").and_then(Value::as_array) else {
                continue;
            };
            if path.len() > MAX_DEPTH {
                return Err(format!(
                    "a component override nests over {MAX_DEPTH} components"
                ));
            }
            let path: Option<Vec<String>> = path
                .iter()
                .map(|step| {
                    (step.pointer("/occurrence/kind").and_then(Value::as_str) == Some("occurrence"))
                        .then(|| step.pointer("/occurrence/value").and_then(Value::as_str))
                        .flatten()
                        .map(str::to_owned)
                })
                .collect();
            if let Some(path) = path {
                entries.entry(path).or_insert(entry);
            }
        }
        overrides.insert(*id, entries);
    }
    let mut tree = Products {
        definitions: &definitions,
        rows: &rows,
        overrides,
        used: BTreeSet::new(),
        seen: BTreeSet::new(),
        out: Vec::new(),
        path: Vec::new(),
        level: 0,
    };
    for root in roots {
        tree.visit(root, None, &[])?;
    }
    // A row no root definition reaches is placed inside a component the design does not
    // place; the placed tree cannot carry it, so refuse rather than drop it silently.
    if rows.keys().any(|id| !tree.seen.contains(*id)) {
        return Err(
            "some components are placed inside components the design does not place".to_owned(),
        );
    }
    let out = tree.out;
    if let Some(model) = model.as_object_mut() {
        model.insert("occurrences".to_owned(), Value::Array(out));
    }
    Ok(())
}

/// The scope of a Fusion native identity's namespace, the part that names the record kind
/// (`model:component`, `xref:reference`): the namespace of an identity of the root file is
/// `f3d:<scope>`, of one read from an archive member `f3d:<member key>@<scope>`, and of one
/// from a member as earlier builds of cadmpeg wrote it `f3d:xref/<member key>/<scope>`.
fn fusion_scope(namespace: &str) -> Option<&str> {
    let local = namespace.strip_prefix("f3d:")?;
    if let Some((_, scope)) = local.split_once('@') {
        return Some(scope);
    }
    match local.strip_prefix("xref/") {
        Some(member) => member.rsplit_once('/').map(|(_, scope)| scope),
        None => Some(local),
    }
}

/// Whether the Fusion native identity `id` was read from an archive member rather than from
/// the root file.
pub(super) fn is_member_identity(id: &str) -> bool {
    let Some(local) = id.strip_prefix("f3d:") else {
        return false;
    };
    local.starts_with("xref/")
        || local
            .split(':')
            .next()
            .is_some_and(|scope| scope.contains('@'))
}

/// Fusion file roots are now the components themselves. Keep
/// the document containers Dutchman wrote around them before cadmpeg #1465.
/// Component identities survive the fold; Fusion archive document identities
/// use the separate `f3d:archive:product-definition` namespace. This is a placed
/// view only: neither the decoded definitions nor their geometry are rewritten.
fn file_containers(model: &mut Value) -> Result<(), String> {
    let Some(definitions) = model.get("product_definitions").and_then(Value::as_array) else {
        return Ok(());
    };
    let rows: BTreeMap<&str, &Value> = model
        .get("occurrences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let definitions_by_id: BTreeMap<&str, &Value> = definitions
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    // Root-level xrefs, unresolved insert declarations, and stored-frame groups stayed in the
    // file container before root-component folding.
    let stays_in_file = |child: &Value| {
        let row = child.as_str().and_then(|id| rows.get(id)).copied();
        let reference = row
            .and_then(|row| row.get("native_ref"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let namespace = reference
            .rsplit_once('#')
            .map(|(namespace, _)| namespace)
            .unwrap_or("");
        let xref = fusion_scope(namespace) == Some("xref:reference");
        let unresolved = namespace.ends_with(":design-parameter-scope")
            && row
                .and_then(|row| row.get("prototype"))
                .and_then(Value::as_str)
                .and_then(|id| definitions_by_id.get(id))
                .and_then(|definition| definition.pointer("/storage/kind"))
                .and_then(Value::as_str)
                == Some("external");
        let stored = child
            .as_str()
            .is_some_and(|id| id.ends_with("/stored-frame-occurrence"));
        xref || unresolved || stored
    };
    let component_file = |definition: &Value| {
        let id = definition.get("id").and_then(Value::as_str).unwrap_or("");
        let namespace = id
            .rsplit_once('#')
            .map(|(namespace, _)| namespace)
            .unwrap_or("");
        let file = definition.pointer("/storage/kind").and_then(Value::as_str) == Some("file");
        // The root component of an archive member that places components of its own is the
        // member's file definition now, and held them below a root component of its own before.
        let member_root = fusion_scope(namespace) == Some("xref:product-definition")
            && definition
                .get("occurrences")
                .and_then(Value::as_array)
                .is_some_and(|children| children.iter().any(|child| !stays_in_file(child)));
        // SolidWorks already uses the file as its assembly container.
        (fusion_scope(namespace) == Some("model:component") || member_root) && file
    };
    if !definitions.iter().any(component_file) {
        return Ok(());
    }
    let mut parts = Vec::with_capacity(definitions.len());
    let mut containers = Vec::new();
    let mut roots = Vec::new();
    let mut replaced = BTreeMap::new();
    for definition in definitions {
        let id = definition.get("id").and_then(Value::as_str).unwrap_or("");
        if !component_file(definition) {
            parts.push(definition.clone());
            continue;
        }
        let container_id = json!([id, "file"]).to_string();
        let root_id = json!([id, "root"]).to_string();
        let mut part_children = Vec::new();
        let mut file_children = Vec::new();
        let mut inserted = false;
        for child in definition
            .get("occurrences")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if stays_in_file(child) {
                file_children.push(child.clone());
            } else {
                part_children.push(child.clone());
                if !inserted {
                    file_children.push(json!(root_id));
                    inserted = true;
                }
            }
        }
        if !inserted {
            file_children.push(json!(root_id));
        }
        let mut part = definition.clone();
        let fields = part
            .as_object_mut()
            .ok_or("a component definition has no fields")?;
        // Fusion component names are source_name. The fold adopts the archive
        // document's label; that label belongs on its surrounding container.
        if id.starts_with("f3d:") {
            fields.remove("label");
        }
        fields.insert("storage".to_owned(), json!({"kind":"embedded"}));
        fields.insert("occurrences".to_owned(), Value::Array(part_children));
        parts.push(part);
        let mut container = definition.clone();
        let fields = container
            .as_object_mut()
            .ok_or("a file definition has no fields")?;
        fields.insert("id".to_owned(), json!(container_id));
        fields.remove("source_name");
        fields.insert("bodies".to_owned(), json!([]));
        fields.insert("sketches".to_owned(), json!([]));
        fields.insert("occurrences".to_owned(), Value::Array(file_children));
        containers.push(container);
        let mut root = json!({"id":root_id, "prototype":id, "transform":IDENTITY,
            "overrides":[], "file_root_component":true});
        if id.starts_with("sldprt:") {
            let fields = root
                .as_object_mut()
                .ok_or("a root component placement has no fields")?;
            for (key, source) in [("name", "source_name"), ("native_ref", "native_ref")] {
                if let Some(value) = definition.get(source) {
                    fields.insert(key.to_owned(), value.clone());
                }
            }
        }
        roots.push(root);
        replaced.insert(id.to_owned(), container_id);
    }
    if replaced.is_empty() {
        return Ok(());
    }
    let mut occurrences = model
        .get("occurrences")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for occurrence in &mut occurrences {
        if let Some(replacement) = occurrence
            .get("prototype")
            .and_then(Value::as_str)
            .and_then(|id| replaced.get(id))
        {
            if let Some(fields) = occurrence.as_object_mut() {
                fields.insert("prototype".to_owned(), json!(replacement));
            }
        }
    }
    parts.extend(containers);
    occurrences.extend(roots);
    if let Some(fields) = model.as_object_mut() {
        fields.insert("product_definitions".to_owned(), Value::Array(parts));
        fields.insert("occurrences".to_owned(), Value::Array(occurrences));
    }
    Ok(())
}

/// The placed rows that are a source occurrence: that occurrence, or it again in another copy of
/// the component that holds it (see `Products::fresh_id`).
pub(super) struct Uses<'a> {
    original: &'a str,
    /// What the ids of its other uses start with.
    again: String,
}

impl<'a> Uses<'a> {
    pub(super) fn of(original: &'a str) -> Self {
        Self {
            original,
            again: format!("[{},", json!(original)),
        }
    }

    pub(super) fn include(&self, id: &str) -> bool {
        id == self.original
            || id.starts_with(&self.again)
                // A joint alias is such an id with a native key after it.
                && id.rsplit_once("]:").is_some_and(|(_, key)| !key.contains('#'))
    }
}

/// Marks a placed row whose occurrence states no transform, its overrides included.
pub(super) const UNSTATED: &str = "placement_unstated";

/// Marks a placed occurrence whose definition the decoder could not resolve: the source names
/// the component, but what it holds is not stated, and it holds no bodies, parts or children.
pub(super) const UNRESOLVED_REFERENCE: &str = "reference_unresolved";

/// Whether a definition is a reference the decoder left unresolved: its members are marked
/// unstated and it holds nothing the assembly could place.
fn is_unresolved_reference(definition: &Value) -> bool {
    let empty = |key: &str| {
        definition
            .get(key)
            .is_none_or(|value| value.as_array().is_some_and(Vec::is_empty) || value.is_null())
    };
    definition.get("unstated").and_then(Value::as_str) == Some("members")
        && empty("bodies")
        && empty("occurrences")
        && empty("representations")
}

/// The placed view always carries a transform; [`UNSTATED`] tells a stand-in apart from a
/// stated identity, so the assembly can use a displayed pose or refuse the occurrence.
fn place_at_identity_if_unstated(fields: &mut serde_json::Map<String, Value>) {
    if !fields.contains_key("transform") {
        fields.insert("transform".to_owned(), json!(IDENTITY));
        fields.insert(UNSTATED.to_owned(), json!(true));
    }
}

/// The id the source gives the occurrence of the placed row `id`: a component placed inside
/// several copies of another gets a new id for each further copy (see `Products::fresh_id`).
pub(crate) fn source_occurrence_id(id: &str) -> std::borrow::Cow<'_, str> {
    if id.starts_with('[') {
        let mut values = serde_json::Deserializer::from_str(id).into_iter::<(String, usize)>();
        if let Some(Ok((original, _))) = values.next() {
            return original.into();
        }
    }
    id.into()
}

struct Products<'a> {
    definitions: &'a BTreeMap<&'a str, &'a Value>,
    rows: &'a BTreeMap<&'a str, &'a Value>,
    overrides: BTreeMap<&'a str, BTreeMap<Vec<String>, &'a Value>>,
    used: BTreeSet<String>,
    /// Rows the walk reached, or deliberately left out with what they hold.
    seen: BTreeSet<String>,
    out: Vec<Value>,
    path: Vec<String>,
    level: usize,
}

impl Products<'_> {
    fn parent_value(&self, parent: Option<&str>) -> Value {
        parent.map_or_else(
            || json!({"kind":"root"}),
            |id| json!({"kind":"occurrence", "occurrence":id}),
        )
    }

    fn fresh_id(&mut self, original: &str) -> String {
        if self.used.insert(original.to_owned()) {
            original.to_owned()
        } else {
            // A JSON pair cannot alias a typed source id. Keep the native key
            // at the end so explicit nested joint paths can select this use.
            let key = original.rsplit(['#', ':']).next().unwrap_or(original);
            format!("{}:{key}", json!([original, self.out.len()]))
        }
    }

    /// Mark what a deliberately left-out component holds as accounted for.
    fn account_for(&mut self, definition: &Value, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for child in definition
            .get("occurrences")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !self.seen.insert(child.to_owned()) {
                continue;
            }
            let inner = self
                .rows
                .get(child)
                .and_then(|row| row.get("prototype"))
                .and_then(Value::as_str)
                .and_then(|id| self.definitions.get(id))
                .copied();
            if let Some(inner) = inner {
                self.account_for(inner, depth + 1);
            }
        }
    }

    fn visit(
        &mut self,
        definition: &Value,
        parent: Option<&str>,
        overrides: &[(&str, usize)],
    ) -> Result<(), String> {
        if self.level > MAX_DEPTH {
            return Err(format!(
                "it nests over {MAX_DEPTH} components or places a component inside itself"
            ));
        }
        let children = definition
            .get("occurrences")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        for child in children {
            if self.out.len() >= MAX_PLACEMENTS {
                return Err(format!("it places over {MAX_PLACEMENTS} components"));
            }
            let original = child
                .as_str()
                .ok_or("a component placement has no identity")?;
            // FreeCAD can remove bookkeeping occurrences before building the tree.
            let Some(row) = self.rows.get(original) else {
                continue;
            };
            self.seen.insert(original.to_owned());
            let Some(prototype) = row
                .get("prototype")
                .and_then(Value::as_str)
                .and_then(|id| self.definitions.get(id))
            else {
                // The definition is not stated (an unresolved link). Place it as an external
                // component with no file, which the assembly reports as left out.
                let id = self.fresh_id(original);
                let mut placed = (*row).clone();
                let fields = placed
                    .as_object_mut()
                    .ok_or("a component placement has no fields")?;
                place_at_identity_if_unstated(fields);
                fields.insert("id".to_owned(), json!(id));
                fields.insert("ordinal".to_owned(), json!(self.out.len()));
                fields.insert("parent".to_owned(), self.parent_value(parent));
                fields.insert(
                    "prototype".to_owned(),
                    json!({"kind":"external", "document":null, "object":null,
                        "definition":row.get("prototype")}),
                );
                self.out.push(placed);
                continue;
            };
            let mut placed = (*row).clone();
            let source_node = row.get("file_root_component").and_then(Value::as_bool) != Some(true);
            if source_node {
                self.path.push(original.to_owned());
            }
            // Paths are relative to the occurrence carrying the override. Inner
            // values apply first; an enclosing insertion can override them.
            for (scope, start) in overrides.iter().rev() {
                if let Some(entry) = self
                    .overrides
                    .get(scope)
                    .and_then(|entries| self.path.get(*start..).and_then(|path| entries.get(path)))
                {
                    for field in ["transform", "suppressed", "visible", "representation"] {
                        if let Some(value) = entry.get(field).filter(|value| !value.is_null()) {
                            if let Some(fields) = placed.as_object_mut() {
                                fields.insert(field.to_owned(), value.clone());
                            }
                        }
                    }
                }
            }
            // An occurrence the source itself states suppressed is kept, with what it holds,
            // and placed hidden (see `suppresses`). Suppression an override states (Fusion
            // selects each stored layout of a component by suppressing the children an
            // insertion does not hold) still leaves the occurrence out: there it names which
            // children exist, not a component the user suppressed. One whose alternate
            // representation or instance bodies cannot be placed is left out as before, and so
            // is a deactivated definition, which the source removes from the product.
            let stated = row.get("suppressed").and_then(Value::as_bool) == Some(true);
            let suppressed = placed.get("suppressed").and_then(Value::as_bool) == Some(true);
            let by_override = suppressed && !stated;
            let unplaceable = placed.get("representation").is_some()
                || prototype
                    .get("instance_bodies")
                    .and_then(Value::as_array)
                    .is_some_and(|rows| !rows.is_empty());
            if by_override
                || (suppressed && unplaceable)
                || prototype.get("active").and_then(Value::as_bool) == Some(false)
            {
                if source_node {
                    self.path.pop();
                }
                self.account_for(prototype, 0);
                continue;
            }
            if unplaceable {
                return Err(
                    "alternate representations and instance bodies are not supported yet"
                        .to_owned(),
                );
            }
            let id = self.fresh_id(original);
            let storage = prototype.get("storage").unwrap_or(&Value::Null);
            let external = storage.get("kind").and_then(Value::as_str) == Some("external");
            let fields = placed
                .as_object_mut()
                .ok_or("a component placement has no fields")?;
            place_at_identity_if_unstated(fields);
            if is_unresolved_reference(prototype) {
                fields.insert(UNRESOLVED_REFERENCE.to_owned(), json!(true));
            }
            fields.insert("id".to_owned(), json!(id));
            fields.insert("ordinal".to_owned(), json!(self.out.len()));
            fields.insert("parent".to_owned(), self.parent_value(parent));
            fields.insert(
                "prototype".to_owned(),
                if external {
                    json!({"kind":"external", "document":storage, "object":storage.get("object")})
                } else {
                    json!({"kind":"local", "definition":row.get("prototype"), "document":storage.get("document")})
                },
            );
            self.out.push(placed);
            let mut nested = overrides.to_vec();
            if self
                .overrides
                .get(original)
                .is_some_and(|entries| !entries.is_empty())
            {
                nested.push((original, self.path.len()));
            }
            self.level += 1;
            self.visit(prototype, Some(&id), &nested)?;
            self.level -= 1;
            if source_node {
                self.path.pop();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solidworks_file_root_does_not_add_an_occurrence() {
        // Synthetic definition-owned products, with two independent part insertions.
        // The file is the assembly container, not an additional source occurrence.
        let mut model = json!({"product_definitions":[
            {"id":"sldprt:assembly:model#1", "storage":{"kind":"file"},
             "occurrences":["left","right"], "bodies":[]},
            {"id":"part", "storage":{"kind":"external", "path":"Pin.sldprt"},
             "occurrences":[]}
        ], "occurrences":[
            {"id":"left", "prototype":"part", "transform":IDENTITY},
            {"id":"right", "prototype":"part",
             "transform":[[1,0,0,17],[0,1,0,0],[0,0,1,0]]}
        ]});
        project(&mut model).unwrap();
        let rows = model["occurrences"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert_eq!(row["parent"], json!({"kind":"root"}));
            assert!(row.get("file_root_component").is_none());
        }
        assert_eq!(rows[1]["transform"][0][3], 17);
    }

    #[test]
    fn an_occurrence_used_again_is_known_by_its_source_id() {
        for original in ["f3d:model:occurrence#a", "x#q\"]:b", "[\"x\",1]:x"] {
            let mut tree = Products {
                definitions: &BTreeMap::new(),
                rows: &BTreeMap::new(),
                overrides: BTreeMap::new(),
                used: BTreeSet::new(),
                seen: BTreeSet::new(),
                out: Vec::new(),
                path: Vec::new(),
                level: 0,
            };
            let (first, second) = (tree.fresh_id(original), tree.fresh_id(original));
            assert_ne!(first, second);
            let uses = Uses::of(original);
            assert!(uses.include(&first) && uses.include(&second));
            assert!(!uses.include(&format!("{second}#GUID")));
            assert!(!Uses::of("f3d:model:occurrence#b").include(&second));
        }
    }

    #[test]
    fn assembly_xref_document_with_two_top_components_composes_the_instance_pose() {
        // A resolved archive document owns two top components. Neither is a root
        // of the host file: both must follow the document's insertion, including rotation.
        let instance = [[0., -1., 0., 12.], [1., 0., 0., 23.], [0., 0., 1., 34.]];
        for count in [1, 2] {
            let mut model = json!({"product_definitions":[
                {"id":"host", "storage":{"kind":"file"}, "occurrences":["insert"]},
                {"id":"f3d:xref:product-definition#member.f3d",
                 "storage":{"kind":"file", "source":{}, "document":{"path":"member.f3d"}},
                 "occurrences":["left","right"]},
                {"id":"left-part", "storage":{"kind":"embedded"}, "occurrences":[]},
                {"id":"right-part", "storage":{"kind":"embedded"}, "occurrences":[]}
            ], "occurrences":[
                {"id":"insert", "prototype":"f3d:xref:product-definition#member.f3d",
                 "native_ref":"f3d:xref:reference#insert", "transform":instance},
                {"id":"left", "prototype":"left-part", "transform":IDENTITY},
                {"id":"right", "prototype":"right-part", "transform":IDENTITY}
            ]});
            model["product_definitions"][1]["occurrences"] = json!(if count == 1 {
                vec!["left"]
            } else {
                vec!["left", "right"]
            });
            model["occurrences"]
                .as_array_mut()
                .unwrap()
                .truncate(count + 1);
            project(&mut model).unwrap();
            let mut worlds = BTreeMap::new();
            for row in model["occurrences"].as_array().unwrap() {
                let outer = row
                    .pointer("/parent/occurrence")
                    .and_then(Value::as_str)
                    .map(|id| worlds[id])
                    .unwrap_or(IDENTITY);
                worlds.insert(
                    row["id"].as_str().unwrap(),
                    compose(&outer, &transform(row).unwrap()),
                );
            }
            assert_eq!(worlds["left"], instance);
            if count == 2 {
                assert_eq!(worlds["right"], instance);
            }
            // Also exercise the geometry-free tree used by placement selection.
            let positions = worlds
                .iter()
                .map(|(id, pose)| ((*id).to_owned(), *pose))
                .collect();
            let document = json!({"model":model});
            let skeleton =
                super::super::position_skeleton::Skeleton::build(&document, &positions).unwrap();
            assert_eq!(skeleton.worlds()["left"], instance);
            if count == 2 {
                assert_eq!(skeleton.worlds()["right"], instance);
            }
        }
    }

    #[test]
    fn shared_definitions_expand_in_source_order_and_keep_external_identity() {
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file", "document":{}}, "occurrences":["second","first"]},
            {"id":"sub", "storage":{"kind":"embedded"}, "occurrences":["child"]},
            {"id":"part", "storage":{"kind":"external", "path":"part.sldprt", "object":"Default"}, "occurrences":[]}
        ], "occurrences":[
            {"id":"first", "prototype":"sub"},
            {"id":"second", "prototype":"sub"},
            {"id":"child", "prototype":"part"}
        ]});
        project(&mut model).unwrap();
        let rows = model["occurrences"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0]["id"], "second");
        assert_eq!(rows[1]["parent"]["occurrence"], "second");
        assert_eq!(rows[2]["id"], "first");
        assert_eq!(rows[3]["parent"]["occurrence"], "first");
        assert_ne!(rows[1]["id"], rows[3]["id"]);
        for index in [1, 3] {
            assert_eq!(rows[index]["prototype"]["document"]["path"], "part.sldprt");
            assert_eq!(rows[index]["prototype"]["object"], "Default");
        }
    }

    #[test]
    fn nested_overrides_follow_each_insertion_path() {
        let at = |x| json!([[1., 0., 0., x], [0., 1., 0., 0.], [0., 0., 1., 0.]]);
        let path = |ids: &[&str]| {
            ids.iter()
                .map(|id| json!({"occurrence":{"kind":"occurrence","value":id}}))
                .collect::<Vec<_>>()
        };
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file"}, "occurrences":["a","b"]},
            {"id":"sub", "storage":{"kind":"embedded"}, "occurrences":["child"]},
            {"id":"nested", "storage":{"kind":"embedded"}, "occurrences":["leaf","hidden"]},
            {"id":"part", "storage":{"kind":"embedded"}, "occurrences":[]}
        ], "occurrences":[
            {"id":"a", "prototype":"sub", "transform":at(10.)},
            {"id":"b", "prototype":"sub", "transform":at(20.), "overrides":[
                {"path":path(&["child"]), "transform":at(4.)},
                {"path":path(&["child","leaf"]), "transform":at(7.), "visible":false},
                {"path":path(&["child","hidden"]), "suppressed":true}
            ]},
            {"id":"child", "prototype":"nested", "transform":at(2.)},
            {"id":"leaf", "prototype":"part", "transform":at(3.)},
            {"id":"hidden", "prototype":"part", "transform":at(1.)}
        ]});
        project(&mut model).unwrap();
        let rows = model["occurrences"].as_array().unwrap();
        assert_eq!(rows.len(), 7);
        let mut world = BTreeMap::new();
        for row in rows {
            let parent = row
                .pointer("/parent/occurrence")
                .and_then(Value::as_str)
                .and_then(|id| world.get(id))
                .copied()
                .unwrap_or(IDENTITY);
            world.insert(
                row["id"].as_str().unwrap().to_owned(),
                crate::placement::compose(&parent, &transform(row).unwrap()),
            );
        }
        assert_eq!(world["leaf"][0][3], 15.);
        assert_eq!(rows[6]["visible"], false);
        assert_eq!(world[rows[6]["id"].as_str().unwrap()][0][3], 31.);
        assert!(rows[2].get("visible").is_none());
        assert_eq!(rows[5]["parent"]["occurrence"], "b");
    }

    #[test]
    fn nested_joint_paths_select_the_requested_shared_insertion() {
        let at = |x| json!([[1., 0., 0., x], [0., 1., 0., 0.], [0., 0., 1., 0.]]);
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file"}, "occurrences":["a"]},
            {"id":"sub", "storage":{"kind":"embedded"}, "occurrences":["left","right"]},
            {"id":"group", "storage":{"kind":"embedded"}, "occurrences":["leaf"]},
            {"id":"part", "storage":{"kind":"embedded"}, "occurrences":[]}
        ], "occurrences":[
            {"id":"a", "prototype":"sub", "transform":at(10.)},
            {"id":"left", "prototype":"group", "transform":at(2.)},
            {"id":"right", "prototype":"group", "transform":at(3.)},
            {"id":"leaf", "prototype":"part", "transform":at(4.)}
        ]});
        project(&mut model).unwrap();
        let mut positions = BTreeMap::new();
        for row in model["occurrences"].as_array().unwrap() {
            let outer = row
                .pointer("/parent/occurrence")
                .and_then(Value::as_str)
                .and_then(|id| positions.get(id))
                .copied()
                .unwrap_or(IDENTITY);
            positions.insert(
                row["id"].as_str().unwrap().to_owned(),
                compose(&outer, &transform(row).unwrap()),
            );
        }
        let document = json!({"model":model});
        let skeleton =
            super::super::position_skeleton::Skeleton::build(&document, &positions).unwrap();
        let worlds = positions
            .iter()
            .map(|(id, pose)| (id.as_str(), *pose))
            .collect();
        for (group, path, x) in [("left", vec![0, 0, 0], 16.), ("right", vec![0, 1, 0], 17.)] {
            let operand = json!({"container":{"kind":"occurrence", "occurrence":"a", "occurrence_path":[group,"leaf"]},
                "object":"a", "subelements":[]});
            let (located, outer, selected) =
                side_path(&operand, &skeleton.paths, &worlds, &BTreeMap::new()).unwrap();
            assert_eq!(located.own, path);
            assert_eq!(outer[0][3], 10.);
            assert_eq!(selected[0][3], x);
        }
    }

    /// A record of an archive member is named `f3d:<key>@<scope>` now and was named
    /// `f3d:xref/<key>/<scope>`: both are members, and the root file's are not.
    #[test]
    fn archive_member_identities_are_told_from_the_root_files() {
        for (namespace, scope) in [
            ("f3d:model:component", "model:component"),
            ("f3d:xref/test/model:component", "model:component"),
            ("f3d:pin@model:component", "model:component"),
            ("f3d:pin/xref/bolt@model:component", "model:component"),
            ("f3d:pin@xref:reference", "xref:reference"),
            ("f3d:xref:reference", "xref:reference"),
        ] {
            assert_eq!(fusion_scope(namespace), Some(scope), "{namespace}");
        }
        assert_eq!(fusion_scope("sldprt:assembly:model"), None);
        for (id, member) in [
            ("f3d:xref:reference#1", false),
            ("f3d:Design/BulkStream.dat:record#1", false),
            ("f3d:xref/member/Design:occurrence#1", true),
            ("f3d:pin@Design/BulkStream.dat:record#1", true),
            ("f3d:pin/xref/bolt@model:occurrence#2", true),
            ("sldprt:assembly:model#1", false),
        ] {
            assert_eq!(is_member_identity(id), member, "{id}");
        }
    }

    #[test]
    fn cyclic_products_return_an_error() {
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file", "document":{}}, "occurrences":["self"]}
        ], "occurrences":[{"id":"self", "prototype":"root"}]});
        assert!(project(&mut model).unwrap_err().contains("inside itself"));
    }

    #[test]
    fn rows_no_root_reaches_are_refused_but_removed_bookkeeping_is_not() {
        // Bookkeeping removed before the tree is built leaves a child id with no row.
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file", "document":{}}, "occurrences":["a", "gone"]},
            {"id":"part", "storage":{"kind":"embedded"}, "occurrences":[]}
        ], "occurrences":[{"id":"a", "prototype":"part"}]});
        project(&mut model).unwrap();
        assert_eq!(model["occurrences"].as_array().unwrap().len(), 1);
        // A row placed inside a component nothing places is not silently dropped.
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file", "document":{}}, "occurrences":["a"]},
            {"id":"part", "storage":{"kind":"embedded"}, "occurrences":[]},
            {"id":"lost", "storage":{"kind":"embedded"}, "occurrences":["orphan"]}
        ], "occurrences":[{"id":"a", "prototype":"part"}, {"id":"orphan", "prototype":"part"}]});
        assert!(project(&mut model)
            .unwrap_err()
            .contains("the design does not place"));
        // What a suppressed component holds is accounted for, not refused.
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file", "document":{}}, "occurrences":["a"]},
            {"id":"sub", "storage":{"kind":"embedded"}, "occurrences":["inner"]},
            {"id":"part", "storage":{"kind":"embedded"}, "occurrences":[]}
        ], "occurrences":[
            {"id":"a", "prototype":"sub", "suppressed":true, "visible":false, "overrides":[]},
            {"id":"inner", "prototype":"part"}
        ]});
        model["occurrences"][0]["representation"] = json!("x");
        project(&mut model).unwrap();
    }

    #[test]
    fn a_dangling_prototype_is_placed_as_an_unresolved_external_component() {
        let mut model = json!({"product_definitions":[
            {"id":"root", "storage":{"kind":"file", "document":{}}, "occurrences":["a"]}
        ], "occurrences":[{"id":"a", "name":"lost link", "prototype":"absent/unresolved"}]});
        project(&mut model).unwrap();
        let rows = model["occurrences"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["prototype"]["kind"], "external");
        assert_eq!(rows[0]["prototype"]["definition"], "absent/unresolved");
        assert_eq!(rows[0]["parent"]["kind"], "root");
    }
}

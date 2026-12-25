//! DXF pages from the neutral drawing arena. Native formats are decoded by cadmpeg.

mod dimensions;
pub mod entities;
mod geometry;

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::drawings::{CurveSource, CurveVisibility, Drawing, DrawingDefinition};
use cadmpeg_ir::pmi::{PmiAnnotation, PmiDefinition, PresentationForm};
use dutchman_core::drawing::{annotation_name, items, locate, name, Arena, Frame};
use dutchman_core::{Error, Model, Report, Severity, Stage};
use entities::{Document, Entity};

/// One encoded drawing page and its own mapping report.
pub struct Page {
    pub name: String,
    pub bytes: Vec<u8>,
    pub report: Report,
    pub entities_per_layer: BTreeMap<String, usize>,
    pub dimension_representation: &'static str,
}

/// Filename-safe source object name; suffixes are assigned by the caller on collisions.
pub fn safe_name(name: &str) -> String {
    let result: String = name
        .chars()
        .take(100)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if result.is_empty() {
        "Page".into()
    } else {
        result
    }
}

/// Map selected pages. An absent selection exports all pages in source order.
pub fn pages(
    model: &Model,
    selected: Option<&str>,
    report: &mut Report,
) -> Result<Vec<Page>, Error> {
    pages_from_records(
        &model.ir.model.drawings,
        &model.ir.model.pmi,
        selected,
        report,
    )
}

fn pages_from_records(
    drawings: &[Drawing],
    pmi: &[PmiAnnotation],
    selected: Option<&str>,
    report: &mut Report,
) -> Result<Vec<Page>, Error> {
    if drawings.len() > 100_000
        || pmi.len() > 100_000
        || drawings.iter().map(|d| d.curves().len()).sum::<usize>() > 100_000
    {
        return Err(Error::Encode("drawing exceeds 100,000 objects".into()));
    }
    let mut source: Vec<_> = drawings
        .iter()
        .filter(|d| matches!(d.definition, DrawingDefinition::Sheet(_)))
        .collect();
    if source.len() > 1000 {
        return Err(Error::Encode("drawing exceeds 1000 pages".into()));
    }
    if source.is_empty() {
        return Err(Error::Encode("this file has no TechDraw page; add a page in FreeCAD and save it before converting to DXF".into()));
    }
    if let Some(selected) = selected {
        source.retain(|d| name(d) == selected);
    }
    if source.is_empty() {
        return Err(Error::Encode(format!(
            "no TechDraw page named {}; choose a page's object name in FreeCAD",
            selected.unwrap_or_default()
        )));
    }
    let drawing_order: BTreeMap<_, _> = drawings
        .iter()
        .enumerate()
        .map(|(order, drawing)| (drawing.id.as_str(), order))
        .collect();
    let arena = Arena::new(drawings);
    let by_pmi: BTreeMap<&str, &PmiAnnotation> = pmi.iter().map(|a| (a.id.as_str(), a)).collect();
    // The drawn annotations of each sheet, in source order.
    let mut on_sheet: BTreeMap<&str, Vec<(&PmiAnnotation, dutchman_core::drawing::Located)>> =
        BTreeMap::new();
    for annotation in pmi {
        if let Some(located) = locate(&arena, &by_pmi, annotation, 0) {
            on_sheet
                .entry(located.sheet.id.as_str())
                .or_default()
                .push((annotation, located));
        }
    }
    let mut reached = BTreeSet::new();
    let mut reached_annotations = BTreeSet::new();
    let mut result = Vec::new();
    let mut total_bytes = 0_usize;
    let mut mapped_objects = 0_usize;
    let mut text_lines = 0_usize;
    for page in source {
        let DrawingDefinition::Sheet(stated) = &page.definition else {
            continue;
        };
        let mut document = Document::default();
        document
            .layers
            .extend(["DIMENSIONS", "ANNOTATIONS", "TITLE_BLOCK", "FRAME"].map(str::to_owned));
        let mut notes = Report::default();
        let mut saw_dimensions = false;
        let mut written_dimensions = 0_usize;
        let mut omitted_dimensions = 0_usize;
        let mut lined_dimensions = 0_usize;
        notes.push(Severity::Info, name(page), "DXF R2000 in millimeters; one file per page; page selection uses the source object name");
        let template = stated.template.as_ref();
        let size = stated
            .size
            .or_else(|| match &arena.by_id.get(template?.as_str())?.definition {
                DrawingDefinition::Template(template) => template.size,
                _ => None,
            });
        if let Some(size) = size {
            document.sheet = Some([size.width.get(), size.height.get()]);
        } else {
            notes.push_at(Stage::Project, Severity::Dropped, name(page), "sheet dimensions are unavailable in the neutral drawing; DXF page limits are not set");
        }
        let mut queue = vec![(page.id.as_str(), Frame::SHEET)];
        if let Some(template) = template {
            queue.push((template.as_str(), Frame::SHEET));
        }
        let mut visited = BTreeSet::new();
        while let Some((id, frame)) = queue.pop() {
            if !visited.insert(id) {
                continue;
            }
            mapped_objects = mapped_objects.saturating_add(1);
            if mapped_objects > 100_000 {
                return Err(Error::Encode(
                    "drawing exceeds 100,000 page object placements".into(),
                ));
            }
            reached.insert(id);
            let Some(drawing) = arena.by_id.get(id).copied() else {
                notes.push(
                    Severity::Dropped,
                    name(page),
                    format!("drawing relationship {id} is not available in the IR"),
                );
                continue;
            };
            let visible = drawing.visible;
            // A page's, group's or clip's items are typed drawing ids, in source order.
            for placed in items(drawing).iter().rev() {
                if arena.by_id.contains_key(placed.drawing.as_str()) {
                    queue.push((placed.drawing.as_str(), frame.place(placed)));
                } else {
                    notes.push(
                        Severity::Dropped,
                        name(drawing),
                        "a listed view is not a drawing of the document",
                    );
                }
            }
            if matches!(drawing.definition, DrawingDefinition::View(_)) {
                document.layers.insert(format!(
                    "VIEW_{}_{}",
                    drawing_order
                        .get(drawing.id.as_str())
                        .copied()
                        .unwrap_or_default(),
                    safe_name(name(drawing))
                ));
            }
            if visible == Some(false) && !matches!(drawing.definition, DrawingDefinition::Sheet(_))
            {
                notes.push(
                    Severity::Info,
                    name(drawing),
                    "hidden drawing object left out",
                );
                continue;
            }
            match &drawing.definition {
                DrawingDefinition::Sheet(_) | DrawingDefinition::Set(_) => {}
                DrawingDefinition::ProjectionGroup(_) => {}
                DrawingDefinition::Clip(_) => notes.push(
                    Severity::Degraded,
                    name(drawing),
                    "the clip's window is not carried; what it holds is written whole",
                ),
                DrawingDefinition::Template(template) => {
                    if let Some(template) = &template.geometry {
                        if template.curves.len().saturating_add(template.texts.len()) > 100_000 {
                            return Err(Error::Encode(
                                "template exceeds 100,000 primitives".into(),
                            ));
                        }
                        for curve in &template.curves {
                            if let Some(entity) =
                                geometry::placed_curve(curve, [0.0, 0.0], 1.0, 0.0)
                            {
                                document.entities.push(("FRAME".into(), entity));
                            }
                        }
                        for text in &template.texts {
                            // A text with no stored height has no size to write.
                            let Some(height) = text.height else {
                                continue;
                            };
                            document.entities.push((
                                "TITLE_BLOCK".into(),
                                Entity::Text {
                                    position: text.position.get(),
                                    height: height.get(),
                                    rotation: 0.0,
                                    text: text.text.clone(),
                                },
                            ));
                        }
                        notes.push(Severity::Degraded, name(drawing), "template primitives and resolved baseline text are kept; stroke, fill, font appearance, and editable field associations are not carried");
                    } else {
                        notes.push_at(Stage::Project, Severity::Dropped, name(drawing), "template has no neutral primitives or resolved text; frame and title block cannot be written");
                    }
                }
                DrawingDefinition::View(view) => {
                    if view.curves.is_empty() {
                        notes.push_at(Stage::Project, Severity::Dropped, name(drawing), "view curves are unavailable in the neutral drawing; no model projection is substituted");
                    }
                    let scale = arena.scale(drawing, page).unwrap_or(1.0);
                    let placed = arena
                        .listing(id)
                        .is_some_and(|(_, placed)| placed.position.is_some());
                    for curve in &view.curves {
                        if curve.displayed == Some(false) {
                            continue;
                        }
                        let suffix = match curve.source {
                            None => "",
                            Some(CurveSource::Cosmetic) => "_COSMETIC",
                            Some(CurveSource::CenterLine) => "_CENTER",
                        };
                        let hidden = curve.visibility == Some(CurveVisibility::Hidden);
                        let layer = format!(
                            "VIEW_{}_{}{}{}",
                            drawing_order
                                .get(drawing.id.as_str())
                                .copied()
                                .unwrap_or_default(),
                            safe_name(name(drawing)),
                            suffix,
                            if hidden { "_HIDDEN" } else { "" }
                        );
                        document.layers.insert(layer.clone());
                        if hidden {
                            document.hidden_layers.insert(layer.clone());
                        }
                        if curve.source == Some(CurveSource::CenterLine) {
                            document.center_layers.insert(layer.clone());
                        }
                        if !placed {
                            notes.push_at(
                                Stage::Project,
                                Severity::Dropped,
                                name(drawing),
                                "view curve has no resolved page origin",
                            );
                        } else if let Some(entity) = geometry::curve(&curve.geometry, frame, scale)
                        {
                            document.entities.push((layer, entity));
                        } else {
                            notes.push_at(
                                Stage::Project,
                                Severity::Dropped,
                                name(drawing),
                                "a periodic NURBS curve has no DXF form; the curve was left out",
                            );
                        }
                    }
                }
                DrawingDefinition::Native { native_type } => notes.push(
                    Severity::Dropped,
                    name(drawing),
                    format!(
                        "{} drawing geometry is not supported yet",
                        native_type.as_ref().map_or("unknown", |t| t.as_str())
                    ),
                ),
            }
            if document.entities.len() > 100_000 {
                return Err(Error::Encode("DXF page exceeds 100,000 entities".into()));
            }
            if !drawing.assets.is_empty() {
                notes.push(Severity::Dropped, name(drawing), format!("remaining source resources are not carried in DXF (assets: {}); typed placement is used for page entities, and listings and template links for page membership", drawing.assets.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
            }
        }
        for (annotation, located) in on_sheet.remove(page.id.as_str()).unwrap_or_default() {
            let PmiDefinition::Presentation(presentation) = &annotation.definition else {
                continue;
            };
            reached_annotations.insert(annotation.id.as_str());
            let subject = annotation_name(annotation);
            if annotation.visible == Some(false) {
                notes.push(Severity::Info, subject, "hidden drawing object left out");
                continue;
            }
            let position = located.at.map(|at| located.frame.apply(at));
            match &presentation.form {
                Some(PresentationForm::Dimension(display)) => {
                    saw_dimensions = true;
                    let semantic = presentation
                        .semantics
                        .iter()
                        .filter_map(|id| by_pmi.get(id.as_str()))
                        .find_map(|a| match &a.definition {
                            PmiDefinition::Dimension(dimension) => Some(dimension),
                            _ => None,
                        });
                    if semantic.is_none() {
                        omitted_dimensions += 1;
                        notes.push_at(
                            Stage::Project,
                            Severity::Dropped,
                            subject,
                            "dimension has no neutral semantic annotation record",
                        );
                    } else if let Some((label, [x, y])) =
                        dimensions::label(presentation.text.as_deref(), semantic).zip(position)
                    {
                        document.entities.push((
                            "DIMENSIONS".into(),
                            Entity::Text {
                                position: [x, y],
                                height: presentation
                                    .text_style
                                    .as_ref()
                                    .and_then(|style| style.height)
                                    .map_or(2.5, |h| h.get()),
                                rotation: 0.0,
                                text: label,
                            },
                        ));
                        written_dimensions += 1;
                        let anchors: Vec<_> = display
                            .anchors
                            .iter()
                            .map(|anchor| located.frame.apply(anchor.get()))
                            .collect();
                        let kind = semantic.and_then(dimensions::kind);
                        if dimensions::lines(kind, &anchors, [x, y], &mut document.entities) {
                            lined_dimensions += 1;
                            notes.push(Severity::Degraded, subject, "dimension uses neutral reference anchors with generated non-associative lines and open arrows; source line spacing, arrow styling, font family, numeric formatting, and associations are not carried");
                        } else {
                            notes.push(Severity::Degraded, subject, "dimension is text only: neutral reference anchors or a supported linear/radial kind are unavailable; lines and arrows cannot be placed; font family, numeric formatting, and associations are not carried");
                        }
                    } else {
                        omitted_dimensions += 1;
                        notes.push_at(Stage::Project, Severity::Dropped, subject, "dimension has no neutral measurement or replacement text, supported kind, or resolved text position");
                    }
                }
                Some(PresentationForm::Image | PresentationForm::CenterMark { .. }) => notes.push(
                    Severity::Dropped,
                    subject,
                    "image and center mark drawing geometry is not supported yet",
                ),
                Some(form) => {
                    if !matches!(form, PresentationForm::Note) {
                        notes.push(Severity::Dropped, subject, "callout, leader, or symbol geometry is not typed in Drawing; only resolved text can be carried");
                    }
                    if let Some(text) = &presentation.text {
                        if !presentation.assets.is_empty() {
                            notes.push(Severity::Dropped, subject, "annotation resource assets and associations are not carried; only resolved plain text and position are used");
                        }
                        if let Some([x, y]) = position.filter(|_| !text.is_empty()) {
                            let height = presentation
                                .text_style
                                .as_ref()
                                .and_then(|style| style.height)
                                .map_or(2.5, |h| h.get());
                            let angle = located.frame.angle + located.rotation.unwrap_or(0.0);
                            let rotation = angle.to_degrees();
                            let mut line_index = 0_u32;
                            let mut written_lines = 0_u32;
                            for line in text.split('\n') {
                                let line = line.strip_suffix('\r').unwrap_or(line);
                                text_lines = text_lines.saturating_add(1);
                                if text_lines > 100_000 {
                                    return Err(Error::Encode(
                                        "drawing exceeds 100,000 text lines".into(),
                                    ));
                                }
                                if line.chars().take(4097).count() > 4096 {
                                    return Err(Error::Encode(
                                        "DXF text needs lines of at most 4096 characters".into(),
                                    ));
                                }
                                if !line.is_empty() {
                                    let offset = f64::from(line_index) * height * 1.4;
                                    document.entities.push((
                                        "ANNOTATIONS".into(),
                                        Entity::Text {
                                            position: [
                                                x + offset * angle.sin(),
                                                y - offset * angle.cos(),
                                            ],
                                            height,
                                            rotation,
                                            text: line.to_owned(),
                                        },
                                    ));
                                    written_lines = written_lines.saturating_add(1);
                                }
                                line_index = line_index.saturating_add(1);
                            }
                            notes.push(Severity::Info, subject, format!("kept {written_lines} text entities across {line_index} lines at the page position on ANNOTATIONS"));
                            notes.push(Severity::Degraded, subject, "text keeps neutral physical height when available, otherwise 2.5 mm, with line spacing at 1.4 times height; font family, alignment, and rich styling are not mapped yet");
                        } else {
                            notes.push(
                                Severity::Dropped,
                                subject,
                                "annotation has no resolved text or page position",
                            );
                        }
                    } else {
                        notes.push(
                            Severity::Dropped,
                            subject,
                            "annotation has no resolved text record",
                        );
                    }
                }
                None => {}
            }
            if document.entities.len() > 100_000 {
                return Err(Error::Encode("DXF page exceeds 100,000 entities".into()));
            }
        }
        let mut counts: BTreeMap<_, _> = document.layers.iter().map(|l| (l.clone(), 0)).collect();
        counts.entry("0".to_owned()).or_default();
        for (layer, _) in &document.entities {
            *counts.entry(layer.clone()).or_default() += 1;
        }
        let bytes = document.encode()?;
        total_bytes = total_bytes.saturating_add(bytes.len());
        if total_bytes > 64 * 1024 * 1024 {
            return Err(Error::Encode("drawing DXF outputs exceed 64 MiB".into()));
        }
        result.push(Page {
            name: name(page).to_owned(),
            bytes,
            report: notes,
            entities_per_layer: counts,
            dimension_representation: if !saw_dimensions {
                "none"
            } else if written_dimensions == 0 {
                "omitted_missing_ir"
            } else if lined_dimensions == written_dimensions && omitted_dimensions == 0 {
                "lines_and_text"
            } else if lined_dimensions > 0 {
                "partial_lines_and_text"
            } else if omitted_dimensions > 0 {
                "partial_text_only"
            } else {
                "text_only"
            },
        });
    }
    if selected.is_none() {
        for drawing in drawings.iter().filter(|d| {
            !reached.contains(d.id.as_str()) && !matches!(d.definition, DrawingDefinition::Set(_))
        }) {
            report.push(
                Severity::Dropped,
                name(drawing),
                "drawing object has no resolved membership in an exported page",
            );
        }
        for annotation in pmi {
            if matches!(annotation.definition, PmiDefinition::Presentation(_))
                && !reached_annotations.contains(annotation.id.as_str())
            {
                report.push(
                    Severity::Dropped,
                    annotation_name(annotation),
                    "semantic annotation has no resolved membership in an exported drawing page",
                );
            }
        }
    }
    report.push(Severity::Info, "drawing output", "DXF carries pages only; 3D model geometry, feature history, sketches, assembly structure, and non-drawing data are outside drawing output");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadmpeg_ir::design::dimension::Dimension;
    use cadmpeg_ir::drawings::{
        DrawingCurve, DrawingCurveGeometry, DrawingId, Placed, Sheet, Template, TemplateGeometry,
        TemplateText, View,
    };
    use cadmpeg_ir::ids::{Identity, PmiId};
    use cadmpeg_ir::pmi::{
        DimensionDisplay, MeasuredAlong, Placement, PmiDimension, PmiDimensionKind, PmiQuantity,
        PmiValue, Presentation, TextStyle,
    };
    use cadmpeg_ir::scalar::PositiveLength;
    use cadmpeg_ir::units::FiniteVector;

    fn id(name: &str) -> DrawingId {
        DrawingId::mint(format!("synthetic:test:drawing#{name}")).unwrap()
    }

    fn record(name: &str, definition: DrawingDefinition) -> Drawing {
        let mut drawing = Drawing::new(id(name), definition);
        drawing.native_ref = Some(Identity::new(format!("synthetic:test:object#{name}")).unwrap());
        drawing
    }

    fn placed(name: &str, at: [f64; 2]) -> Placed {
        Placed {
            drawing: id(name),
            position: FiniteVector::new(at),
            rotation: None,
        }
    }

    fn line(
        source: Option<CurveSource>,
        visibility: CurveVisibility,
        displayed: bool,
    ) -> DrawingCurve {
        DrawingCurve {
            geometry: DrawingCurveGeometry::Line {
                start: FiniteVector::new([1.0, 2.0]).unwrap(),
                end: FiniteVector::new([8.0, 9.0]).unwrap(),
            },
            visibility: Some(visibility),
            displayed: Some(displayed),
            source,
        }
    }

    /// A page with a template and one view at (20, 30), with a single line.
    fn model() -> Model {
        let view = record(
            "Front",
            DrawingDefinition::View(Box::new(View {
                curves: vec![line(None, CurveVisibility::Visible, true)],
                ..View::default()
            })),
        );
        let template = record(
            "Template",
            DrawingDefinition::Template(Template {
                geometry: Some(TemplateGeometry {
                    curves: vec![DrawingCurveGeometry::Line {
                        start: FiniteVector::new([0.0, 0.0]).unwrap(),
                        end: FiniteVector::new([10.0, 0.0]).unwrap(),
                    }],
                    texts: vec![TemplateText {
                        text: "Synthetic box".into(),
                        position: FiniteVector::new([5.0, 5.0]).unwrap(),
                        height: PositiveLength::new(3.5),
                        field: None,
                    }],
                }),
                ..Template::default()
            }),
        );
        let page = record(
            "Page",
            DrawingDefinition::Sheet(Sheet {
                items: vec![placed("Front", [20.0, 30.0])],
                template: Some(id("Template")),
                ..Sheet::default()
            }),
        );
        let mut model = Model {
            ir: cadmpeg_ir::CadIr::empty().into(),
            fidelity: None,
            name: "Synthetic".into(),
            source_file: None,
            assembly: None,
            source_step: None,
            merge_bodies: false,
            openscad: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
        };
        model.ir.model.drawings = vec![page, view, template];
        model
    }

    fn pages_of(model: &Model) -> Vec<Page> {
        pages(model, None, &mut Report::default()).unwrap()
    }

    fn text_of(page: &Page) -> &str {
        std::str::from_utf8(&page.bytes).unwrap()
    }

    fn presentation(
        name: &str,
        form: PresentationForm,
        text: Option<&str>,
        place: Option<[f64; 2]>,
        semantics: Vec<PmiId>,
    ) -> PmiAnnotation {
        let placement = Placement::Drawing {
            on: id("Page"),
            at: place.and_then(FiniteVector::new),
            rotation: None,
        };
        let mut shown = Presentation::new(text.map(str::to_owned), Some(placement), semantics);
        shown.form = Some(form);
        shown.text_style = Some(TextStyle {
            height: PositiveLength::new(5.0),
            font_family: None,
        });
        let mut annotation = PmiAnnotation::new(
            PmiId::mint(format!("synthetic:test:pmi#{name}:presentation")).unwrap(),
            Vec::new(),
            PmiDefinition::Presentation(shown),
        );
        annotation.native_ref =
            Some(Identity::new(format!("synthetic:test:object#{name}")).unwrap());
        annotation
    }

    fn dimension(
        model: &mut Model,
        kind: PmiDimensionKind,
        along: Option<MeasuredAlong>,
        value: f64,
        quantity: PmiQuantity,
    ) {
        let semantic_id = PmiId::mint("synthetic:test:pmi#Dimension:dimension").unwrap();
        let mut semantic = PmiDimension::new(kind);
        semantic.nominal = PmiValue::new(value, quantity).map(Dimension::Literal);
        semantic.along = along;
        let anchors = vec![
            FiniteVector::new([0.0, 0.0]).unwrap(),
            FiniteVector::new([12.0, 8.0]).unwrap(),
        ];
        let display = DimensionDisplay {
            number_format: None,
            negated: None,
            line_directions: None,
            anchors,
            line_at: None,
        };
        model.ir.model.pmi = vec![
            PmiAnnotation::new(
                semantic_id.clone(),
                Vec::new(),
                PmiDefinition::Dimension(semantic),
            ),
            presentation(
                "Dimension",
                PresentationForm::Dimension(display),
                None,
                Some([40.0, 50.0]),
                vec![semantic_id],
            ),
        ];
    }

    #[test]
    fn linear_radial_and_angular_dimensions_write_text_and_lines() {
        for (kind, along, quantity, representation) in [
            (
                PmiDimensionKind::Linear,
                None,
                PmiQuantity::Length,
                "lines_and_text",
            ),
            (
                PmiDimensionKind::Linear,
                Some(MeasuredAlong::SheetX),
                PmiQuantity::Length,
                "lines_and_text",
            ),
            (
                PmiDimensionKind::Linear,
                Some(MeasuredAlong::SheetY),
                PmiQuantity::Length,
                "lines_and_text",
            ),
            (
                PmiDimensionKind::Radius,
                None,
                PmiQuantity::Length,
                "lines_and_text",
            ),
            (
                PmiDimensionKind::Diameter,
                None,
                PmiQuantity::Length,
                "lines_and_text",
            ),
            (
                PmiDimensionKind::Angular,
                None,
                PmiQuantity::Angle,
                "text_only",
            ),
        ] {
            let mut model = model();
            dimension(&mut model, kind, along, 12.0, quantity);
            let pages = pages_of(&model);
            let page = &pages[0];
            assert_eq!(page.dimension_representation, representation);
            assert!(text_of(page).contains("$INSUNITS\n70\n4\n"));
            assert!(page.entities_per_layer["DIMENSIONS"] > 0);
        }
    }

    #[test]
    fn geometry_template_and_units_are_written() {
        let model = model();
        let pages = pages_of(&model);
        let page = &pages[0];
        assert_eq!(page.name, "Page");
        let text = text_of(page);
        assert!(text.contains("LINE"));
        assert!(text.contains("$INSUNITS"));
        assert_eq!(page.entities_per_layer["FRAME"], 1);
        assert_eq!(page.entities_per_layer["TITLE_BLOCK"], 1);
        assert_eq!(page.entities_per_layer["VIEW_1_Front"], 1);
        // The view is at (20, 30): its line (1, 2)-(8, 9) runs (21, 32)-(28, 39).
        assert!(text.contains("10\n21\n20\n32\n11\n28\n21\n39\n"));
    }

    #[test]
    fn view_curves_keep_placement_visibility_and_source_layers() {
        let mut model = model();
        if let DrawingDefinition::View(view) = &mut model.ir.model.drawings[1].definition {
            view.curves = vec![
                line(Some(CurveSource::Cosmetic), CurveVisibility::Hidden, true),
                line(
                    Some(CurveSource::CenterLine),
                    CurveVisibility::Visible,
                    true,
                ),
                line(None, CurveVisibility::Visible, false),
            ];
        }
        let pages = pages_of(&model);
        let page = &pages[0];
        assert_eq!(page.entities_per_layer["VIEW_1_Front_COSMETIC_HIDDEN"], 1);
        assert_eq!(page.entities_per_layer["VIEW_1_Front_CENTER"], 1);
        assert_eq!(page.entities_per_layer["VIEW_1_Front"], 0);
        let text = text_of(page);
        assert!(text.contains("2\nVIEW_1_Front_COSMETIC_HIDDEN\n70\n0\n62\n7\n6\nHIDDEN\n"));
        assert!(text.contains("2\nVIEW_1_Front_CENTER\n70\n0\n62\n7\n6\nCENTER\n"));
    }

    #[test]
    fn a_view_listed_through_a_group_is_placed_and_scaled_with_it() {
        let mut model = model();
        let group = record(
            "Group",
            DrawingDefinition::ProjectionGroup(cadmpeg_ir::drawings::ProjectionGroup {
                items: vec![placed("Front", [20.0, 30.0])],
                scale: cadmpeg_ir::scalar::PositiveReal::new(2.0),
                ..Default::default()
            }),
        );
        if let DrawingDefinition::Sheet(sheet) = &mut model.ir.model.drawings[0].definition {
            sheet.items = vec![placed("Group", [100.0, 0.0])];
        }
        model.ir.model.drawings.push(group);
        let pages = pages_of(&model);
        // The view sits at (120, 30) at twice the size: (1, 2)-(8, 9) runs (122, 34)-(136, 48).
        assert!(text_of(&pages[0]).contains("10\n122\n20\n34\n11\n136\n21\n48\n"));
    }

    #[test]
    fn a_view_with_no_place_is_reported_not_written_at_the_origin() {
        let mut model = model();
        if let DrawingDefinition::Sheet(sheet) = &mut model.ir.model.drawings[0].definition {
            sheet.items[0].position = None;
        }
        let pages = pages_of(&model);
        assert_eq!(pages[0].entities_per_layer["VIEW_1_Front"], 0);
        assert!(pages[0]
            .report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("no resolved page origin")));
    }

    #[test]
    fn notes_are_written_line_by_line_and_hidden_ones_are_left_out() {
        let mut model = model();
        model.ir.model.pmi = vec![presentation(
            "Note",
            PresentationForm::Note,
            Some("first\n\nthird"),
            Some([60.0, 100.0]),
            Vec::new(),
        )];
        let pages = pages_of(&model);
        assert_eq!(pages[0].entities_per_layer["ANNOTATIONS"], 2);
        let text = text_of(&pages[0]);
        assert!(text.contains("20\n100\n40\n5\n"));
        assert!(text.contains("20\n86\n"));
        assert!(!text.contains("20\n93\n"));
        model.ir.model.pmi[0].visible = Some(false);
        let pages = pages_of(&model);
        assert_eq!(pages[0].entities_per_layer["ANNOTATIONS"], 0);
        assert!(pages[0]
            .report
            .losses()
            .iter()
            .any(|loss| loss.subject == "Note" && loss.detail.contains("hidden")));
    }

    #[test]
    fn dimensions_without_a_measurement_or_place_keep_named_omissions() {
        let mut model = model();
        dimension(
            &mut model,
            PmiDimensionKind::Radius,
            None,
            12.0,
            PmiQuantity::Length,
        );
        let reasons = |model: &Model| {
            let pages = pages_of(model);
            assert_eq!(pages[0].dimension_representation, "omitted_missing_ir");
            pages[0]
                .report
                .losses()
                .iter()
                .filter(|loss| loss.subject == "Dimension")
                .map(|loss| loss.detail.clone())
                .collect::<Vec<_>>()
        };
        if let PmiDefinition::Dimension(semantic) = &mut model.ir.model.pmi[0].definition {
            semantic.nominal = None;
        }
        assert!(reasons(&model)[0].contains("no neutral measurement"));
        if let PmiDefinition::Presentation(shown) = &mut model.ir.model.pmi[1].definition {
            shown.text = Some("TYP".into());
        }
        let pages = pages_of(&model);
        assert!(text_of(&pages[0]).contains("TYP"));
        if let PmiDefinition::Presentation(shown) = &mut model.ir.model.pmi[1].definition {
            shown.placement = Some(Placement::Drawing {
                on: id("Page"),
                at: None,
                rotation: None,
            });
        }
        assert!(reasons(&model)[0].contains("resolved text position"));
        model.ir.model.pmi.remove(0);
        assert!(reasons(&model)[0].contains("no neutral semantic annotation"));
    }

    #[test]
    fn pages_are_selected_by_object_name_and_unreached_objects_are_reported() {
        let mut model = model();
        let mut report = Report::default();
        assert!(matches!(
            pages(&model, Some("Missing"), &mut report),
            Err(Error::Encode(message)) if message.contains("no TechDraw page named Missing")
        ));
        model
            .ir
            .model
            .drawings
            .push(record("Orphan", DrawingDefinition::View(Box::default())));
        let mut report = Report::default();
        let pages = pages(&model, None, &mut report).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.subject == "Orphan"
                    && loss.detail.contains("no resolved membership"))
        );
        model
            .ir
            .model
            .drawings
            .retain(|d| matches!(d.definition, DrawingDefinition::View(_)));
        assert!(matches!(
            super::pages(&model, None, &mut Report::default()),
            Err(Error::Encode(message)) if message.contains("no TechDraw page")
        ));
    }

    #[test]
    fn a_missing_listed_view_is_reported() {
        let mut model = model();
        if let DrawingDefinition::Sheet(sheet) = &mut model.ir.model.drawings[0].definition {
            sheet.items.push(placed("Missing", [0.0, 0.0]));
        }
        let pages = pages_of(&model);
        assert!(pages[0]
            .report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("not a drawing of the document")));
    }
}

//! Dimension labels use neutral measurements and replacement text only.

use cadmpeg_ir::design::dimension::Dimension;
use cadmpeg_ir::design::parameter::Tolerance;
use cadmpeg_ir::pmi::{MeasuredAlong, PmiDimension, PmiDimensionKind};

/// The dimensions DXF text and lines are written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Distance,
    HorizontalDistance,
    VerticalDistance,
    Radius,
    Diameter,
    Angle,
}

pub(crate) fn kind(dimension: &PmiDimension) -> Option<Kind> {
    match (&dimension.dimension, &dimension.along) {
        (PmiDimensionKind::Linear, Some(MeasuredAlong::SheetX)) => Some(Kind::HorizontalDistance),
        (PmiDimensionKind::Linear, Some(MeasuredAlong::SheetY)) => Some(Kind::VerticalDistance),
        (PmiDimensionKind::Linear, _) => Some(Kind::Distance),
        (PmiDimensionKind::Radius, _) => Some(Kind::Radius),
        (PmiDimensionKind::Diameter, _) => Some(Kind::Diameter),
        (
            PmiDimensionKind::Angular
            | PmiDimensionKind::AngularSize
            | PmiDimensionKind::AngularLocation,
            _,
        ) => Some(Kind::Angle),
        _ => None,
    }
}

/// The text a dimension shows: the replacement text, else its measurement with the kind's
/// prefix or unit and its tolerance.
pub(crate) fn label(
    text_override: Option<&str>,
    dimension: Option<&PmiDimension>,
) -> Option<String> {
    if let Some(text) = text_override {
        return Some(text.to_owned());
    }
    let dimension = dimension?;
    let kind = kind(dimension)?;
    let display_value = |value: f64| match kind {
        Kind::Angle => value.to_degrees(),
        _ => value,
    };
    let Some(Dimension::Literal(nominal)) = &dimension.nominal else {
        return None;
    };
    let value = display_value(nominal.value.get());
    let (prefix, suffix) = match kind {
        Kind::Distance | Kind::HorizontalDistance | Kind::VerticalDistance => ("", ""),
        Kind::Radius => ("R", ""),
        Kind::Diameter => ("⌀", ""),
        Kind::Angle => ("", "°"),
    };
    let mut text = format!("{prefix}{value}{suffix}");
    if let Some(Tolerance::Deviations(deviations)) = &dimension.tolerance {
        let upper = display_value(deviations.upper.get());
        let lower = display_value(deviations.lower.get());
        text.push_str(&format!(" ({upper:+}/{lower:+})"));
    }
    Some(text)
}

/// Generate a conventional presentation from reference points, never a source layout.
pub(crate) fn lines(
    kind: Option<Kind>,
    anchors: &[[f64; 2]],
    position: [f64; 2],
    entities: &mut Vec<(String, crate::entities::Entity)>,
) -> bool {
    use crate::entities::Entity;
    let [a, b] = anchors else {
        return false;
    };
    let [x, y] = position;
    let (a, b) = (*a, *b);
    let [ax, ay] = a;
    let [bx, by] = b;
    let (start, end, extensions) = match kind {
        Some(Kind::HorizontalDistance) => ([ax, y], [bx, y], true),
        Some(Kind::VerticalDistance) => ([x, ay], [x, by], true),
        Some(Kind::Distance) => {
            let dx = bx - ax;
            let dy = by - ay;
            let length = dx.hypot(dy);
            if length <= 1e-12 {
                return false;
            }
            let offset = ((x - ax) * -dy + (y - ay) * dx) / length;
            let [sx, sy] = [-dy * offset / length, dx * offset / length];
            ([ax + sx, ay + sy], [bx + sx, by + sy], true)
        }
        Some(Kind::Radius | Kind::Diameter) => (a, b, false),
        _ => return false,
    };
    let [sx, sy] = start;
    let [ex, ey] = end;
    let dx = ex - sx;
    let dy = ey - sy;
    let length = dx.hypot(dy);
    if length <= 1e-12 {
        return false;
    }
    let mut line = |start, end| entities.push(("DIMENSIONS".into(), Entity::Line { start, end }));
    if extensions {
        line(a, start);
        line(b, end);
    }
    line(start, end);
    let size = (length / 4.0).min(2.5);
    for (tip, direction) in [(start, 1.0), (end, -1.0)] {
        if direction > 0.0 && matches!(kind, Some(Kind::Radius)) {
            continue;
        }
        let [tx, ty] = tip;
        for side in [-1.0, 1.0] {
            line(
                tip,
                [
                    tx + size * (direction * dx - side * dy * 0.4) / length,
                    ty + size * (direction * dy + side * dx * 0.4) / length,
                ],
            );
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::Entity;
    use cadmpeg_ir::design::parameter::Deviations;
    use cadmpeg_ir::pmi::{PmiQuantity, PmiValue};
    use cadmpeg_ir::scalar::FiniteReal;
    fn dimension(kind: PmiDimensionKind, value: f64, quantity: PmiQuantity) -> PmiDimension {
        let mut dimension = PmiDimension::new(kind);
        dimension.nominal = PmiValue::new(value, quantity).map(Dimension::Literal);
        dimension
    }

    fn deviations(lower: f64, upper: f64) -> Deviations {
        Deviations {
            lower: FiniteReal::new(lower).unwrap(),
            upper: FiniteReal::new(upper).unwrap(),
        }
    }

    #[test]
    fn angular_labels_keep_degrees_and_signed_tolerances() {
        for kind in [PmiDimensionKind::Angular, PmiDimensionKind::AngularSize] {
            let mut angle = dimension(kind, std::f64::consts::FRAC_PI_2, PmiQuantity::Angle);
            angle.tolerance = Some(Tolerance::Deviations(deviations(
                -0.5_f64.to_radians(),
                1.0_f64.to_radians(),
            )));
            assert_eq!(label(None, Some(&angle)).as_deref(), Some("90° (+1/-0.5)"));
        }
    }

    #[test]
    fn labels_require_measurements_and_keep_replacements_and_tolerances() {
        let mut diameter = PmiDimension::new(PmiDimensionKind::Diameter);
        assert_eq!(label(None, Some(&diameter)), None);
        diameter = dimension(PmiDimensionKind::Diameter, 30.0, PmiQuantity::Length);
        diameter.tolerance = Some(Tolerance::Deviations(deviations(-0.1, 0.2)));
        assert_eq!(
            label(None, Some(&diameter)).as_deref(),
            Some("⌀30 (+0.2/-0.1)")
        );
        assert_eq!(label(Some("TYP"), Some(&diameter)).as_deref(), Some("TYP"));
        assert_eq!(label(Some("TYP"), None).as_deref(), Some("TYP"));
        let area = dimension(
            PmiDimensionKind::Area {
                holes_excluded: None,
            },
            9.0,
            PmiQuantity::Area,
        );
        assert_eq!(label(None, Some(&area)), None);
    }

    #[test]
    fn anchors_generate_page_space_extensions_and_arrows_without_scaling_value() {
        let anchors = [[35.0, 180.0], [95.0, 180.0]];
        let mut entities = Vec::new();
        assert!(lines(
            Some(Kind::HorizontalDistance),
            &anchors,
            [65.0, 160.0],
            &mut entities
        ));
        assert_eq!(entities.len(), 7);
        assert!(matches!(
            entities[0].1,
            Entity::Line {
                start: [35.0, 180.0],
                end: [35.0, 160.0]
            }
        ));
        assert!(matches!(
            entities[2].1,
            Entity::Line {
                start: [35.0, 160.0],
                end: [95.0, 160.0]
            }
        ));
        assert!(!lines(
            Some(Kind::Angle),
            &anchors,
            [65.0, 160.0],
            &mut entities
        ));
        assert_eq!(entities.len(), 7);
        assert!(!lines(
            Some(Kind::Radius),
            &anchors[..1],
            [65.0, 160.0],
            &mut entities
        ));
    }
}

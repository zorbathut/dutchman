//! Emit data as escaped literals, never executable expressions from a design.
use dutchman_core::Error;
use serde_json::Value;

pub(crate) fn quoted(text: &str) -> Result<String, Error> {
    serde_json::to_string(text).map_err(|error| Error::Encode(error.to_string()))
}

/// Fixed scientific formatting preserves even very small model coordinates.
fn json(value: &Value, depth: usize) -> Result<String, Error> {
    if depth > 64 {
        return Err(Error::Encode(
            "macro data exceeds the nesting limit".to_owned(),
        ));
    }
    Ok(match value {
        Value::Number(n) if n.is_f64() => {
            let number = n
                .as_f64()
                .ok_or_else(|| Error::Encode("macro number is not finite".to_owned()))?;
            format!("{number:.17e}")
        }
        Value::Array(rows) => {
            let rows = rows
                .iter()
                .map(|row| json(row, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            format!("[{}]", rows.join(","))
        }
        Value::Object(fields) => {
            let fields = fields
                .iter()
                .map(|(key, value)| Ok(format!("{}:{}", quoted(key)?, json(value, depth + 1)?)))
                .collect::<Result<Vec<_>, Error>>()?;
            format!("{{{}}}", fields.join(","))
        }
        other => other.to_string(),
    })
}

pub(crate) fn data(value: &Value) -> Result<String, Error> {
    Ok(format!("json.loads({})", quoted(&json(value, 0)?)?))
}

/// The mapped features the rebuild script makes.
pub(crate) const KINDS: [&str; 10] = [
    "sketch", "extrude", "revolve", "loft", "sweep", "hole", "pattern", "sphere", "torus", "coil",
];

/// Sketch curves and constraints the rebuild script draws.
const CURVES: [&str; 5] = ["line", "circle", "arc", "ellipse", "spline"];
const CONSTRAINTS: [&str; 22] = [
    "angle",
    "coincident",
    "collinear",
    "concentric",
    "diameter",
    "distance",
    "distance_x",
    "distance_y",
    "equal",
    "fix",
    "horizontal",
    "length",
    "line_angle",
    "midpoint",
    "parallel",
    "perpendicular",
    "point_line_distance",
    "point_on_curve",
    "radius",
    "symmetric",
    "tangent",
    "vertical",
];

/// Sketch constraints the script leaves out of a sketch it draws: the curves stay where the
/// source solved them.
const LEFT_OUT: [&str; 4] = [
    "circle_circle_distance",
    "pattern_point",
    "pattern_radius",
    "point_circle_distance",
];

/// What a helix along a sketched profile needs. The sketch gives its radius and start angle;
/// the history already turns a stated height into turns.
const HELIX: [&str; 6] = ["sketch", "base", "axis", "pitch", "turns", "clockwise"];

fn text<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str)
}

fn list<'a>(row: &'a Value, key: &str) -> &'a [Value] {
    row.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Mapped options the rebuild script does not apply yet, named for the report. Anything the
/// script would silently ignore is refused here so the part stays STEP and the reason is told.
fn unsupported(kind: &str, row: &Value) -> Option<String> {
    let by_point = |owner: &Value| {
        owner
            .get("profiles")
            .and_then(|profiles| text(profiles, "type"))
            == Some("points")
    };
    if by_point(row) || list(row, "sections").iter().any(by_point) {
        return Some("profiles picked by a point inside them".to_owned());
    }
    let reason = match kind {
        "sketch" => return undrawn(row.get("sketch")?),
        "extrude" if row.get("thin").is_some() => "thin-wall extrudes",
        "extrude" => {
            let extent = row.get("extent")?;
            ["from", "to", "to_offset", "taper"]
                .iter()
                .any(|key| extent.get(*key).is_some())
                .then_some("extrudes from or to a point or face, or with taper,")?
        }
        "hole" => {
            let form = row.get("hole").and_then(|hole| text(hole, "type"));
            (row.get("to").is_some() || !matches!(form, Some("simple" | "drilled")))
                .then_some("counterbored, countersunk, or face-ended holes")?
        }
        "loft" => list(row, "sections")
            .iter()
            .any(|section| section.get("point").is_some())
            .then_some("lofts that end at a point")?,
        "sweep" if row.get("path_edges").is_some() => "sweeps along body edges",
        // Curves of a 3D sketch are its wires, named w1, w2, and so on.
        "sweep" => list(row, "path")
            .iter()
            .any(|curve| curve.as_str().is_some_and(|id| id.starts_with('w')))
            .then_some("sweeps along a 3D sketch")?,
        "pattern" if row.get("bodies").is_some() => "patterns of bodies",
        "pattern" => {
            let layout = row.get("pattern")?;
            if text(layout, "type") == Some("path") {
                "patterns along a path"
            } else {
                layout
                    .get("alignment")
                    .is_some()
                    .then_some("patterns centered on their original")?
            }
        }
        // A coil without a section size is a helix along a sketched profile.
        "coil" if row.get("section").is_none() => {
            if row.get("targets").is_some() {
                return Some("helices limited to named bodies".to_owned());
            }
            let missing = HELIX.iter().find(|key| row.get(**key).is_none())?;
            return Some(format!("helices without a resolved {missing}"));
        }
        "coil" => {
            let axis = row.get("axis").and_then(Value::as_array)?;
            let along_z = axis.len() == 3
                && axis
                    .iter()
                    .map(Value::as_f64)
                    .eq([Some(0.0), Some(0.0), Some(1.0)]);
            if !along_z {
                return Some("coils about an axis other than Z".to_owned());
            }
            row.get("targets")
                .is_some()
                .then_some("hollow coils beside other bodies")?
        }
        _ => return None,
    };
    Some(reason.to_owned())
}

/// The first thing in a sketch the rebuild script cannot draw.
fn undrawn(sketch: &Value) -> Option<String> {
    if !list(sketch, "links").is_empty() {
        return Some("sketches with text".to_owned());
    }
    for (key, known) in [
        ("curves", CURVES.as_slice()),
        ("constraints", CONSTRAINTS.as_slice()),
    ] {
        for row in list(sketch, key) {
            let kind = text(row, "type").unwrap_or("unnamed");
            if !known.contains(&kind) && !(key == "constraints" && LEFT_OUT.contains(&kind)) {
                let kind = kind.replace('_', " ");
                return Some(format!("{kind} sketch {key}"));
            }
        }
    }
    None
}

/// The row as the script reads it: without the sketch constraints it leaves out.
fn drawn(row: &Value) -> Value {
    let mut row = row.clone();
    if let Some(constraints) = row
        .pointer_mut("/sketch/constraints")
        .and_then(Value::as_array_mut)
    {
        constraints.retain(|c| text(c, "type").is_none_or(|kind| !LEFT_OUT.contains(&kind)));
    }
    row
}

/// What the script leaves behind of rows it does rebuild, with each row's name.
pub(crate) fn left_behind(rows: &[Value]) -> Vec<(String, &'static str)> {
    rows.iter()
        .filter_map(|row| {
            let dropped = row.get("sketch").is_some_and(|sketch| {
                list(sketch, "constraints")
                    .iter()
                    .any(|c| text(c, "type").is_some_and(|kind| LEFT_OUT.contains(&kind)))
            });
            let wires = row
                .get("sketch")
                .is_some_and(|sketch| !list(sketch, "wires").is_empty());
            let note = if wires {
                "its 3D sketch curves are not supported yet in FreeCAD output; left out"
            } else if dropped {
                "its sketch pattern and circle distance constraints are not supported yet in FreeCAD output; left out"
            } else if row.get("thread").is_some() {
                "its thread label is not supported yet in FreeCAD output; the plain hole is kept"
            } else {
                return None;
            };
            Some((text(row, "name").unwrap_or("feature").to_owned(), note))
        })
        .collect()
}

pub(crate) fn history(rows: &[Value]) -> Result<String, String> {
    emit(rows, false)
}

/// The history of a part whose result is several bodies: each new-body feature starts a Body
/// of its own, and `rebuild_bodies` in [`crate::bodies::PRELUDE`] places every later feature.
pub(crate) fn history_bodies(rows: &[Value]) -> Result<String, String> {
    emit(rows, true)
}

fn emit(rows: &[Value], bodies: bool) -> Result<String, String> {
    if rows.len() > 100_000 {
        return Err("more than 100000 mapped features are not supported yet".to_owned());
    }
    let mut code = if bodies {
        "states = []\nsketch_rows = {}\n"
    } else {
        "objects = {}\nnames = {}\ntip = None\n"
    }
    .to_owned();
    let mut names = std::collections::BTreeSet::new();
    for row in rows {
        let kind = row.get("type").and_then(Value::as_str).unwrap_or("unknown");
        let name = row.get("name").and_then(Value::as_str).unwrap_or(kind);
        if !names.insert(name) {
            return Err(format!(
                "feature {name:?}: duplicate feature names are not supported yet"
            ));
        }
        if !KINDS.contains(&kind) {
            return Err(format!(
                "feature {name:?}: {kind} features are not supported yet in FreeCAD output"
            ));
        }
        if kind == "sketch"
            && ["points", "curves", "constraints"].iter().any(|key| {
                row.get("sketch")
                    .and_then(|sketch| sketch.get(*key))
                    .and_then(Value::as_array)
                    .is_some_and(|rows| rows.len() > 100_000)
            })
        {
            return Err(format!(
                "feature {name:?}: sketch size exceeds the macro limit"
            ));
        }
        if row.get("operation").and_then(Value::as_str) == Some("intersect") {
            return Err(format!(
                "feature {name:?}: intersect operations are not supported yet in FreeCAD output"
            ));
        }
        if row.get("orientation").is_some() || row.get("scale").is_some() {
            return Err(format!(
                "feature {name:?}: fixed, binormal, or scaled sweeps are not supported yet in FreeCAD output"
            ));
        }
        if let Some(reason) = unsupported(kind, row) {
            return Err(format!(
                "feature {name:?}: {reason} are not supported yet in FreeCAD output"
            ));
        }
        if row.get("rails").is_some() || row.get("twist").is_some() {
            return Err(format!(
                "feature {name:?}: guided or twisted features are not supported yet in FreeCAD output"
            ));
        }
        if kind == "pattern" {
            let layout = row.get("pattern").ok_or("pattern has no layout")?;
            if layout.get("count2").is_some() {
                return Err(format!(
                    "feature {name:?}: two-direction patterns are not supported yet in FreeCAD output"
                ));
            }
            let count = layout
                .get("count1")
                .or_else(|| layout.get("count"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok());
            if !count.is_some_and(|n| (1..=10_000).contains(&n)) {
                return Err(format!(
                    "feature {name:?}: pattern count exceeds the macro limit"
                ));
            }
        }
        let row = &drawn(row);
        if bodies {
            let made = row
                .get("body_names")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if made > 1 {
                return Err(format!(
                    "feature {name:?}: one feature that makes several bodies is not supported yet in FreeCAD output"
                ));
            }
            code.push_str("rebuild_bodies(");
            code.push_str(&data(row).map_err(|error| error.to_string())?);
            code.push_str(", states, sketch_rows)\n");
        } else {
            code.push_str("tip = rebuild(");
            code.push_str(&data(row).map_err(|error| error.to_string())?);
            code.push_str(", body, objects, names, tip)\n");
        }
    }
    Ok(code)
}

// Only public scripting interfaces are used. API references are recorded in docs/freecad.md.
pub(crate) const PRELUDE: &str = r#"# -*- coding: utf-8 -*-
# Dutchman FreeCAD rebuild macro. Original geometry is embedded for recovery.
import FreeCAD as App
import Part
import Sketcher
import itertools
import json
import math
import os
import re
import tempfile
if App.GuiUp:
    import FreeCADGui as Gui
doc = App.newDocument('Dutchman')
parents = []

def visible(obj, shown):
    # The document property is saved and read without the GUI; the view follows it.
    obj.Visibility = shown
    if App.GuiUp:
        obj.ViewObject.Visibility = shown

def attach(obj):
    if parents:
        parents[-1].addObject(obj)

def container(label, rows):
    obj = doc.addObject('App::Part', 'Occurrence')
    obj.Label = label
    attach(obj)
    matrix = App.Matrix()
    for i in range(3):
        for j in range(4):
            setattr(matrix, 'A%d%d' % (i + 1, j + 1), rows[i][j])
    obj.Placement = App.Placement(matrix)
    return obj

def original_step(label, text):
    handle, path = tempfile.mkstemp(suffix='.step')
    try:
        with os.fdopen(handle, 'w', encoding='utf-8', newline='\n') as stream:
            stream.write(text)
        shape = Part.Shape()
        shape.read(path)
    finally:
        os.unlink(path)
    obj = doc.addObject('PartDesign::Body', 'OriginalBody')
    obj.Label = label + ' (original STEP)'
    attach(obj)
    base = obj.newObject('PartDesign::Feature', 'OriginalGeometry')
    base.Shape = shape
    doc.recompute()
    return obj

def compare_original(rebuilt, original):
    if len(rebuilt.Solids) != len(original.Solids):
        raise RuntimeError('Rebuilt solid count differs from original STEP')
    difference = rebuilt.cut(original)
    missing = original.cut(rebuilt)
    measure = 'Volume' if original.Solids else 'Area'
    tolerance = max(abs(getattr(original, measure)), 1.0) * 1e-7
    if abs(getattr(difference, measure)) + abs(getattr(missing, measure)) > tolerance:
        raise RuntimeError('Rebuilt geometry differs from original STEP')

def parameter_table(rows):
    obj = doc.addObject('App::FeaturePython', 'Parameters')
    attach(obj)
    for i, row in enumerate(rows):
        key = 'Parameter%d' % (i+1)
        obj.addProperty('App::PropertyString', key + 'Name', 'Parameters')
        setattr(obj, key + 'Name', row['name'])
        obj.addProperty('App::PropertyString', key + 'Expression', 'Parameters')
        setattr(obj, key + 'Expression', row.get('expression') or '')
        value = row.get('value') or {}
        scalar = value.get('value')
        if isinstance(scalar, (int, float)) and math.isfinite(scalar):
            obj.addProperty('App::PropertyFloat', key, 'Parameters')
            setattr(obj, key, scalar)

parameter_values = {}

def quantity(value):
    # Quantities come from the mapper, never from source expressions: numbers with units,
    # parameter names, abs(), and arithmetic. FreeCAD's quantity parser takes a single
    # quantity, so a parameter is its solved value and the arithmetic is done here.
    tokens = re.findall(r'[0-9.]+(?:[eE][+-]?[0-9]+)?\s*[^\W\d]*|[^\W\d]\w*|\S', str(value))[::-1]
    def take():
        return tokens.pop() if tokens else ''
    def factor():
        name = take()
        if name in parameter_values:
            return quantity(parameter_values[name])
        if name == '-':
            return -factor()
        if name == 'abs':
            return abs(factor())
        if name == '(':
            result = total()
            if take() != ')':
                raise RuntimeError('Dimension is not supported: ' + str(value))
            return result
        return App.Units.Quantity(name).Value
    def product():
        result = factor()
        while tokens and tokens[-1] in ('*', '/'):
            result = result * factor() if take() == '*' else result / factor()
        return result
    def total():
        result = product()
        while tokens and tokens[-1] in ('+', '-'):
            result = result + product() if take() == '+' else result - product()
        return result
    result = total()
    if tokens:
        raise RuntimeError('Dimension is not supported: ' + str(value))
    return result

def vector(value):
    return App.Vector(*value)

def plane(value):
    if value['type'] == 'origin':
        frames = {'XY': ([1,0,0], [0,1,0]), 'XZ': ([1,0,0], [0,0,-1]), 'YZ': ([0,1,0], [0,0,1])}
        x, y = map(vector, frames[value['name']])
        origin = App.Vector()
    elif value['type'] == 'offset':
        base = plane(value['base'])
        base.Base += base.Rotation.multVec(App.Vector(0,0,quantity(value['distance'])))
        return base
    else:
        frame = value['plane']
        x, y = vector(frame['x_dir']), vector(frame['y_dir'])
        origin = vector(frame['origin'])
    return App.Placement(origin, App.Rotation(x, y, x.cross(y), 'ZXY'))

def sketch(row, body):
    obj = body.newObject('Sketcher::SketchObject', 'Sketch')
    obj.Label = row['name']
    obj.Placement = plane(row['plane'])
    data = row['sketch']
    points = [App.Vector(*p['pos'], 0) for p in data['points']]
    endpoints = {0: (-1, 1)}
    shared = []
    def endpoint(point, location):
        if point in endpoints:
            shared.append((endpoints[point], location))
        else:
            endpoints[point] = location
    for i, curve in enumerate(data['curves']):
        kind = curve['type']
        if kind == 'line':
            geom = Part.LineSegment(points[curve['a']], points[curve['b']])
            endpoint(curve['a'], (i, 1))
            endpoint(curve['b'], (i, 2))
        elif kind in ('circle', 'arc'):
            center = points[curve['c']]
            if kind == 'circle':
                geom = Part.Circle(center, App.Vector(0,0,1), curve['r'])
            else:
                start, end = points[curve['a']], points[curve['b']]
                radius = (start-center).Length
                a = math.atan2(start.y-center.y, start.x-center.x)
                b = math.atan2(end.y-center.y, end.x-center.x)
                while b <= a:
                    b += 2 * math.pi
                geom = Part.ArcOfCircle(Part.Circle(center, App.Vector(0,0,1), radius), a, b)
                endpoint(curve['a'], (i, 1))
                endpoint(curve['b'], (i, 2))
            endpoint(curve['c'], (i, 3))
        elif kind == 'ellipse':
            center, major = points[curve['c']], points[curve['m']]
            delta = major-center
            minor = center + App.Vector(-delta.y, delta.x, 0).normalize() * curve['r']
            geom = Part.Ellipse(major, minor, center)
            endpoint(curve['c'], (i, 3))
        elif kind == 'spline':
            poles = [points[p] for p in curve['pts']]
            degree = curve['degree']
            spans = len(poles)-degree
            knots = [float(k) for k in range(spans+1)]
            mults = [degree+1] + [1]*(spans-1) + [degree+1]
            geom = Part.BSplineCurve()
            geom.buildFromPolesMultsKnots(poles, mults, knots, False, degree)
        else:
            raise RuntimeError('Sketch curve is not supported: ' + kind)
        obj.addGeometry(geom, curve.get('construction', False))
    for i, point in enumerate(points):
        if i not in endpoints:
            endpoints[i] = (obj.addGeometry(Part.Point(point), True), 1)
    for first, second in shared:
        obj.addConstraint(Sketcher.Constraint('Coincident', *first, *second))
    for constraint in data['constraints']:
        add_constraint(obj, constraint, endpoints)
    doc.recompute()
    return obj

def add_constraint(obj, c, points):
    kind = c['type']
    single = {'horizontal':'Horizontal', 'vertical':'Vertical'}
    pairs = {'parallel':'Parallel', 'perpendicular':'Perpendicular', 'tangent':'Tangent', 'equal':'Equal'}
    if kind in single:
        args = [single[kind], c['l']]
    elif kind in pairs:
        args = [pairs[kind], c['a'], c['b']]
    elif kind == 'coincident':
        args = ['Coincident', *points[c['p']], *points[c['q']]]
    elif kind == 'point_on_curve':
        args = ['PointOnObject', *points[c['p']], c['c']]
    elif kind == 'midpoint':
        args = ['Symmetric', c['l'], 1, c['l'], 2, *points[c['p']]]
    elif kind in ('radius', 'diameter'):
        args = [kind.title(), c['c'], c['value']]
    elif kind == 'length':
        args = ['Distance', c['l'], c['value']]
    elif kind in ('distance', 'distance_x', 'distance_y'):
        args = [{'distance':'Distance','distance_x':'DistanceX','distance_y':'DistanceY'}[kind], *points[c['p']], *points[c['q']], c['value']]
    elif kind == 'angle':
        args = ['Angle', c['a'], c['b'], c['value'] + (math.pi if c.get('flip') else 0)]
    elif kind == 'line_angle':
        args = ['Angle', c['l'], c['value']]
    elif kind == 'fix':
        geo, pos = points[c['p']]
        location = obj.getPoint(geo, pos)
        obj.addConstraint(Sketcher.Constraint('DistanceX', geo, pos, location.x))
        obj.addConstraint(Sketcher.Constraint('DistanceY', geo, pos, location.y))
        return
    elif kind == 'symmetric':
        args = ['Symmetric', *points[c['p']], *points[c['q']], c['l']]
    elif kind == 'concentric':
        args = ['Coincident', c['a'], 3, c['b'], 3]
    elif kind == 'collinear':
        obj.addConstraint(Sketcher.Constraint('Parallel', c['a'], c['b']))
        args = ['PointOnObject', c['a'], 1, c['b']]
    elif kind == 'point_line_distance':
        args = ['Distance', *points[c['p']], c['l'], c['value']]
    else:
        raise RuntimeError('Constraint is not supported: ' + kind)
    index = obj.addConstraint(Sketcher.Constraint(*args))
    if c.get('driven') and 'value' in c:
        obj.setDriving(index, False)

def crossing(source, curves):
    # Solid lines from corner to corner through the region the other curves bound (a center
    # rectangle's diagonals when the source does not mark them construction). FreeCAD cannot
    # pad a sketch they split, and the region taken whole is the same without them.
    solid = [i for i, c in enumerate(curves) if not c.get('construction')]
    degree = {}
    for i in solid:
        for key in ('a', 'b'):
            if key in curves[i]:
                degree[curves[i][key]] = degree.get(curves[i][key], 0) + 1
    candidates = [i for i in solid if curves[i]['type'] == 'line' and degree.get(curves[i]['a'], 0) >= 3 and degree.get(curves[i]['b'], 0) >= 3]
    if not candidates or len(candidates) > 10:
        return set()
    # The fewest such lines whose removal leaves only closed loops that enclose them all.
    for size in range(1, len(candidates) + 1):
        for removed in itertools.combinations(candidates, size):
            left = dict(degree)
            for i in removed:
                left[curves[i]['a']] -= 1
                left[curves[i]['b']] -= 1
            if any(n not in (0, 2) for n in left.values()):
                continue
            try:
                rest = [source.Geometry[i].toShape() for i in solid if i not in removed]
                wires = [Part.Wire(edges) for edges in Part.sortEdges(rest)]
                if not all(w.isClosed() for w in wires):
                    continue
                face = Part.makeFace(wires, 'Part::FaceMakerBullseye')
                lines = [source.Geometry[i] for i in removed]
                if all(face.isInside((l.StartPoint + l.EndPoint) * 0.5, 1e-6, False) for l in lines):
                    return set(removed)
            except Exception:
                continue
    return set()

def profile(row, body, objects):
    source = objects[row['sketch']]
    selection = row.get('profiles', {'type':'all'})
    offset = quantity(row.get('extent', {}).get('start_offset', '0 mm'))
    source_data = objects[('data', row['sketch'])]['sketch']['curves']
    dropped = crossing(source, source_data) if selection['type'] in ('all', 'curves') else set()
    if selection['type'] == 'all' and offset == 0 and not dropped:
        return source
    if selection['type'] == 'all':
        ids = None
    elif selection['type'] == 'curves':
        ids = set(curve for loop in selection['loops'] for curve in loop)
        if dropped:
            # Loops that split the region along those lines and between them take every
            # boundary curve: the region whole, without the lines.
            kept = set(c['id'] for i, c in enumerate(source_data) if not c.get('construction') and i not in dropped)
            lines = set(source_data[i]['id'] for i in dropped)
            if ids <= kept | lines and kept <= ids:
                ids = kept
    elif selection['type'] == 'whole_boundaries':
        ids = set(curve for region in selection['profiles'] for loop in [region['outer']] + region['holes'] for curve in loop)
    else:
        raise RuntimeError('Profile selection is not supported yet')
    selected = body.newObject('Sketcher::SketchObject', 'SelectedProfile')
    placement = source.Placement
    placement.Base += placement.Rotation.multVec(App.Vector(0,0,offset))
    selected.Placement = placement
    for i, curve in enumerate(source_data):
        if (ids is None and not curve.get('construction') and i not in dropped) or (ids is not None and curve['id'] in ids):
            selected.addGeometry(source.Geometry[i], False)
    doc.recompute()
    visible(selected, False)
    return selected

def axis(body, origin, direction):
    # A free datum line along its local Z; a sketch's H_Axis is only valid on the profile sketch.
    obj = body.newObject('PartDesign::Line', 'ReferenceAxis')
    obj.MapMode = 'Deactivated'
    obj.Placement = App.Placement(vector(origin), App.Rotation(App.Vector(0,0,1), vector(direction)))
    doc.recompute()
    visible(obj, False)
    return (obj, [''])

def revolve_axis(row, body, objects):
    line = row['axis']
    if line['type'] == 'line':
        return axis(body, line['origin'], line['dir'])
    # A line of the profile's own sketch, by its curve id.
    data = objects[('data', row['sketch'])]['sketch']
    curve = [c for c in data['curves'] if c['id'] == line['curve']][0]
    place = objects[row['sketch']].Placement
    start, end = [place.multVec(App.Vector(*data['points'][curve[key]]['pos'], 0)) for key in ('a', 'b')]
    return axis(body, start, end - start)

def toward_normal(selected, reference):
    # Whether a right-hand turn about the axis first moves the profile along its sketch normal.
    place = reference[0].Placement
    direction = place.Rotation.multVec(App.Vector(0,0,1))
    normal = selected.Placement.Rotation.multVec(App.Vector(0,0,1))
    middle = selected.Shape.BoundBox.Center
    return direction.cross(middle - place.Base).dot(normal) > 0

def rebuild(row, body, objects, names, tip):
    kind = row['type']
    op = row.get('operation', 'join')
    if kind == 'sketch':
        obj = sketch(row, body)
        objects[row['id']] = obj
        objects[('data', row['id'])] = row
        names[row['name']] = obj
        visible(obj, False)
        return tip
    helix = kind == 'coil' and 'sketch' in row
    if kind in ('extrude', 'revolve', 'loft', 'sweep') or helix:
        types = {'coil': ('AdditiveHelix','SubtractiveHelix'), 'extrude': ('Pad','Pocket'), 'revolve': ('Revolution','Groove'), 'loft': ('AdditiveLoft','SubtractiveLoft'), 'sweep': ('AdditivePipe','SubtractivePipe')}
        typename = types[kind][int(op == 'cut')]
        if kind == 'loft':
            sections = [profile(s, body, objects) for s in row['sections']]
            selected = sections[0]
        else:
            selected = profile(row, body, objects)
        if kind == 'revolve':
            reference = revolve_axis(row, body, objects)
        elif helix:
            reference = axis(body, row['base'], row['axis'])
        if tip:
            body.Tip = tip
        obj = body.newObject('PartDesign::' + typename, 'Feature')
        obj.Profile = selected
        if kind == 'loft':
            obj.Sections = sections[1:]
            obj.Ruled, obj.Closed = False, False
        if kind == 'extrude':
            extent = row['extent']
            cut = op == 'cut'
            symmetric = extent['direction'] == 'symmetric'
            two = 'distance2' in extent
            if extent.get('through_all'):
                # A Pad has no through-all end; up to the last face is the nearest.
                obj.Type = 'ThroughAll' if cut else 'UpToLast'
            else:
                obj.Type = 'Length'
                obj.Length = quantity(extent['distance'])
            if hasattr(obj, 'SideType'):
                obj.SideType = 'Symmetric' if symmetric else ('Two sides' if two else 'One side')
                if two:
                    obj.Type2 = 'Length'
            elif symmetric:
                obj.Midplane = True
            elif two:
                obj.Type = 'TwoLengths'
            if two:
                obj.Length2 = quantity(extent['distance2'])
            # The mapped direction is along the sketch normal; a Pocket cuts against it unless reversed.
            obj.Reversed = (extent['direction'] == 'negative') != cut
        elif kind == 'revolve':
            obj.ReferenceAxis = reference
            # A positive angle turns the profile toward its sketch normal, whichever way the axis runs.
            angle = quantity(row['angle'])
            obj.Angle = abs(angle)
            if abs(angle) < 360 and not row.get('symmetric'):
                obj.Reversed = (angle > 0) != toward_normal(selected, reference)
            if row.get('symmetric'):
                if hasattr(obj, 'SideType'):
                    obj.SideType = 'Symmetric'
                else:
                    obj.Midplane = True
        elif kind == 'sweep':
            path = objects[row['path_sketch']]
            curves = objects[('data', row['path_sketch'])]['sketch']['curves']
            indices = {c['id']: i+1 for i,c in enumerate(c for c in curves if not c.get('construction'))}
            edges = ['Edge%d' % indices[curve] for curve in row['path']]
            obj.Spine = (path, edges)
            obj.Transition = 0
        elif helix:
            turns, pitch = quantity(row['turns']), quantity(row['pitch'])
            if not (0 < turns <= 10000 and pitch > 0):
                raise RuntimeError('Helix exceeds the macro limit')
            # The sketch is the section where it stands: it gives the radius and the start angle.
            obj.ReferenceAxis = reference
            obj.Mode = 'pitch-turns-angle'
            obj.Pitch, obj.Turns, obj.Angle = pitch, turns, 0
            obj.LeftHanded = row['clockwise']
            obj.Reversed = False
    elif kind == 'pattern':
        layout = row['pattern']
        circular = layout['type'] == 'circular'
        reference = axis(body, layout['origin'], layout['axis']) if circular else axis(body, [0,0,0], layout['dir1'])
        if tip:
            body.Tip = tip
        obj = body.newObject('PartDesign::PolarPattern' if circular else 'PartDesign::LinearPattern', 'Pattern')
        obj.Originals = [names[name] for name in row['features']]
        if circular:
            obj.Axis = reference
            obj.Angle = quantity(layout['angle'])
            obj.Occurrences = int(layout['count'])
        else:
            obj.Direction = reference
            count = int(layout['count1'])
            obj.Length = quantity(layout['spacing1']) * (count-1)
            obj.Occurrences = count
    elif kind == 'hole':
        centers = body.newObject('Sketcher::SketchObject', 'HoleCenters')
        if 'points' in row:
            centers.Placement = objects[row['points']['sketch']].Placement
            points = objects[('data', row['points']['sketch'])]['sketch']['points']
            positions = [p['pos'] for p in points if p['id'] in row['points']['ids']]
        else:
            # One hole placed in space, on a plane of its own facing against the drilling.
            facing = App.Rotation(App.Vector(0,0,1), vector(row['direction']) * -1)
            centers.Placement = App.Placement(vector(row['position']), facing)
            positions = [[0, 0]]
        for at in positions:
            centers.addGeometry(Part.Circle(App.Vector(*at, 0), App.Vector(0,0,1), quantity(row['diameter'])/2), False)
        if tip:
            body.Tip = tip
        obj = body.newObject('PartDesign::Hole', 'Hole')
        obj.Profile = centers
        normal = centers.Placement.Rotation.multVec(App.Vector(0,0,1))
        alignment = normal.dot(vector(row['direction']))
        if abs(alignment) < 1 - 1e-9:
            raise RuntimeError('Oblique hole direction is not supported yet')
        obj.Reversed = alignment > 0
        obj.Diameter = quantity(row['diameter'])
        if 'depth' in row:
            obj.DepthType = 'Dimension'
            obj.Depth = quantity(row['depth'])
        else:
            obj.DepthType = 'ThroughAll'
        drilled = row['hole']['type'] == 'drilled'
        obj.DrillPoint = 'Angled' if drilled else 'Flat'
        if drilled:
            obj.DrillPointAngle = quantity(row['hole']['tip_angle'])
            if hasattr(obj, 'DrillForDepth'):
                obj.DrillForDepth = False
        visible(centers, False)
    elif kind == 'coil':
        turns, pitch = quantity(row['turns']), quantity(row['pitch'])
        if not (0 < turns <= 10000 and pitch > 0):
            raise RuntimeError('Coil exceeds the macro limit')
        radius = quantity(row['diameter']) / 2
        size = quantity(row['section_size'])
        offset = row.get('position', 0) * size / 2
        path = Part.makeHelix(pitch, pitch * turns, radius, 0, row.get('clockwise', False))
        center = App.Vector(radius + offset, 0, 0)
        if row['section'] == 'circular':
            wire = Part.Wire([Part.makeCircle(size / 2, center, App.Vector(0,1,0))])
        else:
            corners = [center + App.Vector(x * size / 2, 0, z * size / 2) for x,z in [(-1,-1),(1,-1),(1,1),(-1,1),(-1,-1)]]
            wire = Part.Wire(Part.makePolygon(corners).Edges)
        shape = Part.Wire(path.Edges).makePipeShell([wire], True, True)
        shape.rotate(App.Vector(), App.Vector(0,0,1), quantity(row.get('start_angle', '0 deg')))
        shape.translate(vector(row['base']))
        if tip and op != 'new_body':
            shape = tip.Shape.cut(shape) if op == 'cut' else tip.Shape.fuse(shape)
        obj = body.newObject('PartDesign::Feature', 'Coil')
        obj.Shape = shape
        for key, prop in [('turns','Turns'), ('pitch','Pitch'), ('diameter','Diameter'), ('section_size','SectionSize')]:
            obj.addProperty('App::PropertyFloat', prop, 'Coil')
            setattr(obj, prop, quantity(row[key]))
    elif kind in ('sphere', 'torus'):
        prefix = 'Subtractive' if op == 'cut' else 'Additive'
        obj = body.newObject('PartDesign::' + prefix + kind.title(), 'Primitive')
        obj.Placement = App.Placement(vector(row['center']), App.Rotation())
        if kind == 'sphere':
            obj.Radius = quantity(row['radius'])
        else:
            obj.Radius1, obj.Radius2 = quantity(row['major']), quantity(row['minor'])
    else:
        raise RuntimeError('Feature is not supported: ' + kind)
    obj.Label = row['name']
    doc.recompute()
    if 'Invalid' in obj.State or obj.Shape.isNull() or not obj.Shape.isValid():
        raise RuntimeError('Feature failed: ' + row['name'])
    if tip:
        visible(tip, False)
    visible(obj, True)
    body.Tip = obj
    objects[row['id']] = obj
    names[row['name']] = obj
    return obj

"#;

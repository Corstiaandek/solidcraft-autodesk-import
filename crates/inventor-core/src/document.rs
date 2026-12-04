//! Writer 2: a SolidCraft design document (`solidcraft/77`), the plain JSON SolidCraft opens as
//! a design. Only what the model says is written: names of edges and faces, parameter names of
//! feature inputs, body names and id counters are SolidCraft's to derive when it opens the file.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::geom::{cross, dot, mul, sub, unit, vec3, V2, V3};
use crate::model::*;

pub use autodesk_core::design::{body_only, component as component_object, FORMAT};
use autodesk_core::design;
/// How close (mm) a new point must land to an existing one to be joined to it.
const CONNECT_TOLERANCE: f64 = 1e-6;
/// Half the length (mm) SolidCraft gives an origin axis projected into a sketch.
const AXIS_HALF: f64 = 100.0;
/// The unfold factor of a sheet rule: the one SolidCraft 0.54.1 gives a rule made with
/// `sheet.manage_rules` without one. The design document requires the field (a rule without
/// it does not open: "missing field `k_factor`"); the file's own factor is not read.
const SHEET_K_FACTOR: &str = "0.44";

/// A document and what could not be said in it.
pub struct Document {
    pub json: Value,
    /// Losses of this writer alone, to go after the part's own.
    pub losses: Vec<Loss>,
}

/// One sketch while its tables are filled.
#[derive(Default)]
struct Tables {
    points: Vec<Value>,
    positions: Vec<V2>,
    point_index: HashMap<String, usize>,
    curves: Vec<Value>,
    curve_index: HashMap<String, usize>,
    /// curve index -> (start point, end point) of lines
    line_ends: HashMap<usize, (usize, usize)>,
    constraints: Vec<Value>,
    links: Vec<Value>,
    linked_points: usize,
    /// curve indices of projected edges: which way such a line runs is SolidCraft's to decide
    edge_lines: Vec<usize>,
    /// point indices of the ends of projected edges
    edge_points: Vec<usize>,
}

impl Tables {
    fn new() -> Self {
        let mut t = Tables::default();
        t.add_point("origin", [0.0, 0.0], true, None);
        t
    }

    fn add_point(&mut self, id: &str, at: V2, fixed: bool, link: Option<&str>) -> usize {
        let mut p = object(json!({ "id": id, "pos": at, "fixed": fixed }));
        if let Some(link) = link {
            p.insert("link".into(), json!(link));
        }
        self.points.push(Value::Object(p));
        self.positions.push(at);
        self.point_index
            .insert(id.to_string(), self.points.len() - 1);
        self.points.len() - 1
    }

    /// The point a place names, or a new point `id` at the position.
    fn place(&mut self, place: &Place, id: String, at: V2) -> usize {
        match place {
            Place::Id(existing) => match self.point_index.get(existing) {
                Some(&i) => i,
                None => self.add_point(existing, at, false, None),
            },
            Place::At(_) => self.add_point(&id, at, false, None),
        }
    }

    fn add_curve(
        &mut self,
        id: &str,
        kind: Value,
        construction: bool,
        link: Option<&str>,
    ) -> usize {
        let mut c = object(kind);
        c.insert("id".into(), json!(id));
        c.insert("construction".into(), json!(construction));
        if let Some(link) = link {
            c.insert("link".into(), json!(link));
        }
        self.curves.push(Value::Object(c));
        self.curve_index
            .insert(id.to_string(), self.curves.len() - 1);
        self.curves.len() - 1
    }

    fn add_constraint(&mut self, kind: Value, parameter: Option<&str>) {
        let mut c = object(kind);
        c.insert(
            "id".into(),
            json!(format!("k{}", self.constraints.len() + 1)),
        );
        if let Some(p) = parameter {
            c.insert("param".into(), json!(p));
        }
        self.constraints.push(Value::Object(c));
    }

    /// What SolidCraft's drawing commands do by default, and the script relies on: a new point
    /// (index `first` on) that lands exactly on an existing point, the origin too, is made
    /// coincident with it. The ends of a projected edge are left out: where they are is only
    /// known once SolidCraft has found the edge.
    fn connect(&mut self, first: usize) {
        for q in first..self.points.len() {
            let at = self.positions[q];
            // (the two differences first: nearly every point is far away, and a root and a
            // search of the edge points for each of them is most of a large sketch)
            let near = |o: usize| {
                let (dx, dy) = (self.positions[o][0] - at[0], self.positions[o][1] - at[1]);
                dx.abs() < 2.0 * CONNECT_TOLERANCE
                    && dy.abs() < 2.0 * CONNECT_TOLERANCE
                    && dx.hypot(dy) < CONNECT_TOLERANCE
            };
            let hit = (0..first).find(|&o| near(o) && !self.edge_points.contains(&o));
            if let Some(o) = hit {
                self.add_constraint(json!({ "type": "coincident", "p": o, "q": q }), None);
            }
        }
    }

    fn direction(&self, line: usize) -> Option<V2> {
        let &(a, b) = self.line_ends.get(&line)?;
        Some([
            self.positions[b][0] - self.positions[a][0],
            self.positions[b][1] - self.positions[a][1],
        ])
    }
}

/// The `body` of a projected edge's link: its name when it is known, else "" (SolidCraft
/// then takes the body nearest the point).
fn body_of(body: &Option<String>) -> &str {
    body.as_deref().unwrap_or("")
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn plane(origin: V3, x: V3, y: V3) -> Value {
    json!({ "origin": vec3(origin), "x_dir": vec3(x), "y_dir": vec3(y) })
}

/// The plane through `origin` with this normal, with the in-plane axes SolidCraft itself picks
/// for a plane given that way: world X for a horizontal plane, else the horizontal direction.
fn plane_from_normal(origin: V3, normal: V3) -> Option<Value> {
    let n = unit(normal)?;
    let z = [0.0, 0.0, 1.0];
    let candidate = if dot(n, z).abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        cross(z, n)
    };
    let x = unit(sub(candidate, mul(n, dot(candidate, n))))?;
    Some(plane(origin, x, cross(n, x)))
}

fn wrap(angle: f64) -> f64 {
    let pi = std::f64::consts::PI;
    (angle + pi).rem_euclid(2.0 * pi) - pi
}

/// The constraint as the document says it, or `None` when its entities are not ones the
/// document's kind for it takes.
fn constraint(t: &mut Tables, c: &Constraint) -> Option<()> {
    let point = |t: &Tables, id: &str| t.point_index.get(id).copied();
    let curve = |t: &Tables, id: &str| t.curve_index.get(id).copied();
    let curves = |t: &Tables, kind: &str, a: &str, b: &str| {
        Some(json!({ "type": kind, "a": curve(t, a)?, "b": curve(t, b)? }))
    };
    let (kind, parameter) = match c {
        // the document mirrors points
        Constraint::SymmetricCurves { line, points, .. } => {
            let l = curve(t, line)?;
            let pairs: Option<Vec<(usize, usize)>> = points
                .iter()
                .map(|(a, b)| Some((point(t, a)?, point(t, b)?)))
                .collect();
            for (p, q) in pairs? {
                t.add_constraint(json!({ "type": "symmetric", "p": p, "q": q, "l": l }), None);
            }
            return Some(());
        }
        Constraint::Coincident { a, b } => match (point(t, a), point(t, b)) {
            (Some(p), Some(q)) => (json!({ "type": "coincident", "p": p, "q": q }), None),
            (Some(p), None) => (
                json!({ "type": "point_on_curve", "p": p, "c": curve(t, b)? }),
                None,
            ),
            (None, Some(p)) => (
                json!({ "type": "point_on_curve", "p": p, "c": curve(t, a)? }),
                None,
            ),
            _ => return None,
        },
        Constraint::LineDirection { line, vertical } => (
            json!({ "type": if *vertical { "vertical" } else { "horizontal" }, "l": curve(t, line)? }),
            None,
        ),
        Constraint::PointsAligned { a, b, vertical } => (
            json!({ "type": if *vertical { "vertical_points" } else { "horizontal_points" }, "p": point(t, a)?, "q": point(t, b)? }),
            None,
        ),
        Constraint::Parallel { a, b } => (curves(t, "parallel", a, b)?, None),
        Constraint::Perpendicular { a, b } => (curves(t, "perpendicular", a, b)?, None),
        Constraint::Equal { a, b } => (curves(t, "equal", a, b)?, None),
        Constraint::Tangent { a, b } => (curves(t, "tangent", a, b)?, None),
        Constraint::Concentric { a, b } => (curves(t, "concentric", a, b)?, None),
        Constraint::Symmetric { a, b, line } => (
            json!({ "type": "symmetric", "p": point(t, a)?, "q": point(t, b)?, "l": curve(t, line)? }),
            None,
        ),
        Constraint::Midpoint { point: p, line } => (
            json!({ "type": "midpoint", "p": point(t, p)?, "l": curve(t, line)? }),
            None,
        ),
        Constraint::Dimension {
            entities,
            measure,
            parameter,
            value,
        } => {
            let size = value.abs();
            let first = entities.first()?;
            let kind = match measure {
                Some(Measure::Distance) => {
                    json!({ "type": "distance", "p": point(t, first)?, "q": point(t, entities.get(1)?)?, "value": size })
                }
                Some(Measure::Horizontal) => {
                    json!({ "type": "distance_x", "p": point(t, first)?, "q": point(t, entities.get(1)?)?, "value": size })
                }
                Some(Measure::Vertical) => {
                    json!({ "type": "distance_y", "p": point(t, first)?, "q": point(t, entities.get(1)?)?, "value": size })
                }
                Some(Measure::Diameter) => {
                    json!({ "type": "diameter", "c": curve(t, first)?, "value": size })
                }
                Some(Measure::Radius) => {
                    json!({ "type": "radius", "c": curve(t, first)?, "value": size })
                }
                Some(Measure::Angle) => {
                    // SolidCraft's angle runs counter-clockwise from line a to line b, or to b
                    // reversed with `flip`: of the four ways to say it, the one the lines satisfy
                    let (a, b) = (curve(t, first)?, curve(t, entities.get(1)?)?);
                    if t.edge_lines.contains(&a) || t.edge_lines.contains(&b) {
                        return None;
                    }
                    let (da, db) = (t.direction(a)?, t.direction(b)?);
                    let between =
                        (da[0] * db[1] - da[1] * db[0]).atan2(da[0] * db[0] + da[1] * db[1]);
                    let pi = std::f64::consts::PI;
                    let ways = [
                        (a, b, false, between - size),
                        (a, b, true, between - size - pi),
                        (b, a, false, -between - size),
                        (b, a, true, -between - size - pi),
                    ];
                    let (a, b, flip, _) = ways
                        .into_iter()
                        .min_by(|x, y| wrap(x.3).abs().total_cmp(&wrap(y.3).abs()))?;
                    let mut kind =
                        object(json!({ "type": "angle", "a": a, "b": b, "value": size }));
                    if flip {
                        kind.insert("flip".into(), json!(true));
                    }
                    Value::Object(kind)
                }
                None => {
                    let second = entities.get(1)?;
                    // a point and a line; of two (parallel) lines the first gives its start point
                    let (p, l) = match (point(t, first), point(t, second)) {
                        (Some(p), None) => (p, curve(t, second)?),
                        (None, Some(p)) => (p, curve(t, first)?),
                        (None, None) => (t.line_ends.get(&curve(t, first)?)?.0, curve(t, second)?),
                        _ => return None,
                    };
                    t.line_ends.get(&l)?;
                    json!({ "type": "point_line_distance", "p": p, "l": l, "value": size })
                }
            };
            (kind, Some(parameter.as_str()))
        }
    };
    t.add_constraint(kind, parameter);
    Some(())
}

fn sketch(s: &Sketch, sketches: &HashMap<&str, u64>, losses: &mut Vec<Loss>) -> (Value, Value) {
    let mut t = Tables::new();
    for item in &s.items {
        let first = t.points.len();
        match item {
            Item::Line {
                id,
                a,
                b,
                ends,
                construction,
            } => {
                let pa = t.place(a, format!("{id}.start"), ends[0]);
                let pb = t.place(b, format!("{id}.end"), ends[1]);
                let c = t.add_curve(
                    id,
                    json!({ "type": "line", "a": pa, "b": pb }),
                    *construction,
                    None,
                );
                t.line_ends.insert(c, (pa, pb));
            }
            Item::Projection {
                id,
                source,
                ends,
                construction,
                body,
            } => {
                let link = format!("j{}", t.links.len() + 1);
                let (source, ends) = match source {
                    // as SolidCraft lays an origin axis into a sketch: 100 mm either way from
                    // where the origin falls, along the axis as the sketch sees it
                    ProjectionSource::Axis(name) => {
                        let axis = [
                            (*name == "X") as u8 as f64,
                            (*name == "Y") as u8 as f64,
                            (*name == "Z") as u8 as f64,
                        ];
                        let o = s.frame.local([0.0; 3]);
                        let d = [dot(axis, s.frame.x), dot(axis, s.frame.y)];
                        let len = d[0].hypot(d[1]);
                        let ends = if len > 1e-9 {
                            let u = [d[0] / len * AXIS_HALF, d[1] / len * AXIS_HALF];
                            [[o[0] - u[0], o[1] - u[1]], [o[0] + u[0], o[1] + u[1]]]
                        } else {
                            *ends
                        };
                        (json!({ "type": "axis", "name": name }), ends)
                    }
                    // without a body named SolidCraft takes the body nearest the point
                    ProjectionSource::Edge(at) => {
                        t.edge_lines.push(t.curves.len());
                        (
                            json!({ "type": "edge", "body": body_of(body), "at": at }),
                            *ends,
                        )
                    }
                };
                t.links
                    .push(json!({ "id": link, "kind": "project", "source": source }));
                let end = |t: &mut Tables, at: V2| {
                    t.linked_points += 1;
                    let id = format!("p{}", t.linked_points);
                    t.add_point(&id, at, true, Some(&link))
                };
                let (pa, pb) = (end(&mut t, ends[0]), end(&mut t, ends[1]));
                if t.edge_lines.contains(&t.curves.len()) {
                    t.edge_points.extend([pa, pb]);
                }
                let c = t.add_curve(
                    id,
                    json!({ "type": "line", "a": pa, "b": pb }),
                    *construction,
                    Some(&link),
                );
                t.line_ends.insert(c, (pa, pb));
            }
            Item::Point { id, at } => {
                t.add_point(id, *at, false, None);
            }
            Item::Circle {
                id,
                center,
                center_at,
                radius,
                construction,
            } => {
                let c = t.place(center, format!("{id}.center"), *center_at);
                t.add_curve(
                    id,
                    json!({ "type": "circle", "c": c, "r": radius }),
                    *construction,
                    None,
                );
            }
            Item::Arc {
                id,
                center,
                start,
                end,
                center_at,
                start_at,
                end_at,
                clockwise,
                construction,
            } => {
                let c = t.place(center, format!("{id}.center"), *center_at);
                let a = t.place(start, format!("{id}.start"), *start_at);
                let b = t.place(end, format!("{id}.end"), *end_at);
                // stored counter-clockwise; `reversed` keeps start and end as drawn
                let kind = if *clockwise {
                    json!({ "type": "arc", "c": c, "a": b, "b": a, "reversed": true })
                } else {
                    json!({ "type": "arc", "c": c, "a": a, "b": b })
                };
                t.add_curve(id, kind, *construction, None);
            }
            Item::ProjectedArc {
                id,
                source,
                center_at,
                start_at,
                end_at,
                construction,
                body,
            } => {
                let link = format!("j{}", t.links.len() + 1);
                let source = match source {
                    ArcSource::Sketch { sketch, curve } => {
                        json!({ "type": "sketch_curve", "sketch": sketches.get(sketch.as_str()).copied().unwrap_or(0), "curve": curve })
                    }
                    ArcSource::Edge(at) => {
                        json!({ "type": "edge", "body": body_of(body), "at": at })
                    }
                };
                t.links
                    .push(json!({ "id": link, "kind": "project", "source": source }));
                let end = |t: &mut Tables, at: V2| {
                    t.linked_points += 1;
                    let id = format!("p{}", t.linked_points);
                    t.add_point(&id, at, true, Some(&link))
                };
                let (c, a, b) = (
                    end(&mut t, *center_at),
                    end(&mut t, *start_at),
                    end(&mut t, *end_at),
                );
                t.add_curve(
                    id,
                    json!({ "type": "arc", "c": c, "a": a, "b": b }),
                    *construction,
                    Some(&link),
                );
            }
            Item::ProjectedCircle {
                id,
                at,
                center_at,
                radius,
                construction,
                body,
            } => {
                let link = format!("j{}", t.links.len() + 1);
                t.links.push(json!({ "id": link, "kind": "project", "source": { "type": "edge", "body": body_of(body), "at": at } }));
                t.linked_points += 1;
                let c = t.add_point(
                    &format!("p{}", t.linked_points),
                    *center_at,
                    true,
                    Some(&link),
                );
                t.add_curve(
                    id,
                    json!({ "type": "circle", "c": c, "r": radius }),
                    *construction,
                    Some(&link),
                );
            }
            Item::Ellipse {
                id,
                center_at,
                major_at,
                minor_radius,
                construction,
            } => {
                let end = |t: &mut Tables, at: V2| {
                    t.linked_points += 1;
                    let id = format!("p{}", t.linked_points);
                    t.add_point(&id, at, false, None)
                };
                let (c, m) = (end(&mut t, *center_at), end(&mut t, *major_at));
                t.add_curve(
                    id,
                    json!({ "type": "ellipse", "c": c, "m": m, "r": minor_radius }),
                    *construction,
                    None,
                );
            }
            Item::Spline {
                id,
                degree,
                knots,
                weights,
                points,
                construction,
            } => {
                let pts: Vec<usize> = points
                    .iter()
                    .map(|(place, at)| match place {
                        Place::Id(existing) if t.point_index.contains_key(existing) => {
                            t.point_index[existing]
                        }
                        Place::Id(existing) => t.add_point(existing, *at, false, None),
                        Place::At(_) => {
                            t.linked_points += 1;
                            let id = format!("p{}", t.linked_points);
                            t.add_point(&id, *at, false, None)
                        }
                    })
                    .collect();
                let mut nurbs = object(json!({ "knots": knots }));
                if !weights.is_empty() {
                    nurbs.insert("weights".into(), json!(weights));
                }
                t.add_curve(
                    id,
                    json!({ "type": "spline", "control": true, "degree": degree, "nurbs": nurbs, "pts": pts }),
                    *construction,
                    None,
                );
            }
            Item::Fix { curve } => {
                if let Some(Value::Object(c)) = t.curve_index.get(curve).map(|&i| &mut t.curves[i])
                {
                    c.insert("fixed".into(), json!(true));
                }
            }
            Item::Constraint(c) => {
                if constraint(&mut t, c).is_none() {
                    let what = match c {
                        Constraint::Dimension { parameter, .. } => format!("dimension {parameter}"),
                        _ => "a constraint".to_string(),
                    };
                    losses.push(Loss {
                        severity: "dropped",
                        subject: s.name.clone(),
                        message: format!("{what} in sketch {} joins entities in a way the design document cannot say", s.name),
                        code: "constraint-kind",
                    });
                }
            }
        }
        if !matches!(
            item,
            Item::Projection { .. } | Item::ProjectedArc { .. } | Item::ProjectedCircle { .. }
        ) {
            t.connect(first);
        }
    }
    let f = &s.frame;
    let frame = plane(f.origin, f.x, f.y);
    let place = match &s.plane {
        SketchPlane::Origin(name) => json!({ "type": "origin", "name": name }),
        SketchPlane::Face(at) => json!({ "type": "face", "plane": frame, "at": at }),
        SketchPlane::Free => json!({ "type": "custom", "plane": frame }),
    };
    let mut tables =
        object(json!({ "points": t.points, "curves": t.curves, "constraints": t.constraints }));
    if !t.links.is_empty() {
        tables.insert("links".into(), Value::Array(t.links));
    }
    if !s.wires.is_empty() {
        tables.insert("view".into(), json!({ "three_d": true }));
        tables.insert("wires".into(), Value::Array(wires(&s.wires)));
    }
    (place, Value::Object(tables))
}

/// The curves and points of a 3D sketch as SolidCraft keeps them: `w1`, `w2`, ... for the
/// curves, `q1`, ... for the points; `fit` the points a curve is drawn through, `pts` those
/// it is shown by (for an arc enough to follow it; `sketch.arc3d` keeps as many).
fn wires(wires: &[Wire]) -> Vec<Value> {
    let v = |p: &V3| vec3(*p);
    let (mut curves, mut points) = (0, 0);
    wires
        .iter()
        .map(|w| match w {
            Wire::Line { a, b } => {
                curves += 1;
                json!({ "id": format!("w{curves}"), "fit": [v(a), v(b)], "pts": [v(a), v(b)], "space": "component" })
            }
            Wire::Arc { start, through, end, centre, normal, radius } => {
                curves += 1;
                let shown: Vec<V3> = crate::sketch3d::arc_points(w).iter().map(v).collect();
                json!({
                    "id": format!("w{curves}"),
                    "arc": { "center": v(centre), "start": v(start), "end": v(end), "normal": v(normal), "radius": crate::geom::num(*radius) },
                    "fit": [v(start), v(through), v(end)],
                    "pts": shown,
                    "space": "component",
                })
            }
            Wire::Point(p) => {
                points += 1;
                json!({ "id": format!("q{points}"), "fit": [v(p)], "pts": [v(p)], "space": "component" })
            }
        })
        .collect()
}

fn unit_of(quantity: Quantity) -> &'static str {
    match quantity {
        Quantity::Length => "mm",
        Quantity::Angle => "deg",
        Quantity::Number => "",
    }
}

/// The design document for the part, named `name`.
pub fn write(part: &Part, name: &str) -> Document {
    write_from(part, name, 0)
}

/// As [`write`], the features numbered from `base + 1` on (a part inside an assembly, whose
/// features share the design's ids with those of the other parts: [`rebase`] moves the
/// features of a document written before to the same numbers).
pub fn write_from(part: &Part, name: &str, base: u64) -> Document {
    let mut losses = Vec::new();
    // a parameter that is another one's value has that one's unit
    let mut units: HashMap<&str, &'static str> = HashMap::new();
    let mut params = Vec::new();
    for p in &part.parameters {
        let unit = if p.literal {
            unit_of(p.quantity)
        } else {
            units
                .get(p.expression.as_str())
                .copied()
                .unwrap_or(unit_of(p.quantity))
        };
        units.insert(&p.name, unit);
        params.push(json!({ "name": p.name, "expr": p.expression, "unit": unit }));
    }

    // Sheet rules live under the design's `sheet`, not as timeline features.
    let mut sheet_rules: Vec<Value> = Vec::new();
    let mut sheet_active: Option<String> = None;
    for step in &part.steps {
        if let Step::SheetRule(r) = step {
            sheet_rules.push(json!({
                "name": r.name,
                "thickness": r.thickness,
                "k_factor": SHEET_K_FACTOR,
                "bend_radius": r.bend_radius,
            }));
            sheet_active = Some(r.name.clone());
        }
    }

    let mut features = Vec::new();
    let mut ids: HashMap<&str, u64> = HashMap::new();
    for (i, step) in part.steps.iter().enumerate() {
        let id = base + i as u64 + 1;
        let (name, mut feature) = match step {
            Step::SheetRule(_) => continue,
            Step::Sketch(s) => {
                let (plane, tables) = sketch(s, &ids, &mut losses);
                (
                    &s.name,
                    object(json!({ "type": "sketch", "plane": plane, "sketch": tables })),
                )
            }
            Step::Extrude(e) => {
                let mut extent = object(json!({
                    "distance": e.distance.as_deref().unwrap_or("0"),
                    "convention": "total_distance",
                    "direction": match e.direction {
                        Direction::Positive => "positive",
                        Direction::Negative => "negative",
                        Direction::Symmetric => "symmetric",
                    },
                }));
                match (&e.distance, &e.to) {
                    (Some(_), _) => {}
                    (None, Some(p)) => {
                        extent.insert("to".into(), json!(p));
                    }
                    (None, None) => {
                        extent.insert("through_all".into(), json!(true));
                    }
                }
                if let Some(d) = &e.distance2 {
                    extent.insert("distance2".into(), json!(d));
                }
                if let Some(p) = &e.from {
                    extent.insert("from".into(), json!(p));
                }
                if let Some(taper) = &e.taper {
                    extent.insert("taper".into(), json!(taper));
                }
                let operation = match e.operation {
                    Operation::New => "new_body",
                    Operation::Cut => "cut",
                    Operation::Join => "join",
                    Operation::Intersect => "intersect",
                };
                let feature = json!({
                    "type": "extrude",
                    "sketch": ids.get(e.sketch.as_str()).copied().unwrap_or(0),
                    "profiles": { "type": "points", "points": e.profiles },
                    "extent": extent,
                    "operation": operation,
                });
                (&e.name, object(feature))
            }
            Step::Revolve(r) => {
                let operation = match r.operation {
                    Operation::New => "new_body",
                    Operation::Cut => "cut",
                    Operation::Join => "join",
                    Operation::Intersect => "intersect",
                };
                let axis = match &r.axis {
                    RevolveAxis::SketchLine(id) => json!({ "type": "sketch_line", "curve": id }),
                    RevolveAxis::World(name) => json!({ "type": "world", "axis": name }),
                    RevolveAxis::Free { origin, direction } => {
                        json!({ "type": "line", "origin": vec3(*origin), "dir": vec3(*direction) })
                    }
                };
                let angle = match (&r.angle, r.direction) {
                    (None, _) => "360 deg".to_string(),
                    (Some(angle), Direction::Negative) => format!("-{angle}"),
                    (Some(angle), _) => angle.clone(),
                };
                let mut feature = object(json!({
                    "type": "revolve",
                    "sketch": ids.get(r.sketch.as_str()).copied().unwrap_or(0),
                    "profiles": { "type": "points", "points": r.profiles },
                    "axis": axis,
                    "angle": angle,
                    "convention": "sketch_normal",
                    "operation": operation,
                }));
                if r.angle.is_some() && r.direction == Direction::Symmetric {
                    feature.insert("symmetric".into(), json!(true));
                }
                (&r.name, feature)
            }
            Step::Import(i) => (
                &i.name,
                object(json!({ "type": "import", "file": i.file, "step": i.step })),
            ),
            Step::Fillet(f) => {
                let mut feature =
                    object(json!({ "type": "fillet", "edges": f.edges, "radius": f.radius }));
                if !f.tangent_chain {
                    feature.insert("tangent_chain".into(), json!(false));
                }
                (&f.name, feature)
            }
            Step::Sweep(s) => {
                let operation = match s.operation {
                    Operation::New => "new_body",
                    Operation::Cut => "cut",
                    Operation::Join => "join",
                    Operation::Intersect => "intersect",
                };
                let feature = object(json!({
                    "type": "sweep",
                    "sketch": ids.get(s.sketch.as_str()).copied().unwrap_or(0),
                    "profiles": { "type": "points", "points": s.profiles },
                    "path_sketch": ids.get(s.path_sketch.as_str()).copied().unwrap_or(0),
                    "path": s.path,
                    "operation": operation,
                }));
                (&s.name, feature)
            }
            Step::Loft(l) => {
                let operation = match l.operation {
                    Operation::New => "new_body",
                    Operation::Cut => "cut",
                    Operation::Join => "join",
                    Operation::Intersect => "intersect",
                };
                let sections: Vec<Value> = l
                    .sections
                    .iter()
                    .map(|s| {
                        json!({
                            "sketch": ids.get(s.sketch.as_str()).copied().unwrap_or(0),
                            "profiles": { "type": "points", "points": s.profiles },
                        })
                    })
                    .collect();
                (
                    &l.name,
                    object(json!({ "type": "loft", "sections": sections, "operation": operation })),
                )
            }
            Step::Split(s) => {
                let plane = plane_from_normal(s.origin, s.normal)
                    .map(|p| json!({ "type": "custom", "plane": p }));
                (
                    &s.name,
                    object(
                        json!({ "type": "split", "body": s.body, "body_names": [s.piece], "plane": plane }),
                    ),
                )
            }
            Step::Remove(r) => (
                &r.name,
                object(json!({ "type": "remove", "bodies": r.bodies })),
            ),
            Step::SheetBase(f) => {
                let mut feature = object(json!({ "type": "sheet_base" }));
                if let Some(sketch) = &f.sketch {
                    feature.insert(
                        "sketch".into(),
                        json!(ids.get(sketch.as_str()).copied().unwrap_or(0)),
                    );
                }
                if !f.profiles.is_empty() {
                    feature.insert(
                        "profiles".into(),
                        json!({ "type": "points", "points": f.profiles }),
                    );
                }
                if f.flip {
                    feature.insert("flip".into(), json!(true));
                }
                if let Some(rule) = sheet_active.as_ref() {
                    feature.insert("rule".into(), json!(rule));
                }
                (&f.name, feature)
            }
            Step::Shell(s) => {
                let mut feature =
                    object(json!({ "type": "shell", "faces": s.faces, "thickness": s.thickness }));
                if s.outside {
                    feature.insert("direction".into(), json!("outside"));
                }
                (&s.name, feature)
            }
            Step::Chamfer(c) => {
                let mut feature =
                    object(json!({ "type": "chamfer", "edges": c.edges, "distance": c.distance }));
                if let Some(d) = &c.distance2 {
                    feature.insert("distance2".into(), json!(d));
                }
                if let Some(a) = &c.angle {
                    feature.insert("angle".into(), json!(a));
                }
                if c.flip {
                    feature.insert("flip".into(), json!(true));
                }
                (&c.name, feature)
            }
            Step::Mirror(m) => {
                let plane = match &m.plane {
                    MirrorPlane::Origin(name) => Some(json!({ "type": "origin", "name": name })),
                    MirrorPlane::Free { origin, normal } => plane_from_normal(*origin, *normal)
                        .map(|p| json!({ "type": "custom", "plane": p })),
                };
                let sources: Vec<u64> = m
                    .features
                    .iter()
                    .filter_map(|f| ids.get(f.as_str()).copied())
                    .collect();
                (
                    &m.name,
                    object(json!({ "type": "mirror", "features": sources, "plane": plane })),
                )
            }
            Step::Hole(h) => {
                let form: Map<String, Value> = crate::script::hole_form(h)
                    .into_iter()
                    .map(|(key, value)| (key.to_string(), json!(value)))
                    .collect();
                let mut feature = object(json!({
                    "type": "hole",
                    "position": h.position,
                    "direction": h.direction,
                    "diameter": h.diameter,
                    "hole": form,
                }));
                match &h.end {
                    HoleEnd::Through => {}
                    HoleEnd::Depth(d) => {
                        feature.insert("depth".into(), json!(d));
                    }
                    HoleEnd::To(p) => {
                        feature.insert("to".into(), json!(p));
                    }
                }
                if let Some((sketch, centres)) = &h.points {
                    let mut points = object(json!({
                        "ids": centres,
                        "sketch": ids.get(sketch.as_str()).copied().unwrap_or(0),
                    }));
                    if h.single {
                        points.insert("single".into(), json!(true));
                    }
                    feature.insert("points".into(), Value::Object(points));
                }
                (&h.name, feature)
            }
            Step::Pattern(p) => {
                let sources: Vec<u64> = p
                    .features
                    .iter()
                    .filter_map(|f| ids.get(f.as_str()).copied())
                    .collect();
                let pattern = match &p.kind {
                    PatternKind::Rectangular { first, second } => {
                        let mut o = object(
                            json!({ "type": "rectangular", "dir1": first.direction, "count1": first.count, "spacing1": first.spacing }),
                        );
                        if let Some(row) = second {
                            o.insert("dir2".into(), json!(row.direction));
                            o.insert("count2".into(), json!(row.count));
                            o.insert("spacing2".into(), json!(row.spacing));
                        }
                        o
                    }
                    PatternKind::Circular {
                        origin,
                        direction,
                        count,
                        angle,
                        reversed,
                    } => {
                        let angle = angle.clone().unwrap_or_else(|| "360 deg".to_string());
                        let mut o = object(
                            json!({ "type": "circular", "origin": origin, "axis": direction, "count": count, "angle": angle }),
                        );
                        if *reversed {
                            o.insert("reversed".into(), json!(true));
                        }
                        o
                    }
                };
                (
                    &p.name,
                    object(json!({ "type": "pattern", "features": sources, "pattern": pattern })),
                )
            }
        };
        feature.insert("id".into(), json!(id));
        feature.insert("name".into(), json!(name));
        // a part of several bodies (docs/inventor/MAPPING.md "Several bodies"): the name of the body
        // the feature makes, and the bodies it works on, as SolidCraft saves the command's
        // `body_name` and `targets`
        if let Some(b) = part.bodies.get(name.as_str()) {
            if let Some(body) = &b.makes {
                feature.insert("body_names".into(), json!([body]));
            }
            if !b.works_on.is_empty() {
                feature.insert("participants".into(), json!(b.works_on));
            }
        }
        ids.insert(name, id);
        features.push(Value::Object(feature));
    }
    // the sketches hidden and shown as the file has them (MAPPING.md "Sketch visibility")
    let used = used_sketches(&features);
    let (mut hidden, mut shown) = (Vec::new(), Vec::new());
    for (i, step) in part.steps.iter().enumerate() {
        let id = base + i as u64 + 1;
        match step {
            Step::Sketch(Sketch { shown: Some(false), .. }) => hidden.push(id),
            Step::Sketch(Sketch { shown: Some(true), .. }) if used.contains(&id) => shown.push(id),
            _ => {}
        }
    }
    let unused = hidden.iter().filter(|id| !used.contains(id)).count();
    if let Some(item) = visibility_item(unused, shown.len()) {
        losses.push(item);
    }
    let mut json = json!({ "format": FORMAT, "name": name, "units": "mm", "params": params, "features": features });
    set_sketch_visibility(&mut json, &hidden, &shown);
    if !part.text_parameters.is_empty() {
        json["text_params"] = part
            .text_parameters
            .iter()
            .map(|t| json!({ "name": t.name, "text": t.text }))
            .collect();
    }
    if !sheet_rules.is_empty() {
        let mut sheet = object(json!({ "rules": sheet_rules }));
        if let Some(active) = sheet_active {
            sheet.insert("active".into(), json!(active));
        }
        json["sheet"] = Value::Object(sheet);
    }
    // the file properties (MAPPING.md "File properties"), as `document.metadata.set` leaves them
    if !part.metadata.is_empty() {
        json["metadata"] = Value::Object(part.metadata.clone());
    }
    let (component, renamed) = component_name(name);
    losses.extend(renamed);
    in_component(&mut json, &component, &part.component);
    // the part's Inventor appearance as its component's (MAPPING.md "Appearance")
    if let (Some(look), Some(id)) = (
        part.appearance.as_ref().and_then(|a| a.look()),
        json["components"][0]["id"].as_u64(),
    ) {
        crate::appearance::apply(&mut json, &[(id, look)]);
    }
    Document { json, losses }
}

/// The ids of the sketches that a feature of `features` uses (its profile, path or section,
/// the points of its holes): SolidCraft hides such a sketch unless the design's
/// `visibility.shown_sketches` names it, and shows every other one unless
/// `visibility.hidden_sketches` does.
pub fn used_sketches(features: &[Value]) -> std::collections::HashSet<u64> {
    let mut used = std::collections::HashSet::new();
    for f in features.iter().filter(|f| f["type"] != "sketch") {
        let sections = f["sections"].as_array().into_iter().flatten();
        let named = [&f["sketch"], &f["path_sketch"], &f["points"]["sketch"]];
        used.extend(
            named
                .into_iter()
                .chain(sections.map(|s| &s["sketch"]))
                .filter_map(Value::as_u64),
        );
    }
    used
}

/// The report item of the sketches whose visibility is not what a user expects (code
/// `sketches-hidden`, info): `hidden` hidden ones that no feature uses, `shown` ones a
/// feature uses that are shown all the same. None when there is neither: a hidden sketch
/// that a feature uses is every part's normal state.
pub fn visibility_item(hidden: usize, shown: usize) -> Option<Loss> {
    let count = |n: usize| format!("{n} sketch{}", if n == 1 { "" } else { "es" });
    let are = |n: usize| if n == 1 { "is" } else { "are" };
    let message = match (hidden, shown) {
        (0, 0) => return None,
        (h, 0) => format!("{} that no feature uses {} hidden, as in Inventor", count(h), are(h)),
        (0, s) => format!("{} that a feature uses {} shown, as in Inventor", count(s), are(s)),
        (h, s) => format!(
            "{} that no feature uses {} hidden and {} that a feature uses {} shown, as in Inventor",
            count(h),
            are(h),
            count(s),
            are(s)
        ),
    };
    Some(Loss {
        severity: "info",
        subject: "sketches".into(),
        message,
        code: "sketches-hidden",
    })
}

/// Writes the sketches a design hides and shows against SolidCraft's default into its
/// `visibility` (`hidden_sketches`, `shown_sketches`: feature ids), beside what is there.
pub fn set_sketch_visibility(json: &mut Value, hidden: &[u64], shown: &[u64]) {
    for (key, ids) in [("hidden_sketches", hidden), ("shown_sketches", shown)] {
        if !ids.is_empty() {
            if !json["visibility"].is_object() {
                json["visibility"] = json!({});
            }
            json["visibility"][key] = json!(ids);
        }
    }
}

/// The sketches a part's document ([`write`]) hides and shows (`visibility.hidden_sketches`,
/// `shown_sketches`), as feature ids.
pub fn sketch_visibility(json: &Value) -> (Vec<u64>, Vec<u64>) {
    let ids = |key: &str| -> Vec<u64> {
        json["visibility"][key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect()
    };
    (ids("hidden_sketches"), ids("shown_sketches"))
}

/// Moves the `features` of a part's document ([`write`]) by `by` ids and into the component
/// `component`: each feature's own id and every id by which one of them names another (the
/// sketch of an extrusion, revolution, sweep, loft section or hole, the features a mirror or
/// pattern repeats, the sketch a projected curve comes from). An assembly's design holds the
/// features of all its parts in one id space (MAPPING.md "Assemblies: parts with their
/// history").
pub fn rebase(features: &mut [Value], by: i64, component: u64) {
    let moved = |v: &mut Value| {
        // 0 stands for "none" (a sketch that is not in the design)
        if let Some(id) = v.as_u64().filter(|id| *id != 0) {
            *v = json!((id as i64 + by) as u64);
        }
    };
    for f in features {
        let Some(f) = f.as_object_mut() else { continue };
        f.insert("component".into(), json!(component));
        for key in ["id", "sketch", "path_sketch"] {
            if let Some(v) = f.get_mut(key).filter(|v| v.is_u64()) {
                moved(v);
            }
        }
        for section in f
            .get_mut("sections")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(v) = section.get_mut("sketch") {
                moved(v);
            }
        }
        if let Some(v) = f.get_mut("points").and_then(|p| p.get_mut("sketch")) {
            moved(v);
        }
        let repeats = matches!(
            f.get("type").and_then(Value::as_str),
            Some("mirror" | "pattern")
        );
        if repeats {
            for v in f
                .get_mut("features")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                moved(v);
            }
        }
        // (a sketch's own tables are under the key `sketch`, an object)
        let links = f
            .get_mut("sketch")
            .and_then(|s| s.get_mut("links"))
            .and_then(Value::as_array_mut);
        for link in links.into_iter().flatten() {
            if link["source"]["type"] == "sketch_curve" {
                moved(&mut link["source"]["sketch"]);
            }
        }
    }
}

/// The prefix the parameters of the part named `name` get inside an assembly (MAPPING.md
/// "Assemblies: parts with their history"): the name with everything but ASCII letters and
/// digits as `_`, runs of `_` as one and none at its end, at most 32 characters, `p_` in front
/// when it does not start with a letter; `_2`, `_3`, ... after it while another part in
/// `taken` has the same, whatever the case; then `__`. No name ends in `_` or holds `__`, so
/// the prefix of one part followed by a parameter's name is never that of another part
/// followed by another name. The prefix is added to `taken`.
pub fn parameter_prefix(name: &str, taken: &mut Vec<String>) -> String {
    let mut base = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() { c } else { '_' };
        if (c != '_' || !base.ends_with('_')) && base.len() < 32 {
            base.push(c);
        }
    }
    let mut base = base.trim_end_matches('_').to_string();
    if !base.starts_with(|c: char| c.is_ascii_alphabetic()) {
        base = format!("p_{base}").trim_end_matches('_').to_string();
    }
    let is_taken =
        |prefix: &str, taken: &[String]| taken.iter().any(|t| t.eq_ignore_ascii_case(prefix));
    let mut prefix = format!("{base}__");
    let mut n = 1;
    while is_taken(&prefix, taken) {
        n += 1;
        prefix = format!("{base}_{n}__");
    }
    taken.push(prefix.clone());
    prefix
}

/// The name SolidCraft holds for a component made as `name` (MAPPING.md "The part is one
/// component"), with a loss item when that is more than `name` without the white space at its
/// ends: `component.create` and `file.insert_step` drop leading and trailing white space
/// (Unicode's, a no-break space included) and keep everything else; a name of white space
/// only becomes `Component1` (SolidCraft's own name for a first component without one).
pub fn component_name(name: &str) -> (String, Option<Loss>) {
    if let Some(held) = design::held_name(name) {
        return (held.to_string(), None);
    }
    let given = design::UNNAMED_COMPONENT;
    let loss = Loss {
        severity: "info",
        subject: given.into(),
        message: format!(
            "the part's file name {name:?} is blank, so its component is named {given}"
        ),
        code: "component-name",
    };
    (given.into(), Some(loss))
}

/// The part as one component (MAPPING.md "Output"), as SolidCraft's own STEP import makes a
/// one-part file: a component named `name` holding every feature, sketches included, with
/// the part's component properties (`part_number`, `description`, `revision` and `material`
/// in its `metadata`, the free ones in `properties`), placed once, grounded, where it was
/// drawn (`NAME:1`). The parameters stay the design's. The component and its occurrence take
/// the ids after the features'.
fn in_component(json: &mut Value, name: &str, properties: &Map<String, Value>) {
    let id = next_id(json);
    if let Some(features) = json["features"].as_array_mut() {
        for f in features {
            f["component"] = json!(id);
        }
    }
    json["components"] = json!([component_object(id, name, 0, properties)]);
    json["occurrences"] = Value::Array(vec![design::occurrence(
        id + 1,
        id,
        0,
        &format!("{name}:1"),
        design::IDENTITY,
        true,
    )]);
}

/// The id after every id `document` uses (features, components and occurrences share them).
fn next_id(document: &Value) -> u64 {
    ["features", "components", "occurrences"]
        .iter()
        .filter_map(|k| document[k].as_array())
        .flatten()
        .filter_map(|f| f["id"].as_u64())
        .max()
        .unwrap_or(0)
        + 1
}

/// The safety net (docs/inventor/MAPPING.md "Checking a rebuild"): `document` with the solid stored in
/// the part in place of its solid features. The exact body comes first, as an import feature
/// with `step` (the STEP text), so sketches on its faces find them; then the sketches, with
/// their ids; the parameters stay. Extrudes, revolves, fillets and mirrors are left out. The
/// body goes into the part's component.
pub fn with_exact_body(document: &Value, step: &str, name: &str) -> Value {
    let mut out = document.clone();
    let features: Vec<Value> = document["features"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .to_vec();
    let mut body = json!({ "type": "import", "id": next_id(document), "name": name, "file": format!("{name}.step"), "step": step });
    // in the part's component, where the features were
    if let Some(component) = document["components"][0].get("id") {
        body["component"] = component.clone();
    }
    let mut kept = vec![body];
    kept.extend(features.into_iter().filter(|f| f["type"] == "sketch"));
    out["features"] = Value::Array(kept);
    out
}

/// The last resort for a part whose stored solid is too large to be read
/// (`budget::Level::SketchesOnly`): `document` with its sketches and parameters only. No
/// feature that makes a body stays: without the stored solid none of them can be checked,
/// and bodies brought in whole are not there at all.
pub fn sketches_only(document: &Value) -> Value {
    let mut out = document.clone();
    let sketches: Vec<Value> = document["features"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|f| f["type"] == "sketch")
        .cloned()
        .collect();
    out["features"] = Value::Array(sketches);
    out
}

/// [`with_exact_body`] as the bytes of the design file, as `serde_json::to_vec` writes it,
/// without a second copy of the STEP text in memory (it can be tens of MB, and the plugin
/// has 128 MiB for everything): the design is written with a mark in the text's place, and
/// the text is written into the bytes where the mark stands.
pub fn exact_body_bytes(document: &Value, step: &str, name: &str) -> Vec<u8> {
    // a text no STEP file and no part name holds
    let mark = "\u{1}the exact body goes here\u{1}";
    let marked = serde_json::to_vec(&with_exact_body(document, mark, name)).unwrap_or_default();
    let quoted = serde_json::to_vec(mark).unwrap_or_default();
    let places: Vec<usize> = (0..marked.len().saturating_sub(quoted.len() - 1))
        .filter(|&at| marked[at..].starts_with(&quoted))
        .collect();
    let &[at] = places.as_slice() else {
        // the mark is in the design itself: the plain way
        return serde_json::to_vec(&with_exact_body(document, step, name)).unwrap_or_default();
    };
    let mut out = Vec::with_capacity(marked.len() + step.len() + step.len() / 16);
    out.extend_from_slice(&marked[..at]);
    let _ = serde_json::to_writer(&mut out, step);
    out.extend_from_slice(&marked[at + quoted.len()..]);
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    /// [`super::write`] with the part's one component taken off again: the tests of the
    /// features look at the features alone (`the_part_is_one_component` at the component).
    fn write(part: &crate::model::Part, name: &str) -> super::Document {
        let mut d = super::write(part, name);
        let id = d.json["components"][0]["id"].clone();
        for f in d.json["features"].as_array_mut().unwrap() {
            assert_eq!(
                f.as_object_mut().unwrap().shift_remove("component"),
                Some(id.clone())
            );
        }
        let o = d.json.as_object_mut().unwrap();
        o.shift_remove("components");
        o.shift_remove("occurrences");
        d
    }

    /// The features of a part moved into an assembly's id space are those written there.
    #[test]
    fn features_moved_by_ids_are_those_written_from_there() {
        let folder = format!("{}/../../tests/fixtures", env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<std::path::PathBuf> = ["bar.ipt", "seitenteil.ipt", "verbinder.ipt"]
            .iter()
            .map(|f| std::path::Path::new(&folder).join(f))
            .collect();
        files.extend(
            std::fs::read_dir(format!("{folder}/nist"))
                .unwrap()
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "ipt")),
        );
        assert!(files.len() >= 14);
        let mut references = 0;
        for file in files {
            let part = crate::import(&std::fs::read(&file).unwrap(), None).unwrap();
            let mut moved = super::write(&part, "p").json["features"]
                .as_array()
                .unwrap()
                .clone();
            super::rebase(&mut moved, 1000, 7);
            let mut there = super::write_from(&part, "p", 1000).json["features"]
                .as_array()
                .unwrap()
                .clone();
            for f in &mut there {
                f["component"] = json!(7);
            }
            assert_eq!(moved, there, "{}", file.display());
            assert!(moved.iter().all(|f| f["id"].as_u64().unwrap() > 1000));
            references += moved
                .iter()
                .filter(|f| f["sketch"].is_u64() || f["type"] == "mirror")
                .count();
            // and back
            super::rebase(&mut moved, -1000, 3);
            assert_eq!(moved[0]["id"], 1);
        }
        assert!(references > 20, "{references}");
    }

    #[test]
    fn a_parts_parameter_prefix_keeps_the_names_of_two_parts_apart() {
        let mut taken = Vec::new();
        assert_eq!(super::parameter_prefix("bar", &mut taken), "bar__");
        assert_eq!(
            super::parameter_prefix("6703-ZZ Bearing", &mut taken),
            "p_6703_ZZ_Bearing__"
        );
        assert_eq!(
            super::parameter_prefix("Gehäuse  (alt)", &mut taken),
            "Geh_use_alt__"
        );
        // a second file of the name; a name that begins with another part's
        assert_eq!(super::parameter_prefix("BAR", &mut taken), "BAR_2__");
        assert_eq!(super::parameter_prefix("bar_x", &mut taken), "bar_x__");
        assert_eq!(super::parameter_prefix("bar__x", &mut taken), "bar_x_2__");
        assert_eq!(super::parameter_prefix("   ", &mut taken), "p__");
        assert_eq!(
            super::parameter_prefix(&"x".repeat(50), &mut taken).len(),
            34
        );
        // bar's `x__d0` and bar_x's `d0` stay two names
        assert_ne!(format!("{}x__d0", taken[0]), format!("{}d0", taken[4]));
        for a in &taken {
            let base = a.strip_suffix("__").unwrap();
            assert!(
                base.chars().next().unwrap().is_ascii_alphabetic()
                    && base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "{a}"
            );
            assert!(!base.contains("__") && !base.ends_with('_'), "{a}");
        }
    }

    #[test]
    fn the_exact_body_written_in_place_is_the_same_bytes() {
        let d = json!({ "format": super::FORMAT, "name": "p \"q\"", "params": [{ "name": "L", "expr": "10 mm" }],
            "features": [{ "type": "sketch", "id": 1, "name": "S1" }, { "type": "extrude", "id": 2, "name": "E1" }] });
        for step in [
            "ISO-10303-21;\nDATA;\n#1=PRODUCT('a \"b\" \\ c','é',$);\tENDSEC;\n",
            "",
            "\u{1}the exact body goes here\u{1}",
        ] {
            let plain = serde_json::to_vec(&super::with_exact_body(&d, step, "p \"q\"")).unwrap();
            assert_eq!(super::exact_body_bytes(&d, step, "p \"q\""), plain);
        }
        // a design that holds the mark itself
        let odd = json!({ "format": super::FORMAT, "name": "\u{1}the exact body goes here\u{1}", "params": [], "features": [] });
        let plain = serde_json::to_vec(&super::with_exact_body(&odd, "STEP", "n")).unwrap();
        assert_eq!(super::exact_body_bytes(&odd, "STEP", "n"), plain);
    }

    /// A part with text parameters and a 3D sketch, for both writers.
    pub(crate) fn with_texts_and_3d_sketch() -> crate::model::Part {
        use crate::model::*;
        let mut part = crate::model::tests::sample();
        part.text_parameters = vec![
            TextParameter { name: "JOBNUM".into(), text: "F-6802".into() },
            TextParameter { name: "NOTE".into(), text: " 5\" pipe ".into() },
            TextParameter { name: "EMPTY".into(), text: String::new() },
        ];
        part.parameters.push(Parameter {
            name: "half".into(),
            expression: "3 / 2".into(),
            quantity: Quantity::Number,
            literal: false,
        });
        part.steps.push(Step::Sketch(Sketch {
            name: "LOGO".into(),
            plane: SketchPlane::Origin("XY"),
            frame: crate::geom::Frame {
                origin: [0.0; 3],
                x: [1.0, 0.0, 0.0],
                y: [0.0, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            items: Vec::new(),
            wires: vec![
                Wire::Line { a: [0.0, 0.0, 1.5], b: [10.0, 20.0, 30.0] },
                Wire::Point([1.0, 2.0, 3.0]),
                Wire::Arc {
                    start: [8.0, 10.0, 5.0],
                    through: [10.0, 8.0, 5.0],
                    end: [12.0, 10.0, 5.0],
                    centre: [10.0, 10.0, 5.0],
                    normal: [0.0, 0.0, 1.0],
                    radius: 2.0,
                },
            ],
            shown: None,
        }));
        part
    }

    /// Text parameters are a list of their own; a 3D sketch is a sketch on XY with 3D on
    /// and its curves as `wires` (WORKING-NOTES "Text parameters and 3D sketches").
    #[test]
    fn text_parameters_and_a_3d_sketch_are_written() {
        let d = write(&with_texts_and_3d_sketch(), "plate").json;
        assert_eq!(
            d["text_params"],
            json!([
                { "name": "JOBNUM", "text": "F-6802" },
                { "name": "NOTE", "text": " 5\" pipe " },
                { "name": "EMPTY", "text": "" },
            ])
        );
        assert!(d["params"].as_array().unwrap().contains(&json!({ "name": "half", "expr": "3 / 2", "unit": "" })));
        let f = d["features"].as_array().unwrap().last().unwrap();
        assert_eq!((&f["type"], &f["name"]), (&json!("sketch"), &json!("LOGO")));
        assert_eq!(f["plane"], json!({ "type": "origin", "name": "XY" }));
        assert_eq!(f["sketch"]["view"], json!({ "three_d": true }));
        assert_eq!(f["sketch"]["curves"], json!([]));
        let wires = f["sketch"]["wires"].as_array().unwrap();
        assert_eq!(
            wires[0],
            json!({ "id": "w1", "fit": [[0.0, 0.0, 1.5], [10.0, 20.0, 30.0]], "pts": [[0.0, 0.0, 1.5], [10.0, 20.0, 30.0]], "space": "component" })
        );
        assert_eq!(
            wires[1],
            json!({ "id": "q1", "fit": [[1.0, 2.0, 3.0]], "pts": [[1.0, 2.0, 3.0]], "space": "component" })
        );
        assert_eq!(wires[2]["id"], "w2");
        assert_eq!(
            wires[2]["arc"],
            json!({ "center": [10.0, 10.0, 5.0], "start": [8.0, 10.0, 5.0], "end": [12.0, 10.0, 5.0], "normal": [0.0, 0.0, 1.0], "radius": 2.0 })
        );
        assert_eq!(wires[2]["fit"], json!([[8.0, 10.0, 5.0], [10.0, 8.0, 5.0], [12.0, 10.0, 5.0]]));
        assert_eq!(wires[2]["pts"].as_array().unwrap().len(), 51);
        // a part without either says neither
        let plain = write(&crate::model::tests::sample(), "plate").json;
        assert!(plain.get("text_params").is_none());
        assert!(plain["features"].as_array().unwrap().iter().all(|f| f["sketch"].get("wires").is_none()));
        // the safety net keeps both
        let kept = super::with_exact_body(&d, "STEP", "plate");
        assert_eq!(kept["text_params"], d["text_params"]);
        assert!(kept["features"].as_array().unwrap().iter().any(|f| f["name"] == "LOGO"));
    }

    #[test]
    fn sketches_only_keeps_parameters_and_sketches() {
        let d = json!({ "format": super::FORMAT, "name": "p", "params": [{ "name": "L", "expr": "10 mm" }],
            "features": [{ "type": "sketch", "id": 1, "name": "S1" }, { "type": "extrude", "id": 2, "name": "E1" },
                         { "type": "import", "id": 3, "name": "B" }, { "type": "sketch", "id": 4, "name": "S2" }] });
        let out = super::sketches_only(&d);
        assert_eq!(
            (&out["params"], &out["format"], &out["name"]),
            (&d["params"], &d["format"], &d["name"])
        );
        let names: Vec<&str> = out["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|f| f["name"].as_str())
            .collect();
        assert_eq!(names, ["S1", "S2"]);
    }

    #[test]
    fn exact_body_keeps_parameters_and_sketches() {
        let d = json!({ "format": super::FORMAT, "name": "p", "params": [{ "name": "L", "expr": "10 mm" }],
            "features": [{ "type": "sketch", "id": 1, "name": "S1" }, { "type": "extrude", "id": 2, "name": "E1" },
                         { "type": "sketch", "id": 3, "name": "S2" }, { "type": "fillet", "id": 4, "name": "F1" }] });
        let out = super::with_exact_body(&d, "ISO-10303-21;", "p");
        assert_eq!(out["params"], d["params"]);
        let f = out["features"].as_array().unwrap();
        assert_eq!(f.len(), 3);
        assert_eq!(
            f[0],
            json!({ "type": "import", "id": 5, "name": "p", "file": "p.step", "step": "ISO-10303-21;" })
        );
        assert_eq!(
            (f[1]["id"].clone(), f[2]["id"].clone()),
            (json!(1), json!(3))
        );
    }

    use crate::model::*;

    /// The file properties go into the document's `metadata` and into the script's first
    /// command, the same object; the exact body keeps them.
    #[test]
    fn both_writers_carry_the_metadata() {
        let mut part = crate::model::tests::sample();
        assert!(write(&part, "p").json.get("metadata").is_none());
        assert_ne!(
            crate::script::write(&part, "p")[0]["command"],
            "document.metadata.set"
        );
        let meta = json!({ "part_number": "P-1", "com.autodesk.inventor": { "iproperties": { "Design Tracking Properties": { "Part Number": "P-1" } } } });
        part.metadata = meta.as_object().unwrap().clone();
        let d = write(&part, "p").json;
        assert_eq!(d["metadata"], meta);
        assert_eq!(
            crate::script::write(&part, "p")[0],
            json!({ "command": "document.metadata.set", "params": { "values": meta } })
        );
        assert_eq!(
            super::with_exact_body(&d, "ISO-10303-21;", "p")["metadata"],
            meta
        );
        assert_eq!(super::sketches_only(&d)["metadata"], meta);
    }

    /// The part is one component named after it, holding every feature, placed once and
    /// grounded, with the part's properties; the parameters and the design's metadata stay
    /// the design's. The script makes the same with `component.create` and
    /// `component.metadata.set` after the parameters. Every route the plugin can give keeps it.
    #[test]
    fn the_part_is_one_component() {
        let mut part = crate::model::tests::sample();
        let fields = json!({ "part_number": "P-1", "material": "Steel", "properties": { "Designer": "Ann", "Density": "0.63" } });
        part.component = fields.as_object().unwrap().clone();
        part.metadata = json!({ "part_number": "P-1" }).as_object().unwrap().clone();
        let d = super::write(&part, "plate").json;
        let features = d["features"].as_array().unwrap();
        let top = features
            .iter()
            .map(|f| f["id"].as_u64().unwrap())
            .max()
            .unwrap();
        assert_eq!(
            d["components"],
            json!([{ "id": top + 1, "name": "plate", "parent": 0, "metadata": { "part_number": "P-1", "material": "Steel" },
                     "properties": { "Designer": "Ann", "Density": "0.63" } }])
        );
        assert_eq!(
            d["occurrences"],
            json!([{ "id": top + 2, "component": top + 1, "parent": 0, "name": "plate:1",
                     "transform": [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]], "grounded": true }])
        );
        assert!(features.iter().all(|f| f["component"] == json!(top + 1)));
        assert!(d["params"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p.get("component").is_none()));
        assert_eq!(d["metadata"], json!({ "part_number": "P-1" }));
        // the exact body goes into the component, with an id of its own; the sketches stay in it
        let exact = super::with_exact_body(&d, "ISO-10303-21;", "plate");
        assert_eq!(
            (&exact["components"], &exact["occurrences"]),
            (&d["components"], &d["occurrences"])
        );
        let body = &exact["features"][0];
        assert_eq!(
            (
                body["type"].as_str(),
                body["id"].as_u64(),
                &body["component"]
            ),
            (Some("import"), Some(top + 3), &json!(top + 1))
        );
        assert!(exact["features"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["component"] == json!(top + 1)));
        let sketches = super::sketches_only(&d);
        assert_eq!(
            (&sketches["components"], &sketches["occurrences"]),
            (&d["components"], &d["occurrences"])
        );
        // a part without properties is a component all the same
        part.component.clear();
        let bare = super::write(&part, "plate").json;
        assert_eq!(
            bare["components"],
            json!([{ "id": top + 1, "name": "plate", "parent": 0 }])
        );
        // the script: the same component, made after the parameters, its properties set at once
        part.component = fields.as_object().unwrap().clone();
        let script = crate::script::write(&part, "plate");
        let at = script
            .iter()
            .position(|c| c["command"] == "component.create")
            .unwrap();
        assert!(script[..at]
            .iter()
            .all(|c| c["command"] == "parameters.add" || c["command"] == "document.metadata.set"));
        assert!(script[at + 2..]
            .iter()
            .all(|c| !c["command"].as_str().unwrap().starts_with("component.")));
        assert_eq!(script[at]["params"], json!({ "name": "plate" }));
        assert_eq!(
            script[at + 1],
            json!({ "command": "component.metadata.set", "params": { "component": 1, "part_number": "P-1", "material": "Steel",
                    "properties": { "Designer": "Ann", "Density": "0.63" } } })
        );
        part.component.clear();
        assert_ne!(
            crate::script::write(&part, "plate")[at + 1]["command"],
            "component.metadata.set"
        );
    }

    /// The component is named as SolidCraft holds the name: without white space at its ends
    /// (a file `Hex Spacer 1-2 .ipt`), `Component1` with a loss item when nothing is left;
    /// the script makes it under the same name.
    #[test]
    fn the_component_is_named_as_solidcraft_holds_it() {
        let part = crate::model::tests::sample();
        for (given, held) in [
            ("Hex Spacer 1-2 ", "Hex Spacer 1-2"),
            ("\u{a0} 3\t", "3"),
            ("in  ner", "in  ner"),
            ("zw\u{200b}", "zw\u{200b}"),
        ] {
            let d = super::write(&part, given);
            assert_eq!(
                (
                    d.json["components"][0]["name"].as_str(),
                    d.json["occurrences"][0]["name"].as_str()
                ),
                (Some(held), Some(format!("{held}:1").as_str()))
            );
            assert!(d.losses.iter().all(|l| l.code != "component-name"));
            let script = crate::script::write(&part, given);
            assert!(script.iter().any(
                |c| c == &json!({ "command": "component.create", "params": { "name": held } })
            ));
        }
        let d = super::write(&part, "  ");
        assert_eq!(d.json["components"][0]["name"], "Component1");
        assert_eq!(
            d.losses
                .iter()
                .filter(|l| l.code == "component-name")
                .count(),
            1
        );
    }

    /// A body brought in whole is an import feature that carries the STEP text; the exact
    /// body of the whole part takes its place when the history is given up.
    #[test]
    fn a_body_brought_in_is_an_import_feature() {
        let mut part = crate::model::tests::sample();
        assert!(!part.import_only());
        part.steps.insert(
            0,
            Step::Import(Import {
                name: "Base1".into(),
                file: "imported/1.step".into(),
                step: "ISO-10303-21;".into(),
            }),
        );
        assert!(!part.import_only(), "features follow the import");
        let d = write(&part, "p").json;
        let first = &d["features"][0];
        assert_eq!(
            (
                &first["type"],
                &first["name"],
                &first["file"],
                &first["step"]
            ),
            (
                &json!("import"),
                &json!("Base1"),
                &json!("imported/1.step"),
                &json!("ISO-10303-21;")
            )
        );
        let exact = super::with_exact_body(&d, "ISO-10303-21;whole", "p");
        let imports: Vec<_> = exact["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["type"] == "import")
            .collect();
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0]["step"], json!("ISO-10303-21;whole"));
    }

    #[test]
    fn a_sheet_rule_and_a_living_base_are_written() {
        use crate::model::{SheetBase, SheetRule};
        let mut part = crate::model::tests::sample();
        part.steps.push(Step::SheetRule(SheetRule {
            name: "Sheet rule".into(),
            thickness: "2 mm".into(),
            bend_radius: "3 mm".into(),
        }));
        part.steps.push(Step::SheetBase(SheetBase {
            name: "Base1".into(),
            sketch: Some("Sketch1".into()),
            profiles: vec![[1.0, 2.0]],
            flip: true,
        }));
        let d = write(&part, "plate").json;
        let features = d["features"].as_array().unwrap();
        let types: Vec<_> = features.iter().filter_map(|f| f["type"].as_str()).collect();
        // the rule is the design's, not a timeline feature
        assert!(!types.iter().any(|t| t.contains("rule")), "{types:?}");
        let base = features.iter().find(|f| f["type"] == "sheet_base").unwrap();
        assert_eq!(base["flip"], json!(true));
        assert_eq!(base["rule"], "Sheet rule");
        assert_eq!(base["profiles"]["points"], json!([[1.0, 2.0]]));
        assert_eq!(d["sheet"]["active"], "Sheet rule");
        assert_eq!(d["sheet"]["rules"][0]["thickness"], "2 mm");
        // the unfold factor is SolidCraft's default (the design document needs one)
        assert_eq!(d["sheet"]["rules"][0]["k_factor"], super::SHEET_K_FACTOR);
        // a side that is not asked for is not written
        if let Some(Step::SheetBase(b)) = part.steps.last_mut() {
            b.flip = false;
        }
        let d = write(&part, "plate").json;
        let base = d["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "sheet_base")
            .unwrap()
            .clone();
        assert!(base.get("flip").is_none());
    }

    #[test]
    fn writes_the_document_of_a_small_part() {
        let part = crate::model::tests::sample();
        let document = write(&part, "plate");
        assert!(document.losses.is_empty());
        let d = &document.json;
        assert_eq!(d["format"], "solidcraft/77");
        assert_eq!(d["name"], "plate");
        // a parameter that is another one's value has that one's unit
        assert_eq!(
            d["params"][2],
            json!({ "name": "depth", "expr": "thick", "unit": "mm" })
        );
        assert_eq!(
            d["params"][3],
            json!({ "name": "count", "expr": "3", "unit": "" })
        );

        let sketch = &d["features"][0];
        assert_eq!(sketch["plane"], json!({ "type": "origin", "name": "XY" }));
        let ids: Vec<&str> = sketch["sketch"]["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        // shared corners are one point each
        assert_eq!(
            ids,
            [
                "origin",
                "l1.start",
                "l1.end",
                "l2.end",
                "l3.start",
                "l3.end",
                "a1.center"
            ]
        );
        assert_eq!(
            sketch["sketch"]["curves"][3],
            json!({ "type": "line", "a": 5, "b": 1, "id": "l4", "construction": false })
        );
        assert_eq!(
            sketch["sketch"]["curves"][4],
            json!({ "type": "arc", "c": 6, "a": 3, "b": 4, "id": "a1", "construction": false })
        );
        assert_eq!(
            sketch["sketch"]["constraints"],
            json!([
                // the first corner was drawn onto the origin: SolidCraft's drawing commands join it
                { "type": "coincident", "p": 0, "q": 1, "id": "k1" },
                { "type": "horizontal", "l": 0, "id": "k2" },
                { "type": "tangent", "a": 1, "b": 4, "id": "k3" },
                { "type": "distance_x", "p": 1, "q": 2, "value": 40.0, "id": "k4", "param": "width" },
            ])
        );
        assert!(sketch["sketch"].get("links").is_none());

        assert_eq!(
            d["features"][1],
            json!({
                "type": "extrude",
                "sketch": 1,
                "profiles": { "type": "points", "points": [[20.0, 10.0]] },
                "extent": { "distance": "depth", "convention": "total_distance", "direction": "positive" },
                "operation": "new_body",
                "id": 2,
                "name": "Extrusion1",
            })
        );
        assert_eq!(
            d["features"][2],
            json!({ "type": "fillet", "edges": [[0.0, 0.0, 2.5]], "radius": "thick", "id": 3, "name": "Fillet1" })
        );
    }

    #[test]
    fn projections_are_links() {
        let mut part = crate::model::tests::sample();
        let frame = match &part.steps[0] {
            Step::Sketch(s) => s.frame,
            _ => unreachable!(),
        };
        let items = vec![
            Item::ProjectedArc {
                id: "a1".into(),
                source: ArcSource::Sketch {
                    sketch: "Sketch1".into(),
                    curve: "a1".into(),
                },
                center_at: [35.0, 15.0],
                start_at: [40.0, 15.0],
                end_at: [35.0, 20.0],
                construction: true,
                body: None,
            },
            Item::Projection {
                id: "l1".into(),
                source: ProjectionSource::Axis("Y"),
                ends: [[0.0, 3.0], [0.0, 7.0]],
                construction: true,
                body: None,
            },
            Item::Projection {
                id: "l2".into(),
                source: ProjectionSource::Edge([20.0, 0.0, 5.0]),
                ends: [[0.0, 0.0], [40.0, 0.0]],
                construction: false,
                body: None,
            },
        ];
        part.steps.push(Step::Sketch(Sketch {
            name: "Sketch2".into(),
            plane: SketchPlane::Free,
            frame,
            items,
            wires: Vec::new(),
            shown: None,
        }));
        let d = write(&part, "plate").json;
        let sketch = &d["features"][3]["sketch"];
        assert_eq!(
            sketch["links"],
            json!([
                { "id": "j1", "kind": "project", "source": { "type": "sketch_curve", "sketch": 1, "curve": "a1" } },
                { "id": "j2", "kind": "project", "source": { "type": "axis", "name": "Y" } },
                { "id": "j3", "kind": "project", "source": { "type": "edge", "body": "", "at": [20.0, 0.0, 5.0] } },
            ])
        );
        let points: Vec<(&str, f64, f64)> = sketch["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p["id"].as_str().unwrap(),
                    p["pos"][0].as_f64().unwrap(),
                    p["pos"][1].as_f64().unwrap(),
                )
            })
            .collect();
        // an axis is laid 100 mm either way, as SolidCraft lays it; an edge where the file has it
        assert_eq!(
            points,
            [
                ("origin", 0.0, 0.0),
                ("p1", 35.0, 15.0),
                ("p2", 40.0, 15.0),
                ("p3", 35.0, 20.0),
                ("p4", 0.0, -100.0),
                ("p5", 0.0, 100.0),
                ("p6", 0.0, 0.0),
                ("p7", 40.0, 0.0),
            ]
        );
        assert_eq!(
            sketch["curves"][0],
            json!({ "type": "arc", "c": 1, "a": 2, "b": 3, "id": "a1", "construction": true, "link": "j1" })
        );
        // projected points are not joined to others by the writer
        assert_eq!(sketch["constraints"], json!([]));
        assert_eq!(d["features"][3]["plane"]["type"], "custom");
    }

    /// The items a projected arc, a stand-in line and a projected circle of one sketch make.
    pub(crate) fn projected_from_edges() -> Vec<Item> {
        vec![
            Item::ProjectedArc {
                id: "a1".into(),
                source: ArcSource::Edge([37.0, 27.0, 10.0]),
                center_at: [30.0, 20.0],
                start_at: [40.0, 20.0],
                end_at: [30.0, 30.0],
                construction: true,
                body: None,
            },
            Item::Line {
                id: "l1".into(),
                a: Place::At([0.0, 5.0]),
                b: Place::At([40.0, 5.0]),
                ends: [[0.0, 5.0], [40.0, 5.0]],
                construction: true,
            },
            Item::Fix { curve: "l1".into() },
            Item::ProjectedCircle {
                id: "c1".into(),
                at: [20.0, 15.0, 10.0],
                center_at: [15.0, 15.0],
                radius: 5.0,
                construction: false,
                body: Some("Solid2".into()),
            },
        ]
    }

    #[test]
    fn writes_curves_projected_from_edges_and_stand_ins() {
        let mut part = crate::model::tests::sample();
        let frame = match &part.steps[0] {
            Step::Sketch(s) => s.frame,
            _ => unreachable!(),
        };
        part.steps.push(Step::Sketch(Sketch {
            name: "Sketch2".into(),
            plane: SketchPlane::Free,
            frame,
            items: projected_from_edges(),
            wires: Vec::new(),
            shown: None,
        }));
        let d = write(&part, "plate").json;
        let sketch = &d["features"].as_array().unwrap().last().unwrap()["sketch"];
        assert_eq!(
            sketch["links"],
            json!([
                { "id": "j1", "kind": "project", "source": { "type": "edge", "body": "", "at": [37.0, 27.0, 10.0] } },
                { "id": "j2", "kind": "project", "source": { "type": "edge", "body": "Solid2", "at": [20.0, 15.0, 10.0] } },
            ])
        );
        assert_eq!(
            sketch["curves"],
            json!([
                { "type": "arc", "c": 1, "a": 2, "b": 3, "id": "a1", "construction": true, "link": "j1" },
                { "type": "line", "a": 4, "b": 5, "id": "l1", "construction": true, "fixed": true },
                { "type": "circle", "c": 6, "r": 5.0, "id": "c1", "construction": false, "link": "j2" },
            ])
        );
        // the circle's centre is the fourth projected point
        assert_eq!(sketch["points"][6]["id"], "p4");
        assert_eq!(sketch["points"][6]["link"], "j2");
    }

    #[test]
    fn writes_a_revolve() {
        use crate::model::tests::revolved;
        let last = |part| {
            let doc = write(&part, "p").json;
            doc["features"].as_array().unwrap().last().unwrap().clone()
        };
        let full = last(revolved(
            RevolveAxis::SketchLine("l5".into()),
            None,
            Direction::Positive,
        ));
        assert_eq!(
            full,
            json!({ "type": "revolve", "sketch": 1, "profiles": { "type": "points", "points": [[5.0, 2.0]] },
                    "axis": { "type": "sketch_line", "curve": "l5" }, "angle": "360 deg",
                    "convention": "sketch_normal", "operation": "new_body", "id": 2, "name": "Revolution1" })
        );
        let back = last(revolved(
            RevolveAxis::World("Z"),
            Some("d3"),
            Direction::Negative,
        ));
        assert_eq!(back["axis"], json!({ "type": "world", "axis": "Z" }));
        assert_eq!(back["angle"], "-d3");
        assert!(back.get("symmetric").is_none());
        let both = last(revolved(
            RevolveAxis::Free {
                origin: [1.0, 2.0, 0.0],
                direction: [0.0, 1.0, 0.0],
            },
            Some("d3"),
            Direction::Symmetric,
        ));
        assert_eq!(
            both["axis"],
            json!({ "type": "line", "origin": [1.0, 2.0, 0.0], "dir": [0.0, 1.0, 0.0] })
        );
        assert_eq!(
            (&both["angle"], &both["symmetric"]),
            (&json!("d3"), &json!(true))
        );
    }

    #[test]
    fn writes_a_fillet_of_the_picked_edges_only() {
        let mut part = crate::model::tests::sample();
        part.steps.push(Step::Fillet(crate::model::Fillet {
            name: "Fillet2".into(),
            edges: vec![[1.0, 2.0, 3.0]],
            radius: "d5".into(),
            tangent_chain: false,
            feature: Some(7),
        }));
        let d = write(&part, "plate").json;
        assert_eq!(
            d["features"][3],
            json!({ "type": "fillet", "edges": [[1.0, 2.0, 3.0]], "radius": "d5", "tangent_chain": false,
                    "id": 4, "name": "Fillet2" })
        );
    }

    #[test]
    fn writes_a_chamfer() {
        let mut part = crate::model::tests::sample();
        part.steps.push(Step::Chamfer(Chamfer {
            name: "Chamfer1".into(),
            edges: vec![[1.0, 2.0, 3.0]],
            distance: "d5".into(),
            distance2: Some("d6".into()),
            angle: None,
            flip: true,
        }));
        let d = write(&part, "plate").json;
        assert_eq!(
            d["features"][3],
            json!({ "type": "chamfer", "edges": [[1.0, 2.0, 3.0]], "distance": "d5", "distance2": "d6",
                    "flip": true, "id": 4, "name": "Chamfer1" })
        );
    }

    #[test]
    fn writes_a_sweep() {
        let mut part = crate::model::tests::sample();
        // the sample's sketch is feature 1: profile and path name sketches by their ids
        let sketch = match &part.steps[0] {
            Step::Sketch(s) => s.name.clone(),
            _ => panic!("the sample starts with a sketch"),
        };
        let sweep = crate::model::Sweep {
            name: "Sweep1".into(),
            sketch: sketch.clone(),
            profiles: vec![[0.0, 710.0]],
            operation: Operation::Cut,
            path_sketch: sketch,
            path: vec!["l3".into(), "a3".into()],
        };
        part.steps.push(Step::Sweep(sweep));
        let d = write(&part, "plate").json;
        assert_eq!(
            d["features"][3],
            json!({ "type": "sweep", "sketch": 1, "profiles": { "type": "points", "points": [[0.0, 710.0]] },
                    "path_sketch": 1, "path": ["l3", "a3"], "operation": "cut", "id": 4, "name": "Sweep1" })
        );
    }

    #[test]
    fn writes_a_loft() {
        let mut part = crate::model::tests::sample();
        let sketch = match &part.steps[0] {
            Step::Sketch(s) => s.name.clone(),
            _ => panic!("the sample starts with a sketch"),
        };
        let section = |at: [f64; 2]| crate::model::LoftSection {
            sketch: sketch.clone(),
            profiles: vec![at],
        };
        part.steps.push(Step::Loft(crate::model::Loft {
            name: "Loft1".into(),
            sections: vec![section([0.0, 1.5]), section([2.0, 0.0])],
            operation: Operation::New,
        }));
        let d = write(&part, "plate").json;
        assert_eq!(
            d["features"][3],
            json!({ "type": "loft",
                    "sections": [{ "sketch": 1, "profiles": { "type": "points", "points": [[0.0, 1.5]] } },
                                 { "sketch": 1, "profiles": { "type": "points", "points": [[2.0, 0.0]] } }],
                    "operation": "new_body", "id": 4, "name": "Loft1" })
        );
    }

    #[test]
    fn writes_an_extrude_with_two_sides() {
        let mut part = crate::model::tests::sample();
        let sketch = match &part.steps[0] {
            Step::Sketch(s) => s.name.clone(),
            _ => panic!("the sample starts with a sketch"),
        };
        part.steps.push(Step::Extrude(crate::model::Extrude {
            name: "axle".into(),
            sketch,
            profiles: vec![[1.0, 2.0]],
            operation: Operation::Join,
            direction: Direction::Negative,
            distance: Some("d7".into()),
            distance2: Some("d8".into()),
            to: None,
            from: None,
            taper: None,
        }));
        let d = write(&part, "plate").json;
        // as SolidCraft 0.44.1 saves a Two Sides extrude
        assert_eq!(
            d["features"][3]["extent"],
            json!({ "convention": "total_distance", "direction": "negative", "distance": "d7", "distance2": "d8" })
        );
        assert!(d["features"][3].get("participants").is_none());
        assert!(d["features"][3].get("body_names").is_none());
        // a part of several bodies: as SolidCraft 0.45.0 saves `targets` and `body_name`
        part.bodies.insert(
            "axle".into(),
            crate::model::StepBodies {
                makes: None,
                works_on: vec!["Solid2".into()],
            },
        );
        let d = write(&part, "plate").json;
        assert_eq!(d["features"][3]["participants"], json!(["Solid2"]));
        part.bodies.insert(
            "axle".into(),
            crate::model::StepBodies {
                makes: Some("Solid3".into()),
                works_on: Vec::new(),
            },
        );
        let d = write(&part, "plate").json;
        assert_eq!(d["features"][3]["body_names"], json!(["Solid3"]));
    }

    #[test]
    fn writes_an_extrude_a_distance_from_a_plane() {
        let mut part = crate::model::tests::sample();
        let sketch = match &part.steps[0] {
            Step::Sketch(s) => s.name.clone(),
            _ => unreachable!(),
        };
        part.steps.push(Step::Extrude(crate::model::Extrude {
            name: "rib".into(),
            sketch,
            profiles: vec![[1.0, 2.0]],
            operation: Operation::Cut,
            direction: Direction::Positive,
            distance: Some("d7".into()),
            distance2: None,
            to: None,
            from: Some([90.0, 2.0, -20.0]),
            taper: None,
        }));
        let d = write(&part, "plate").json;
        // as SolidCraft 0.45.0 saves an extrude From Object with a distance
        assert_eq!(
            d["features"][3]["extent"],
            json!({ "convention": "total_distance", "direction": "positive", "distance": "d7",
                    "from": [90.0, 2.0, -20.0] })
        );
    }

    #[test]
    fn writes_a_split_that_trims() {
        use crate::model::{Remove, Split};
        let mut part = crate::model::tests::sample();
        part.steps.push(Step::Split(Split {
            name: "Split1".into(),
            body: "Solid1".into(),
            origin: [0.0, 0.0, 5.0],
            normal: [0.0, 0.0, -1.0],
            piece: "Split1 (removed)".into(),
        }));
        part.steps.push(Step::Remove(Remove {
            name: "Split1_2".into(),
            bodies: vec!["Split1 (removed)".into()],
            split: "Split1".into(),
        }));
        let d = write(&part, "plate").json;
        // as SolidCraft 0.45.0 saves solid.split_body and solid.remove: x_dir × y_dir is the
        // normal, and the piece on that side keeps the body's name
        assert_eq!(
            d["features"][3],
            json!({ "type": "split", "body": "Solid1", "body_names": ["Split1 (removed)"],
                    "plane": { "type": "custom", "plane": { "origin": [0.0, 0.0, 5.0], "x_dir": [1.0, 0.0, 0.0], "y_dir": [0.0, -1.0, 0.0] } },
                    "id": 4, "name": "Split1" })
        );
        assert_eq!(
            d["features"][4],
            json!({ "type": "remove", "bodies": ["Split1 (removed)"], "id": 5, "name": "Split1_2" })
        );
    }

    #[test]
    fn writes_a_shell() {
        let mut part = crate::model::tests::sample();
        let mut shell = crate::model::Shell {
            name: "Shell1".into(),
            faces: vec![[1.0, 2.0, 3.0]],
            thickness: "d5".into(),
            outside: false,
        };
        part.steps.push(Step::Shell(shell.clone()));
        shell.name = "Shell2".into();
        shell.faces.clear();
        shell.outside = true;
        part.steps.push(Step::Shell(shell));
        let d = write(&part, "plate").json;
        assert_eq!(
            d["features"][3],
            json!({ "type": "shell", "faces": [[1.0, 2.0, 3.0]], "thickness": "d5", "id": 4, "name": "Shell1" })
        );
        assert_eq!(
            d["features"][4],
            json!({ "type": "shell", "faces": [], "thickness": "d5", "direction": "outside", "id": 5,
                    "name": "Shell2" })
        );
    }

    #[test]
    fn writes_holes() {
        let mut part = crate::model::tests::sample();
        let sketch = match &part.steps[0] {
            Step::Sketch(s) => s.name.clone(),
            _ => unreachable!(),
        };
        let mut hole = Hole {
            name: "Hole1".into(),
            points: Some((sketch, vec!["q7".into(), "c1.center".into()])),
            single: false,
            position: [1.0, 2.0, 3.0],
            direction: [0.0, 0.0, -1.0],
            diameter: "d5".into(),
            end: HoleEnd::Depth("d6".into()),
            tip_angle: Some("d7".into()),
            form: HoleForm::Counterbore {
                diameter: "d8".into(),
                depth: "d9".into(),
            },
        };
        part.steps.push(Step::Hole(hole.clone()));
        hole.name = "Hole2".into();
        hole.points = None;
        hole.end = HoleEnd::To([1.0, 2.0, -4.0]);
        hole.tip_angle = None;
        hole.form = HoleForm::Plain;
        part.steps.push(Step::Hole(hole));
        let d = write(&part, "plate").json;
        assert_eq!(
            d["features"][3],
            json!({ "type": "hole", "position": [1.0, 2.0, 3.0], "direction": [0.0, 0.0, -1.0],
                    "diameter": "d5",
                    "hole": { "type": "counterbore", "cb_diameter": "d8", "cb_depth": "d9", "tip_angle": "d7" },
                    "depth": "d6", "points": { "ids": ["q7", "c1.center"], "sketch": 1 },
                    "id": 4, "name": "Hole1" })
        );
        assert_eq!(
            d["features"][4],
            json!({ "type": "hole", "position": [1.0, 2.0, 3.0], "direction": [0.0, 0.0, -1.0],
                    "diameter": "d5", "hole": { "type": "simple" }, "to": [1.0, 2.0, -4.0],
                    "id": 5, "name": "Hole2" })
        );
    }

    fn fixture(name: &str) -> Part {
        let path = format!("{}/../../tests/fixtures/{name}.ipt", env!("CARGO_MANIFEST_DIR"));
        crate::import(&std::fs::read(path).unwrap(), None).unwrap()
    }

    /// The names of the sketches of a design's `visibility` list.
    fn listed(d: &serde_json::Value, key: &str) -> Vec<String> {
        let ids = super::sketch_visibility(d);
        let ids = if key == "hidden_sketches" { ids.0 } else { ids.1 };
        let name = |id: &u64| {
            let f = d["features"].as_array().unwrap().iter().find(|f| f["id"] == *id);
            f.unwrap()["name"].as_str().unwrap().to_string()
        };
        ids.iter().map(name).collect()
    }

    /// A sketch the file hides is in `visibility.hidden_sketches` by its feature id, a sketch
    /// the file shows that a feature uses in `shown_sketches`; a sketch the importer makes
    /// itself and a shown one that no feature uses are in neither (SolidCraft's default
    /// holds), and a design with neither has no `visibility`. The report item counts the
    /// hidden ones that no feature uses and the shown ones that one uses.
    #[test]
    fn sketches_are_hidden_and_shown_as_the_file_has_them() {
        let part = crate::model::tests::sample();
        let plain = write(&part, "plate");
        assert!(plain.json.get("visibility").is_none());
        assert!(plain.losses.iter().all(|l| l.code != "sketches-hidden"));

        let with = |shown: Option<bool>, base: u64| {
            let mut part = part.clone();
            for step in &mut part.steps {
                if let Step::Sketch(s) = step {
                    s.shown = shown;
                }
            }
            super::write_from(&part, "plate", base)
        };
        let used = plain.json["features"][0]["id"].as_u64().unwrap();
        let hidden = with(Some(false), 0);
        assert_eq!(hidden.json["visibility"], json!({ "hidden_sketches": [used] }));
        // (hidden and used by a feature: every part's normal state, no item)
        assert!(hidden.losses.iter().all(|l| l.code != "sketches-hidden"));
        // the ids are the features', also when they start further up (a part in an assembly)
        assert_eq!(
            with(Some(false), 40).json["visibility"],
            json!({ "hidden_sketches": [used + 40] })
        );
        let shown = with(Some(true), 0);
        assert_eq!(shown.json["visibility"], json!({ "shown_sketches": [used] }));
        let item = shown.losses.iter().find(|l| l.code == "sketches-hidden").unwrap();
        assert_eq!(item.message, "1 sketch that a feature uses is shown, as in Inventor");
        // a shown sketch that no feature uses: SolidCraft shows it by itself
        let mut alone = part.clone();
        alone.steps.retain(|s| matches!(s, Step::Sketch(_)));
        for step in &mut alone.steps {
            if let Step::Sketch(s) = step {
                s.shown = Some(true);
            }
        }
        let written = write(&alone, "plate");
        assert!(written.json.get("visibility").is_none());
        assert!(written.losses.iter().all(|l| l.code != "sketches-hidden"));
        // a hidden one that no feature uses is said
        for step in &mut alone.steps {
            if let Step::Sketch(s) = step {
                s.shown = Some(false);
            }
        }
        let written = write(&alone, "plate");
        assert_eq!(written.json["visibility"], json!({ "hidden_sketches": [used] }));
        let item = written.losses.iter().find(|l| l.code == "sketches-hidden").unwrap();
        assert_eq!(
            (item.severity, item.message.as_str()),
            ("info", "1 sketch that no feature uses is hidden, as in Inventor")
        );
        // the exact body's design and the sketches alone keep the lists
        let exact = super::with_exact_body(&hidden.json, "ISO-10303-21;", "plate");
        assert_eq!(exact["visibility"], hidden.json["visibility"]);
        assert_eq!(super::sketches_only(&hidden.json)["visibility"], hidden.json["visibility"]);
        assert_eq!(
            super::visibility_item(3, 2).unwrap().message,
            "3 sketches that no feature uses are hidden and 2 sketches that a feature uses are shown, as in Inventor"
        );
    }

    /// The flag in the fixtures (FORMAT.md "Sketch", "Shown or hidden"): `bar` hides every
    /// sketch, also "base geometry", which no feature uses; NIST CTC 05 shows `Sketch12`,
    /// which no feature uses, and hides the others.
    #[test]
    fn the_fixtures_sketches_are_hidden_as_the_files_have_them() {
        let sketches = |part: &Part| -> Vec<(String, Option<bool>)> {
            let all = part.steps.iter().filter_map(|s| match s {
                Step::Sketch(s) => Some((s.name.clone(), s.shown)),
                _ => None,
            });
            all.collect()
        };
        let bar = fixture("bar");
        assert!(sketches(&bar).contains(&("base geometry".to_string(), Some(false))));
        assert!(sketches(&bar).iter().all(|s| s.1 == Some(false)), "{:?}", sketches(&bar));
        let d = write(&bar, "bar").json;
        assert_eq!(listed(&d, "hidden_sketches").len(), sketches(&bar).len());
        assert!(listed(&d, "shown_sketches").is_empty());

        let ctc = fixture("nist/INV_nist_ctc_05_asme1_2021");
        let found = sketches(&ctc);
        assert!(found.contains(&("Sketch12".to_string(), Some(true))), "{found:?}");
        let d = write(&ctc, "ctc").json;
        let hidden = listed(&d, "hidden_sketches");
        assert!(!hidden.contains(&"Sketch12".to_string()));
        assert_eq!(hidden.len(), found.iter().filter(|s| s.1 == Some(false)).count());
        assert!(d["visibility"].get("hidden_origin").is_none());
    }
}

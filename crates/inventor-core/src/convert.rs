//! From the decoded design segment to the neutral model (docs/inventor/MAPPING.md).
//!
//! Lengths arrive in cm and leave in mm; angles arrive in radians.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::brep::{Around, Curve, FaceName, GivenEdge, IdEdge, Solid, Surface};
use crate::curve::{Flat, Nurbs};
use crate::drill::{Bodies, Start};
use crate::geom::{
    self, add, cross, dot, hypot, mul, near, num, sub, text, vec3, Frame, Shape, EPS, V2, V3,
};
use crate::model::*;
use crate::nodes::{self as n, Body, Model, Record};
use crate::regions::{self, Piece};
use std::f64::consts::TAU;

/// Why a feature or sketch cannot be converted, in words fit for the loss report.
type Reason = String;
type R<T> = Result<T, Reason>;

/// name, sketch x, sketch y as SolidCraft defines its origin planes
const ORIGIN_PLANES: [(&str, V3, V3); 3] = [
    ("XY", [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ("XZ", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    ("YZ", [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
];

/// The axes SolidCraft gives a sketch on a face with this outward normal.
fn face_axes(normal: [i64; 3]) -> Option<(V3, V3)> {
    Some(match normal {
        [0, 0, 1] => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        [0, 0, -1] => ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        [1, 0, 0] => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        [-1, 0, 0] => ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        [0, 1, 0] => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        [0, -1, 0] => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        _ => return None,
    })
}

fn unit(a: V3) -> R<V3> {
    geom::unit(a).ok_or_else(|| "a direction of length zero".to_string())
}

/// The angle (radians) at which a whole circle is picked: away from angle 0, where SolidCraft
/// puts the seam of a round face, whose straight edge is as near to a point there as the
/// circle is.
const CIRCLE_PICK: f64 = 2.0;

/// The point at `CIRCLE_PICK` on a circle of the stored solid.
fn on_circle(centre: V3, normal: V3, major: V3, radius: f64) -> V3 {
    let (u, v) = (major, cross(normal, major));
    add(
        centre,
        add(
            mul(u, radius * CIRCLE_PICK.cos()),
            mul(v, radius * CIRCLE_PICK.sin()),
        ),
    )
}

/// The most curves and points a 3D sketch is carried over with: a command script draws each
/// with one command, and SolidCraft takes longer for each the more there are (WORKING-NOTES).
const SKETCH3D_MOST: usize = 1000;

/// A name SolidCraft takes for the parameter `name` that none in `taken` has (MAPPING.md
/// "Parameters"); it is taken then.
fn renamed(name: &str, taken: &mut HashSet<String>) -> String {
    let mut base: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if !base.starts_with(|c: char| c.is_ascii_alphabetic()) || RESERVED_NAMES.contains(&base.as_str())
    {
        base = format!("p_{base}");
    }
    let mut new = base.clone();
    let mut k = 1;
    while taken.contains(&new.to_lowercase()) {
        k += 1;
        new = format!("{base}_{k}");
    }
    taken.insert(new.to_lowercase());
    new
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !RESERVED_NAMES.contains(&name)
}

/// Names SolidCraft's expressions keep for themselves and refuse as a parameter name
/// (`parameters.complete` of 0.45.0 and `parameters.add` tried one by one; case-sensitive).
const RESERVED_NAMES: &[&str] = &[
    "pi", "PI", // constants
    "abs", "acos", "acosh", "asin", "asinh", "atan", "atan2", "atanh", "ceil", "cos", "cosh",
    "exp", "floor", "hypot", "ln", "log", "log10", "max", "min", "mod", "pow", "round", "sign",
    "sin", "sinh", "sqrt", "tan", "tanh", "trunc", // functions
    "cm", "deg", "ft", "in", "inch", "km", "m", "mil", "mm", "nm", "rad", "um", "yd", // units
];

/// The sizes of the sheet rule the file's sheet-metal style gives, as expressions.
#[derive(Default)]
struct SheetSizes {
    thickness: Option<String>,
    bend_radius: Option<String>,
}

/// What is known about one sketch while and after it is converted.
#[derive(Default)]
struct SketchState {
    number: u32,
    entities: Vec<u32>,
    transform: u32,
    name: String,
    frame: Option<Frame>,
    /// entity node number -> SolidCraft id
    ids: HashMap<u32, String>,
    /// id -> shape in stored mm, for curves that can bound regions, in the order they were made
    shapes: Vec<(String, Shape)>,
    emitted: bool,
    failed: bool,
    /// Frame of the SolidCraft sketch when it differs from the stored one (on a face)
    out: Option<Frame>,
    /// SolidCraft's sketch normal points against the stored one
    flip: bool,
    /// stored x runs along SolidCraft's y (`None`: along neither)
    swap: Option<bool>,
    /// entity node number -> the ellipse or spline that was made for it, in stored mm
    free: HashMap<u32, Rc<Flat>>,
    /// ids of the origin axes projected into the sketch
    axis_ids: HashSet<String>,
}

impl SketchState {
    fn frame(&self) -> Frame {
        self.frame.expect("a sketch state always has its frame")
    }

    /// A stored 2D position (cm) as the SolidCraft sketch sees it, in mm.
    fn at(&self, x: f64, y: f64) -> V2 {
        match &self.out {
            None => [num(x * 10.0), num(y * 10.0)],
            Some(out) => {
                let p = out.local(self.frame().world(x * 10.0, y * 10.0, 0.0));
                [num(p[0]), num(p[1])]
            }
        }
    }

    fn set_shape(&mut self, id: &str, shape: Shape) {
        match self.shapes.iter_mut().find(|(i, _)| i == id) {
            Some(s) => s.1 = shape,
            None => self.shapes.push((id.to_string(), shape)),
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Extrude,
    Revolve,
    Fillet,
    Chamfer,
    Mirror,
    Hole,
    Pattern,
    /// brings in a finished body
    Body,
    Shell,
    Sweep,
    Loft,
    /// trims a solid at a plane or divides it in two there
    Split,
    /// sheet metal: Face, Plate, Flange, Contour Flange
    Sheet,
}

/// A feature that made it into the model.
struct Built {
    name: String,
    kind: Kind,
    sketch: u32,
    frame: Option<Frame>,
    /// range along the sketch normal, mm from the sketch plane
    low: f64,
    high: f64,
    /// +1 extruded along the normal, -1 against it
    sign: i32,
    operation: Option<Operation>,
    /// loops as polygons in stored sketch mm
    outer: Vec<Vec<V2>>,
    holes: Vec<Vec<V2>>,
    /// world box of what it sweeps
    bbox: Option<[V3; 2]>,
    order: usize,
    /// curve entity number -> (start point number, end point number)
    pieces: HashMap<u32, (u32, u32)>,
    /// names of the further SolidCraft features it became (a hole drilled point by point)
    more: Vec<String>,
    /// regions of its sketch too thin to tell whether they belong to its profile
    slivers: usize,
    /// one point inside each region of its profile, in stored sketch mm
    picks: Vec<V2>,
    /// `low` and `high` are where its caps are (not an estimate of the body's extent)
    exact_range: bool,
    /// an extrude with a length of its own on each side of its sketch plane
    two_sided: bool,
}

impl Built {
    fn new(name: &str, kind: Kind) -> Self {
        Built {
            name: name.to_string(),
            kind,
            sketch: 0,
            frame: None,
            low: 0.0,
            high: 0.0,
            sign: 1,
            operation: None,
            outer: Vec::new(),
            holes: Vec::new(),
            bbox: None,
            order: 0,
            pieces: HashMap::new(),
            more: Vec::new(),
            slivers: 0,
            picks: Vec::new(),
            exact_range: false,
            two_sided: false,
        }
    }
}

struct Line<'a> {
    number: u32,
    points: &'a [u32],
    construction: bool,
    reference: bool,
}

struct Circle<'a> {
    number: u32,
    ends: &'a [u32],
    center: u32,
    radius: f64,
    closed: bool,
    construction: bool,
    reference: bool,
}

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
    reference: bool,
}

/// An ellipse or spline of a sketch as it is drawn: in stored cm.
struct FreeCurve<'a> {
    /// its sketch points: the ends first, then points on it
    points: &'a [u32],
    /// a whole ellipse: centre node, centre, end of the longer half-axis, the shorter one
    ellipse: Option<(u32, V2, V2, f64)>,
    curve: Nurbs,
    /// what it is called in a loss item
    what: &'static str,
    /// what is not kept of it although it is drawn exactly
    note: Option<&'static str>,
    construction: bool,
    projected: bool,
}

enum Geo {
    P(V2),
    L(V2, V2),
    C(V2, f64),
}

#[derive(PartialEq)]
enum Held {
    Yes,
    No,
    Centre,
}

pub(crate) struct Output {
    pub features: Vec<FeatureNote>,
    /// The places in `features` of those whose place in the history is not known (a node
    /// that could not be read, a feature the browser does not list).
    pub unlisted: Vec<usize>,
    pub parameters: Vec<Parameter>,
    pub text_parameters: Vec<TextParameter>,
    pub steps: Vec<Step>,
    pub losses: Vec<Loss>,
    pub counts: Counts,
    /// See `Part::bodies`.
    pub bodies: std::collections::BTreeMap<String, crate::model::StepBodies>,
    /// Whether the part has a sheet-metal Plate: a conversion with a living sheet base may
    /// differ from this one ([`Converter::with_living_sheet`]).
    pub sheet_plate: bool,
    /// The Plate this conversion carried over as a living sheet base (its name).
    pub living_base: Option<String>,
}

pub(crate) struct Converter<'a> {
    m: &'a Model<'a>,
    out: Output,
    /// Whether the features of the part name more than one body (FORMAT.md "The bodies a
    /// feature works on"); only then are bodies named in the output.
    several_bodies: bool,
    /// Body node -> the name of the body in the output, for the bodies a step that is
    /// carried over has made and no later step has joined to another.
    body_names: HashMap<u32, String>,
    /// Every name given to a body so far.
    body_names_used: HashSet<String>,
    /// The body nodes that the features so far (carried over or not) name or bring in.
    bodies_seen: HashSet<u32>,
    /// The body nodes that a step has made under a name (in `body_names` or not).
    bodies_made: HashSet<u32>,
    /// Body node -> the last feature that worked on it under its name, not yet asked whether
    /// its step left the body in more pieces (asked only when a later feature names the body).
    worked_on: HashMap<u32, u32>,
    /// The body nodes that a split which is carried over works on: these get a name also
    /// in a part whose features name one body (MAPPING.md "Split").
    split_bodies: HashSet<u32>,
    /// The `index` of each split that left the solid as it was in the file (the history
    /// kept with the stored solid proves it): it is not carried over.
    inert: &'a HashSet<u32>,
    labels: HashMap<u32, String>,
    /// The feature that was carried over as the part's first sheet base (Face, Plate or
    /// Contour Flange): a second one would be a second sheet body.
    sheet_base: Option<u32>,
    /// Whether the first sheet-metal Plate is carried over as a living flat base from its
    /// sketch, and the sheet-metal entries are read as such. Off, a sheet feature is a lost
    /// feature of a kind not carried over, as for any feature of a kind this crate does not
    /// read.
    living_sheet: bool,
    /// owner -> (class of its label, the entries below it in the browser)
    tree: HashMap<u32, (String, Vec<u32>)>,
    /// (is an edge id, index) -> node number
    by_index: HashMap<(bool, u32), u32>,
    /// index of a face id -> (its name table node number, its key)
    face_ids: HashMap<u32, (u32, u32)>,
    /// (sketch number, entity number) -> entity node number
    attributes: HashMap<(u32, u32), u32>,
    has_attribute: HashSet<u32>,
    /// name table: key -> entry node number
    names: HashMap<u32, u32>,
    /// (name table node number, key) -> entry node number
    table_names: HashMap<(u32, u32), u32>,
    /// curve node number -> edge item node number
    links: HashMap<u32, u32>,
    /// transforms of sketches placed on a face
    on_face: HashSet<u32>,
    sketches: Vec<SketchState>,
    sketch_slot: HashMap<u32, usize>,
    /// feature node number -> what it built, in the order built
    built: Vec<(u32, Built)>,
    /// feature node number -> the names of the features it became
    made: HashMap<u32, Vec<String>>,
    /// running bounding box of the body
    body: Option<[V3; 2]>,
    /// a feature that shapes the body was lost
    unfaithful: bool,
    angle_params: HashSet<u32>,
    /// parameter node number -> emitted name
    param_names: HashMap<u32, String>,
    /// Put in front of every parameter's name (a part inside an assembly: a SolidCraft design
    /// has one list of parameters for all its parts); empty: none.
    param_prefix: &'a str,
    /// curve nodes that some profile loop uses
    profile_curves: HashSet<u32>,
    /// The store of sketch curves, split into its records when a curve is first asked of it.
    curve_store: std::cell::OnceCell<Result<crate::brep::Parsed, String>>,
    /// sketches being converted right now
    emitting: HashSet<u32>,
    /// the final body stored in the file, when it can be read
    solid: Option<&'a Solid>,
    /// the solid body the design knows by this `index`, as it was when it came into the part
    as_made: &'a dyn Fn(u32) -> Result<Solid, String>,
    /// the bodies as they were just before the shell feature with this `index`
    before_shell: &'a dyn Fn(u32) -> Result<Vec<Solid>, String>,
    /// the edges that carried an edge id just before the fillet or chamfer with this `index`
    given_edges: &'a dyn Fn(u32) -> Result<Vec<GivenEdge>, String>,
    /// the edges that carried an edge id just before the feature with this `index` changed
    /// the body (without one: in the final body)
    edges_then: &'a dyn Fn(Option<u32>) -> Result<Vec<IdEdge>, String>,
    /// the bodies just before and just after the step of the feature with this `index`
    around: &'a dyn Fn(u32) -> Result<Around, String>,
    /// what `edges_then` answered, by the feature asked for
    then: RefCell<HashMap<Option<u32>, Rc<Result<Vec<IdEdge>, String>>>>,
    /// the feature being converted (node number); none once all are done
    current: Option<u32>,
    /// the cylinders of the holes written so far, but for countersunk ones and those with a
    /// drill point: a point on the axis, the way the hole runs and the radius (mm)
    hole_walls: Vec<(V3, V3, f64)>,
    /// a point on each face that a shell carried over so far has removed
    opened: Vec<V3>,
    /// `index` of each body that was brought in → the feature that did it
    brought: HashMap<u32, String>,
    /// entry node number → why it was set aside as leaving the body as it is ([`Self::aside`],
    /// [`Self::group`]): a mirror or pattern of it has nothing of it to repeat
    set_aside: HashMap<u32, String>,
    /// The 3D sketches that are carried over, in the order of the history: they go after
    /// every other step (MAPPING.md "3D sketches").
    sketches_3d: Vec<Sketch>,
    /// (sketch name, point): edge projections SolidCraft refused at an earlier try
    avoid: &'a [(String, V3)],
    /// the fillets (by the name of their command) to ask of SolidCraft another way
    fillet_ways: &'a [(String, FilletWay)],
    /// sketch points that are the centre of a hole
    hole_points: HashSet<u32>,
    /// sketch name -> the circles drawn into it for holes made as cuts (centre, radius; mm)
    hole_cuts: HashMap<String, Vec<(V2, f64)>>,
    /// hole feature node number -> designation of its thread
    threads: HashMap<u32, String>,
}

/// Where the walls an extrude made in its own step of the stored solid's history end.
enum StepEnd {
    /// In one plane parallel to the sketch, this far along its normal (mm).
    Flat(f64),
    /// On one face of the body as it was before the step that is no such plane: a point of
    /// that face under the profile, the range of the walls along the sketch normal, and
    /// whether they run along the normal.
    Face(V3, (f64, f64), bool),
}

/// An edge found by its name: a point on it and, when a sketch circle or arc made it, that
/// curve in the part.
struct Named {
    at: V3,
    /// of a straight edge: its two ends, as the feature made it
    line: Option<(V3, V3)>,
    round: Option<Round>,
}

struct Round {
    centre: V3,
    normal: V3,
    radius: f64,
    /// of an arc: its two ends and the point half-way along
    ends: Option<(V3, V3, V3)>,
}

/// A projected curve as its sketch stores it, in mm.
#[derive(Clone, Copy)]
enum Stored {
    Line(V2, V2),
    Circle(V2, f64),
    /// centre, radius, the two ends and the point half-way along
    Arc(V2, f64, V2, V2, V2),
}

/// What the history kept with the stored solid says about the edge of a projected curve
/// (MAPPING.md "Projected curves").
enum Then {
    /// a point on the edge, which projects onto the curve as the sketch stores it, and
    /// whether the edge is straight
    At(V3, bool),
    /// the edge is known and gives another curve, or SolidCraft refused it
    Differs(String),
    /// the history does not say which edge it was
    Unknown(String),
}

/// What the history kept with the stored solid says about the edges of one edge item
/// (MAPPING.md "Edges", rule 0).
struct Given {
    /// A point on each edge the item stood for just before the feature, where the feature
    /// worked on it.
    points: Vec<V3>,
    /// How many of its edges the feature left as they were.
    kept: usize,
    /// Why there is no point, when the history does not answer.
    why: Option<String>,
}

/// Whether the polygons form one piece: each can be reached from the first through polygons
/// that touch or overlap (a corner of one in or on the other). No polygon is no piece.
fn connected(polygons: &[Vec<V2>]) -> bool {
    // a point of `a` inside `b`, or two points of `a` apart on the edge of `b`: pieces that meet
    // at one point only (a tangent, a corner) are bodies of their own in SolidCraft, though the
    // file keeps them as one (`22.10.2025-01.ipt` `Wyciągnięcie proste1`: four)
    let touch = |a: &[V2], b: &[V2]| {
        let [x0, y0, x1, y1] = geom::bbox(b);
        let tol = 1e-6 * (x1 - x0).abs().max((y1 - y0).abs()).max(1.0);
        let on: Vec<V2> = a
            .iter()
            .copied()
            .filter(|&p| geom::edge_distance(b, p) <= tol)
            .collect();
        a.iter()
            .any(|&p| geom::inside(b, p) && geom::edge_distance(b, p) > tol)
            || on.iter().any(|p| {
                on.iter()
                    .any(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 1e3 * tol)
            })
    };
    if polygons.is_empty() {
        return false;
    }
    let mut reached = vec![false; polygons.len()];
    reached[0] = true;
    let mut todo = vec![0];
    while let Some(i) = todo.pop() {
        for j in 0..polygons.len() {
            if !reached[j]
                && (touch(&polygons[i], &polygons[j]) || touch(&polygons[j], &polygons[i]))
            {
                reached[j] = true;
                todo.push(j);
            }
        }
    }
    reached.iter().all(|&r| r)
}

/// One entry of the history.
enum Entry {
    /// A feature that shapes the body.
    Feature(u32),
    /// An entry that leaves the body as it is, and why.
    Aside(u32, &'static str),
    /// An add-in's folder around sketches and work features: it leaves the body as it is.
    Group(u32),
    /// A 3D sketch: it leaves the body as it is.
    Sketch3d(u32),
    /// An entry of a kind that is not known; it may shape the body.
    Unknown(u32),
}

/// Why a suppressed feature is set aside (its loss has the code `suppressed`).
/// The loss for a source `other` of the mirror or pattern `name` (`code` `mirror-source` or
/// `pattern-source`) that is not carried over. `no_geometry`: why it leaves the body as it is
/// (`Converter::no_geometry`); then nothing of it is missing from the body and the loss is
/// `degraded`. Without it the source is a lost feature and the loss is `dropped`, which
/// `oracle::lost_features` counts (MAPPING.md *Mirror*).
fn source_left_out(name: &str, other: &str, no_geometry: Option<&str>, code: &'static str) -> Loss {
    let verb = if code == "mirror-source" {
        "mirror"
    } else {
        "repeat"
    };
    let (severity, message) = match no_geometry {
        Some(why) => ("degraded", format!(
            "{name} does not {verb} {other}, which is not carried over and leaves the body as it is ({why}); there is nothing of it to {verb}"
        )),
        None => ("dropped", format!("{name} does not {verb} {other}, which is not carried over")),
    };
    Loss {
        severity,
        subject: name.to_string(),
        message,
        code,
    }
}

const SUPPRESSED: &str =
    "it is switched off in the file (suppressed), so it is not part of the body";

/// The eight corners of a box.
fn corners(b: &[V3; 2]) -> Vec<V3> {
    (0..8)
        .map(|i| [b[i & 1][0], b[(i >> 1) & 1][1], b[(i >> 2) & 1][2]])
        .collect()
}

fn pair(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

impl<'a> Converter<'a> {
    /// From now on every parameter is named with `prefix` in front (letters, digits and `_`,
    /// starting with a letter: `document::parameter_prefix`), in its own place and wherever
    /// it is used.
    pub(crate) fn with_parameter_prefix(mut self, prefix: &'a str) -> Self {
        self.param_prefix = prefix;
        self
    }

    /// Carries the first sheet-metal Plate over as a living flat base (MAPPING.md "Sheet
    /// metal"). The part is then not the history the file has: the check gives it only when
    /// it measures equal to the file's solid ([`crate::model::Part::living_sheet`]).
    pub(crate) fn with_living_sheet(mut self, on: bool) -> Self {
        self.living_sheet = on;
        self
    }

    pub(crate) fn new(
        m: &'a Model<'a>,
        solid: Option<&'a Solid>,
        as_made: &'a dyn Fn(u32) -> Result<Solid, String>,
        before_shell: &'a dyn Fn(u32) -> Result<Vec<Solid>, String>,
        given_edges: &'a dyn Fn(u32) -> Result<Vec<GivenEdge>, String>,
        edges_then: &'a dyn Fn(Option<u32>) -> Result<Vec<IdEdge>, String>,
        around: &'a dyn Fn(u32) -> Result<Around, String>,
        avoid: &'a [(String, V3)],
        fillet_ways: &'a [(String, FilletWay)],
        inert: &'a HashSet<u32>,
    ) -> Self {
        let mut c = Converter {
            m,
            out: Output {
                features: Vec::new(),
                unlisted: Vec::new(),
                parameters: Vec::new(),
                text_parameters: Vec::new(),
                steps: Vec::new(),
                losses: Vec::new(),
                counts: Counts::default(),
                bodies: Default::default(),
                sheet_plate: false,
                living_base: None,
            },
            sketches_3d: Vec::new(),
            several_bodies: false,
            body_names: HashMap::new(),
            body_names_used: HashSet::new(),
            bodies_seen: HashSet::new(),
            bodies_made: HashSet::new(),
            worked_on: HashMap::new(),
            split_bodies: HashSet::new(),
            inert,
            labels: HashMap::new(),
            sheet_base: None,
            living_sheet: false,
            tree: HashMap::new(),
            by_index: HashMap::new(),
            face_ids: HashMap::new(),
            attributes: HashMap::new(),
            has_attribute: HashSet::new(),
            names: HashMap::new(),
            table_names: HashMap::new(),
            links: HashMap::new(),
            on_face: HashSet::new(),
            sketches: Vec::new(),
            sketch_slot: HashMap::new(),
            built: Vec::new(),
            made: HashMap::new(),
            body: None,
            unfaithful: false,
            angle_params: HashSet::new(),
            param_names: HashMap::new(),
            param_prefix: "",
            profile_curves: HashSet::new(),
            curve_store: std::cell::OnceCell::new(),
            emitting: HashSet::new(),
            solid,
            as_made,
            before_shell,
            given_edges,
            edges_then,
            around,
            then: RefCell::new(HashMap::new()),
            current: None,
            hole_walls: Vec::new(),
            opened: Vec::new(),
            brought: HashMap::new(),
            set_aside: HashMap::new(),
            avoid,
            fillet_ways,
            hole_points: HashSet::new(),
            hole_cuts: HashMap::new(),
            threads: HashMap::new(),
        };
        c.index();
        for r in m.of_type(&[n::ENTITY_REFERENCE]) {
            if let Body::EntityReference { entity, sketch, .. } = r.body {
                if let Some(&node) = c.attributes.get(&(sketch, entity)) {
                    c.profile_curves.insert(node);
                }
            }
        }
        c
    }

    // bookkeeping -------------------------------------------------------------------------------
    fn lose(&mut self, severity: &'static str, subject: &str, message: String, code: &'static str) {
        self.out.losses.push(Loss {
            severity,
            subject: subject.to_string(),
            message,
            code,
        });
    }

    fn index(&mut self) {
        let m = self.m;
        for r in m.records() {
            if r.body == Body::Undecoded {
                continue;
            }
            if let (Some(idx), Body::FaceId { table, key }) = (r.index, &r.body) {
                self.face_ids.entry(idx).or_insert((*table, *key));
            }
            if let Some(idx) = r.index {
                if matches!(r.type_id.as_str(), n::EDGE_ID | n::FEATURE | n::MIRROR) {
                    self.by_index
                        .entry((r.type_id == n::EDGE_ID, idx))
                        .or_insert(r.number);
                }
            }
            match &r.body {
                Body::Label {
                    owner,
                    name,
                    class,
                    children,
                    ..
                } => {
                    if !name.is_empty() {
                        self.labels.entry(*owner).or_insert_with(|| name.clone());
                    }
                    self.tree
                        .entry(*owner)
                        .or_insert_with(|| (class.clone(), children.clone()));
                }
                Body::EntityAttribute {
                    owner,
                    entity_number,
                } => {
                    self.has_attribute.insert(*owner);
                    if let Some(sk) = self.sketch_of(*owner) {
                        if sk != 0 {
                            self.attributes
                                .entry((sk, *entity_number))
                                .or_insert(*owner);
                        }
                    }
                }
                Body::NameTable { entries } => {
                    for &(k, v) in entries {
                        self.names.entry(k).or_insert(v);
                        self.table_names.insert((r.number, k), v);
                    }
                }
                Body::ProjectionLink { curve, edge_item } => {
                    self.links.entry(*curve).or_insert(*edge_item);
                }
                Body::FacePlacement { transform } => {
                    self.on_face.insert(*transform);
                }
                Body::HoleCentres { points } => self.hole_points.extend(points),
                Body::ThreadNote { owner, designation } => {
                    self.threads
                        .entry(*owner)
                        .or_insert_with(|| designation.clone());
                }
                _ => {}
            }
        }
    }

    fn sketch_of(&self, number: u32) -> Option<u32> {
        let m = self.m;
        if let Some(r) = m.get(number) {
            return r.sketch();
        }
        if m.failed.contains_key(&number) {
            return None;
        }
        let t = m.type_of(number)?;
        if Model::known_type(t) {
            return None;
        }
        m.sketch_by_header(number)
            .filter(|&s| m.type_of(s) == Some(n::SKETCH))
    }

    fn name_of(&self, number: u32, fallback: &str) -> String {
        match self.labels.get(&number) {
            Some(name) => name.clone(),
            None => format!("{fallback}{number}"),
        }
    }

    // records -----------------------------------------------------------------------------------
    fn point(&self, number: u32) -> Option<Point> {
        match self.m.get(number)?.body {
            Body::Point {
                x, y, reference, ..
            } => Some(Point { x, y, reference }),
            _ => None,
        }
    }

    fn line(&self, number: u32) -> Option<Line<'a>> {
        match &self.m.get(number)?.body {
            Body::Line {
                points,
                construction,
                reference,
                ..
            } => Some(Line {
                number,
                points,
                construction: *construction,
                reference: *reference,
            }),
            _ => None,
        }
    }

    fn circle(&self, number: u32) -> Option<Circle<'a>> {
        match &self.m.get(number)?.body {
            Body::Circle {
                ends,
                center,
                radius,
                closed,
                construction,
                reference,
                ..
            } => Some(Circle {
                number,
                ends,
                center: *center,
                radius: *radius,
                closed: *closed,
                construction: *construction,
                reference: *reference,
            }),
            _ => None,
        }
    }

    /// The ellipse or spline in the node, as SolidCraft can be given it; `None` when the node
    /// is neither, the reason when it cannot be drawn as the same curve.
    /// The curve `id` of the store of sketch curves as it lies in the sketch with `frame`
    /// (cm): the store keeps it in the part's space, a spline, and what the sketch shows is
    /// that curve seen along the sketch's normal.
    fn curve_of_store(&self, id: u32, frame: Option<Frame>, drawn: bool) -> R<Nurbs> {
        let unread = "its shape is not in the sketch but in the part's store of curves";
        let Some(node) = self.m.bytes_of(crate::brep::SOLID_NODE) else {
            return Err(format!("{unread}, which the file does not have"));
        };
        let parsed = self
            .curve_store
            .get_or_init(|| crate::brep::Parsed::of(node).map_err(|b| b.reasons.join("; ")));
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(why) => return Err(format!("{unread}, which could not be read ({why})")),
        };
        let Some(frame) = frame else {
            return Err(format!(
                "{unread}, and where the sketch lies in the part is not known"
            ));
        };
        let curve = crate::brep::stored_curve(parsed, node, id as i32).map_err(|b| {
            format!(
                "{unread}, as a curve that is not read ({})",
                b.reasons.join("; ")
            )
        })?;
        let Curve::Spline {
            degree,
            knots,
            multiplicities,
            points,
            weights,
            tolerance,
            ..
        } = curve
        else {
            return Err(format!("{unread}, and is not a spline there"));
        };
        if tolerance > 0.0 {
            return Err(format!(
                "{unread}, where only a spline near the true curve is kept (within {} mm), not the curve itself",
                num(tolerance)
            ));
        }
        let local: Vec<V3> = points.iter().map(|p| frame.local(*p)).collect();
        let size = local.iter().flatten().fold(1e-3f64, |s, v| s.max(v.abs()));
        if drawn && local.iter().any(|p| p[2].abs() > 1e-7 * size) {
            return Err(format!(
                "{unread}, and does not lie in the sketch's plane there"
            ));
        }
        Ok(Nurbs {
            degree,
            knots: knots
                .iter()
                .zip(&multiplicities)
                .flat_map(|(k, m)| std::iter::repeat(*k).take(*m))
                .collect(),
            weights: weights.unwrap_or_default(),
            points: local.iter().map(|p| [p[0] / 10.0, p[1] / 10.0]).collect(),
        })
    }

    fn free_curve(&self, number: u32, frame: Option<Frame>) -> Option<R<FreeCurve<'a>>> {
        let projected = self.links.contains_key(&number);
        match &self.m.get(number)?.body {
            Body::Ellipse {
                points,
                center,
                direction,
                radii,
                closed,
                construction,
                reference,
                ..
            } => {
                let (d, [a, b]) = (*direction, *radii);
                let read = || -> R<FreeCurve<'a>> {
                    let c = self.point(*center).ok_or("its centre could not be read")?;
                    if !(a > 1e-9 && b > 1e-9 && a.is_finite() && b.is_finite())
                        || (hypot(d[0], d[1]) - 1.0).abs() > 1e-9
                    {
                        return Err("its axes could not be read".into());
                    }
                    let centre = [c.x, c.y];
                    let common = |curve: Nurbs, ellipse, what, note| FreeCurve {
                        points,
                        ellipse,
                        curve,
                        what,
                        note,
                        construction: *construction,
                        projected: projected || *reference,
                    };
                    if *closed {
                        let (major, minor) = if a >= b {
                            ([c.x + a * d[0], c.y + a * d[1]], b)
                        } else {
                            ([c.x - b * d[1], c.y + b * d[0]], a)
                        };
                        let curve = Nurbs::ellipse(centre, d, a, b, 0.0, TAU);
                        return Ok(common(
                            curve,
                            Some((*center, centre, major, minor)),
                            "an ellipse",
                            None,
                        ));
                    }
                    // a piece: counter-clockwise from its first end to its second
                    let mut angles = [0.0; 2];
                    for (k, angle) in angles.iter_mut().enumerate() {
                        let p = points
                            .get(k)
                            .and_then(|&p| self.point(p))
                            .ok_or("its end points could not be read")?;
                        let (u, v) = (
                            ((p.x - c.x) * d[0] + (p.y - c.y) * d[1]) / a,
                            (-(p.x - c.x) * d[1] + (p.y - c.y) * d[0]) / b,
                        );
                        if (hypot(u, v) - 1.0).abs() > 1e-6 {
                            return Err("its end points do not lie on it".into());
                        }
                        *angle = v.atan2(u);
                    }
                    let sweep = (angles[1] - angles[0]).rem_euclid(TAU);
                    if points.len() < 2 || points[0] == points[1] || sweep < 1e-9 {
                        return Err("its end points could not be read".into());
                    }
                    Ok(common(
                        Nurbs::ellipse(centre, d, a, b, angles[0], sweep),
                        None,
                        "a piece of an ellipse",
                        Some("it is drawn as the same curve, a spline; SolidCraft's sketch has no ellipse with ends, so its centre and axes are not kept"),
                    ))
                };
                Some(
                    read().map_err(|why| {
                        format!("an ellipse in sketch {{}} is not carried over: {why}")
                    }),
                )
            }
            Body::Spline {
                points,
                curve,
                range,
                stored,
                construction,
                reference,
                ..
            } => {
                let fit = self.m.type_of(number) == Some(n::FIT_SPLINE);
                let read = || -> R<FreeCurve<'a>> {
                    let piece = "only a piece of the stored spline is the curve, and the piece is not worked out";
                    let from_store;
                    let curve = match curve {
                        Some(curve) => {
                            let (lo, hi) = curve.range();
                            if (range[0] - lo).abs() > 1e-12 * (hi - lo)
                                || (range[1] - hi).abs() > 1e-12 * (hi - lo)
                            {
                                return Err(piece.into());
                            }
                            curve
                        }
                        None => {
                            from_store =
                                self.curve_of_store(*stored, frame, !(projected || *reference))?;
                            // it is the whole spline when the spline ends where the node's ends are
                            let c = &from_store.points;
                            let size = c.iter().flatten().fold(1e-3f64, |s, v| s.max(v.abs()));
                            let (first, last) = (c[0], c[c.len() - 1]);
                            let at = |k: usize| {
                                points
                                    .get(k)
                                    .and_then(|&p| self.point(p))
                                    .map(|p| [p.x, p.y])
                            };
                            let near = |a: Option<V2>, b: V2| {
                                a.is_some_and(|a| hypot(a[0] - b[0], a[1] - b[1]) <= 1e-6 * size)
                            };
                            let whole = (near(at(0), first) && near(at(1), last))
                                || (near(at(0), last) && near(at(1), first));
                            if !whole {
                                return Err(piece.into());
                            }
                            &from_store
                        }
                    };
                    if let Some(why) = curve.refused() {
                        return Err(format!("it is {why}"));
                    }
                    Ok(FreeCurve {
                        points,
                        ellipse: None,
                        curve: curve.clone(),
                        what: "a spline",
                        note: fit.then_some("it is drawn as the same curve by its control points; its fit points and their handles are not kept"),
                        construction: *construction,
                        projected: projected || *reference,
                    })
                };
                Some(
                    read().map_err(|why| {
                        format!("a spline in sketch {{}} is not carried over: {why}")
                    }),
                )
            }
            _ => None,
        }
    }

    fn ends_of(&self, ln: &Line) -> Option<(Point, Point)> {
        Some((
            self.point(*ln.points.first()?)?,
            self.point(*ln.points.get(1)?)?,
        ))
    }

    // parameters --------------------------------------------------------------------------------
    fn parameters(&mut self) {
        let m = self.m;
        for r in m.of_type(&[n::ANGLE]) {
            if let Body::Constraint {
                parameter,
                parameter_is_ref: true,
                ..
            } = r.body
            {
                self.angle_params.insert(parameter);
            }
        }
        for f in m.of_type(&[n::FEATURE]) {
            if let Body::Feature { properties } = &f.body {
                if self.kind_of(f) == Some(Kind::Extrude) && properties.len() > 5 {
                    self.angle_params.insert(properties[5]);
                }
                if self.kind_of(f) == Some(Kind::Revolve) {
                    self.angle_params.insert(properties[4]);
                }
            }
        }
        struct P<'p> {
            number: u32,
            name: &'p str,
            unit: u32,
            formula: u32,
            value: f64,
        }
        let params: Vec<P> = m
            .of_type(&[n::PARAMETER])
            .filter_map(|r| match &r.body {
                Body::Parameter {
                    name,
                    unit,
                    formula,
                    value,
                } => Some(P {
                    number: r.number,
                    name,
                    unit: *unit,
                    formula: *formula,
                    value: *value,
                }),
                _ => None,
            })
            .collect();
        let mut safe: HashMap<&str, String> = HashMap::new();
        let mut taken: HashSet<String> = HashSet::new();
        for p in &params {
            if !p.name.is_empty() && !safe.contains_key(p.name) && valid_name(p.name) {
                safe.insert(p.name, p.name.to_string());
                taken.insert(p.name.to_lowercase());
            }
        }
        for p in &params {
            if !p.name.is_empty() && !safe.contains_key(p.name) {
                let new = renamed(p.name, &mut taken);
                self.lose(
                    "degraded",
                    p.name,
                    format!("parameter {} is renamed to {new}", p.name),
                    "param-name",
                );
                safe.insert(p.name, new);
            }
        }
        self.text_parameters(&mut taken);
        // inside an assembly every name gets the part's prefix: the names stay apart as they were
        if !self.param_prefix.is_empty() {
            for name in safe.values_mut() {
                *name = format!("{}{name}", self.param_prefix);
            }
        }
        // name -> the parameter that stands for it
        let mut first: HashMap<&str, usize> = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            if !p.name.is_empty() {
                first.entry(p.name).or_insert(i);
                self.param_names.insert(p.number, safe[p.name].clone());
            }
        }
        let angle_names: HashSet<&str> = params
            .iter()
            .filter(|p| !p.name.is_empty() && self.angle_params.contains(&p.number))
            .map(|p| p.name)
            .collect();

        struct Walk<'w, 'p> {
            params: &'w [P<'p>],
            first: &'w HashMap<&'p str, usize>,
            safe: &'w HashMap<&'p str, String>,
            angle_names: &'w HashSet<&'p str>,
            done: HashSet<&'p str>,
            active: HashSet<&'p str>,
        }
        fn quantity_of(c: &Converter, w: &Walk, p: &P) -> Quantity {
            if w.angle_names.contains(p.name) {
                Quantity::Angle
            } else {
                match c.unit_kind(p.unit) {
                    Some("angle") => Quantity::Angle,
                    Some("number") => Quantity::Number,
                    _ => Quantity::Length,
                }
            }
        }
        /// The formula of parameter `i`, which is of sums, differences, products and
        /// quotients, in SolidCraft's words; `None` unless every part of it can be said and
        /// SolidCraft comes to the value the file has for the parameter (MAPPING.md
        /// "Parameters"). The parameters it names are emitted first.
        fn formula_of<'p>(
            c: &mut Converter,
            w: &mut Walk<'_, 'p>,
            i: usize,
            quantity: Quantity,
        ) -> Option<String> {
            use crate::formula::{self, Formula, Written};
            let m = c.m;
            let p = &w.params[i];
            let tree = formula::read(m, p.formula)?;
            let mut named: Vec<(u32, usize)> = Vec::new();
            for node in tree.parameters() {
                let name = match m.get_as(node, n::PARAMETER).map(|r| &r.body) {
                    Some(Body::Parameter { name, .. })
                        if !name.is_empty() && name != p.name && !w.active.contains(name.as_str()) =>
                    {
                        name.as_str()
                    }
                    _ => return None,
                };
                named.push((node, *w.first.get(name)?));
            }
            for &(_, at) in &named {
                put(c, w, at);
            }
            // (powers of length, of angle) and the value as SolidCraft has it
            let powers = |q: Quantity| match q {
                Quantity::Length => (1, 0),
                Quantity::Angle => (0, 1),
                Quantity::Number => (0, 0),
            };
            let said = |q: Quantity, v: f64| match q {
                Quantity::Length => v * 10.0,
                Quantity::Angle => v.to_degrees(),
                Quantity::Number => v,
            };
            // a number as short as the other values are written when that is the same number
            let number = |v: f64| {
                let short = text(v);
                match short.parse::<f64>() {
                    Ok(r) if (r - v).abs() <= 1e-12 * v.abs().max(1.0) => (r, short),
                    _ => (v, formula::exact(v)),
                }
            };
            let mut leaf = |f: &Formula| match f {
                Formula::Number { value, unit } => {
                    let kind = match &m.get_as(*unit, n::UNIT)?.body {
                        Body::Unit { over, under } if under.is_empty() && over.len() == 1 => {
                            n::formula_unit_kind(m.type_of(over[0])?)?
                        }
                        _ => return None,
                    };
                    let (q, unit) = match kind {
                        "length" => (Quantity::Length, " mm"),
                        "angle" => (Quantity::Angle, " deg"),
                        _ => (Quantity::Number, ""),
                    };
                    let (v, digits) = number(said(q, *value));
                    let (length, angle) = powers(q);
                    Some(Written::leaf(v, length, angle, format!("{digits}{unit}")))
                }
                Formula::Parameter(node) => {
                    let q = &w.params[named.iter().find(|(n, _)| n == node)?.1];
                    let quantity = quantity_of(c, w, q);
                    let (length, angle) = powers(quantity);
                    Some(Written::leaf(
                        said(quantity, q.value),
                        length,
                        angle,
                        w.safe[q.name].clone(),
                    ))
                }
                _ => None,
            };
            let written = formula::write(&tree, &mut leaf)?;
            let want = said(quantity, p.value);
            (powers(quantity) == (written.length, written.angle)
                && (written.value - want).abs() <= 1e-9 * want.abs().max(1.0))
            .then_some(written.text)
        }
        fn put<'p>(c: &mut Converter, w: &mut Walk<'_, 'p>, i: usize) {
            let p = &w.params[i];
            if w.done.contains(p.name) || w.active.contains(p.name) {
                return;
            }
            w.active.insert(p.name);
            let m = c.m;
            let quantity = quantity_of(c, w, p);
            let value = match quantity {
                Quantity::Angle => format!("{} deg", text(p.value.to_degrees())),
                Quantity::Length => format!("{} mm", text(p.value * 10.0)),
                Quantity::Number => text(p.value),
            };
            let mut expression = value.clone();
            let mut literal = true;
            let ftype = if p.formula != 0 {
                m.type_of(p.formula)
            } else {
                None
            };
            let formula = if p.formula != 0 {
                m.get(p.formula)
            } else {
                None
            };
            match (ftype, formula.map(|f| &f.body)) {
                (Some(n::FORMULA_PARAMETER), Some(Body::FormulaParameter { operand })) => {
                    let target = match m.get_as(*operand, n::PARAMETER).map(|r| &r.body) {
                        Some(Body::Parameter { name, .. }) if !name.is_empty() && name != p.name && !w.active.contains(name.as_str()) => Some(name.as_str()),
                        _ => None,
                    };
                    match target.and_then(|t| w.first.get_key_value(t)) {
                        Some((&name, &at)) => {
                            put(c, w, at);
                            expression = w.safe[name].clone();
                            literal = false;
                        }
                        None => c.lose(
                            "degraded",
                            p.name,
                            format!("parameter {} refers to a parameter that was not found; its value {value} is kept", p.name),
                            "param-formula",
                        ),
                    }
                }
                (Some(n::FORMULA_NUMBER), Some(_)) => {}
                _ if p.formula != 0 => match formula_of(c, w, i, quantity) {
                    Some(formula) => {
                        expression = formula;
                        literal = false;
                    }
                    None => c.lose("degraded", p.name, format!("the formula of parameter {} is not carried over; its value {value} is kept", p.name), "param-formula"),
                },
                _ => {}
            }
            c.out.parameters.push(Parameter {
                name: w.safe[p.name].clone(),
                expression,
                quantity,
                literal,
            });
            w.active.remove(p.name);
            w.done.insert(p.name);
        }
        let mut walk = Walk {
            params: &params,
            first: &first,
            safe: &safe,
            angle_names: &angle_names,
            done: HashSet::new(),
            active: HashSet::new(),
        };
        for (i, p) in params.iter().enumerate() {
            if !p.name.is_empty() && first[p.name] == i {
                put(self, &mut walk, i);
            }
        }
    }

    /// The parameters that hold a text (MAPPING.md "Parameters"); `taken` are the names the
    /// other parameters have.
    fn text_parameters(&mut self, taken: &mut HashSet<String>) {
        let m = self.m;
        let nodes: Vec<u32> = m.numbers_of(n::TEXT_PARAMETER).collect();
        for node in nodes {
            let Some((name, text)) = crate::formula::text_parameter(m, node) else {
                self.lose(
                    "dropped",
                    "Text parameter",
                    "a text parameter could not be read and is not carried over".into(),
                    "param-text",
                );
                continue;
            };
            // a command says a text between quotes of one kind
            if name.is_empty() || (text.contains('"') && text.contains('\'')) {
                let why = if name.is_empty() {
                    "it has no name"
                } else {
                    "it holds both kinds of quotation marks"
                };
                self.lose(
                    "dropped",
                    &name,
                    format!("the text parameter {name} with the text {text:?} is not carried over: {why}"),
                    "param-text",
                );
                continue;
            }
            let new = if valid_name(&name) && taken.insert(name.to_lowercase()) {
                name.clone()
            } else {
                let new = renamed(&name, taken);
                self.lose(
                    "degraded",
                    &name,
                    format!("parameter {name} is renamed to {new}"),
                    "param-name",
                );
                new
            };
            self.out.text_parameters.push(TextParameter {
                name: format!("{}{new}", self.param_prefix),
                text,
            });
        }
    }

    /// `length`, `angle` or `number` when the parameter's unit node says so.
    fn unit_kind(&self, unit: u32) -> Option<&'static str> {
        match &self.m.get_as(unit, n::UNIT)?.body {
            Body::Unit { over, under } if under.is_empty() && over.len() == 1 => {
                n::unit_kind(self.m.type_of(over[0])?)
            }
            _ => None,
        }
    }

    /// The emitted name of a parameter node.
    fn parameter(&self, number: u32) -> Option<&str> {
        self.param_names.get(&number).map(String::as_str)
    }

    fn parameter_value(&self, number: u32) -> Option<f64> {
        match self.m.get_as(number, n::PARAMETER)?.body {
            Body::Parameter { value, .. } => Some(value),
            _ => None,
        }
    }

    // sketches ----------------------------------------------------------------------------------
    fn sketch_slot(&mut self, number: u32) -> R<usize> {
        if let Some(&slot) = self.sketch_slot.get(&number) {
            return Ok(slot);
        }
        let Some(Body::Sketch {
            entities,
            transform,
        }) = self.m.get_as(number, n::SKETCH).map(|r| &r.body)
        else {
            return Err("its sketch could not be read".into());
        };
        let Some(Body::Transform { matrix: t }) =
            self.m.get_as(*transform, n::TRANSFORM).map(|r| &r.body)
        else {
            return Err("the placement of its sketch could not be read".into());
        };
        let col = |j: usize| [t[0][j], t[1][j], t[2][j]];
        let frame = Frame {
            origin: mul(col(3), 10.0),
            x: unit(col(0))?,
            y: unit(col(1))?,
            normal: unit(col(2))?,
        };
        let state = SketchState {
            number,
            entities: entities.clone(),
            transform: *transform,
            name: self.name_of(number, "Sketch"),
            frame: Some(frame),
            swap: Some(false),
            ..Default::default()
        };
        self.sketches.push(state);
        self.sketch_slot.insert(number, self.sketches.len() - 1);
        Ok(self.sketches.len() - 1)
    }

    /// The slot of a sketch, converting the sketch first if that has not happened.
    fn need_sketch(&mut self, number: u32) -> R<usize> {
        let slot = self.sketch_slot(number)?;
        if self.sketches[slot].failed {
            return Err(format!(
                "its sketch {} was not carried over",
                self.sketches[slot].name
            ));
        }
        if self.emitting.contains(&number) {
            return Err("its sketch depends on itself".into());
        }
        if !self.sketches[slot].emitted {
            let (mark, lost) = (self.out.steps.len(), self.out.losses.len());
            let mut st = std::mem::take(&mut self.sketches[slot]);
            st.emitted = true;
            self.emitting.insert(number);
            let result = self.emit_sketch(&mut st);
            self.emitting.remove(&number);
            let name = st.name.clone();
            if result.is_err() {
                st.failed = true;
                st.ids.clear();
                st.shapes.clear();
            }
            self.sketches[slot] = st;
            if let Err(reason) = result {
                self.out.steps.truncate(mark);
                self.out.losses.truncate(lost);
                // sketches it had made on the way for their curves went with it
                let kept: HashSet<&str> = self
                    .out
                    .steps
                    .iter()
                    .filter_map(|s| match s {
                        Step::Sketch(s) => Some(s.name.as_str()),
                        _ => None,
                    })
                    .collect();
                for other in self
                    .sketches
                    .iter_mut()
                    .filter(|o| o.emitted && !o.failed && !kept.contains(o.name.as_str()))
                {
                    other.emitted = false;
                    other.ids.clear();
                    other.shapes.clear();
                }
                self.lose(
                    "dropped",
                    &name,
                    format!("sketch {name} could not be converted ({reason})"),
                    "sketch-error",
                );
                return Err(format!("its sketch {name} was not carried over"));
            }
        }
        Ok(slot)
    }

    /// (point on a body face in the sketch plane, SolidCraft's frame there)
    fn face_pick(&self, st: &SketchState) -> Option<(V3, Frame)> {
        let f = st.frame();
        if self.unfaithful {
            // the body is no longer the one the file had: a pick could land anywhere
            return None;
        }
        let mut order: Vec<&Built> = self.built.iter().map(|(_, b)| b).collect();
        order.sort_by_key(|b| b.order);
        for b in order {
            if b.kind != Kind::Extrude
                || !matches!(b.operation, Some(Operation::New | Operation::Join))
                || b.outer.is_empty()
            {
                continue;
            }
            let Some(bf) = b.frame else { continue };
            if (dot(bf.normal, f.normal).abs() - 1.0).abs() > 1e-9 {
                continue;
            }
            for (h, outward) in [(b.high, bf.normal), (b.low, mul(bf.normal, -1.0))] {
                if dot(sub(bf.world(0.0, 0.0, h), f.origin), f.normal).abs() > 1e-6 {
                    continue;
                }
                if b.operation == Some(Operation::Join) && h.abs() < 1e-9 {
                    continue; // where a join starts it usually sits on the body: no face there
                }
                // a shell has removed this cap: what is left of it is the rim of the wall
                if self.opened.iter().any(|&w| {
                    let l = bf.local(w);
                    (l[2] - h).abs() <= 1e-6 && geom::inside(&b.outer[0], [l[0], l[1]])
                }) {
                    continue;
                }
                let key = [
                    outward[0].round_ties_even(),
                    outward[1].round_ties_even(),
                    outward[2].round_ties_even(),
                ];
                let Some((ax, ay)) = face_axes([key[0] as i64, key[1] as i64, key[2] as i64])
                else {
                    continue;
                };
                if !near(key, outward, 1e-9) {
                    continue;
                }
                let later: Vec<[V3; 2]> = self
                    .built
                    .iter()
                    .filter(|(_, o)| o.order > b.order)
                    .filter_map(|(_, o)| o.bbox)
                    .collect();
                let rounds = self.rounds();
                let free = |p: V2| {
                    let w = bf.world(p[0], p[1], h);
                    !later.iter().any(|[lo, hi]| {
                        (0..3).all(|i| lo[i] - 1e-6 <= w[i] && w[i] <= hi[i] + 1e-6)
                    }) && !rounds
                        .iter()
                        .any(|&(solid, face)| crate::blend::in_round(solid, face, w))
                };
                // SolidCraft refuses a pick closer to another face than a thousandth of the body's size
                let size = self
                    .body
                    .map_or(0.0, |[lo, hi]| dot(sub(hi, lo), sub(hi, lo)).sqrt());
                let Some(p) = geom::interior_point(&b.outer[0], &b.holes, &free, 3e-3 * size)
                else {
                    continue;
                };
                let o = mul(outward, dot(f.origin, outward)); // the part origin dropped onto the face plane
                return Some((
                    bf.world(p[0], p[1], h),
                    Frame {
                        origin: o,
                        x: ax,
                        y: ay,
                        normal: outward,
                    },
                ));
            }
        }
        None
    }

    /// The faces of the final body that the fillets carried over so far left: where they
    /// are, the faces beside them are gone (MAPPING.md "Sketch on a face").
    fn rounds(&self) -> Vec<(&'a Solid, &'a crate::brep::Face)> {
        let Some(solid) = self.solid else {
            return Vec::new();
        };
        let fillets: HashSet<u32> = self
            .built
            .iter()
            .filter(|(_, b)| b.kind == Kind::Fillet)
            .filter_map(|(f, _)| self.m.get(*f)?.index)
            .collect();
        solid
            .faces
            .iter()
            .filter(|f| {
                f.blends
                    .iter()
                    .any(|(feature, _)| fillets.contains(feature))
            })
            .map(|f| (solid, f))
            .collect()
    }

    fn items(&mut self) -> &mut Vec<Item> {
        match self.out.steps.last_mut() {
            Some(Step::Sketch(s)) => &mut s.items,
            _ => unreachable!("sketch items are made while their sketch is the last step"),
        }
    }

    fn emit_sketch(&mut self, st: &mut SketchState) -> R<()> {
        let m = self.m;
        let f = st.frame();
        let mut plane = None;
        let mut normal = cross(f.x, f.y);
        if near(f.origin, [0.0; 3], EPS) {
            for (name, px, py) in ORIGIN_PLANES {
                if near(f.x, px, EPS) && near(f.y, py, EPS) {
                    plane = Some(SketchPlane::Origin(name));
                }
            }
        }
        let mut frame = f;
        if plane.is_none() && self.on_face.contains(&st.transform) {
            match self.face_pick(st) {
                Some((at, out)) => {
                    plane = Some(SketchPlane::Face(vec3(at)));
                    normal = out.normal;
                    let ex = [dot(f.x, out.x), dot(f.x, out.y)];
                    st.swap = if (ex[0].abs() - 1.0).abs() < 1e-9 {
                        Some(false)
                    } else if (ex[1].abs() - 1.0).abs() < 1e-9 {
                        Some(true)
                    } else {
                        None
                    };
                    let same = near(out.origin, f.origin, 1e-6) && near(out.x, f.x, EPS) && near(out.y, f.y, EPS);
                    st.out = (!same).then_some(out);
                    frame = out;
                }
                None => self.lose(
                    "degraded",
                    &st.name,
                    format!("sketch {} was placed on a face; it is now a free plane at the same position", st.name),
                    "sketch-face",
                ),
            }
        }
        st.flip = dot(normal, f.normal) < 0.0;
        let turned = st.out.is_some_and(|out| {
            dot(f.x, out.x) * dot(f.y, out.y) - dot(f.x, out.y) * dot(f.y, out.x) < 0.0
        });

        let mut entities: Vec<u32> = Vec::new();
        for &e in &st.entities {
            if e != 0 && !entities.contains(&e) {
                entities.push(e);
            }
        }
        let lines: Vec<Line> = entities.iter().filter_map(|&e| self.line(e)).collect();
        let all_circles: Vec<Circle> = entities.iter().filter_map(|&e| self.circle(e)).collect();

        // Projected curves in the same place of the sketch: SolidCraft projects into a place
        // once, so each later one (key) is the first one (value). `bound`: the first ones that
        // bound a profile, themselves or through a later one.
        let mut twins: HashMap<u32, u32> = HashMap::new();
        let mut bound: HashSet<u32> = HashSet::new();
        {
            let is_projected =
                |number: u32, reference: bool| reference || self.links.contains_key(&number);
            let mut placed: Vec<(u32, Stored)> = Vec::new();
            let stored = lines
                .iter()
                .filter(|ln| {
                    // a line without a link that lies on an origin axis is that axis, unless
                    // it bounds a profile
                    is_projected(ln.number, ln.reference)
                        && (self.links.contains_key(&ln.number)
                            || self.profile_curves.contains(&ln.number)
                            || self.on_axis(st, ln).is_none())
                })
                .filter_map(|ln| Some((ln.number, self.stored_line(ln)?)))
                .chain(
                    all_circles
                        .iter()
                        .filter(|c| is_projected(c.number, c.reference))
                        .filter_map(|c| Some((c.number, self.stored_curve(c)?))),
                );
            for (number, stored) in stored {
                let first = match placed
                    .iter()
                    .find(|(_, other)| Self::same_place(other, &stored))
                {
                    Some(&(first, _)) => {
                        twins.insert(number, first);
                        first
                    }
                    None => {
                        placed.push((number, stored));
                        number
                    }
                };
                if self.profile_curves.contains(&number) {
                    bound.insert(first);
                }
            }
        }

        // projected arcs: the sketches they come from are made first
        // projected curves that are drawn instead, with the reason
        let mut drawn: HashMap<u32, String> = HashMap::new();
        let mut borrowed: Vec<(usize, ArcSource)> = Vec::new();
        for (i, c) in all_circles.iter().enumerate() {
            if c.closed
                || !(c.reference || self.links.contains_key(&c.number))
                || twins.contains_key(&c.number)
            {
                continue;
            }
            let found = self.arc_source(st, c).and_then(|(sketch, node)| {
                let slot = self.need_sketch(sketch).ok()?;
                Some(ArcSource::Sketch {
                    sketch: self.sketches[slot].name.clone(),
                    curve: self.sketches[slot].ids.get(&node)?.clone(),
                })
            });
            let found = match found {
                Some(source) => Ok(source),
                None => self
                    .stored_curve(c)
                    .ok_or_else(|| "its end points could not be read".to_string())
                    .and_then(|stored| self.source(st, c.number, &stored))
                    .map(|at| ArcSource::Edge(vec3(at))),
            };
            match found {
                Ok(source) => borrowed.push((i, source)),
                Err(why) => {
                    drawn.insert(c.number, why);
                }
            }
        }
        self.out.steps.push(Step::Sketch(Sketch {
            name: st.name.clone(),
            plane: plane.unwrap_or(SketchPlane::Free),
            frame,
            items: Vec::new(),
            wires: Vec::new(),
            shown: self.m.sketch_shown(st.number),
        }));
        let mut arcs = 0;
        // projected points made so far: SolidCraft numbers them `p1`, `p2`, ... through the sketch
        let mut linked = 0;
        for (i, source) in borrowed {
            let c = &all_circles[i];
            let read = match c.ends {
                [a, b, ..] => self
                    .point(*a)
                    .zip(self.point(*b))
                    .zip(self.point(c.center))
                    .map(|((pa, pb), pc)| (*a, *b, pa, pb, pc)),
                _ => None,
            };
            let (a, b, pa, pb, pc) =
                read.ok_or_else(|| "a projected arc without end points".to_string())?;
            arcs += 1;
            let id = format!("a{arcs}");
            // one that no profile uses is only there to be referred to: it must not cut regions
            let construction = !bound.contains(&c.number);
            // SolidCraft runs a projected arc counter-clockwise in the sketch it lands in
            let ((start, ps), (end, pe)) = if turned {
                ((b, pb), (a, pa))
            } else {
                ((a, pa), (b, pb))
            };
            let body = match source {
                ArcSource::Edge(_) => self.edge_body(c.number),
                ArcSource::Sketch { .. } => None,
            };
            self.items().push(Item::ProjectedArc {
                id: id.clone(),
                source,
                center_at: st.at(pc.x, pc.y),
                start_at: st.at(ps.x, ps.y),
                end_at: st.at(pe.x, pe.y),
                construction,
                body,
            });
            st.ids.insert(c.number, id.clone());
            for point in [c.center, start, end] {
                linked += 1;
                st.ids.entry(point).or_insert_with(|| format!("p{linked}"));
            }
            if !construction {
                let from = (pa.y - pc.y).atan2(pa.x - pc.x);
                let mut to = (pb.y - pc.y).atan2(pb.x - pc.x);
                if to <= from {
                    to += 2.0 * std::f64::consts::PI;
                }
                st.set_shape(
                    &id,
                    Shape::Arc([pc.x * 10.0, pc.y * 10.0], c.radius * 10.0, from, to),
                );
            }
        }
        let (mut constraints, mut others) = (Vec::new(), Vec::new());
        for &e in &entities {
            let t = m.type_of(e).unwrap_or("");
            if matches!(
                t,
                n::POINT | n::LINE | n::CIRCLE | n::ELLIPSE | n::FIT_SPLINE | n::CURVE
            ) {
                if m.get(e).is_none() {
                    others.push(e);
                }
            } else if n::constraint_arity(t).is_some()
                || n::is_dimension(t)
                || !self.has_attribute.contains(&e)
            {
                constraints.push(e);
            } else {
                others.push(e);
            }
        }
        let point = |c: &Self, e: u32| {
            c.point(e)
                .ok_or_else(|| "a point of a curve could not be read".to_string())
        };
        let place = |c: &Self, st: &SketchState, e: u32| -> R<(Place, V2)> {
            let p = c.point(e);
            match st.ids.get(&e) {
                Some(id) => Ok((
                    Place::Id(id.clone()),
                    p.map_or([0.0, 0.0], |p| st.at(p.x, p.y)),
                )),
                None => {
                    let p = p.ok_or_else(|| "a point of a curve could not be read".to_string())?;
                    Ok((Place::At(st.at(p.x, p.y)), st.at(p.x, p.y)))
                }
            }
        };

        // 1. lines
        let mut count = 0;
        let mut axes: Vec<(&'static str, String)> = Vec::new();
        let axis_of: HashMap<u32, Option<&'static str>> = lines
            .iter()
            .filter(|ln| ln.reference && !self.links.contains_key(&ln.number))
            // SolidCraft's projected axis is a short line about the origin: a line on an axis
            // that bounds a profile is drawn with its own ends instead
            .filter(|ln| !self.profile_curves.contains(&ln.number))
            .map(|ln| (ln.number, self.on_axis(st, ln)))
            .collect();
        for ln in &lines {
            if ln.reference || self.links.contains_key(&ln.number) {
                let axis = axis_of.get(&ln.number).copied().flatten();
                if let Some(axis) = axis {
                    if let Some((_, id)) = axes.iter().find(|(a, _)| *a == axis) {
                        // an axis can be projected once: further pieces are that line
                        st.ids.insert(ln.number, id.clone());
                        continue;
                    }
                }
                if let Some(&first) = twins.get(&ln.number) {
                    self.twin(st, "edge", ln.number, first, &[], &[]);
                    continue;
                }
                let found = match (axis, self.stored_line(ln)) {
                    (Some(_), _) => Err(String::new()),
                    (None, Some(stored)) => self.source(st, ln.number, &stored),
                    (None, None) => Err("its end points could not be read".into()),
                };
                let source = match (axis, found) {
                    (Some(axis), _) => Some(ProjectionSource::Axis(axis)),
                    (None, Ok(at)) => Some(ProjectionSource::Edge(vec3(at))),
                    (None, Err(why)) => {
                        drawn.insert(ln.number, why);
                        None
                    }
                };
                if let Some(source) = source {
                    // one that no profile uses is only there to be referred to: it must not cut regions
                    let construction = axis.is_some()
                        || !(self.profile_curves.contains(&ln.number)
                            || bound.contains(&ln.number));
                    let (pa, pb) = self
                        .ends_of(ln)
                        .ok_or_else(|| "a projected line without end points".to_string())?;
                    count += 1;
                    linked += 2;
                    let id = format!("l{count}");
                    let body = match source {
                        ProjectionSource::Edge(_) => self.edge_body(ln.number),
                        ProjectionSource::Axis(_) => None,
                    };
                    self.items().push(Item::Projection {
                        id: id.clone(),
                        source,
                        ends: [st.at(pa.x, pa.y), st.at(pb.x, pb.y)],
                        construction,
                        body,
                    });
                    st.ids.insert(ln.number, id.clone());
                    if let Some(axis) = axis {
                        axes.push((axis, id.clone()));
                        st.axis_ids.insert(id.clone());
                    }
                    if !construction {
                        st.set_shape(&id, self.segment(pa, pb));
                    }
                    continue;
                }
            }
            // a projected line whose source is not known is drawn where the file has it
            let stand_in = drawn.remove(&ln.number);
            let as_construction = match stand_in {
                Some(_) => !bound.contains(&ln.number),
                None => ln.construction,
            };
            if ln.points.len() < 2 {
                return Err("a line without end points".into());
            }
            let (a, b) = (ln.points[0], ln.points[1]);
            let (pa, pb) = (point(self, a)?, point(self, b)?);
            if a == b || hypot(pa.x - pb.x, pa.y - pb.y) < 1e-9 {
                self.lose(
                    "dropped",
                    &st.name,
                    format!(
                        "a line of length zero in sketch {} is not carried over",
                        st.name
                    ),
                    "sketch-entity",
                );
                continue;
            }
            let ((place_a, at_a), (place_b, at_b)) = (place(self, st, a)?, place(self, st, b)?);
            count += 1;
            let id = format!("l{count}");
            self.items().push(Item::Line {
                id: id.clone(),
                a: place_a,
                b: place_b,
                ends: [at_a, at_b],
                construction: as_construction,
            });
            if let Some(why) = stand_in {
                self.stands_in(st, "edge", &id, why);
            }
            st.ids.insert(ln.number, id.clone());
            if !as_construction {
                st.set_shape(&id, self.segment(pa, pb));
            }
            st.ids.entry(a).or_insert_with(|| format!("{id}.start"));
            st.ids.entry(b).or_insert_with(|| format!("{id}.end"));
        }

        // 2. free points that constraints or dimensions use
        // points that get their id from the circle or arc they belong to
        let centres: HashSet<u32> = all_circles
            .iter()
            .flat_map(|c| {
                std::iter::once(c.center)
                    .chain(c.ends.iter().take(if c.closed { 0 } else { 2 }).copied())
            })
            .chain(
                entities
                    .iter()
                    .filter_map(|&e| match self.free_curve(e, None) {
                        Some(Ok(FreeCurve {
                            ellipse: Some((centre, ..)),
                            ..
                        })) => Some(centre),
                        _ => None,
                    }),
            )
            .collect();
        let mut used = Vec::new();
        for &e in &constraints {
            if let Some(Body::Constraint { items, .. }) = m.get(e).map(|r| &r.body) {
                used.extend(items.iter().copied().filter(|&i| self.point(i).is_some()));
            }
        }
        // and the centres of holes
        used.extend(
            entities
                .iter()
                .copied()
                .filter(|e| self.hole_points.contains(e) && self.point(*e).is_some()),
        );
        for e in used {
            if st.ids.contains_key(&e) || centres.contains(&e) {
                continue;
            }
            let p = point(self, e)?;
            if p.reference && p.x.abs() < 1e-9 && p.y.abs() < 1e-9 && st.out.is_none() {
                st.ids.insert(e, "origin".into());
                continue;
            }
            let id = format!("q{e}");
            self.items().push(Item::Point {
                id: id.clone(),
                at: st.at(p.x, p.y),
            });
            st.ids.insert(e, id);
        }

        // 3. circles
        let mut count = 0;
        for c in all_circles.iter().filter(|c| c.closed) {
            let mut stand_in = None;
            if let Some(&first) = twins.get(&c.number) {
                let of_first = self.circle(first).map_or(0, |o| o.center);
                self.twin(st, "circle", c.number, first, &[c.center], &[of_first]);
                continue;
            }
            if c.reference || self.links.contains_key(&c.number) {
                let found = self
                    .stored_curve(c)
                    .ok_or_else(|| "its centre could not be read".to_string())
                    .and_then(|stored| self.source(st, c.number, &stored));
                match found {
                    Ok(at) => {
                        let centre = point(self, c.center)?;
                        let construction = !bound.contains(&c.number);
                        count += 1;
                        linked += 1;
                        let id = format!("c{count}");
                        let body = self.edge_body(c.number);
                        self.items().push(Item::ProjectedCircle {
                            id: id.clone(),
                            at: vec3(at),
                            center_at: st.at(centre.x, centre.y),
                            radius: num(c.radius * 10.0),
                            construction,
                            body,
                        });
                        st.ids.insert(c.number, id.clone());
                        st.ids
                            .entry(c.center)
                            .or_insert_with(|| format!("p{linked}"));
                        if !construction {
                            st.set_shape(
                                &id,
                                Shape::Circle([centre.x * 10.0, centre.y * 10.0], c.radius * 10.0),
                            );
                        }
                        continue;
                    }
                    Err(why) => stand_in = Some(why),
                }
            }
            let as_construction = match stand_in {
                Some(_) => !bound.contains(&c.number),
                None => c.construction,
            };
            let (center, center_at) = place(self, st, c.center)?;
            count += 1;
            let id = format!("c{count}");
            self.items().push(Item::Circle {
                id: id.clone(),
                center,
                center_at,
                radius: num(c.radius * 10.0),
                construction: as_construction,
            });
            if let Some(why) = stand_in {
                self.stands_in(st, "circle", &id, why);
            }
            st.ids.insert(c.number, id.clone());
            if !as_construction {
                let centre = point(self, c.center)?;
                st.set_shape(
                    &id,
                    Shape::Circle([centre.x * 10.0, centre.y * 10.0], c.radius * 10.0),
                );
            }
            st.ids
                .entry(c.center)
                .or_insert_with(|| format!("{id}.center"));
        }

        // 4. arcs: stored counter-clockwise from the first end point to the second
        let mut count = arcs;
        for c in all_circles.iter().filter(|c| !c.closed) {
            if st.ids.contains_key(&c.number) {
                continue; // a projection, made above
            }
            if let Some(&first) = twins.get(&c.number) {
                let mine: Vec<u32> = std::iter::once(c.center)
                    .chain(c.ends.iter().take(2).copied())
                    .collect();
                let theirs: Vec<u32> = self.circle(first).map_or(Vec::new(), |o| {
                    std::iter::once(o.center)
                        .chain(o.ends.iter().take(2).copied())
                        .collect()
                });
                self.twin(st, "arc", c.number, first, &mine, &theirs);
                continue;
            }
            // a projected arc whose source is not known is drawn where the file has it
            let stand_in = drawn.remove(&c.number);
            let as_construction = match stand_in {
                Some(_) => !bound.contains(&c.number),
                None => c.construction,
            };
            let read = match c.ends {
                [a, b, ..] if *a != 0 && *b != 0 && a != b => self
                    .point(*a)
                    .zip(self.point(*b))
                    .zip(self.point(c.center))
                    .map(|((pa, pb), pc)| (*a, *b, pa, pb, pc)),
                _ => None,
            };
            let radius = c.radius;
            let on = |p: Point, pc: Point| {
                (hypot(p.x - pc.x, p.y - pc.y) - radius).abs() <= 1e-6 * radius.max(1.0)
            };
            let Some((a, b, pa, pb, pc)) = read.filter(|&(_, _, pa, pb, pc)| {
                radius > 1e-9 && on(pa, pc) && on(pb, pc) && hypot(pa.x - pb.x, pa.y - pb.y) > 1e-9
            }) else {
                self.lose(
                    "dropped",
                    &st.name,
                    format!(
                        "an arc in sketch {} has no readable end points and is not carried over",
                        st.name
                    ),
                    "sketch-entity",
                );
                continue;
            };
            let (center, center_at) = place(self, st, c.center)?;
            let ((start, start_at), (end, end_at)) = (place(self, st, a)?, place(self, st, b)?);
            count += 1;
            let id = format!("a{count}");
            self.items().push(Item::Arc {
                id: id.clone(),
                center,
                start,
                end,
                center_at,
                start_at,
                end_at,
                clockwise: turned,
                construction: as_construction,
            });
            if let Some(why) = stand_in {
                self.stands_in(st, "arc", &id, why);
            }
            st.ids.insert(c.number, id.clone());
            if !as_construction {
                let from = (pa.y - pc.y).atan2(pa.x - pc.x);
                let mut to = (pb.y - pc.y).atan2(pb.x - pc.x);
                if to <= from {
                    to += 2.0 * std::f64::consts::PI;
                }
                st.set_shape(
                    &id,
                    Shape::Arc([pc.x * 10.0, pc.y * 10.0], radius * 10.0, from, to),
                );
            }
            st.ids
                .entry(c.center)
                .or_insert_with(|| format!("{id}.center"));
            st.ids.entry(a).or_insert_with(|| format!("{id}.start"));
            st.ids.entry(b).or_insert_with(|| format!("{id}.end"));
        }

        // 4b. ellipses and splines: exactly the stored curve, or a loss
        let (mut ellipses, mut splines) = (0, 0);
        for &e in &entities {
            let free = match self.free_curve(e, st.frame) {
                None => continue,
                Some(Ok(free)) => free,
                Some(Err(why)) => {
                    self.lose(
                        "dropped",
                        &st.name,
                        why.replace("{}", &st.name),
                        "sketch-entity",
                    );
                    continue;
                }
            };
            // one projected from the model is drawn where the file has it
            let construction = if free.projected {
                !self.profile_curves.contains(&e)
            } else {
                free.construction
            };
            let id = match free.ellipse {
                Some((centre, at, major, minor)) => {
                    ellipses += 1;
                    let id = format!("e{ellipses}");
                    self.items().push(Item::Ellipse {
                        id: id.clone(),
                        center_at: st.at(at[0], at[1]),
                        major_at: st.at(major[0], major[1]),
                        minor_radius: num(minor * 10.0),
                        construction,
                    });
                    st.ids
                        .entry(centre)
                        .or_insert_with(|| format!("p{}", linked + 1));
                    linked += 2;
                    id
                }
                None => {
                    splines += 1;
                    let id = format!("s{splines}");
                    // a control point where a point of the curve lies is that point
                    let size = free
                        .curve
                        .points
                        .iter()
                        .flatten()
                        .fold(1e-3f64, |s, v| s.max(v.abs()));
                    let mut taken: Vec<u32> = Vec::new();
                    let mut points = Vec::new();
                    for c in &free.curve.points {
                        let at = st.at(c[0], c[1]);
                        let node = free.points.iter().copied().find(|&p| {
                            p != 0
                                && !taken.contains(&p)
                                && self
                                    .point(p)
                                    .is_some_and(|q| hypot(q.x - c[0], q.y - c[1]) <= 1e-8 * size)
                        });
                        let known = node.and_then(|p| st.ids.get(&p).cloned());
                        taken.extend(node);
                        points.push(match known {
                            Some(known) => (Place::Id(known), at),
                            None => {
                                linked += 1;
                                if let Some(p) = node {
                                    st.ids.insert(p, format!("p{linked}"));
                                }
                                (Place::At(at), at)
                            }
                        });
                    }
                    self.items().push(Item::Spline {
                        id: id.clone(),
                        degree: free.curve.degree,
                        knots: free.curve.knots.clone(),
                        weights: free.curve.weights.clone(),
                        points,
                        construction,
                    });
                    id
                }
            };
            if free.projected {
                let what = free.what.split_once(' ').map_or(free.what, |w| w.1);
                self.stands_in(
                    st,
                    what,
                    &id,
                    "SolidCraft is not asked to project an edge that gives an ellipse or a spline"
                        .into(),
                );
            } else if let Some(note) = free.note {
                self.lose(
                    "degraded",
                    &st.name,
                    format!(
                        "{} in sketch {} is kept, but not as it was drawn: {note}",
                        free.what, st.name
                    ),
                    "sketch-entity",
                );
            }
            st.ids.insert(e, id.clone());
            let flat = Rc::new(Flat::new(free.curve.moved(|p| [p[0] * 10.0, p[1] * 10.0])));
            st.free.insert(e, flat.clone());
            if !construction {
                st.set_shape(&id, Shape::Free(flat));
            }
        }

        // 5. anything else that is geometry
        for e in others {
            let t = m.type_of(e).unwrap_or("?");
            self.lose(
                "dropped",
                &st.name,
                format!(
                    "a sketch entity of type {t} in sketch {} is not carried over",
                    st.name
                ),
                "sketch-entity",
            );
        }

        // 6. constraints and dimensions
        let mut offsets = Vec::new();
        let mut distances: HashMap<(u32, u32), (String, f64)> = HashMap::new();
        for e in constraints {
            let t = m.type_of(e).unwrap_or("?");
            if n::constraint_arity(t).is_none() && !n::is_dimension(t) {
                self.lose(
                    "dropped",
                    &st.name,
                    format!(
                        "a constraint of type {t} in sketch {} is not carried over",
                        st.name
                    ),
                    "constraint-kind",
                );
                continue;
            }
            let Some(Body::Constraint {
                parameter,
                parameter_is_ref,
                items,
            }) = m.get(e).map(|r| &r.body)
            else {
                self.lose(
                    "dropped",
                    &st.name,
                    format!(
                        "a constraint of type {t} in sketch {} could not be read",
                        st.name
                    ),
                    "constraint-kind",
                );
                continue;
            };
            if t == n::OFFSET {
                offsets.push(items);
                continue;
            }
            // the field names a parameter only when its top bit is set
            let parameter = if *parameter_is_ref { *parameter } else { 0 };
            self.constraint(st, t, parameter, items, &mut distances);
        }
        for items in offsets {
            self.offset(st, items, &distances);
        }
        Ok(())
    }

    /// The drawn arc of another sketch that lies exactly where this projected arc does:
    /// (sketch node, arc node). `None` unless there is exactly one.
    fn arc_source(&mut self, st: &SketchState, c: &Circle) -> Option<(u32, u32)> {
        let m = self.m;
        let world = |frame: &Frame, p: Point| frame.world(p.x * 10.0, p.y * 10.0, 0.0);
        let key = |s: &Self, frame: &Frame, c: &Circle| match c.ends {
            [a, b, ..] => Some((
                world(frame, s.point(c.center)?),
                world(frame, s.point(*a)?),
                world(frame, s.point(*b)?),
            )),
            _ => None,
        };
        let frame = st.frame();
        let (centre, a, b) = key(self, &frame, c)?;
        let tol = 1e-6 * (c.radius * 10.0).max(1.0);
        let mut found = Vec::new();
        let sketches: Vec<(u32, &'a [u32])> = m
            .of_type(&[n::SKETCH])
            .filter_map(|r| match &r.body {
                Body::Sketch { entities, .. } if r.number != st.number => {
                    Some((r.number, entities.as_slice()))
                }
                _ => None,
            })
            .collect();
        for (number, entities) in sketches {
            if self.emitting.contains(&number) {
                continue;
            }
            let Ok(slot) = self.sketch_slot(number) else {
                continue;
            };
            let Some(other) = self.sketches[slot].frame else {
                continue;
            };
            if dot(other.normal, frame.normal).abs() < 1.0 - 1e-9 {
                continue;
            }
            for &e in entities {
                let Some(o) = self.circle(e).filter(|o| {
                    !o.closed && !o.reference && (o.radius - c.radius).abs() * 10.0 <= tol
                }) else {
                    continue;
                };
                let Some((oc, oa, ob)) = key(self, &other, &o) else {
                    continue;
                };
                if near(oc, centre, tol)
                    && ((near(oa, a, tol) && near(ob, b, tol))
                        || (near(oa, b, tol) && near(ob, a, tol)))
                    && !found.contains(&(number, e))
                {
                    found.push((number, e));
                }
            }
        }
        match found[..] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// A projected curve that is drawn instead: it is fixed where the file has it, and reported.
    fn stands_in(&mut self, st: &SketchState, what: &str, id: &str, why: String) {
        self.items().push(Item::Fix {
            curve: id.to_string(),
        });
        self.lose(
            "degraded",
            &st.name,
            format!(
                "a projected {what} in sketch {} is drawn where the file has it and no longer follows the model ({why})",
                st.name
            ),
            "projection",
        );
    }

    fn stored_line(&self, ln: &Line) -> Option<Stored> {
        let (a, b) = self.ends_of(ln)?;
        Some(Stored::Line(
            [a.x * 10.0, a.y * 10.0],
            [b.x * 10.0, b.y * 10.0],
        ))
    }

    fn stored_curve(&self, c: &Circle) -> Option<Stored> {
        let pc = self.point(c.center)?;
        let (centre, radius) = ([pc.x * 10.0, pc.y * 10.0], c.radius * 10.0);
        if c.closed {
            return Some(Stored::Circle(centre, radius));
        }
        let (pa, pb) = match c.ends {
            [a, b, ..] => (self.point(*a)?, self.point(*b)?),
            _ => return None,
        };
        // counter-clockwise from the first end to the second
        let from = (pa.y - pc.y).atan2(pa.x - pc.x);
        let mut to = (pb.y - pc.y).atan2(pb.x - pc.x);
        if to <= from {
            to += 2.0 * std::f64::consts::PI;
        }
        let half = (from + to) / 2.0;
        Some(Stored::Arc(
            centre,
            radius,
            [pa.x * 10.0, pa.y * 10.0],
            [pb.x * 10.0, pb.y * 10.0],
            [
                centre[0] + radius * half.cos(),
                centre[1] + radius * half.sin(),
            ],
        ))
    }

    /// A projected curve in the place of an earlier one of its sketch (node `first`) is that
    /// curve; its points are the earlier one's points in the same places.
    fn twin(
        &mut self,
        st: &mut SketchState,
        what: &str,
        number: u32,
        first: u32,
        points: &[u32],
        first_points: &[u32],
    ) {
        let Some(id) = st.ids.get(&first).cloned() else {
            self.lose(
                "dropped",
                &st.name,
                format!(
                    "a projected {what} in sketch {} is not carried over (the curve in the same place was not carried over)",
                    st.name
                ),
                "projection",
            );
            return;
        };
        st.ids.insert(number, id);
        for &p in points {
            let Some(at) = self.point(p) else { continue };
            let same = first_points.iter().find(|&&q| {
                self.point(q)
                    .is_some_and(|o| hypot(o.x - at.x, o.y - at.y) < 1e-7)
            });
            if let Some(id) = same.and_then(|q| st.ids.get(q)).cloned() {
                st.ids.entry(p).or_insert(id);
            }
        }
        self.lose(
            "degraded",
            &st.name,
            format!(
                "a projected {what} in sketch {} lies where another projected curve of the sketch is; that one stands for both",
                st.name
            ),
            "projection",
        );
    }

    /// A point on the body edge a projected curve (node `number`) comes from, or why it is
    /// not known: the edge its link names, when that edge projects onto the curve as the
    /// sketch stores it, else an edge of the stored solid that does (MAPPING.md "Projected
    /// curves").
    fn source(&self, st: &SketchState, number: u32, stored: &Stored) -> Result<V3, String> {
        let Some(item) = self.links.get(&number).copied().filter(|&i| i != 0) else {
            return Err("it has no link to an edge of the model".into());
        };
        if self.unfaithful {
            // SolidCraft takes the nearest edge, whatever it is: without the body the file
            // had, a point says nothing
            return Err(
                "an earlier feature was lost, so the body is not the one the file had".into(),
            );
        }
        let name = match self.edge_named(item) {
            Ok(named) if !self.agrees(st, stored, &named) => {
                Err("its source edge was not found where the sketch has it".to_string())
            }
            Ok(named) if self.avoided(st, named.at) => {
                Err("SolidCraft does not find the edge its name gives".to_string())
            }
            Ok(named) => Ok(named.at),
            Err((_, why)) => Err(why),
        };
        // the edge the file's body had there says more than the name: the name gives the
        // edge as its feature made it
        let then = match self.edge_then(st, item, stored, name.as_ref().ok().copied()) {
            // SolidCraft divides a round edge where its own faces have their seams, the file
            // where its faces have theirs: the edge SolidCraft has there can be shorter or
            // longer. A round edge is taken only where the name gives a point for the curve
            // or the final body has an edge for it, and then at that point: what SolidCraft
            // makes of it there is known from the parts that were measured with it.
            Then::At(_, false) => match (&name, self.source_edge(st, stored)) {
                (Ok(named), _) => return Ok(*named),
                (Err(_), Ok(last)) => return Ok(last),
                (Err(_), Err(_)) => Then::Differs(
                    "the edge its id stands on is a round one that neither its name nor the \
                     final body confirms, and SolidCraft can divide a round edge at another \
                     place than the file"
                        .into(),
                ),
            },
            Then::At(at, _) => return Ok(at),
            then => then,
        };
        let name = match name {
            Ok(at) => return Ok(at),
            Err(why) => why,
        };
        match then {
            Then::At(at, _) => Ok(at),
            Then::Differs(then) => Err(format!("{name}; {then}")),
            Then::Unknown(then) => self
                .source_edge(st, stored)
                .map_err(|shape| format!("{name}; {then}; {shape}")),
        }
    }

    /// The name of the body whose edge the projected curve (node `number`) comes from, in a
    /// part whose features name several bodies: the features that made the edge or the two
    /// faces it is named after (FORMAT.md "Edges that a sketch projects") must all name one
    /// and the same body, and that body must have a name here (MAPPING.md "Projected
    /// curves", the body of the edge). `None` when it is not known.
    fn edge_body(&self, number: u32) -> Option<String> {
        if !self.several_bodies {
            return None;
        }
        let item = self.links.get(&number).copied().filter(|&i| i != 0)?;
        let mut makers: Vec<u32> = Vec::new();
        let makers_of = |entry: u32| match self.m.get(entry).map(|r| &r.body) {
            Some(Body::NameEntry { makers, .. })
            | Some(Body::NameFace { makers, .. })
            | Some(Body::NameBlendFace { makers, .. })
                if !makers.is_empty() =>
            {
                Some(makers.iter().map(|m| m.0).collect::<Vec<_>>())
            }
            _ => None,
        };
        let keys = self.edge_keys(item);
        if keys.is_empty() {
            return None;
        }
        for key in keys {
            let entry = *self.names.get(&key)?;
            match self.m.get(entry).map(|r| &r.body) {
                Some(Body::NameEdgeBetween { faces }) if !faces.is_empty() => {
                    for face in faces {
                        makers.extend(makers_of(*self.table_names.get(face)?)?);
                    }
                }
                _ => makers.extend(makers_of(entry)?),
            }
        }
        let mut found: Option<String> = None;
        for maker in makers {
            let feature = *self.by_index.get(&(false, maker))?;
            let Some(Body::Feature { properties }) = self.m.get(feature).map(|r| &r.body) else {
                return None;
            };
            let bodies = self.bodies_named(properties)?;
            let [body] = bodies[..] else { return None };
            let name = self.body_names.get(&body)?;
            match &found {
                Some(other) if other != name => return None,
                _ => found = Some(name.clone()),
            }
        }
        found
    }

    /// The edges that carried an edge id in the file's body at the place of the sketches
    /// being written: just before the feature being converted, or at the end.
    fn edges_now(&self) -> Rc<Result<Vec<IdEdge>, String>> {
        let index = match self.current {
            Some(feature) => match self.m.get(feature).and_then(|r| r.index) {
                Some(index) => Some(index),
                None => return Rc::new(Err("the feature could not be read".into())),
            },
            None => None,
        };
        self.then
            .borrow_mut()
            .entry(index)
            .or_insert_with(|| Rc::new((self.edges_then)(index)))
            .clone()
    }

    /// A point on the edge that the edge item of a projected curve stood for when the sketch
    /// was made, read from the history kept with the stored solid (MAPPING.md "Projected
    /// curves", by the edge itself). `named` is the point the name of the edge gives: it is
    /// kept when it lies on the same edge.
    fn edge_then(&self, st: &SketchState, item: u32, stored: &Stored, named: Option<V3>) -> Then {
        let Some(Body::EdgeItem { ids }) = self.m.get_as(item, n::EDGE_ITEM).map(|r| &r.body)
        else {
            return Then::Unknown("the edge its link names could not be read".into());
        };
        if ids.is_empty() {
            return Then::Unknown("its link names no edge id".into());
        }
        let edges = self.edges_now();
        let edges = match &*edges {
            Ok(edges) => edges,
            Err(why) => {
                return Then::Unknown(format!(
                    "the body at the sketch's place cannot be read back from the file ({why})"
                ))
            }
        };
        let f = st.frame();
        let tol = 1e-5 * Self::size_of(stored).max(1.0);
        let mut there = false;
        for &id in ids {
            let key = self
                .by_index
                .get(&(true, id))
                .and_then(|&e| match self.m.get(e)?.body {
                    Body::EdgeId { key } => Some(key),
                    _ => None,
                });
            for edge in edges.iter().filter(|e| e.id == id && Some(e.key) == key) {
                there = true;
                let at = Self::projects(
                    &f,
                    stored,
                    edge.start,
                    edge.end,
                    &edge.curve,
                    edge.forward,
                    tol,
                );
                if let Some(at) = at {
                    let whole = near(edge.start, edge.end, tol);
                    let at = match named {
                        Some(p)
                            if near(p, at, 1e-6)
                                || (whole
                                    && crate::brep::distance_from_curve(&edge.curve, p)
                                        <= 1e-6) =>
                        {
                            p
                        }
                        _ => at,
                    };
                    return if self.avoided(st, at) {
                        Then::Differs("SolidCraft does not find the edge its id stands on".into())
                    } else {
                        Then::At(at, matches!(edge.curve, Curve::Line { .. }))
                    };
                }
            }
        }
        if there {
            Then::Differs(
                "the edge its id stands on in the file's body at the sketch's place does not \
                 project onto it"
                    .into(),
            )
        } else {
            Then::Unknown(
                "no edge of the file's body at the sketch's place stands for its edge id".into(),
            )
        }
    }

    /// A point on the edge from `s` to `t` along `curve` when the edge projects along the
    /// normal of the sketch frame `f` onto a curve exactly as the sketch stores it: the
    /// middle of a straight edge or an arc, the pick point of a whole circle.
    fn projects(
        f: &Frame,
        stored: &Stored,
        s: V3,
        t: V3,
        curve: &Curve,
        forward: bool,
        tol: f64,
    ) -> Option<V3> {
        let flat = |p: V3| {
            let l = f.local(p);
            [l[0], l[1]]
        };
        let same = |p: V2, q: V2| hypot(p[0] - q[0], p[1] - q[1]) <= tol;
        let whole = near(s, t, tol);
        match (stored, curve) {
            (Stored::Line(a, b), Curve::Line { .. }) => {
                let (p, q) = (flat(s), flat(t));
                ((same(p, *a) && same(q, *b)) || (same(p, *b) && same(q, *a)))
                    .then(|| mul(add(s, t), 0.5))
            }
            (
                stored,
                Curve::Ellipse {
                    centre,
                    normal,
                    major,
                    radius,
                    ratio,
                },
            ) if (ratio - 1.0).abs() < 1e-9 => {
                let along = dot(*normal, f.normal);
                let facing = (along.abs() - 1.0).abs() < 1e-9;
                match stored {
                    // a whole circle seen from its side is a line across it
                    Stored::Line(a, b) if whole && along.abs() < 1e-9 => {
                        let d = mul(cross(f.normal, *normal), *radius);
                        let (p, q) = (flat(add(*centre, d)), flat(sub(*centre, d)));
                        ((same(p, *a) && same(q, *b)) || (same(p, *b) && same(q, *a)))
                            .then(|| on_circle(*centre, *normal, *major, *radius))
                    }
                    Stored::Circle(c, r) if whole && facing => ((radius - r).abs() <= tol
                        && same(flat(*centre), *c))
                    .then(|| on_circle(*centre, *normal, *major, *radius)),
                    Stored::Arc(c, r, a, b, half) if !whole && facing => {
                        let (u, v) = (*major, cross(*normal, *major));
                        let angle = |p: V3| dot(sub(p, *centre), v).atan2(dot(sub(p, *centre), u));
                        let (from, mut to) = if forward {
                            (angle(s), angle(t))
                        } else {
                            (angle(t), angle(s))
                        };
                        if to <= from {
                            to += 2.0 * std::f64::consts::PI;
                        }
                        let m = (from + to) / 2.0;
                        let middle = add(
                            *centre,
                            add(mul(u, radius * m.cos()), mul(v, radius * m.sin())),
                        );
                        let (p, q) = (flat(s), flat(t));
                        ((radius - r).abs() <= tol
                            && same(flat(*centre), *c)
                            && ((same(p, *a) && same(q, *b)) || (same(p, *b) && same(q, *a)))
                            && same(flat(middle), *half))
                        .then_some(middle)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Did SolidCraft refuse to project the edge at this point into the sketch at an earlier try?
    fn avoided(&self, st: &SketchState, at: V3) -> bool {
        self.avoid
            .iter()
            .any(|(sketch, p)| *sketch == st.name && near(*p, at, 1e-6))
    }

    /// The size of a projected curve, for tolerances.
    fn size_of(stored: &Stored) -> f64 {
        match stored {
            Stored::Line(a, b) => hypot(b[0] - a[0], b[1] - a[1]),
            Stored::Circle(_, r) | Stored::Arc(_, r, ..) => *r,
        }
    }

    /// Do two projected curves lie in the same place of their sketch?
    fn same_place(a: &Stored, b: &Stored) -> bool {
        let tol = 1e-6 * Self::size_of(a).max(1.0);
        let same = |p: &V2, q: &V2| hypot(p[0] - q[0], p[1] - q[1]) <= tol;
        match (a, b) {
            (Stored::Line(a1, b1), Stored::Line(a2, b2)) => {
                (same(a1, a2) && same(b1, b2)) || (same(a1, b2) && same(b1, a2))
            }
            (Stored::Circle(c1, r1), Stored::Circle(c2, r2)) => {
                same(c1, c2) && (r1 - r2).abs() <= tol
            }
            (Stored::Arc(c1, r1, a1, b1, h1), Stored::Arc(c2, r2, a2, b2, h2)) => {
                same(c1, c2)
                    && (r1 - r2).abs() <= tol
                    && same(h1, h2)
                    && ((same(a1, a2) && same(b1, b2)) || (same(a1, b2) && same(b1, a2)))
            }
            _ => false,
        }
    }

    /// Does the edge found by a name project onto the curve as the sketch stores it?
    fn agrees(&self, st: &SketchState, stored: &Stored, named: &Named) -> bool {
        let f = st.frame();
        let flat = |p: V3| {
            let l = f.local(p);
            [l[0], l[1]]
        };
        let tol = 1e-4 * Self::size_of(stored).max(1.0);
        let same = |p: V2, q: V2| hypot(p[0] - q[0], p[1] - q[1]) <= tol;
        match (stored, &named.round) {
            // The edge as the feature made it projects onto the line. The edge may be shorter
            // by now, as the stored line then is: a point of it on the line will do, if it
            // runs along the line.
            (Stored::Line(a, b), None) => named.line.is_some_and(|(p, q)| {
                let (p, q) = (flat(p), flat(q));
                let whole = (same(p, *a) && same(q, *b)) || (same(p, *b) && same(q, *a));
                let d = [b[0] - a[0], b[1] - a[1]];
                let v = [q[0] - p[0], q[1] - p[1]];
                let (lv, ld) = (hypot(v[0], v[1]), hypot(d[0], d[1]));
                whole
                    || (geom::edge_distance(&[*a, *b], flat(named.at)) <= tol
                        && lv > 1e-6
                        && (v[0] * d[1] - v[1] * d[0]).abs() <= 1e-6 * lv * ld)
            }),
            // a whole circle seen from its side is a line across it
            (Stored::Line(a, b), Some(r)) => {
                r.ends.is_none()
                    && dot(r.normal, f.normal).abs() < 1e-9
                    && (hypot(b[0] - a[0], b[1] - a[1]) - 2.0 * r.radius).abs() <= tol
                    && same(flat(r.centre), [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
            }
            (Stored::Circle(c, radius), Some(r)) => {
                r.ends.is_none()
                    && (dot(r.normal, f.normal).abs() - 1.0).abs() < 1e-9
                    && (r.radius - radius).abs() <= tol
                    && same(flat(r.centre), *c)
            }
            (Stored::Arc(c, radius, a, b, half), Some(r)) => r.ends.is_some_and(|(p, q, m)| {
                (dot(r.normal, f.normal).abs() - 1.0).abs() < 1e-9
                    && (r.radius - radius).abs() <= tol
                    && same(flat(r.centre), *c)
                    && ((same(flat(p), *a) && same(flat(q), *b))
                        || (same(flat(p), *b) && same(flat(q), *a)))
                    && same(flat(m), *half)
            }),
            _ => false,
        }
    }

    /// A point on the edge of the body that projects onto a curve of the sketch exactly as
    /// the sketch stores it (MAPPING.md "Projected curves", by shape), or why there is none.
    fn source_edge(&self, st: &SketchState, stored: &Stored) -> Result<V3, String> {
        let Some(solid) = self.solid else {
            return Err("the solid stored in the file cannot be read".into());
        };
        let Some([lo, hi]) = self.body else {
            return Err("there is no body yet".into());
        };
        let f = st.frame();
        let flat = |p: V3| {
            let l = f.local(p);
            ([l[0], l[1]], l[2])
        };
        let tol = 1e-5 * Self::size_of(stored).max(1.0);
        let mut best: Option<(f64, V3)> = None;
        // the faces beside every edge
        let mut beside: Vec<Vec<usize>> = vec![Vec::new(); solid.edges.len()];
        for (k, face) in solid.faces.iter().enumerate() {
            for l in &face.loops {
                if let crate::brep::Loop::Edges(edges) = l {
                    for &(e, _) in edges {
                        if let Some(list) = beside.get_mut(e) {
                            list.push(k);
                        }
                    }
                }
            }
        }
        let mut later = false;
        for (i, e) in solid.edges.iter().enumerate() {
            let (Some(&s), Some(&t)) = (solid.points.get(e.start), solid.points.get(e.end)) else {
                continue;
            };
            let at = solid
                .curves
                .get(e.curve)
                .and_then(|curve| Self::projects(&f, stored, s, t, curve, e.forward, tol));
            let Some(at) = at.filter(|&at| !self.avoided(st, at)) else {
                continue;
            };
            // an edge beside a face that a feature not built yet makes is not there yet:
            // SolidCraft would take whatever edge is nearest to the point
            if beside.get(i).is_some_and(|faces| {
                faces
                    .iter()
                    .filter_map(|&k| solid.faces.get(k))
                    .any(|face| self.not_made_yet(face))
            }) {
                later = true;
                continue;
            }
            // the body so far must reach there
            let reach = 1e-3 + 1e-6 * dot(sub(hi, lo), sub(hi, lo)).sqrt();
            if (0..3).any(|k| at[k] < lo[k] - reach || at[k] > hi[k] + reach) {
                continue;
            }
            let height = flat(at).1.abs();
            if best.is_none_or(|(h, _)| height < h - 1e-9) {
                best = Some((height, at));
            }
        }
        best.map(|(_, at)| at).ok_or_else(|| {
            if later {
                "the edges of the stored solid that project onto it lie beside faces that later features make".to_string()
            } else {
                "no edge of the stored solid projects onto it".to_string()
            }
        })
    }

    /// Whether the name of a face of the stored solid says that a feature which is not
    /// built yet made it (or copied it, or cut or rounded an edge into it): the feature
    /// being converted, a later one, or one that is not carried over. A face without such a
    /// name (a hole, a revolve, a shell wall) says nothing.
    fn not_made_yet(&self, face: &crate::brep::Face) -> bool {
        face.made
            .iter()
            .flat_map(|name| name.makers.iter().map(|maker| maker.0))
            .chain(face.blends.iter().map(|blend| blend.0))
            .any(|index| {
                self.by_index
                    .get(&(false, index))
                    .is_some_and(|feature| !self.made.contains_key(feature))
            })
    }

    fn segment(&self, a: Point, b: Point) -> Shape {
        Shape::Segment([a.x * 10.0, a.y * 10.0], [b.x * 10.0, b.y * 10.0])
    }

    /// `X`, `Y` or `Z` when a reference line without a source edge lies where that origin axis
    /// projects into the sketch.
    fn on_axis(&self, st: &SketchState, ln: &Line) -> Option<&'static str> {
        let (p, q) = self.ends_of(ln)?;
        let frame = st.frame();
        let (a, b) = (
            frame.world(p.x * 10.0, p.y * 10.0, 0.0),
            frame.world(q.x * 10.0, q.y * 10.0, 0.0),
        );
        let d = sub(b, a);
        let length = dot(d, d).sqrt();
        if length < 1e-9 {
            return None;
        }
        for (k, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let mut axis = [0.0; 3];
            axis[k] = 1.0;
            if dot(axis, frame.normal).abs() > 1e-9
                || (dot(d, axis).abs() / length - 1.0).abs() > 1e-9
            {
                continue;
            }
            let off = sub(a, mul(axis, dot(a, axis))); // from the axis to the line
            let off = sub(off, mul(frame.normal, dot(off, frame.normal)));
            if dot(off, off).sqrt() < 1e-6 {
                return Some(name);
            }
        }
        None
    }

    fn push_constraint(&mut self, c: Constraint) {
        // the file can hold the same symmetry twice; SolidCraft refuses the second
        let (a, b, line) = match &c {
            Constraint::Symmetric { a, b, line }
            | Constraint::SymmetricCurves { a, b, line, .. } => (a, b, line),
            _ => return self.items().push(Item::Constraint(c)),
        };
        let again = |i: &Item| match i {
            Item::Constraint(
                Constraint::Symmetric {
                    a: a2,
                    b: b2,
                    line: l2,
                }
                | Constraint::SymmetricCurves {
                    a: a2,
                    b: b2,
                    line: l2,
                    ..
                },
            ) => l2 == line && ((a2 == a && b2 == b) || (a2 == b && b2 == a)),
            _ => false,
        };
        if self.items().iter().any(again) {
            return;
        }
        self.items().push(Item::Constraint(c));
    }

    fn constraint(
        &mut self,
        st: &SketchState,
        t: &str,
        parameter: u32,
        items: &[u32],
        distances: &mut HashMap<(u32, u32), (String, f64)>,
    ) {
        let m = self.m;
        // a dimension between two points: a distance dimension whose parameter sits elsewhere
        let t = if t == n::POINT_DISTANCE {
            n::DISTANCE
        } else {
            t
        };
        let mut ids: Vec<Option<String>> = items.iter().map(|e| st.ids.get(e).cloned()).collect();
        let mut kinds: Vec<&str> = items.iter().map(|&e| m.type_of(e).unwrap_or("")).collect();
        let label = match t {
            n::COINCIDENT => "coincident",
            n::PARALLEL => "parallel",
            n::PERPENDICULAR => "perpendicular",
            n::EQUAL_LENGTH | n::EQUAL_RADIUS => "equal",
            n::CENTER_TIE => "concentric",
            n::HORIZONTAL => "horizontal",
            n::VERTICAL => "vertical",
            n::MIDPOINT => "midpoint",
            n::TANGENT => "tangent",
            n::SYMMETRIC => "symmetry",
            n::SAME_X | n::SAME_Y => "point alignment",
            n::DISTANCE => "distance",
            n::ANGLE => "angle",
            n::DIAMETER => "diameter",
            _ => "radius",
        };
        let dimension = n::is_dimension(t);
        let pname = if dimension {
            self.parameter(parameter).map(String::from)
        } else {
            None
        };
        let what = match &pname {
            Some(p) => format!("dimension {p}"),
            None => format!(
                "a {label} {}",
                if dimension { "dimension" } else { "constraint" }
            ),
        };
        let name = st.name.as_str();
        let lost_ref = |c: &mut Self| {
            c.lose(
                "dropped",
                name,
                format!("{what} in sketch {name} refers to geometry that is not carried over"),
                "constraint-ref",
            )
        };

        // things that need nothing
        if t == n::COINCIDENT && items.len() == 2 {
            for (a, b) in [(0, 1), (1, 0)] {
                if self
                    .line(items[a])
                    .is_some_and(|ln| ln.points.iter().take(2).any(|&p| p == items[b]))
                {
                    return;
                }
            }
            // an end point of an arc lies on it by construction
            for (a, b) in [(0, 1), (1, 0)] {
                if self
                    .circle(items[a])
                    .is_some_and(|c| !c.closed && c.ends.iter().take(2).any(|&p| p == items[b]))
                    && ids[a].is_some()
                {
                    return;
                }
            }
            if ids[0].is_some() && ids[0] == ids[1] {
                return;
            }
        }
        if matches!(t, n::SAME_X | n::SAME_Y)
            && items.len() == 2
            && ids[0].is_some()
            && ids[0] == ids[1]
        {
            return;
        }
        if t == n::CENTER_TIE {
            // a circle or arc and its centre point, or two of them around one centre
            let centres: Vec<Option<u32>> = items
                .iter()
                .map(|&e| {
                    self.circle(e)
                        .map(|c| c.center)
                        .or_else(|| self.point(e).map(|_| e))
                })
                .collect();
            if let [Some(ca), Some(cb)] = centres[..] {
                if ca == cb {
                    return;
                }
                if let (Some(a), Some(b), Some(pa), Some(pb)) = (
                    st.ids.get(&ca),
                    st.ids.get(&cb),
                    self.point(ca),
                    self.point(cb),
                ) {
                    if hypot(pa.x - pb.x, pa.y - pb.y) <= 1e-7 {
                        if let ([Some(curve_a), Some(curve_b)], true) =
                            (&ids[..], items.iter().all(|&e| self.circle(e).is_some()))
                        {
                            self.push_constraint(Constraint::Concentric {
                                a: curve_a.clone(),
                                b: curve_b.clone(),
                            });
                            return;
                        }
                        if a != b {
                            self.push_constraint(Constraint::Coincident {
                                a: a.clone(),
                                b: b.clone(),
                            });
                        }
                        return;
                    }
                }
            }
            ids = vec![None];
        }
        if ids.is_empty() || ids.iter().any(Option::is_none) {
            lost_ref(self);
            return;
        }
        let mut ids: Vec<String> = ids.into_iter().flatten().collect();
        let Some(pname) = pname.or((!dimension).then(String::new)) else {
            self.lose(
                "dropped",
                name,
                format!("a {label} dimension in sketch {name} has no parameter"),
                "constraint-ref",
            );
            return;
        };
        let letter = |k: &str| match k {
            n::POINT => 'p',
            n::LINE => 'l',
            n::CIRCLE => 'c',
            _ => '?',
        };
        let mut shape: String = kinds.iter().map(|k| letter(k)).collect();
        let mut items: Vec<u32> = items.to_vec();
        if t == n::MIDPOINT && shape == "pl" {
            ids.reverse();
            kinds.reverse();
            items.reverse();
            shape = "lp".into();
        }
        let accepts: &[&str] = match t {
            n::COINCIDENT => &["pp", "pl", "lp", "pc", "cp"],
            n::PARALLEL | n::PERPENDICULAR | n::EQUAL_LENGTH | n::ANGLE => &["ll"],
            n::EQUAL_RADIUS => &["cc"],
            n::HORIZONTAL | n::VERTICAL => &["l"],
            n::MIDPOINT => &["lp"],
            n::DISTANCE => &["pp", "pl", "lp", "ll"],
            n::DIAMETER | n::RADIUS => &["c"],
            n::TANGENT => &["lc", "cl", "cc"],
            n::SYMMETRIC => &["ppl", "lll", "ccl"],
            n::SAME_X | n::SAME_Y => &["pp"],
            _ => &[],
        };
        if !accepts.contains(&shape.as_str()) {
            self.lose(
                "dropped",
                name,
                format!("{what} in sketch {name} joins entities in a way that is not carried over"),
                "constraint-kind",
            );
            return;
        }
        let stored = if dimension {
            self.parameter_value(parameter)
        } else {
            None
        };
        match self.holds(t, &shape, &items, stored) {
            Held::Centre => {
                // a point "on" a circle that sits at its centre: the two centres coincide
                let k = shape.find('c').unwrap_or(0);
                match self.circle(items[k]).and_then(|c| st.ids.get(&c.center)) {
                    None => lost_ref(self),
                    Some(centre) if *centre != ids[1 - k] => {
                        self.push_constraint(Constraint::Coincident {
                            a: ids[1 - k].clone(),
                            b: centre.clone(),
                        })
                    }
                    Some(_) => {}
                }
                return;
            }
            Held::No => {
                self.lose(
                    "dropped",
                    name,
                    format!("{what} in sketch {name} does not agree with the stored geometry and is not carried over"),
                    "constraint-mismatch",
                );
                return;
            }
            Held::Yes => {}
        }
        let value = stored.unwrap_or(0.0);
        let two = |ids: &[String]| (ids[0].clone(), ids[1].clone());
        match t {
            n::COINCIDENT => {
                let (a, b) = two(&ids);
                self.push_constraint(Constraint::Coincident { a, b });
            }
            n::HORIZONTAL | n::VERTICAL => {
                let Some(swap) = st.swap else {
                    self.lose(
                        "dropped",
                        name,
                        format!("a {label} constraint in sketch {name} is not carried over"),
                        "constraint-kind",
                    );
                    return;
                };
                self.push_constraint(Constraint::LineDirection {
                    line: ids[0].clone(),
                    vertical: (t == n::VERTICAL) != swap,
                });
            }
            n::PARALLEL => {
                let (a, b) = two(&ids);
                self.push_constraint(Constraint::Parallel { a, b });
            }
            n::PERPENDICULAR => {
                let (a, b) = two(&ids);
                self.push_constraint(Constraint::Perpendicular { a, b });
            }
            n::EQUAL_LENGTH | n::EQUAL_RADIUS => {
                let (a, b) = two(&ids);
                self.push_constraint(Constraint::Equal { a, b });
            }
            n::MIDPOINT => {
                // SolidCraft's projected origin axis is one line of fixed length about the
                // origin's foot, not the file's piece of the axis: a point anywhere else is
                // only on the line
                if st.axis_ids.contains(&ids[0]) {
                    let foot = st.frame().local([0.0; 3]);
                    let away = self
                        .point(items[1])
                        .is_some_and(|p| hypot(p.x * 10.0 - foot[0], p.y * 10.0 - foot[1]) > 1e-6);
                    if away {
                        self.lose(
                            "degraded",
                            name,
                            format!(
                                "a midpoint constraint in sketch {name} on a piece of the projected \
                                 origin axis {} becomes a point on that axis: SolidCraft projects \
                                 the axis as one line about the origin, and the piece's middle is \
                                 elsewhere",
                                ids[0]
                            ),
                            "constraint-kind",
                        );
                        self.push_constraint(Constraint::Coincident {
                            a: ids[1].clone(),
                            b: ids[0].clone(),
                        });
                        return;
                    }
                }
                self.push_constraint(Constraint::Midpoint {
                    point: ids[1].clone(),
                    line: ids[0].clone(),
                })
            }
            n::TANGENT => {
                let (a, b) = two(&ids);
                self.push_constraint(Constraint::Tangent { a, b });
            }
            n::SAME_X | n::SAME_Y => {
                let Some(swap) = st.swap else {
                    self.lose(
                        "dropped",
                        name,
                        format!("a {label} constraint in sketch {name} is not carried over"),
                        "constraint-kind",
                    );
                    return;
                };
                let (a, b) = two(&ids);
                self.push_constraint(Constraint::PointsAligned {
                    a,
                    b,
                    vertical: (t == n::SAME_X) != swap,
                });
            }
            n::SYMMETRIC => {
                // SolidCraft mirrors points: lines go by their ends, circles and arcs by their centres
                let pairs: Option<Vec<(u32, u32)>> = match shape.as_str() {
                    "ppl" => Some(vec![(items[0], items[1])]),
                    "ccl" => self
                        .circle(items[0])
                        .zip(self.circle(items[1]))
                        .map(|(a, b)| vec![(a.center, b.center)]),
                    _ => self
                        .line(items[0])
                        .zip(self.line(items[1]))
                        .and_then(|(a, b)| match (a.points, b.points) {
                            ([a0, a1, ..], [b0, b1, ..]) => {
                                let same = self.mirrored(*a0, *b0, items[2]);
                                Some(if same {
                                    vec![(*a0, *b0), (*a1, *b1)]
                                } else {
                                    vec![(*a0, *b1), (*a1, *b0)]
                                })
                            }
                            _ => None,
                        }),
                };
                let Some(pairs) = pairs else {
                    return lost_ref(self);
                };
                if !pairs.iter().all(|&(a, b)| self.mirrored(a, b, items[2])) {
                    self.lose(
                        "dropped",
                        name,
                        format!("{what} in sketch {name} does not agree with the stored geometry and is not carried over"),
                        "constraint-mismatch",
                    );
                    return;
                }
                let named: Option<Vec<(String, String)>> = pairs
                    .iter()
                    .map(|(a, b)| Some((st.ids.get(a)?.clone(), st.ids.get(b)?.clone())))
                    .collect();
                let Some(named) = named else {
                    return lost_ref(self);
                };
                let named: Vec<(String, String)> =
                    named.into_iter().filter(|(a, b)| a != b).collect();
                if shape == "ppl" {
                    for (a, b) in named {
                        self.push_constraint(Constraint::Symmetric {
                            a,
                            b,
                            line: ids[2].clone(),
                        });
                    }
                } else if !named.is_empty() {
                    self.push_constraint(Constraint::SymmetricCurves {
                        a: ids[0].clone(),
                        b: ids[1].clone(),
                        line: ids[2].clone(),
                        points: named,
                    });
                }
                if shape == "ccl" {
                    let (a, b) = two(&ids);
                    self.push_constraint(Constraint::Equal { a, b });
                }
            }
            n::DISTANCE => {
                let mut measure = None;
                if shape == "pp" {
                    let (Some(a), Some(b)) = (self.point(items[0]), self.point(items[1])) else {
                        return;
                    };
                    let size = value.abs();
                    let (dx, dy) = ((a.x - b.x).abs(), (a.y - b.y).abs());
                    let tol = 1e-6 * size.max(1.0);
                    measure = Some(if (hypot(dx, dy) - size).abs() <= tol {
                        Measure::Distance
                    } else if (dx - size).abs() <= tol && st.swap.is_some() {
                        if st.swap == Some(true) {
                            Measure::Vertical
                        } else {
                            Measure::Horizontal
                        }
                    } else if (dy - size).abs() <= tol && st.swap.is_some() {
                        if st.swap == Some(true) {
                            Measure::Horizontal
                        } else {
                            Measure::Vertical
                        }
                    } else {
                        self.lose(
                            "dropped",
                            name,
                            format!("dimension {pname} in sketch {name} does not agree with the stored geometry and is not carried over"),
                            "constraint-mismatch",
                        );
                        return;
                    });
                }
                let entities = self.apart(st, items[0], items[1]);
                distances.insert(pair(items[0], items[1]), (pname.clone(), value * 10.0));
                self.push_constraint(Constraint::Dimension {
                    entities,
                    measure,
                    parameter: pname,
                    value: value * 10.0,
                });
            }
            n::ANGLE => self.push_constraint(Constraint::Dimension {
                entities: ids,
                measure: Some(Measure::Angle),
                parameter: pname,
                value,
            }),
            _ => {
                let measure = if t == n::DIAMETER {
                    Measure::Diameter
                } else {
                    Measure::Radius
                };
                self.push_constraint(Constraint::Dimension {
                    entities: ids,
                    measure: Some(measure),
                    parameter: pname,
                    value: value * 10.0,
                });
            }
        }
    }

    /// Does the stored geometry satisfy this constraint as it is about to be made? One that does
    /// not was misread (or means something else) and would only fight the others.
    fn holds(&self, t: &str, shape: &str, items: &[u32], value: Option<f64>) -> Held {
        let mut geo = Vec::new();
        for (&e, k) in items.iter().zip(shape.chars()) {
            match k {
                'p' => match self.point(e) {
                    Some(p) => geo.push(Geo::P([p.x, p.y])),
                    None => return Held::No,
                },
                'l' => match self.line(e).and_then(|ln| self.ends_of(&ln)) {
                    Some((a, b)) => geo.push(Geo::L([a.x, a.y], [b.x, b.y])),
                    None => return Held::No,
                },
                _ => match self
                    .circle(e)
                    .and_then(|c| Some((self.point(c.center)?, c.radius)))
                {
                    Some((cp, r)) => geo.push(Geo::C([cp.x, cp.y], r)),
                    None => return Held::No,
                },
            }
        }
        let size = geo
            .iter()
            .flat_map(|g| match g {
                Geo::P(p) | Geo::L(p, _) | Geo::C(p, _) => [p[0].abs(), p[1].abs()],
            })
            .fold(1e-3, f64::max);
        let tol = 1e-5 * size;
        let direction = |a: V2, b: V2| {
            let ln = hypot(b[0] - a[0], b[1] - a[1]);
            (ln > 1e-12).then(|| [(b[0] - a[0]) / ln, (b[1] - a[1]) / ln])
        };
        let off = |pt: V2, a: V2, b: V2| match direction(a, b) {
            None => hypot(pt[0] - a[0], pt[1] - a[1]),
            Some(d) => ((pt[0] - a[0]) * d[1] - (pt[1] - a[1]) * d[0]).abs(),
        };
        // cosine and sine of the angle between two lines
        let between = |g1: &Geo, g2: &Geo| match (g1, g2) {
            (Geo::L(a1, b1), Geo::L(a2, b2)) => {
                let (d1, d2) = (direction(*a1, *b1)?, direction(*a2, *b2)?);
                Some((d1[0] * d2[0] + d1[1] * d2[1], d1[0] * d2[1] - d1[1] * d2[0]))
            }
            _ => None,
        };
        let yes = |b: bool| if b { Held::Yes } else { Held::No };
        let find = |k: char| shape.find(k).and_then(|i| geo.get(i));
        let point_line = || match (find('p'), find('l')) {
            (Some(Geo::P(pt)), Some(Geo::L(a, b))) => Some(off(*pt, *a, *b)),
            _ => None,
        };
        match t {
            n::COINCIDENT => {
                if let [Geo::P(a), Geo::P(b)] = geo[..] {
                    return yes(hypot(a[0] - b[0], a[1] - b[1]) <= tol);
                }
                if let Some(d) = point_line() {
                    return yes(d <= tol);
                }
                match (find('p'), find('c')) {
                    (Some(Geo::P(pt)), Some(Geo::C(centre, radius))) => {
                        let d = hypot(pt[0] - centre[0], pt[1] - centre[1]);
                        if (d - radius).abs() <= tol {
                            Held::Yes
                        } else if d <= tol {
                            Held::Centre
                        } else {
                            Held::No
                        }
                    }
                    _ => Held::No,
                }
            }
            n::PARALLEL | n::PERPENDICULAR => {
                yes(between(&geo[0], &geo[1]).is_some_and(|(cos, sin)| {
                    (if t == n::PARALLEL { sin } else { cos }).abs() <= 1e-6
                }))
            }
            n::EQUAL_LENGTH => match geo[..] {
                [Geo::L(a1, b1), Geo::L(a2, b2)] => yes((hypot(b1[0] - a1[0], b1[1] - a1[1])
                    - hypot(b2[0] - a2[0], b2[1] - a2[1]))
                .abs()
                    <= tol),
                _ => Held::No,
            },
            n::EQUAL_RADIUS => match geo[..] {
                [Geo::C(_, r1), Geo::C(_, r2)] => yes((r1 - r2).abs() <= tol),
                _ => Held::No,
            },
            n::HORIZONTAL | n::VERTICAL => match geo[..] {
                [Geo::L(a, b)] => yes(direction(a, b)
                    .is_some_and(|d| (if t == n::HORIZONTAL { d[1] } else { d[0] }).abs() <= 1e-6)),
                _ => Held::No,
            },
            n::MIDPOINT => match geo[..] {
                [Geo::L(a, b), Geo::P(pt)] => {
                    yes(hypot((a[0] + b[0]) / 2.0 - pt[0], (a[1] + b[1]) / 2.0 - pt[1]) <= tol)
                }
                _ => Held::No,
            },
            n::TANGENT => match geo[..] {
                [Geo::L(a, b), Geo::C(c, r)] | [Geo::C(c, r), Geo::L(a, b)] => {
                    yes((off(c, a, b) - r).abs() <= tol)
                }
                [Geo::C(c1, r1), Geo::C(c2, r2)] => {
                    let d = hypot(c1[0] - c2[0], c1[1] - c2[1]);
                    yes((d - (r1 + r2)).abs() <= tol || (d - (r1 - r2).abs()).abs() <= tol)
                }
                _ => Held::No,
            },
            n::SAME_X | n::SAME_Y => match geo[..] {
                [Geo::P(a), Geo::P(b)] => yes((if t == n::SAME_X {
                    a[0] - b[0]
                } else {
                    a[1] - b[1]
                })
                .abs()
                    <= tol),
                _ => Held::No,
            },
            // checked pair by pair where it is made
            n::SYMMETRIC => Held::Yes,
            _ => {
                let Some(value) = value else { return Held::No };
                let vtol = 1e-5 * size.max(value.abs());
                match (t, &geo[..]) {
                    (n::DISTANCE, [Geo::P(_), Geo::P(_)]) => Held::Yes, // the caller finds out which way it measures
                    (n::DISTANCE, [Geo::L(a1, _), Geo::L(a2, b2)]) => yes(between(
                        &geo[0], &geo[1],
                    )
                    .is_some_and(|(_, sin)| sin.abs() <= 1e-6)
                        && (off(*a1, *a2, *b2) - value.abs()).abs() <= vtol),
                    (n::DISTANCE, _) => {
                        yes(point_line().is_some_and(|d| (d - value.abs()).abs() <= vtol))
                    }
                    (n::ANGLE, _) => match between(&geo[0], &geo[1]) {
                        None => Held::No,
                        Some((cos, sin)) => {
                            let angle = sin.abs().atan2(cos);
                            yes((angle - value.abs())
                                .abs()
                                .min((std::f64::consts::PI - angle - value.abs()).abs())
                                <= 1e-5)
                        }
                    },
                    (n::DIAMETER, [Geo::C(_, r)]) => yes((2.0 * r - value.abs()).abs() <= vtol),
                    (n::RADIUS, [Geo::C(_, r)]) => yes((r - value.abs()).abs() <= vtol),
                    _ => Held::No,
                }
            }
        }
    }

    /// Is point `b` the mirror image of point `a` about the line?
    fn mirrored(&self, a: u32, b: u32, line: u32) -> bool {
        let (Some(a), Some(b), Some((p, q))) = (
            self.point(a),
            self.point(b),
            self.line(line).and_then(|ln| self.ends_of(&ln)),
        ) else {
            return false;
        };
        let (dx, dy) = (q.x - p.x, q.y - p.y);
        let len2 = dx * dx + dy * dy;
        if len2 < 1e-18 {
            return false;
        }
        let along = ((a.x - p.x) * dx + (a.y - p.y) * dy) / len2;
        let foot = [p.x + along * dx, p.y + along * dy];
        let image = [2.0 * foot[0] - a.x, 2.0 * foot[1] - a.y];
        let size = [a.x, a.y, b.x, b.y]
            .iter()
            .fold(1e-3_f64, |m, v| m.max(v.abs()));
        hypot(image[0] - b.x, image[1] - b.y) <= 1e-5 * size
    }

    /// The two entities of a distance dimension. Between two lines SolidCraft measures a distance
    /// only while they are parallel, so one line is replaced by one of its end points.
    fn apart(&self, st: &SketchState, a: u32, b: u32) -> Vec<String> {
        let (ia, ib) = (st.ids[&a].clone(), st.ids[&b].clone());
        if let (Some(la), Some(lb)) = (self.line(a), self.line(b)) {
            for (line, other) in [(la, &ib), (lb, &ia)] {
                let end = line.points.first().and_then(|p| st.ids.get(p));
                if let Some(end) = end {
                    if !(line.reference || self.links.contains_key(&line.number)) {
                        return vec![end.clone(), other.clone()];
                    }
                }
            }
        }
        vec![ia, ib]
    }

    fn offset(
        &mut self,
        st: &SketchState,
        items: &[u32],
        distances: &HashMap<(u32, u32), (String, f64)>,
    ) {
        let m = self.m;
        let pairs: Vec<(u32, u32)> = (0..items.len().saturating_sub(1))
            .step_by(2)
            .map(|i| (items[i], items[i + 1]))
            .collect();
        let driver = pairs.iter().find_map(|&(a, b)| distances.get(&pair(a, b)));
        for &(a, b) in &pairs {
            let (Some(ia), Some(ib), Some(n::LINE), Some(n::LINE)) =
                (st.ids.get(&a), st.ids.get(&b), m.type_of(a), m.type_of(b))
            else {
                self.lose(
                    "dropped",
                    &st.name,
                    format!("an offset constraint in sketch {} refers to geometry that is not carried over", st.name),
                    "constraint-ref",
                );
                continue;
            };
            self.push_constraint(Constraint::Parallel {
                a: ia.clone(),
                b: ib.clone(),
            });
            if let Some((name, value)) = driver {
                if !distances.contains_key(&pair(a, b)) {
                    let entities = self.apart(st, a, b);
                    self.push_constraint(Constraint::Dimension {
                        entities,
                        measure: None,
                        parameter: name.clone(),
                        value: *value,
                    });
                }
            }
        }
    }

    // edges -------------------------------------------------------------------------------------
    /// A point (mm) and the normal of the extrude cap that a face item names. Docs: FORMAT.md
    /// "Extrude" (extent 7), MAPPING.md "Extrude".
    fn cap_of(&self, item: &Body) -> R<(V3, V3, String)> {
        let m = self.m;
        let unread = || "the face it ends at could not be read".to_string();
        let Body::FaceItem { ids } = item else {
            return Err(unread());
        };
        let [idx] = ids[..] else {
            return Err("it ends at several faces, which is not carried over".into());
        };
        let name = self.face_ids.get(&idx).ok_or_else(unread)?;
        let entry = self.table_names.get(name).copied().filter(|&e| e != 0);
        let Some(Body::NameFace {
            makers,
            entity,
            kind,
        }) = entry
            .and_then(|e| m.get_as(e, n::NAME_FACE))
            .map(|r| &r.body)
        else {
            return Err(format!(
                "it ends at a face named by an entry of type {}, which is not read yet",
                entry.and_then(|e| m.type_of(e)).unwrap_or("unknown")
            ));
        };
        if makers.len() != 1 || *entity != 0 || !matches!(kind, 4 | 12) {
            return Err(
                "it ends at a face that is not a cap of an extrude, which is not read yet".into(),
            );
        }
        let feature = self.by_index.get(&(false, makers[0].0)).copied();
        let Some(b) = feature
            .and_then(|f| self.built(f))
            .filter(|b| b.kind == Kind::Extrude && b.exact_range)
        else {
            return Err(format!(
                "it ends at a cap of {}, which is not carried over with a known length",
                feature.map_or("an unknown feature".to_string(), |f| self
                    .name_of(f, "a feature"))
            ));
        };
        let Some(frame) = b.frame else {
            return Err(unread());
        };
        if b.low < -1e-9 && b.high > 1e-9 {
            return Err(format!(
                "it ends at a cap of {}, which reaches to both sides of its sketch; which cap is meant is not known",
                b.name
            ));
        }
        let (far, start) = if b.sign > 0 {
            (b.high, b.low)
        } else {
            (b.low, b.high)
        };
        let h = if *kind == 12 { far } else { start };
        Ok((frame.world(0.0, 0.0, h), frame.normal, b.name.clone()))
    }

    /// Where the plane an extrude starts or ends at (`verb`) lies along the normal of `frame`
    /// (mm from the sketch plane), what it is, and what it no longer follows: a work plane at
    /// `plane`, the plane of a face at `surface`, or a face named at `face`. Docs: FORMAT.md
    /// "Extrude" (extents 6 and 7), MAPPING.md "Extrude".
    fn extent_plane(
        &self,
        properties: &[u32],
        plane: usize,
        surface: usize,
        face: Option<usize>,
        frame: &Frame,
        verb: &str,
    ) -> R<(f64, String, &'static str)> {
        let (point, across, what, kind) = if let Some(r) = self.prop(properties, plane, n::PLANE) {
            let Body::Plane {
                origin,
                dir_u,
                dir_v,
            } = &r.body
            else {
                return Err(format!("the plane it {verb} at could not be read"));
            };
            (
                mul(*origin, 10.0),
                geom::unit(cross(*dir_u, *dir_v)),
                self.name_of(r.number, "a work plane"),
                "the plane",
            )
        } else if let Some(r) = self.prop(properties, surface, n::FACE_SURFACE) {
            let Body::Plane {
                origin,
                dir_u,
                dir_v,
            } = &r.body
            else {
                return Err(format!(
                    "it {verb} at a face that is not a plane, which is not read yet"
                ));
            };
            (
                mul(*origin, 10.0),
                geom::unit(cross(*dir_u, *dir_v)),
                "a face".to_string(),
                "that face",
            )
        } else if let Some(r) = face.and_then(|i| self.prop(properties, i, n::FACE_ITEM)) {
            let (point, normal, maker) = self.cap_of(&r.body)?;
            (
                point,
                Some(normal),
                format!("a cap of {maker}"),
                "that face",
            )
        } else {
            return Err(format!("the plane or face it {verb} at could not be read"));
        };
        if across.is_none_or(|a| dot(a, frame.normal).abs() < 1.0 - 1e-9) {
            return Err(format!(
                "it {verb} at {what}, which is not parallel to its sketch; that is not carried over yet"
            ));
        }
        Ok((dot(sub(point, frame.origin), frame.normal), what, kind))
    }

    /// Where the walls that the extrude `number` made in its own step of the stored solid's
    /// history end, on the side away from the sketch plane (`towards`: +1 along the normal
    /// of `frame`, -1 against it, 0: the end further from the sketch plane). `flip`: the
    /// SolidCraft sketch looks against that normal. `picks`: a point inside each region of
    /// its profile (frame mm). Docs: FORMAT.md "What an extrude's step
    /// shows", MAPPING.md "Extrude" (extent 4).
    fn step_end(
        &self,
        number: u32,
        frame: &Frame,
        flip: bool,
        towards: i32,
        picks: &[V2],
    ) -> R<StepEnd> {
        use crate::brep::{Face, Loop};
        const NEAR: f64 = 1e-5;
        let index = self
            .m
            .get(number)
            .and_then(|r| r.index)
            .ok_or("it could not be read")?;
        let around = (self.around)(index).map_err(|why| {
            format!("the body around its step cannot be read from the file ({why})")
        })?;
        if !around.left_out.is_empty() {
            return Err(format!(
                "a body around its step cannot be read from the file ({})",
                around.left_out.join(", ")
            ));
        }
        let h = |p: V3| dot(sub(p, frame.origin), frame.normal);
        let wall = |f: &Face| {
            f.made
                .iter()
                .any(|n| n.makers.len() == 1 && n.makers[0].0 == index && n.kind & 16 != 0)
        };
        let on_edge = |s: &Solid, e: usize| -> [V3; 5] {
            let i = s.inner[e];
            [
                s.points[s.edges[e].start],
                i[0],
                i[1],
                i[2],
                s.points[s.edges[e].end],
            ]
        };
        // the walls: how far each reaches, and their edges
        let mut reach: Vec<(f64, f64)> = Vec::new();
        let mut wall_edges: Vec<HashSet<usize>> = Vec::new();
        for s in &around.after {
            let mut edges = HashSet::new();
            for f in s.faces.iter().filter(|f| wall(f)) {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for l in &f.loops {
                    if let Loop::Edges(es) = l {
                        for &(e, _) in es {
                            edges.insert(e);
                            for p in on_edge(s, e) {
                                lo = lo.min(h(p));
                                hi = hi.max(h(p));
                            }
                        }
                    }
                }
                if lo <= hi {
                    reach.push((lo, hi));
                }
            }
            wall_edges.push(edges);
        }
        if reach.is_empty() {
            return Err("its step in the file made no wall".into());
        }
        let lo = reach.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        let hi = reach.iter().map(|r| r.1).fold(f64::NEG_INFINITY, f64::max);
        let up = match towards {
            0 => hi.abs() >= lo.abs(),
            t => t > 0,
        };
        let (far, start) = if up { (hi, lo) } else { (lo, hi) };
        if (far - start).abs() < NEAR {
            return Err("its step in the file made no wall".into());
        }
        // the faces beside the walls at their far ends
        let along = |s: &Surface| match s {
            Surface::Plane { normal, .. } => {
                geom::unit(*normal).is_some_and(|n| dot(n, frame.normal).abs() < 1e-9)
            }
            Surface::Cone { axis, sine, .. } => {
                *sine == 0.0
                    && geom::unit(*axis).is_some_and(|a| dot(a, frame.normal).abs() > 1.0 - 1e-9)
            }
            _ => false,
        };
        // (surface, points of the edges shared with walls)
        let mut ends: Vec<(&Surface, Vec<V3>)> = Vec::new();
        for (s, edges) in around.after.iter().zip(&wall_edges) {
            for f in s.faces.iter().filter(|f| !wall(f)) {
                let surface = &s.surfaces[f.surface];
                let mut points = Vec::new();
                for l in &f.loops {
                    let Loop::Edges(es) = l else { continue };
                    for &(e, _) in es {
                        let on = on_edge(s, e);
                        if !edges.contains(&e) || on.iter().all(|&p| (h(p) - start).abs() < NEAR) {
                            continue;
                        }
                        points.extend(on);
                    }
                }
                if !points.is_empty() && !along(surface) {
                    ends.push((surface, points));
                }
            }
        }
        if ends.is_empty() {
            return Err("its walls end on no face in the file".into());
        }
        let level = |s: &Surface| match s {
            Surface::Plane { origin, normal, .. } => geom::unit(*normal)
                .filter(|n| dot(*n, frame.normal).abs() > 1.0 - 1e-9)
                .map(|_| h(*origin)),
            _ => None,
        };
        if ends.iter().all(|e| level(e.0).is_some()) {
            let flat = ends
                .iter()
                .all(|e| level(e.0).is_some_and(|l| (l - far).abs() < NEAR))
                && reach
                    .iter()
                    .all(|r| ((if up { r.1 } else { r.0 }) - far).abs() < NEAR);
            return if flat {
                Ok(StepEnd::Flat(far))
            } else {
                Err("its walls end at several heights in the file".into())
            };
        }
        // one face that is no such plane: every far end lies on its surface
        let off = |s: &Surface, p: V3| {
            crate::blend::nearest(s, p).map(|(foot, normal)| dot(sub(p, foot), normal))
        };
        let surface = ends[0].0;
        let one = ends.len() == 1
            || ends.iter().all(|e| {
                std::mem::discriminant(e.0) == std::mem::discriminant(surface)
                    && e.1
                        .iter()
                        .all(|&p| off(surface, p).is_some_and(|d| d.abs() < 1e-6))
            });
        if !one {
            return Err(format!("its walls end on {} faces of the body", ends.len()));
        }
        if self.unfaithful {
            return Err(
                "an earlier feature is not carried over, so the face it ends on cannot be picked on the body"
                    .into(),
            );
        }
        // a point of that face under the profile: where the line through a point of the
        // profile along the sketch normal meets the surface, nearest to the far ends
        let heights: Vec<f64> = ends
            .iter()
            .flat_map(|e| e.1.iter().map(|&p| h(p)))
            .collect();
        let (a, z) = heights
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), &v| {
                (a.min(v), z.max(v))
            });
        let middle = (a + z) / 2.0;
        let Some(pick) = picks.first() else {
            return Err("its profile has no region".into());
        };
        let line = |t: f64| frame.world(pick[0], pick[1], t);
        // a surface whose nearest point is worked out: it is for the points on it
        if !ends[0].1.iter().any(|&p| off(surface, p).is_some()) {
            return Err(
                "its walls end on a face of a kind for which the place SolidCraft would end it at cannot be worked out"
                    .into(),
            );
        }
        // every place where that line meets the surface, as far as the bodies reach
        let (mut from, mut to) = (lo.min(0.0), hi.max(0.0));
        for p in around.after.iter().flat_map(|s| s.reach()) {
            from = from.min(h(p));
            to = to.max(h(p));
        }
        let margin = 1.0 + 0.01 * (to - from);
        const STEPS: usize = 1024;
        let t_of = |i: usize| from - margin + (to - from + 2.0 * margin) * i as f64 / STEPS as f64;
        let mut roots: Vec<f64> = Vec::new();
        for i in 0..STEPS {
            let (mut t0, mut t1) = (t_of(i), t_of(i + 1));
            // no nearest point: beyond the tip of a cone, on an axis; the line does not
            // meet the surface there
            let (Some(d0), Some(d1)) = (off(surface, line(t0)), off(surface, line(t1))) else {
                continue;
            };
            if d0 == 0.0 {
                roots.push(t0);
            } else if d1 != 0.0 && (d0 < 0.0) != (d1 < 0.0) {
                let rising = d0 < 0.0;
                for _ in 0..80 {
                    let t = (t0 + t1) / 2.0;
                    match off(surface, line(t)) {
                        Some(d) if (d < 0.0) == rising => t0 = t,
                        Some(_) => t1 = t,
                        None => break,
                    }
                }
                let t = (t0 + t1) / 2.0;
                if off(surface, line(t)).is_some_and(|d| d.abs() < 1e-7) {
                    roots.push(t);
                }
            }
        }
        let Some(&best) = roots
            .iter()
            .min_by(|x, y| (*x - middle).abs().total_cmp(&(*y - middle).abs()))
        else {
            return Err(
                "the face its walls end on does not lie under the first region of its profile"
                    .into(),
            );
        };
        // SolidCraft ends a To Object extrude at the first place of the face along the
        // sketch's own normal, and looks the other way only when there is none; `direction`
        // and the side of the point do not count (MAPPING.md "Extrude")
        let own = if flip { -1.0 } else { 1.0 };
        let ahead = |t: f64, side: f64| t * side > NEAR;
        let side = if up { 1.0 } else { -1.0 };
        let first = roots
            .iter()
            .copied()
            .filter(|&t| ahead(t, side))
            .min_by(|x, y| x.abs().total_cmp(&y.abs()));
        if first != Some(best) || (side != own && roots.iter().any(|&t| ahead(t, own))) {
            return Err(
                "its walls end on a face that the extrude meets more than once, and SolidCraft would end it at another place"
                    .into(),
            );
        }
        let at = line(best);
        // the face was there before the step: only then can it be picked
        let same = |other: &Surface| {
            std::mem::discriminant(other) == std::mem::discriminant(surface)
                && match (other, surface) {
                    (Surface::Plane { normal: m, .. }, Surface::Plane { normal: n, .. }) => {
                        matches!((geom::unit(*m), geom::unit(*n)), (Some(m), Some(n)) if dot(m, n).abs() > 1.0 - 1e-9)
                            && off(other, at).is_some_and(|d| d.abs() < 1e-6)
                    }
                    _ => ends
                        .iter()
                        .flat_map(|e| e.1.iter())
                        .chain([&at])
                        .all(|&p| off(other, p).is_some_and(|d| d.abs() < 1e-6)),
                }
        };
        let before = around
            .before
            .iter()
            .any(|s| s.faces.iter().any(|f| same(&s.surfaces[f.surface])));
        if !before {
            return Err("the face its walls end on is not a face of the body before it".into());
        }
        Ok(StepEnd::Face(at, (lo, hi), up))
    }

    /// A sketch x (frame mm) beside everything the body can reach: a point there in a plane
    /// parallel to the sketch lies on no face, so SolidCraft takes the plane through it.
    fn beside(&self, frame: &Frame, b: &Built) -> f64 {
        let mut corners = self.body_corners();
        if let Some(bb) = self.solid.and_then(|s| s.vertex_box()) {
            for i in 0..8 {
                corners.push([bb[i & 1][0], bb[(i >> 1) & 1][1], bb[i >> 2][2]]);
            }
        }
        let xs: Vec<f64> = corners
            .iter()
            .map(|&c| frame.local(c)[0])
            .chain(b.outer.iter().flatten().map(|p| p[0]))
            .collect();
        let (x_lo, x_hi) = xs
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), &x| {
                (a.min(x), z.max(x))
            });
        x_hi + 0.25 * (x_hi - x_lo) + 10.0
    }

    fn built(&self, feature: u32) -> Option<&Built> {
        self.built
            .iter()
            .find(|(f, _)| *f == feature)
            .map(|(_, b)| b)
    }

    /// Why a source of a mirror or a pattern that is not carried over makes no geometry of
    /// the body (MAPPING.md *Mirror*): an entry set aside as leaving the body as it is (a
    /// suppressed feature, a cosmetic thread, ...) or a work feature. `None` for a feature
    /// that is lost: that loss stands.
    fn no_geometry(&self, source: u32) -> Option<String> {
        if let Some(why) = self.set_aside.get(&source) {
            return Some(why.clone());
        }
        matches!(
            self.m.type_of(source),
            Some(n::PLANE | n::AXIS | n::WORK_POINT | n::UCS)
        )
        .then(|| "it is a work feature and makes no geometry".to_string())
    }

    /// A world point on the edge, or (loss code, reason).
    fn edge_point(&self, item: u32) -> Result<V3, (&'static str, String)> {
        self.edge_named(item).map(|named| named.at)
    }

    /// The edge an edge item names, or (loss code, reason).
    fn edge_named(&self, item: u32) -> Result<Named, (&'static str, String)> {
        let m = self.m;
        let Some(Body::EdgeItem { ids }) = m.get_as(item, n::EDGE_ITEM).map(|r| &r.body) else {
            return Err(("edge-name", "the edge could not be read".into()));
        };
        let mut why = ("edge-name", "the edge has no name".to_string());
        for &idx in ids {
            let Some(Body::EdgeId { key }) = self
                .by_index
                .get(&(true, idx))
                .and_then(|&e| m.get(e))
                .map(|r| &r.body)
            else {
                continue;
            };
            let entry_no = self.names.get(key).copied().filter(|&e| e != 0);
            let Some(Body::NameEntry {
                makers,
                entity,
                kind,
            }) = entry_no.and_then(|e| m.get(e)).map(|r| &r.body)
            else {
                why.1 = match entry_no.and_then(|e| m.type_of(e)) {
                    Some(n::NAME_EDGE_BETWEEN) => {
                        "the edge is named as the place where two faces meet".into()
                    }
                    Some(t) if !matches!(t, n::NAME_ENTRY | n::NAME_ENTRY_F4) => format!(
                        "the edge is named by an entry of type {t}, which is not understood"
                    ),
                    _ => "the name of the edge could not be read".into(),
                };
                continue;
            };
            let feature = makers
                .first()
                .and_then(|mk| self.by_index.get(&(false, mk.0)))
                .copied();
            let Some(b) = feature
                .and_then(|f| self.built(f))
                .filter(|b| b.kind == Kind::Extrude)
            else {
                why.1 = format!(
                    "the edge was made by {}, which is not carried over",
                    feature.map_or("an unknown feature".to_string(), |f| self
                        .name_of(f, "feature "))
                );
                continue;
            };
            let Some(frame) = b.frame else { continue };
            let node = self.attributes.get(&(b.sketch, *entity)).copied();
            if *kind == 18 {
                let Some(p) = node.and_then(|e| self.point(e)) else {
                    why.1 = "the sketch point that made the edge was not found".into();
                    continue;
                };
                return Ok(Named {
                    at: frame.world(p.x * 10.0, p.y * 10.0, (b.low + b.high) / 2.0),
                    line: Some((
                        frame.world(p.x * 10.0, p.y * 10.0, b.low),
                        frame.world(p.x * 10.0, p.y * 10.0, b.high),
                    )),
                    round: None,
                });
            }
            if matches!(*kind, 10 | 2 | 4106) {
                let (far, start) = if b.sign > 0 {
                    (b.high, b.low)
                } else {
                    (b.low, b.high)
                };
                let h = match *kind {
                    // the end of the second side (FORMAT.md "Extrude", "A second side")
                    4106 if b.two_sided => start,
                    4106 => b.low,
                    10 => far,
                    _ if b.two_sided => {
                        why.1 = format!(
                            "the edge is named as lying where {} starts, which has two sides",
                            b.name
                        );
                        continue;
                    }
                    _ => start,
                };
                if let Some(c) = node.and_then(|e| self.circle(e)) {
                    let at = |p: V2| frame.world(p[0], p[1], h);
                    let round = match self.stored_curve(&c) {
                        Some(Stored::Circle(centre, radius)) => Some((
                            at([
                                centre[0] + radius * CIRCLE_PICK.cos(),
                                centre[1] + radius * CIRCLE_PICK.sin(),
                            ]),
                            Round {
                                centre: at(centre),
                                normal: frame.normal,
                                radius,
                                ends: None,
                            },
                        )),
                        Some(Stored::Arc(centre, radius, p, q, half)) => Some((
                            at(half),
                            Round {
                                centre: at(centre),
                                normal: frame.normal,
                                radius,
                                ends: Some((at(p), at(q), at(half))),
                            },
                        )),
                        _ => None,
                    };
                    let Some((at, round)) = round else {
                        why.1 = "the sketch circle that made the edge could not be read".into();
                        continue;
                    };
                    return Ok(Named {
                        at,
                        line: None,
                        round: Some(round),
                    });
                }
                let Some(ln) = node.and_then(|e| self.line(e)) else {
                    why.1 = "the sketch line that made the edge was not found".into();
                    continue;
                };
                let ends = b
                    .pieces
                    .get(entity)
                    .copied()
                    .or_else(|| Some((*ln.points.first()?, *ln.points.get(1)?)));
                let Some((p, q)) = ends.and_then(|(p, q)| Some((self.point(p)?, self.point(q)?)))
                else {
                    why.1 = "the sketch line that made the edge has no end points".into();
                    continue;
                };
                return Ok(Named {
                    at: frame.world((p.x + q.x) * 5.0, (p.y + q.y) * 5.0, h),
                    line: Some((
                        frame.world(p.x * 10.0, p.y * 10.0, h),
                        frame.world(q.x * 10.0, q.y * 10.0, h),
                    )),
                    round: None,
                });
            }
            why = (
                "edge-kind",
                format!("an edge of kind {kind} of {} cannot be located yet", b.name),
            );
        }
        Err(why)
    }

    // features ----------------------------------------------------------------------------------
    /// The history of the part in its order (FORMAT.md "History"): the entries below the part
    /// in the browser, each after the features it holds.
    /// Whether a folder without a name holds nothing but folders like itself.
    fn hollow(&self, folder: u32, depth: usize) -> bool {
        depth < 16
            && self.tree.get(&folder).is_none_or(|(_, kids)| {
                kids.iter().all(|&k| {
                    self.m.type_of(k) == Some(n::UNNAMED_FOLDER) && self.hollow(k, depth + 1)
                })
            })
    }

    /// The entries, and how many of them the browser lists: those after them are features
    /// the history does not list, in node order.
    fn history(&self) -> (Vec<Entry>, usize) {
        const FEATURES: [&str; 4] = [
            n::FEATURE,
            n::MIRROR,
            n::RECTANGULAR_PATTERN,
            n::CIRCULAR_PATTERN,
        ];
        let m = self.m;
        let is_feature = |k: u32| m.type_of(k).is_some_and(|t| FEATURES.contains(&t));
        let roots: Vec<&Vec<u32>> = m
            .records()
            .filter(|r| r.type_id == n::ROOT)
            .filter_map(|r| self.tree.get(&r.number).map(|(_, kids)| kids))
            .collect();
        let mut out = Vec::new();
        let mut seen: HashSet<u32> = HashSet::new();
        if let Some(top) = roots.first() {
            let mut ended = false;
            for &k in top.iter() {
                if m.type_of(k) == Some(n::END_OF_PART) {
                    ended = true;
                    continue;
                }
                // what an entry holds comes before it: a feature that used up other features
                let mut stack = vec![(k, false)];
                while let Some((e, opened)) = stack.pop() {
                    let held = self.tree.get(&e).map(|(_, kids)| kids.as_slice());
                    let held = held.unwrap_or(&[]);
                    if !opened {
                        if !seen.insert(e) {
                            continue;
                        }
                        stack.push((e, true));
                        for &h in held.iter().rev() {
                            let holder = matches!(m.type_of(h), Some(n::BASE_HOLDER))
                                && m.type_of(e) == Some(n::IMPORTED_FILE);
                            if (is_feature(h) || holder) && !top.contains(&h) && !seen.contains(&h)
                            {
                                stack.push((h, false));
                            }
                        }
                        continue;
                    }
                    let kind = m.type_of(e).unwrap_or("");
                    let class = self.tree.get(&e).map(|(c, _)| c.as_str()).unwrap_or("");
                    out.push(if is_feature(e) {
                        if ended {
                            Entry::Aside(e, "it stands below the end-of-part marker")
                        } else if m.switched_off(e) {
                            Entry::Aside(e, SUPPRESSED)
                        } else if class == n::CLASS_THREAD {
                            Entry::Aside(
                                e,
                                "a thread is only drawn on its face, the body stays as it is",
                            )
                        } else if class == n::CLASS_TAGGING {
                            Entry::Aside(e, "it marks the faces of a derived body and makes none")
                        } else if self.living_sheet && class == n::CLASS_FLAT_PATTERN {
                            Entry::Aside(e, "it is the flat pattern, not part of the folded body")
                        } else if self.living_sheet && class == n::CLASS_A_SIDE_DEFINITION {
                            Entry::Aside(e, "it marks the A-side of the sheet and makes no geometry")
                        } else {
                            Entry::Feature(e)
                        }
                    } else {
                        match kind {
                            // folders and what a feature is made from, not entries of their own;
                            // work features and annotations: see MAPPING.md "History"
                            n::FOLDER
                            | n::ORIGIN
                            | n::BODY
                            | n::SKETCH
                            | n::PLANE
                            | n::AXIS
                            | n::WORK_POINT
                            | n::UCS
                            | n::ANNOTATIONS => continue,
                            n::SKETCH_3D => Entry::Sketch3d(e),
                            n::DECAL => Entry::Aside(e, "a decal does not change the body"),
                            // empty, or holding only folders like itself: nothing to lose
                            n::UNNAMED_FOLDER if self.hollow(e, 0) => continue,
                            n::UNNAMED_FOLDER => {
                                Entry::Aside(e, "it is a folder of a kind that is not known")
                            }
                            // an add-in's entry without a feature: MAPPING.md "History"
                            n::CLIENT_FEATURE
                                if !held.is_empty()
                                    && held.iter().all(|&h| {
                                        matches!(
                                            m.type_of(h),
                                            Some(n::SKETCH | n::PLANE | n::AXIS | n::WORK_POINT)
                                        )
                                    }) =>
                            {
                                Entry::Group(e)
                            }
                            // its features are entries themselves
                            _ if held.iter().any(|&h| is_feature(h)) => continue,
                            // an imported file: the base feature in its holder is the entry
                            n::IMPORTED_FILE
                                if !held.is_empty()
                                    && held.iter().all(|&h| {
                                        m.type_of(h) == Some(n::BASE_HOLDER)
                                            && self.tree.get(&h).is_some_and(|(_, kids)| {
                                                kids.iter().any(|&k| is_feature(k))
                                            })
                                    }) =>
                            {
                                continue
                            }
                            _ => Entry::Unknown(e),
                        }
                    });
                }
            }
        }
        // what the history does not list (no part node, or a second model such as a flat
        // pattern): in node order, as features of the body
        let listed = out.len();
        for r in m
            .records()
            .filter(|r| FEATURES.contains(&r.type_id.as_str()))
        {
            if seen.insert(r.number) {
                out.push(Entry::Feature(r.number));
            }
        }
        (out, listed)
    }

    /// A history entry that is not built: one that leaves the body as it is.
    fn aside(&mut self, number: u32, why: &str) {
        let name = self.name_of(number, "Entry");
        self.set_aside.insert(number, why.to_string());
        self.lose(
            "degraded",
            &name,
            format!("{name} is not carried over: {why}"),
            if why == SUPPRESSED {
                "suppressed"
            } else {
                "feature-aside"
            },
        );
    }

    /// A 3D sketch (MAPPING.md "3D sketches"): its lines, arcs and free points become a 3D
    /// sketch after every other step, what else it holds is named. It leaves the body as it
    /// is either way.
    fn sketch_3d(&mut self, number: u32) {
        const ASIDE: &str = "a 3D sketch does not change the body";
        let name = self.name_of(number, "Entry");
        self.set_aside.insert(number, ASIDE.to_string());
        let read = crate::sketch3d::read(self.m, number);
        let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut holds = Vec::new();
        let mut unread = Vec::new();
        if let Some(r) = &read {
            let of = |f: fn(&Wire) -> bool| r.wires.iter().filter(|w| f(w)).count();
            for (n, one, many) in [
                (of(|w| matches!(w, Wire::Line { .. })), "line", "lines"),
                (of(|w| matches!(w, Wire::Arc { .. })), "arc", "arcs"),
                (of(|w| matches!(w, Wire::Point(_))), "point", "points"),
            ] {
                if n > 0 {
                    holds.push(count(n, one, many));
                }
            }
            unread = r.unread.iter().map(|(what, n)| format!("{n} × {what}")).collect();
        }
        // why the sketch is not carried over at all
        let why = match &read {
            None => Some("it could not be read".to_string()),
            Some(r) if r.wires.is_empty() && unread.is_empty() => Some("it is empty".to_string()),
            Some(r) if r.wires.is_empty() => Some(format!(
                "it holds only what is not read ({})",
                unread.join(", ")
            )),
            Some(r) if r.wires.len() > SKETCH3D_MOST => Some(format!(
                "it holds {}, more than the {SKETCH3D_MOST} curves and points a 3D sketch is given",
                holds.join(", ")
            )),
            // a second entry of its name: the features find their sketches by name
            Some(_) if self.labels.values().filter(|l| **l == name).count() > 1 => {
                Some(format!("another entry is named {name} too (it holds {})", holds.join(", ")))
            }
            Some(_) => None,
        };
        if let Some(why) = why {
            self.lose(
                "degraded",
                &name,
                format!("{name} is not carried over: {ASIDE}, and {why}"),
                "feature-aside",
            );
            return;
        }
        let r = read.expect("read above");
        let mut message = format!(
            "{name} is carried over as a 3D sketch with {}, each where the file has it; nothing holds them there",
            match holds.as_slice() {
                [most @ .., last] if !most.is_empty() => format!("{} and {last}", most.join(", ")),
                _ => holds.join(", "),
            }
        );
        if r.constraints > 0 {
            message.push_str(&format!(
                "; its {} not carried over",
                count(
                    r.constraints,
                    "constraint or dimension is",
                    "constraints and dimensions are"
                )
            ));
        }
        if !unread.is_empty() {
            message.push_str(&format!("; not carried over: {}", unread.join(", ")));
        }
        self.lose("degraded", &name, message, "sketch3d");
        self.sketches_3d.push(Sketch {
            name,
            plane: SketchPlane::Origin("XY"),
            frame: Frame {
                origin: [0.0; 3],
                x: [1.0, 0.0, 0.0],
                y: [0.0, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            items: Vec::new(),
            wires: r.wires,
            shown: self.m.sketch_shown(number),
        });
    }

    /// A client feature that holds sketches and work features and no feature (`Driven Length`
    /// of a frame member): the add-in's folder is not carried over, and the loss says where
    /// what it held went.
    fn group(&mut self, number: u32) {
        let m = self.m;
        let name = self.name_of(number, "Entry");
        let held = self
            .tree
            .get(&number)
            .map(|(_, kids)| kids.clone())
            .unwrap_or_default();
        let list = |names: &[String]| match names {
            [] => String::new(),
            [one] => one.clone(),
            [first @ .., last] => format!("{} and {last}", first.join(", ")),
        };
        let names = |of: &dyn Fn(u32) -> bool| -> Vec<String> {
            let kept = held.iter().filter(|&&h| of(h));
            kept.map(|&h| self.name_of(h, "Entry")).collect()
        };
        let is_sketch = |h: u32| m.type_of(h) == Some(n::SKETCH);
        let (all, sketches, work) = (
            names(&|_| true),
            names(&is_sketch),
            names(&|h| !is_sketch(h)),
        );
        // the parameters of the dimensions in its sketches
        let mut measured: Vec<String> = Vec::new();
        for &h in held.iter().filter(|&&h| is_sketch(h)) {
            let Some(Body::Sketch { entities, .. }) = m.get(h).map(|r| &r.body) else {
                continue;
            };
            for &e in entities {
                let parameter = match m.get(e).map(|r| &r.body) {
                    Some(Body::Constraint {
                        parameter,
                        parameter_is_ref: true,
                        ..
                    }) => *parameter,
                    _ => continue,
                };
                if let Some(Body::Parameter { name, .. }) = m.get(parameter).map(|r| &r.body) {
                    if !name.is_empty() && !measured.contains(name) {
                        measured.push(name.clone());
                    }
                }
            }
        }
        self.set_aside.insert(
            number,
            "it is a folder of an add-in and makes no geometry".into(),
        );
        let mut message = format!(
            "{name} is not carried over: it is a folder that an add-in made around {}, and it \
             makes no geometry",
            list(&all)
        );
        if !sketches.is_empty() {
            message.push_str(&format!(
                "; {} {} carried over as {} of {} own",
                list(&sketches),
                if sketches.len() == 1 { "is" } else { "are" },
                if sketches.len() == 1 {
                    "a sketch"
                } else {
                    "sketches"
                },
                if sketches.len() == 1 { "its" } else { "their" },
            ));
        }
        if !measured.is_empty() {
            message.push_str(&format!(
                "; the dimension{} {} in {} keep{} the value {} had",
                if measured.len() == 1 { "" } else { "s" },
                list(&measured),
                if sketches.len() == 1 { "it" } else { "them" },
                if measured.len() == 1 { "s" } else { "" },
                if measured.len() == 1 { "it" } else { "they" },
            ));
        }
        if !work.is_empty() {
            message.push_str(&format!(
                "; {} {} not carried over",
                list(&work),
                if work.len() == 1 { "is" } else { "are" },
            ));
        }
        self.lose("degraded", &name, message, "feature-aside");
    }

    /// What a feature is, or `None` for a kind that is not carried over.
    fn kind_of(&self, f: &Record) -> Option<Kind> {
        let properties = match &f.body {
            Body::Mirror { .. } => return Some(Kind::Mirror),
            Body::Pattern { .. } => return Some(Kind::Pattern),
            Body::Feature { properties } => properties,
            _ => return None,
        };
        let at = |i: usize| {
            properties
                .get(i)
                .filter(|&&p| p != 0)
                .and_then(|&p| self.m.type_of(p))
        };
        let class = self.tree.get(&f.number).map(|(c, _)| c.as_str());
        if matches!(class, Some(n::CLASS_BASE | n::CLASS_DERIVED_BODY))
            && at(0) == Some(n::BODY)
            && at(1) == Some(n::BODY)
        {
            return Some(Kind::Body);
        }
        if self.living_sheet
            && matches!(
                class,
                Some(
                    n::CLASS_SHEET_FACE
                        | n::CLASS_SHEET_PLATE
                        | n::CLASS_SHEET_FLANGE
                        | n::CLASS_SHEET_CONTOUR_FLANGE
                )
            )
        {
            return Some(Kind::Sheet);
        }
        if at(0) == Some(n::LOFT_SECTIONS) && at(1) == Some(n::OPERATION) {
            Some(Kind::Loft)
        } else if at(0) == Some(n::PATCH)
            && at(1) == Some(n::PATH)
            && at(2) == Some(n::OPERATION)
            && at(4) == Some(n::EXTENT)
        {
            Some(Kind::Sweep)
        } else if at(0) == Some(n::OPERATION)
            && at(1) == Some(n::PATCH)
            && at(2) == Some(n::DIRECTION)
            && at(6) == Some(n::EXTENT)
        {
            Some(Kind::Extrude)
        } else if at(0) == Some(n::OPERATION)
            && at(1) == Some(n::PATCH)
            && at(2) == Some(n::AXIS)
            && at(3) == Some(n::EXTENT)
            && at(5) == Some(n::REVOLVE_SIDE)
        {
            Some(Kind::Revolve)
        } else if at(0) == Some(n::FILLET_SETS) {
            Some(Kind::Fillet)
        } else if at(0) == Some(n::EDGE_COLLECTION) && at(4) == Some(n::CHAMFER_KIND) {
            Some(Kind::Chamfer)
        } else if at(0) == Some(n::HOLE_KIND)
            && at(8) == Some(n::TRANSFORM)
            && at(9) == Some(n::EXTENT)
            && at(16) == Some(n::DIRECTION)
        {
            Some(Kind::Hole)
        } else if at(0) == Some(n::SHELL_SIDE)
            && at(1) == Some(n::FACE_COLLECTION)
            && at(3) == Some(n::PARAMETER)
        {
            Some(Kind::Shell)
        } else if at(0) == Some(n::SPLIT_KIND)
            && at(3) == Some(n::SPLIT_TOOL)
            && at(6) == Some(n::SPLIT_SIDE)
            && at(7) == Some(n::SPLIT_BODY)
        {
            // one that divides faces changes no solid and is not carried over
            match self.prop(properties, 0, n::SPLIT_KIND).map(|r| &r.body) {
                Some(Body::Enum { value: 1 | 3 }) => Some(Kind::Split),
                _ => None,
            }
        } else {
            None
        }
    }

    fn features(&mut self) {
        let m = self.m;
        self.out.sheet_plate = self
            .tree
            .values()
            .any(|(class, _)| class == n::CLASS_SHEET_PLATE);
        for &number in m.failed.keys() {
            if matches!(m.type_of(number), Some(n::FEATURE | n::MIRROR)) {
                self.out.counts.unsupported += 1;
                self.unfaithful = true;
                let name = self.name_of(number, "Feature");
                self.out.unlisted.push(self.out.features.len());
                self.out.features.push(FeatureNote {
                    name: name.clone(),
                    kind: "other",
                    lost: Some("it could not be read".into()),
                    index: m.index_of(number),
                    solid: None,
                });
                self.lose(
                    "dropped",
                    &name,
                    format!("feature {name} could not be read and is not carried over"),
                    "feature-kind",
                );
            }
        }
        self.several_bodies = {
            let named: HashSet<u32> = m
                .records()
                .filter_map(|r| match &r.body {
                    Body::Feature { properties } => self.bodies_named(properties),
                    _ => None,
                })
                .flatten()
                .collect();
            named.len() > 1
        };
        self.split_bodies = m
            .records()
            .filter(|r| self.kind_of(r) == Some(Kind::Split))
            .filter(|r| !r.index.is_some_and(|i| self.inert.contains(&i)))
            .filter_map(|r| match &r.body {
                Body::Feature { properties } if self.trims_at_plane(properties) => {
                    self.split_body(properties)
                }
                _ => None,
            })
            .collect();
        let (history, listed) = self.history();
        for (place, entry) in history.into_iter().enumerate() {
            if place >= listed {
                self.out.unlisted.push(self.out.features.len());
            }
            // the bodies this entry is the first to name
            let unseen = match entry {
                Entry::Feature(n)
                | Entry::Aside(n, _)
                | Entry::Group(n)
                | Entry::Sketch3d(n)
                | Entry::Unknown(n) => self.see_bodies(n),
            };
            let number = match entry {
                Entry::Feature(number) => number,
                Entry::Aside(number, why) => {
                    self.aside(number, why);
                    continue;
                }
                Entry::Group(number) => {
                    self.group(number);
                    continue;
                }
                Entry::Sketch3d(number) => {
                    self.sketch_3d(number);
                    continue;
                }
                Entry::Unknown(number) => {
                    let name = self.name_of(number, "Entry");
                    self.out.counts.unsupported += 1;
                    self.lose(
                        "dropped",
                        &name,
                        format!("{name} is of a kind that is not carried over"),
                        "feature-kind",
                    );
                    self.out.features.push(FeatureNote {
                        name,
                        kind: "other",
                        lost: Some("its kind is not carried over".into()),
                        index: m.index_of(number),
                        solid: None,
                    });
                    self.unfaithful = true;
                    continue;
                }
            };
            // a node that could not be read was reported above
            let Some(f) = m.records().find(|r| r.number == number) else {
                continue;
            };
            let name = self.name_of(f.number, "Feature");
            let Some(kind) = self.kind_of(f) else {
                self.out.counts.unsupported += 1;
                self.lose(
                    "dropped",
                    &name,
                    format!("feature {name} is of a kind that is not carried over"),
                    "feature-kind",
                );
                self.out.features.push(FeatureNote {
                    name,
                    kind: "other",
                    lost: Some("its kind is not carried over".into()),
                    index: m.index_of(f.number),
                    solid: None,
                });
                self.unfaithful = true;
                continue;
            };
            if kind == Kind::Body {
                // a second feature on a body that is in the part already changes nothing
                let index = match &f.body {
                    Body::Feature { properties } => {
                        properties.get(1).and_then(|&body| m.index_of(body))
                    }
                    _ => None,
                };
                if let Some(first) = index.and_then(|i| self.brought.get(&i)) {
                    let why = format!(
                        "it stands for a body that {first} has brought in already, and \
                         changes nothing in it"
                    );
                    self.aside(f.number, &why);
                    continue;
                }
            }
            let kind_name = match kind {
                Kind::Extrude => "extrude",
                Kind::Revolve => "revolve",
                Kind::Fillet => "fillet",
                Kind::Chamfer => "chamfer",
                Kind::Mirror => "mirror",
                Kind::Hole => "hole",
                Kind::Pattern => "pattern",
                Kind::Body => "import",
                Kind::Shell => "shell",
                Kind::Sweep => "sweep",
                Kind::Loft => "loft",
                Kind::Split => "split",
                Kind::Sheet => "sheet",
            };
            self.out.features.push(FeatureNote {
                name: name.clone(),
                kind: kind_name,
                lost: None,
                index: m.index_of(f.number),
                solid: None,
            });
            let (mark, lost) = (self.out.steps.len(), self.out.losses.len());
            self.current = Some(f.number);
            let result = match (kind, &f.body) {
                (Kind::Extrude, Body::Feature { properties }) => {
                    self.out.counts.extrude += 1;
                    self.profiled(f.number, properties, &name, Kind::Extrude)
                }
                (Kind::Revolve, Body::Feature { properties }) => {
                    self.out.counts.revolve += 1;
                    self.profiled(f.number, properties, &name, Kind::Revolve)
                }
                (Kind::Fillet, Body::Feature { properties }) => {
                    self.out.counts.fillet += 1;
                    self.fillet(f.number, properties, &name)
                }
                (Kind::Chamfer, Body::Feature { properties }) => {
                    self.out.counts.chamfer += 1;
                    self.chamfer(f.number, properties, &name)
                }
                (Kind::Hole, Body::Feature { properties }) => {
                    self.out.counts.hole += 1;
                    self.hole(f.number, properties, &name)
                }
                (Kind::Body, Body::Feature { properties }) => {
                    self.out.counts.import += 1;
                    self.brought_in(f.number, properties, &name)
                }
                (Kind::Shell, Body::Feature { properties }) => {
                    self.out.counts.shell += 1;
                    self.shell(f.number, properties, &name)
                }
                (Kind::Sweep, Body::Feature { properties }) => {
                    self.out.counts.sweep += 1;
                    self.sweep(f.number, properties, &name)
                }
                (Kind::Loft, Body::Feature { properties }) => {
                    self.out.counts.loft += 1;
                    self.loft(f.number, properties, &name)
                }
                (Kind::Split, Body::Feature { properties }) => {
                    self.out.counts.split += 1;
                    self.split(f.number, properties, &name)
                }
                (Kind::Sheet, Body::Feature { .. }) => self.sheet(f.number, &name),
                (_, Body::Mirror { features, plane }) => {
                    self.out.counts.mirror += 1;
                    self.mirror(f.number, features, *plane, &name)
                }
                (
                    _,
                    Body::Pattern {
                        features,
                        head,
                        tail,
                    },
                ) => {
                    self.out.counts.pattern += 1;
                    let circular = f.type_id == n::CIRCULAR_PATTERN;
                    self.pattern(f.number, circular, features, head, tail, &name)
                }
                _ => Ok(()),
            };
            if result.is_ok() {
                let names = self.out.steps[mark..]
                    .iter()
                    .filter_map(|s| match s {
                        Step::Sketch(_) => None,
                        Step::Extrude(x) => Some(x.name.clone()),
                        Step::Revolve(x) => Some(x.name.clone()),
                        Step::Fillet(x) => Some(x.name.clone()),
                        Step::Chamfer(x) => Some(x.name.clone()),
                        Step::Mirror(x) => Some(x.name.clone()),
                        Step::Hole(x) => Some(x.name.clone()),
                        Step::Pattern(x) => Some(x.name.clone()),
                        Step::Import(x) => Some(x.name.clone()),
                        Step::Shell(x) => Some(x.name.clone()),
                        Step::Sweep(x) => Some(x.name.clone()),
                        Step::Loft(x) => Some(x.name.clone()),
                        Step::Split(x) => Some(x.name.clone()),
                        Step::Remove(x) => Some(x.name.clone()),
                        Step::SheetRule(x) => Some(x.name.clone()),
                        Step::SheetBase(x) => Some(x.name.clone()),
                    })
                    .collect();
                self.made.insert(f.number, names);
                if let Body::Feature { properties } = &f.body {
                    if kind == Kind::Body {
                        self.name_brought(properties, &name);
                    }
                    self.bodies_of(f.number, properties, mark, &name, &unseen);
                }
            }
            if let Err(reason) = result {
                // roll the feature back, but keep sketches that were made on its behalf
                let keep = self.out.steps[mark..]
                    .iter()
                    .take_while(|s| matches!(s, Step::Sketch(_)))
                    .count();
                self.out.steps.truncate(mark + keep);
                let kept: Vec<Loss> = self.out.losses[lost..]
                    .iter()
                    .filter(|l| {
                        keep > 0
                            && !matches!(
                                l.code,
                                "edge-name"
                                    | "edge-kind"
                                    | "mirror-source"
                                    | "pattern-source"
                                    | "extrude-extent"
                            )
                    })
                    .cloned()
                    .collect();
                self.out.losses.truncate(lost);
                self.out.losses.extend(kept);
                self.built.retain(|(number, _)| *number != f.number);
                self.unfaithful = true;
                if let Some(note) = self.out.features.last_mut() {
                    note.lost = Some(reason.clone());
                }
                self.lose(
                    "dropped",
                    &name,
                    format!("feature {name} is not carried over: {reason}"),
                    "feature-error",
                );
            }
        }
        self.current = None;
    }

    /// The body nodes a feature names in its list of bodies (the first such list among its
    /// properties), when it has one that can be read.
    fn bodies_named(&self, properties: &[u32]) -> Option<Vec<u32>> {
        properties
            .iter()
            .find_map(|&p| match &self.m.get_as(p, n::BODIES)?.body {
                Body::Bodies { bodies } => Some(
                    bodies
                        .iter()
                        .copied()
                        .filter(|&b| self.m.type_of(b) == Some(n::BODY))
                        .collect(),
                ),
                _ => None,
            })
    }

    /// Marks the bodies the feature at `number` names in its list, and the body nodes among
    /// its properties (a body it brings in), as seen; gives those of its list that no
    /// feature before it named or brought in.
    fn see_bodies(&mut self, number: u32) -> Vec<u32> {
        let Some(Body::Feature { properties }) = self.m.get(number).map(|r| &r.body) else {
            return Vec::new();
        };
        let named = self.bodies_named(properties).unwrap_or_default();
        let unseen: Vec<u32> = named
            .iter()
            .copied()
            .filter(|b| !self.bodies_seen.contains(b))
            .collect();
        self.bodies_seen.extend(named);
        let brought = properties
            .iter()
            .copied()
            .filter(|&p| p != 0 && self.m.type_of(p) == Some(n::BODY));
        self.bodies_seen.extend(brought);
        unseen
    }

    /// In a part whose features name more than one body: the body the feature's steps
    /// (those from `mark` on) make, or the bodies they work on, as the feature's list of
    /// bodies says (MAPPING.md "Several bodies"). A feature that makes a new body gives it
    /// its name. A join that names a body no feature before it named (`unseen`) makes that
    /// body: it becomes a new body. A cut, join, intersect or hole names the bodies it works
    /// on when a step before it made each of them under a name; else it works on every body
    /// it reaches, which is said (`feature-bodies`).
    fn bodies_of(
        &mut self,
        number: u32,
        properties: &[u32],
        mark: usize,
        name: &str,
        unseen: &[u32],
    ) {
        if !self.several_bodies {
            self.name_for_split(number, properties, mark);
            return;
        }
        let Some(named) = self.bodies_named(properties) else {
            return;
        };
        if named.is_empty() {
            return;
        }
        // (step name, its operation; a hole cuts)
        let operations = |steps: &[Step]| -> Vec<(String, Operation)> {
            steps
                .iter()
                .filter_map(|s| match s {
                    Step::Extrude(x) => Some((x.name.clone(), x.operation)),
                    Step::Revolve(x) => Some((x.name.clone(), x.operation)),
                    Step::Sweep(x) => Some((x.name.clone(), x.operation)),
                    Step::Loft(x) => Some((x.name.clone(), x.operation)),
                    Step::Hole(x) => Some((x.name.clone(), Operation::Cut)),
                    _ => None,
                })
                .collect()
        };
        // a profile of several regions can make a body in several pieces; SolidCraft makes
        // each piece a body of its own (`NAME`, `NAME (2)`, ...), and how many is not known
        // (the outer loops of the file's profile that overlap or share a stretch of edge are
        // one piece, whatever regions of the sketch they are made of)
        let one_loop = self
            .built
            .iter()
            .rev()
            .find(|(n, _)| *n == number)
            .is_some_and(|(_, b)| connected(&b.outer));
        let one_piece = one_loop
            || self.out.steps[mark..].iter().all(|s| match s {
                Step::Extrude(x) => x.profiles.len() == 1,
                Step::Revolve(x) => x.profiles.len() == 1,
                Step::Sweep(x) => x.profiles.len() == 1,
                _ => true,
            });
        let mut steps = operations(&self.out.steps[mark..]);
        if steps.is_empty() {
            return;
        }
        if let ([(_, Operation::Join)], [body]) = (&steps[..], &named[..]) {
            if unseen.contains(body) {
                for s in &mut self.out.steps[mark..] {
                    match s {
                        Step::Extrude(x) => x.operation = Operation::New,
                        Step::Revolve(x) => x.operation = Operation::New,
                        Step::Sweep(x) => x.operation = Operation::New,
                        Step::Loft(x) => x.operation = Operation::New,
                        _ => {}
                    }
                }
                if let Some((_, b)) = self.built.iter_mut().rev().find(|(n, _)| *n == number) {
                    b.operation = Some(Operation::New);
                }
                steps = operations(&self.out.steps[mark..]);
            }
        }
        if steps.iter().any(|(_, o)| *o == Operation::New) {
            // one step that makes the one body the feature names
            if let ([(step, _)], [body]) = (&steps[..], &named[..]) {
                if !self.body_names.contains_key(body) && !self.bodies_made.contains(body) {
                    self.bodies_made.insert(*body);
                    let wanted = match self.labels.get(body) {
                        Some(label) if !label.trim().is_empty() => label.clone(),
                        _ => format!("Solid{}", self.body_names_used.len() + 1),
                    };
                    let mut given = wanted.clone();
                    let mut k = 2;
                    while !self.body_names_used.insert(given.clone()) {
                        given = format!("{wanted} ({k})");
                        k += 1;
                    }
                    if one_piece {
                        self.body_names.insert(*body, given.clone());
                    }
                    self.out.bodies.entry(step.clone()).or_default().makes = Some(given);
                }
            }
            return;
        }
        // a cut that divided a body, or a join whose piece did not touch it, left it in pieces
        // that SolidCraft makes bodies of their own: the name then stands for one piece only
        for b in &named {
            if let Some(step) = self.worked_on.remove(b) {
                if self.pieces_added(step).is_some_and(|n| n > 0) {
                    self.body_names.remove(b);
                }
            }
        }
        let known: Option<Vec<String>> = named
            .iter()
            .map(|b| self.body_names.get(b).cloned())
            .collect();
        match known {
            Some(names) => {
                for (step, _) in &steps {
                    self.out.bodies.entry(step.clone()).or_default().works_on = names.clone();
                }
                // a join of several bodies leaves one of them; which name it keeps is not known
                if named.len() > 1 {
                    for b in &named {
                        self.body_names.remove(b);
                    }
                } else {
                    self.worked_on.extend(named.iter().map(|&b| (b, number)));
                }
            }
            None => self.lose(
                "degraded",
                name,
                format!(
                    "{name} works in the part on {} alone; that is not carried over (a body it \
                     names is not made by a feature that gives it a name here, may be in \
                     several pieces, or was joined from several): it works on every body it \
                     reaches",
                    if named.len() == 1 {
                        "one of the bodies".to_string()
                    } else {
                        format!("{} of the bodies", named.len())
                    }
                ),
                "feature-bodies",
            ),
        }
    }

    /// A mirror or pattern (`name`) that copies a step making a new body together with steps
    /// limited to named bodies: SolidCraft makes the copy of the new piece a body of its own,
    /// and the copies of the limited steps leave it alone (`Lifting frame.ipt` `Mirror1`: two
    /// bodies where the file has one). Those steps then work on every body they reach, as
    /// without the names, which is said (`feature-bodies`).
    fn copies_named(&mut self, name: &str, sources: &[String]) {
        let new = |s: &Step| match s {
            Step::Extrude(x) => sources.contains(&x.name) && x.operation == Operation::New,
            Step::Revolve(x) => sources.contains(&x.name) && x.operation == Operation::New,
            Step::Sweep(x) => sources.contains(&x.name) && x.operation == Operation::New,
            Step::Loft(x) => sources.contains(&x.name) && x.operation == Operation::New,
            _ => false,
        };
        if !self.out.steps.iter().any(new) {
            return;
        }
        for source in sources {
            let Some(b) = self.out.bodies.get_mut(source) else {
                continue;
            };
            if b.works_on.is_empty() {
                continue;
            }
            b.works_on.clear();
            self.lose(
                "degraded",
                source,
                format!(
                    "{source} works in the part on some of the bodies alone; that is not carried \
                     over because {name} copies it together with a new body: it works on every \
                     body it reaches"
                ),
                "feature-bodies",
            );
        }
    }

    /// A mirror or pattern that copies the step making the only body there is so far: in the
    /// file the copies are pieces of that body, joined where they touch it; SolidCraft replays
    /// a `new` step as a new body for each copy. The step is then written as a join, which
    /// makes the body while there is none and whose copies join it (MAPPING.md "Mirror", *The
    /// copy of the step that makes the body*). Not when another step made, brought in or
    /// divided a body since: a copy could then join that one too.
    fn copies_join(&mut self, sources: &[String]) {
        fn operation(s: &Step) -> Option<(&String, Operation)> {
            match s {
                Step::Extrude(x) => Some((&x.name, x.operation)),
                Step::Revolve(x) => Some((&x.name, x.operation)),
                Step::Sweep(x) => Some((&x.name, x.operation)),
                Step::Loft(x) => Some((&x.name, x.operation)),
                _ => None,
            }
        }
        // the steps that add or make a body, or leave one in pieces
        let mut solids = self.out.steps.iter().enumerate().filter(|(_, s)| {
            matches!(s, Step::Import(_) | Step::Split(_))
                || operation(s).is_some_and(|(_, o)| matches!(o, Operation::New | Operation::Join))
        });
        let Some((first, step)) = solids.next() else {
            return;
        };
        if !operation(step).is_some_and(|(name, o)| o == Operation::New && sources.contains(name)) {
            return;
        }
        if solids.any(|(_, s)| !operation(s).is_some_and(|(_, o)| o == Operation::Join)) {
            return;
        }
        match &mut self.out.steps[first] {
            Step::Extrude(x) => x.operation = Operation::Join,
            Step::Revolve(x) => x.operation = Operation::Join,
            Step::Sweep(x) => x.operation = Operation::Join,
            Step::Loft(x) => x.operation = Operation::Join,
            _ => {}
        }
    }

    /// How many more pieces the bodies are in just after the step of the feature at `number`
    /// than just before it, as the history kept with the stored solid shows (0 when not more);
    /// none when that cannot be read.
    fn pieces_added(&self, number: u32) -> Option<usize> {
        let index = self.m.get(number).and_then(|r| r.index)?;
        let pieces = |solids: &[Solid]| solids.iter().map(|s| s.solids.len()).sum::<usize>();
        match (self.around)(index) {
            Ok(a) if a.left_out.is_empty() => {
                Some(pieces(&a.after).saturating_sub(pieces(&a.before)))
            }
            _ => None,
        }
    }

    /// Is this a split that trims a solid at a plane (FORMAT.md "Split": kind 1, tool 2)?
    fn trims_at_plane(&self, properties: &[u32]) -> bool {
        let value = |i: usize, t: &str| match self.prop(properties, i, t).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        value(0, n::SPLIT_KIND) == Some(1) && value(3, n::SPLIT_TOOL) == Some(2)
    }

    /// The body a split works on (FORMAT.md "Split", property 7).
    fn split_body(&self, properties: &[u32]) -> Option<u32> {
        match &self.prop(properties, 7, n::SPLIT_BODY)?.body {
            Body::Bodies { bodies } => match bodies[..] {
                [one] if self.m.type_of(one) == Some(n::BODY) => Some(one),
                _ => None,
            },
            _ => None,
        }
    }

    /// A body that the feature `name` brought in whole, when a split that is carried over
    /// works on it: SolidCraft has it under the feature's name (MAPPING.md "Split").
    fn name_brought(&mut self, properties: &[u32], name: &str) {
        let Some(&body) = properties.get(1) else {
            return;
        };
        if !self.split_bodies.contains(&body) || self.bodies_made.contains(&body) {
            return;
        }
        self.bodies_made.insert(body);
        if self.body_names_used.insert(name.to_string()) {
            self.body_names.insert(body, name.to_string());
            self.out.bodies.entry(name.to_string()).or_default().makes = Some(name.to_string());
        }
    }

    /// In a part whose features name one body: when a split that is carried over works on
    /// that body, the step (from `mark` on) that makes it gives it its name, the label of
    /// the body node (MAPPING.md "Split"). Only a body made in one piece is then known by
    /// that name (`body_names`), as in a part of several bodies.
    fn name_for_split(&mut self, number: u32, properties: &[u32], mark: usize) {
        if self.split_bodies.is_empty() {
            return;
        }
        let made: Vec<(String, bool)> = self.out.steps[mark..]
            .iter()
            .filter_map(|s| match s {
                Step::Extrude(x) if x.operation == Operation::New => {
                    Some((x.name.clone(), x.profiles.len() == 1))
                }
                Step::Revolve(x) if x.operation == Operation::New => {
                    Some((x.name.clone(), x.profiles.len() == 1))
                }
                Step::Sweep(x) if x.operation == Operation::New => {
                    Some((x.name.clone(), x.profiles.len() == 1))
                }
                Step::Loft(x) if x.operation == Operation::New => Some((x.name.clone(), true)),
                _ => None,
            })
            .collect();
        let [(step, one_profile)] = &made[..] else {
            return;
        };
        // the body the feature names; where its list cannot be read, the first body made
        // is the one body of the part
        let body = match self.bodies_named(properties).as_deref() {
            Some([one]) => *one,
            Some(_) => return,
            None if self.bodies_made.is_empty() && self.split_bodies.len() == 1 => {
                match self.split_bodies.iter().next() {
                    Some(&one) => one,
                    None => return,
                }
            }
            None => return,
        };
        if !self.split_bodies.contains(&body) || !self.bodies_made.insert(body) {
            return;
        }
        let wanted = match self.labels.get(&body) {
            Some(label) if !label.trim().is_empty() => label.clone(),
            _ => "Solid1".to_string(),
        };
        if !self.body_names_used.insert(wanted.clone()) {
            return;
        }
        let one_loop = self
            .built
            .iter()
            .rev()
            .find(|(n, _)| *n == number)
            .is_some_and(|(_, b)| connected(&b.outer));
        if one_loop || *one_profile {
            self.body_names.insert(body, wanted.clone());
        }
        self.out.bodies.entry(step.clone()).or_default().makes = Some(wanted);
    }

    /// A split that trims a solid at a plane: what lies on one side of the plane is cut off
    /// and removed (FORMAT.md "Split", MAPPING.md "Split"). Every other split that changes a
    /// solid is lost by name, with the kind it is of.
    fn split(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let value = |i: usize, t: &str| match self.prop(properties, i, t).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        let two = match value(0, n::SPLIT_KIND) {
            Some(1) => false,
            Some(3) => true,
            _ => return Err("what it does could not be read".into()),
        };
        let does = if two {
            "divides a solid into two bodies"
        } else {
            "trims a solid"
        };
        if self
            .m
            .index_of(number)
            .is_some_and(|i| self.inert.contains(&i))
        {
            return Err(format!(
                "it {does}, and in the file its tool cut nothing off the solid"
            ));
        }
        if two {
            return Err("it divides a solid into two bodies; that is not carried over yet".into());
        }
        match value(3, n::SPLIT_TOOL) {
            Some(2) => {}
            Some(1) => {
                return Err(format!(
                    "it {does} along curves of a sketch; only a split at a plane is carried over"
                ))
            }
            Some(3) => {
                return Err(format!(
                    "it {does} at a surface body, and surfaces are not carried over"
                ))
            }
            _ => {
                return Err(format!(
                    "it {does} with a tool of a kind that is not understood"
                ))
            }
        }
        let Some(Body::Plane {
            origin,
            dir_u,
            dir_v,
        }) = self.prop(properties, 5, n::PLANE).map(|r| &r.body)
        else {
            return Err("the plane it splits at could not be read".into());
        };
        let normal = unit(cross(*dir_u, *dir_v))?;
        let origin = mul(*origin, 10.0);
        let along = match self.prop(properties, 6, n::SPLIT_SIDE).map(|r| &r.body) {
            Some(Body::Boolean { value }) => *value,
            _ => return Err("the side it removes could not be read".into()),
        };
        let Some(on) = self.split_body(properties) else {
            return Err("the body it works on could not be read".into());
        };
        if self.body.is_none() {
            return Err("there is no body to split yet".into());
        }
        let Some(body) = self.body_names.get(&on).cloned() else {
            return Err(
                "the body it works on has no name here that SolidCraft knows it by: the \
                        feature that made it is not carried over or made it in several pieces, or \
                        it was joined from several bodies"
                    .into(),
            );
        };
        // the piece on the side the normal points to keeps the body's name: the side that stays
        let keep = if along { normal } else { mul(normal, -1.0) };
        let piece = format!("{name} (removed)");
        let remove = format!("{name}_2");
        self.out.steps.push(Step::Split(Split {
            name: name.to_string(),
            body,
            origin: vec3(origin),
            normal: vec3(keep),
            piece: piece.clone(),
        }));
        self.out.steps.push(Step::Remove(Remove {
            name: remove.clone(),
            bodies: vec![piece],
            split: name.to_string(),
        }));
        let mut built = Built::new(name, Kind::Split);
        built.more.push(remove);
        self.built.push((number, built));
        Ok(())
    }

    /// The sheet rule's sizes from the sheet-metal style's own parameters in the file, by those
    /// names only (`Thickness`, `BendRadius`, or `sheet_thickness`, `bend_radius`; any case): a
    /// sketch dimension that happens to be called `radius` is not a bend radius. The unfold
    /// factor is not read: SolidCraft's default stands (`document::SHEET_K_FACTOR`).
    fn sheet_rule_sizes(&self) -> SheetSizes {
        let mut sizes = SheetSizes::default();
        for p in &self.out.parameters {
            let name = p
                .name
                .strip_prefix(self.param_prefix)
                .unwrap_or(&p.name)
                .to_ascii_lowercase();
            let slot = match name.as_str() {
                "thickness" | "sheet_thickness" => &mut sizes.thickness,
                "bendradius" | "bend_radius" => &mut sizes.bend_radius,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(p.expression.clone());
            }
        }
        sizes
    }

    /// The number and the entries beside it in the browser under the same owner: what one
    /// sheet-metal base is made of (a Face with its Plate, a Contour Flange with its Plate).
    fn sheet_group(&self, number: u32) -> Vec<u32> {
        let mut group = vec![number];
        for (owner, (_, kids)) in &self.tree {
            // the part's root holds every top-level entry: it makes no group of them
            if self.m.type_of(*owner) == Some(n::ROOT) {
                continue;
            }
            if kids.contains(&number) {
                group.push(*owner);
                group.extend(kids.iter().copied());
            }
        }
        group
    }

    /// The sheet-metal entry `number` in a conversion with a living sheet base (MAPPING.md
    /// "Sheet metal"). Only the first Plate that stands alone and makes a flat sheet on its
    /// sketch plane is carried over, as a living base from its sketch with the sheet rule of
    /// the file's style (the thickness and the bend radius); every other sheet-metal feature is
    /// a lost feature, named, with why. A Plate is not taken as in the body without the file's
    /// solid to show it.
    fn sheet(&mut self, number: u32, name: &str) -> R<()> {
        let index = self.m.get(number).and_then(|r| r.index);
        let class = self
            .tree
            .get(&number)
            .map(|(c, _)| c.clone())
            .unwrap_or_default();
        if class != n::CLASS_SHEET_PLATE {
            return Err("it is a sheet-metal feature that is not a Plate (a Face, a Flange, a Contour Flange): it is not carried over".into());
        }
        // a Plate that is an entry of a Face or a flange is no base of its own
        let belongs = self.sheet_group(number).into_iter().any(|g| {
            matches!(
                self.tree.get(&g).map(|(c, _)| c.as_str()),
                Some(n::CLASS_SHEET_FACE | n::CLASS_SHEET_FLANGE | n::CLASS_SHEET_CONTOUR_FLANGE)
            )
        });
        if belongs {
            return Err("it is an entry of a Face or a flange: only a Plate that stands alone is carried over".into());
        }
        if self.sheet_base.is_some() {
            return Err(
                "it is a second sheet-metal base: only the first is carried over".into(),
            );
        }
        if self.body.is_some() {
            return Err(
                "it is a sheet-metal base on a body that features before it made: it is not carried over".into(),
            );
        }
        let sizes = self.sheet_rule_sizes();
        if sizes.thickness.is_none() || sizes.bend_radius.is_none() {
            return Err("the thickness or the bend radius of its sheet-metal style is not read from the file: it is not carried over as sheet metal".into());
        }
        let Some(around) = index.and_then(|index| (self.around)(index).ok()) else {
            return Err("the solid the file has after it could not be read: it is not carried over as sheet metal".into());
        };
        if !around.left_out.is_empty() || around.after.len() != 1 {
            return Err("the solid the file has after it is not one body that can be read: it is not carried over as sheet metal".into());
        }
        let Some(steps) = self.living_base(number, name, &around.after[0], &sizes) else {
            return Err("it is not a flat sheet on its sketch plane that the sketch makes: it is not carried over as sheet metal".into());
        };
        // (the sketch this made for itself stands in the steps before)
        self.out.steps.extend(steps);
        self.lose(
            "degraded",
            name,
            format!(
                "{name} is carried over as a living sheet base built from its sketch (sheet.flange), \
                 given because the history with it was measured equal to the file's solid; the \
                 bends, corners and flanges the file has after it are not carried over by it"
            ),
            "sheet-base",
        );
        self.lose(
            "degraded",
            name,
            format!(
                "the unfold factor of the sheet rule of {name} is not read from the file; \
                 SolidCraft's default (0.44) stands"
            ),
            "sheet-k-factor",
        );
        for p in around.after[0].reach() {
            self.grow(p);
        }
        // the features after it are converted on the body the file has after it, which the
        // living base has too (the check settles it)
        self.unfaithful = false;
        self.built.push((number, Built::new(name, Kind::Sheet)));
        self.sheet_base = Some(number);
        self.out.living_base = Some(name.to_string());
        Ok(())
    }

    /// The steps that carry the first sheet body over as a living flat base from its sketch,
    /// with the sheet rule of the file: the closed profile of the sketch, thickness to the
    /// side where the stored solid lies across the sketch plane (a solid that is not as thick
    /// as the sheet, or off the plane, is not flat and gets none). `None` when the sketch,
    /// the sizes or the solid do not say enough.
    fn living_base(
        &mut self,
        number: u32,
        name: &str,
        solid: &Solid,
        sizes: &SheetSizes,
    ) -> Option<Vec<Step>> {
        let (Some(t), Some(r)) = (&sizes.thickness, &sizes.bend_radius) else {
            return None;
        };
        let thickness = mm_value(t)?;
        let (sketch, slot) = self.sheet_sketch(number)?;
        let st = &self.sketches[slot];
        // where the stored solid lies across the sketch plane (the plane as SolidCraft has it)
        let frame = st.out.unwrap_or_else(|| st.frame());
        let normal = if st.out.is_none() && st.flip {
            mul(frame.normal, -1.0)
        } else {
            frame.normal
        };
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in solid.reach() {
            let h = dot(sub(p, frame.origin), normal);
            lo = lo.min(h);
            hi = hi.max(h);
        }
        if !lo.is_finite() || !hi.is_finite() {
            return None;
        }
        let flip = sheet_side(lo, hi, thickness)?;
        // the regions of the sketch the base is made of, by a point in each; the sketch
        // must close into loops one by one (an open chain or a spline is no flat base)
        let curves: Vec<Shape> = st.shapes.iter().map(|(_, shape)| shape.clone()).collect();
        let Ok((picks, 0)) = regions::closed_picks(&curves) else {
            return None;
        };
        let profiles: Vec<V2> = picks
            .into_iter()
            .map(|p| st.at(p[0] / 10.0, p[1] / 10.0))
            .collect();
        Some(vec![
            Step::SheetRule(SheetRule {
                name: format!("Sheet {t} R{r}"),
                thickness: t.clone(),
                bend_radius: r.clone(),
            }),
            Step::SheetBase(SheetBase {
                name: name.to_string(),
                sketch: Some(sketch),
                profiles,
                flip,
            }),
        ])
    }

    /// The first sketch under a sheet feature or beside it under the same owner (a Contour
    /// Flange keeps its sketch next to its Plate), emitted: its name and slot.
    fn sheet_sketch(&mut self, number: u32) -> Option<(String, usize)> {
        let mut kids = self.tree.get(&number).map(|(_, kids)| kids.clone())?;
        for (owner, (_, beside)) in &self.tree {
            if self.m.type_of(*owner) == Some(n::ROOT) {
                continue;
            }
            if beside.contains(&number) {
                kids.extend(beside.iter().copied().filter(|k| *k != number));
            }
        }
        for child in kids {
            if self.m.type_of(child) != Some(n::SKETCH) {
                continue;
            }
            if self.need_sketch(child).is_ok() {
                let slot = *self.sketch_slot.get(&child)?;
                return Some((self.sketches[slot].name.clone(), slot));
            }
        }
        None
    }

    /// A feature that brings in a finished body (from an imported file, or derived from
    /// another part): the body as it was when it came in becomes an import of its own
    /// (MAPPING.md "Imported and derived bodies").
    fn brought_in(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let index = properties
            .get(1)
            .and_then(|&body| self.m.index_of(body))
            .ok_or("its body could not be read")?;
        let solid = (self.as_made)(index)?;
        self.brought.insert(index, name.to_string());
        let k = self.out.counts.import;
        self.out.steps.push(Step::Import(Import {
            name: name.to_string(),
            file: format!("imported/{k}.step"),
            step: crate::step::write(&solid, name),
        }));
        for p in solid.reach() {
            self.grow(p);
        }
        self.lose(
            "degraded",
            name,
            format!(
                "{name} brings in a finished body; it is carried over as that body, as the \
                 file stores it, without the link to where it came from"
            ),
            "body-import",
        );
        self.built.push((number, Built::new(name, Kind::Body)));
        Ok(())
    }

    /// A shell (MAPPING.md "Shell"): the body hollowed out to a wall, open where the faces
    /// it names were. Those faces are picked on the body the file had just before the shell.
    fn shell(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let m = self.m;
        let outside = match self.prop(properties, 0, n::SHELL_SIDE).map(|r| &r.body) {
            Some(Body::Enum { value: 0 }) => false,
            Some(Body::Enum { value: 1 }) => true,
            Some(Body::Enum { value }) => {
                return Err(format!(
                    "the side its wall is put on (kind {value}) is not understood"
                ))
            }
            _ => return Err("the side its wall is put on could not be read".into()),
        };
        let wall = properties.get(3).copied().unwrap_or(0);
        let (Some(thickness), Some(value)) = (
            self.parameter(wall).map(String::from),
            self.parameter_value(wall),
        ) else {
            return Err("it has no thickness parameter".into());
        };
        if value.is_nan() || value <= 0.0 {
            return Err(format!("its thickness {thickness} is not above 0"));
        }
        if properties.get(2).is_some_and(|&p| p != 0) {
            match self.prop(properties, 2, n::THICKNESS_SETS).map(|r| &r.body) {
                Some(Body::ThicknessSets { sets }) if sets.is_empty() => {}
                Some(Body::ThicknessSets { sets }) => {
                    return Err(format!(
                        "{} of its sets of faces have a thickness of their own, and \
                         SolidCraft's shell has one thickness for all faces",
                        sets.len()
                    ))
                }
                _ => return Err("its faces with a thickness of their own could not be read".into()),
            }
        }
        let Some(Body::FaceCollection { items }) = self
            .prop(properties, 1, n::FACE_COLLECTION)
            .map(|r| &r.body)
        else {
            return Err("the faces it removes could not be read".into());
        };
        if self.body.is_none() {
            return Err("there is no body to hollow out yet".into());
        }
        let mut faces: Vec<V3> = Vec::new();
        if !items.is_empty() {
            if self.unfaithful {
                return Err(
                    "an earlier feature is not carried over, so the faces it removes \
                            cannot be picked on the body"
                        .into(),
                );
            }
            let index = m
                .get(number)
                .and_then(|r| r.index)
                .ok_or("it could not be read")?;
            let bodies = (self.before_shell)(index).map_err(|why| {
                format!("the body it hollows out cannot be read from the file ({why})")
            })?;
            for &item in items {
                let ids = match m.get_as(item, n::FACE_ITEM).map(|r| &r.body) {
                    Some(Body::FaceItem { ids }) if !ids.is_empty() => ids,
                    Some(Body::FaceItem { .. }) => {
                        return Err("a face it removes has lost its name in the file".into())
                    }
                    _ => return Err("a face it removes could not be read".into()),
                };
                for &id in ids {
                    let found: Vec<(&Solid, &crate::brep::Face)> = bodies
                        .iter()
                        .flat_map(|solid| {
                            solid
                                .faces
                                .iter()
                                .filter(|f| f.matched.iter().any(|&(face_id, _)| face_id == id))
                                .map(move |f| (solid, f))
                        })
                        .collect();
                    let (solid, face) = match found[..] {
                        [one] => one,
                        [] => {
                            return Err("a face it removes is not on the bodies the file had \
                                        before it"
                                .into())
                        }
                        _ => {
                            return Err(format!(
                                "a face it removes stands for {} faces of the body the file \
                                 had before it",
                                found.len()
                            ))
                        }
                    };
                    let p = crate::pick::face_point(solid, face)
                        .ok_or("no point is worked out that picks one of the faces it removes")?;
                    if !faces.contains(&vec3(p)) {
                        faces.push(vec3(p));
                    }
                }
            }
        }
        if outside {
            // the wall stands on the outside: the body grows by it on every side at most
            if let Some([low, high]) = self.body {
                let t = value * 10.0;
                self.grow([low[0] - t, low[1] - t, low[2] - t]);
                self.grow([high[0] + t, high[1] + t, high[2] + t]);
            }
        }
        self.opened.extend(faces.iter().copied());
        self.out.steps.push(Step::Shell(Shell {
            name: name.to_string(),
            faces,
            thickness,
            outside,
        }));
        self.built.push((number, Built::new(name, Kind::Shell)));
        Ok(())
    }

    /// A sweep: a profile of one sketch carried along a path drawn in another.
    /// Docs: FORMAT.md "Sweep", MAPPING.md "Sweep".
    fn sweep(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let m = self.m;
        let enum_value = |i: usize, t: &str| match self.prop(properties, i, t).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        let shown = |v: Option<u32>| v.map_or("missing".to_string(), |v| v.to_string());
        if enum_value(2, n::OPERATION) == Some(5) {
            return Err("it makes a surface, and surfaces are not carried over".into());
        }
        let rail = properties.get(11).is_some_and(|&p| p != 0);
        match enum_value(8, n::SWEEP_KIND) {
            Some(0) if !rail => {}
            Some(1) | Some(0) => {
                return Err(
                    "its profile follows a guide rail beside the path, which is not carried over"
                        .into(),
                )
            }
            other => return Err(format!("its kind of sweep ({}) is not known", shown(other))),
        }
        // 0: the profile turns with the path. 1 (presumably: it keeps its direction) was
        // seen on straight paths only, where the two are the same
        let turns = match enum_value(9, n::SWEEP_ORIENTATION) {
            Some(0) => true,
            Some(1) => false,
            other => {
                return Err(format!(
                    "how its profile is held along the path (setting {}) is not known",
                    shown(other)
                ))
            }
        };
        let setting = enum_value(10, n::SWEEP_SETTING);
        if setting != Some(0) {
            return Err(format!(
                "one of its settings ({}) has a value whose meaning is not known",
                shown(setting)
            ));
        }
        let taper = properties.get(3).copied().unwrap_or(0);
        if self.parameter_value(taper).unwrap_or(0.0).abs() > 1e-12 {
            return Err("it has a taper angle, which is not carried over".into());
        }

        // the profile and the path: each a bound that names its sketch and its loops
        let of = |owner: Option<&u32>, t: &'static str| -> Vec<(u32, &'a [u32])> {
            let owner = owner.copied().unwrap_or(0);
            m.records()
                .filter_map(|r| match &r.body {
                    Body::Bound {
                        loops,
                        sketch,
                        patch,
                    } if r.type_id == t && *patch == owner && owner != 0 => {
                        Some((*sketch, loops.as_slice()))
                    }
                    _ => None,
                })
                .collect()
        };
        let bounds = of(properties.first(), n::BOUND);
        let Some(&(sketch, _)) = bounds.first() else {
            return Err("its profile was not found".into());
        };
        let path = of(properties.get(1), n::PATH_BOUND);
        let (path_sketch, path_loop) = match path.as_slice() {
            [(sketch, [one])] => (*sketch, *one),
            [] => return Err("its path was not found".into()),
            _ => return Err("its path is not one chain of curves in one sketch".into()),
        };
        if m.type_of(path_sketch) != Some(n::SKETCH) {
            return Err("its path is not drawn in a 2D sketch".into());
        }
        if path_sketch == sketch {
            return Err("its path is drawn in the sketch of its profile".into());
        }
        let Some(Body::Loop { items, .. }) = m.get_as(path_loop, n::LOOP).map(|r| &r.body) else {
            return Err("its path could not be read".into());
        };
        let path_slot = self.need_sketch(path_sketch)?;
        let slot = self.need_sketch(sketch)?;

        // the path: every piece must be a whole curve that the SolidCraft sketch has
        let ps = &self.sketches[path_slot];
        let path_frame = ps.frame();
        let path_name = ps.name.clone();
        let (pieces, _) = self.profile_loop(ps, items, &mut HashMap::new(), "path")?;
        let mut ids: Vec<String> = Vec::new();
        for (&item, piece) in items.iter().zip(&pieces) {
            let node = match m.get_as(item, n::ENTITY_REFERENCE).map(|r| &r.body) {
                Some(Body::EntityReference { entity, .. }) => {
                    self.attributes.get(&(ps.number, *entity)).copied()
                }
                _ => None,
            };
            let Some(id) = node.and_then(|node| ps.ids.get(&node)) else {
                return Err(format!(
                    "a curve of its path was not found in sketch {path_name}"
                ));
            };
            let whole = ps
                .shapes
                .iter()
                .find(|(i, _)| i == id)
                .is_some_and(|(_, shape)| {
                    let near2 = |a: V2, b: V2, size: f64| {
                        hypot(a[0] - b[0], a[1] - b[1]) <= 1e-7 * size.max(1.0)
                    };
                    match (shape.clone(), piece.clone()) {
                        (Shape::Free(c), Piece::Free { from, to, .. }) => {
                            let (lo, hi) = c.range();
                            (from.min(to) - lo).abs() <= 1e-9 * (hi - lo)
                                && (from.max(to) - hi).abs() <= 1e-9 * (hi - lo)
                        }
                        (Shape::Segment(a, b), Piece::Line(p, q)) => {
                            let size = hypot(a[0] - b[0], a[1] - b[1]);
                            (near2(a, p, size) && near2(b, q, size))
                                || (near2(a, q, size) && near2(b, p, size))
                        }
                        (Shape::Circle(..), Piece::Arc { sweep, .. }) => {
                            (sweep.abs() - TAU).abs() < 1e-9
                        }
                        (Shape::Arc(_, _, from, to), Piece::Arc { sweep, .. }) => {
                            (sweep.abs() - (to - from)).abs() < 1e-7
                        }
                        _ => false,
                    }
                });
            if !whole {
                return Err(format!(
                    "its path runs along only a piece of a curve of sketch {path_name}, and a \
                     path is given as whole curves"
                ));
            }
            if ids.contains(id) {
                return Err(format!(
                    "its path runs along a curve of sketch {path_name} more than once"
                ));
            }
            ids.push(id.clone());
        }
        if ids.is_empty() {
            return Err("its path is empty".into());
        }
        // the path in the part: points along it, end to end
        let mut along: Vec<V3> = Vec::new();
        for piece in &pieces {
            let steps = match piece {
                Piece::Line(..) => 1,
                Piece::Arc { sweep, .. } => (sweep.abs() / TAU * 64.0).ceil().max(1.0) as usize,
                Piece::Free { c, .. } => c.samples(),
            };
            for k in 0..=steps {
                let p = piece.at(k as f64 / steps as f64);
                along.push(path_frame.world(p[0], p[1], 0.0));
            }
        }

        // a straight path only moves the profile: it cannot turn
        let straight = match (along.first(), along.last()) {
            (Some(&a), Some(&z)) => geom::unit(sub(z, a)).is_some_and(|d| {
                let length = dot(sub(z, a), d);
                pieces.iter().all(|p| matches!(p, Piece::Line(..)))
                    && along.iter().all(|&p| {
                        let off = sub(sub(p, a), mul(d, dot(sub(p, a), d)));
                        dot(off, off).sqrt() <= 1e-9 * length
                    })
            }),
            _ => false,
        };
        if !turns && !straight {
            return Err(
                "its profile is not turned with the path (presumably it keeps its direction), \
                 which was not seen on a path with a bend and is not carried over"
                    .into(),
            );
        }
        let st = std::mem::take(&mut self.sketches[slot]);
        let result = self.sweep_on(
            &st, number, properties, name, &bounds, &along, &pieces, path_frame, straight,
        );
        self.sketches[slot] = st;
        result?;
        let profiles = match self.built.last() {
            Some((n, b)) if *n == number => b
                .picks
                .iter()
                .map(|p| self.sketches[slot].at(p[0] / 10.0, p[1] / 10.0))
                .collect(),
            _ => Vec::new(),
        };
        let operation = self
            .built
            .last()
            .and_then(|(_, b)| b.operation)
            .unwrap_or(Operation::New);
        self.out.steps.push(Step::Sweep(Sweep {
            name: name.to_string(),
            sketch: self.sketches[slot].name.clone(),
            profiles,
            operation,
            path_sketch: path_name,
            path: ids,
        }));
        Ok(())
    }

    /// The profile of a sweep in its sketch `st`, and where the path (points `along` it, in
    /// the part) meets the plane of that sketch.
    #[allow(clippy::too_many_arguments)]
    fn sweep_on(
        &mut self,
        st: &SketchState,
        number: u32,
        properties: &[u32],
        name: &str,
        bounds: &[(u32, &[u32])],
        along: &[V3],
        pieces: &[Piece],
        path_frame: Frame,
        straight: bool,
    ) -> R<()> {
        let frame = st.frame();
        let mut b = Built::new(name, Kind::Sweep);
        b.sketch = st.number;
        b.frame = Some(frame);
        self.profiles(st, bounds, &mut b)?;
        if b.slivers > 0 {
            self.lose(
                "degraded",
                name,
                format!(
                    "{} of the regions of sketch {} too thin to place a point in left out of the profile of {name}; whether the file has them in it is not known",
                    b.slivers, st.name
                ),
                "profile-sliver",
            );
        }
        let operation = self.operation(properties, 2)?;
        b.operation = Some(operation);

        // where the path goes through the plane of the profile
        let height = |p: V2| frame.local(path_frame.world(p[0], p[1], 0.0))[2];
        let size = along
            .iter()
            .flat_map(|p| p.iter().map(|v| v.abs()))
            .fold(1.0, f64::max);
        let tol = 1e-7 * size;
        let mut crossings: Vec<(usize, f64)> = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            const N: usize = 64;
            // a piece that lies in the plane goes through it nowhere
            if (0..=N).all(|k| height(piece.at(k as f64 / N as f64)).abs() <= tol) {
                continue;
            }
            let mut last = height(piece.at(0.0));
            if last.abs() <= tol {
                crossings.push((i, 0.0));
            }
            for k in 1..=N {
                let t = k as f64 / N as f64;
                let h = height(piece.at(t));
                if h.abs() <= tol {
                    crossings.push((i, t));
                } else if last.abs() > tol && (h > 0.0) != (last > 0.0) {
                    let (mut lo, mut hi) = ((k - 1) as f64 / N as f64, t);
                    for _ in 0..60 {
                        let mid = 0.5 * (lo + hi);
                        if (height(piece.at(mid)) > 0.0) == (last > 0.0) {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    crossings.push((i, 0.5 * (lo + hi)));
                }
                last = h;
            }
        }
        let world = |i: usize, t: f64| {
            let p = pieces[i].at(t);
            path_frame.world(p[0], p[1], 0.0)
        };
        // (the place, the sine of the angle between the path there and the plane's normal)
        let mut places: Vec<(V3, f64)> = Vec::new();
        let closed = along
            .first()
            .zip(along.last())
            .is_some_and(|(a, z)| near(*a, *z, 1e3 * tol));
        for &(i, t) in &crossings {
            let at = world(i, t);
            if places.iter().any(|(p, ..)| near(*p, at, 1e3 * tol)) {
                continue;
            }
            let (t0, t1) = ((t - 1e-4).max(0.0), (t + 1e-4).min(1.0));
            let tangent = geom::unit(sub(world(i, t1), world(i, t0))).unwrap_or([0.0; 3]);
            let slant = cross(tangent, frame.normal);
            places.push((at, dot(slant, slant).sqrt()));
        }
        let outline: Vec<V3> = b
            .outer
            .iter()
            .flatten()
            .map(|p| frame.world(p[0], p[1], 0.0))
            .collect();
        let inside = |at: V3| {
            let l = frame.local(at);
            b.outer.iter().any(|poly| geom::inside(poly, [l[0], l[1]]))
        };
        // the place the profile is carried from: where the path goes through its outline,
        // else the place nearest to it
        let near_profile = |at: V3| {
            outline
                .iter()
                .map(|p| dot(sub(*p, at), sub(*p, at)))
                .fold(f64::INFINITY, f64::min)
        };
        places.sort_by(|a, b| {
            (!inside(a.0), near_profile(a.0))
                .partial_cmp(&(!inside(b.0), near_profile(b.0)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if places.is_empty() && !closed && !pieces.is_empty() {
            // the path stops short of the plane: the end nearer to it stands for the place
            let ends: [(usize, f64); 2] = [(0, 0.0), (pieces.len() - 1, 1.0)];
            let (i, t) = if height(pieces[0].at(0.0)).abs()
                <= height(pieces[pieces.len() - 1].at(1.0)).abs()
            {
                ends[0]
            } else {
                ends[1]
            };
            let (t0, t1) = ((t - 1e-4).max(0.0), (t + 1e-4).min(1.0));
            let tangent = geom::unit(sub(world(i, t1), world(i, t0))).unwrap_or([0.0; 3]);
            let slant = cross(tangent, frame.normal);
            places.push((world(i, t), dot(slant, slant).sqrt()));
        }
        if !straight {
            match places.first() {
                None => {
                    return Err(format!(
                        "its path does not go through the plane of its profile (sketch {}), and \
                         from where the profile is then carried is not understood",
                        st.name
                    ))
                }
                Some(&(_, slant)) if slant > 1e-3 => {
                    return Err(format!(
                        "its path leaves the plane of its profile (sketch {}) at a slant ({} deg \
                         off the right angle), and how the profile is then carried is not understood",
                        st.name,
                        text(slant.asin().to_degrees())
                    ))
                }
                Some(_) => {}
            }
        }

        // the box of what it sweeps: the path, widened by how far the profile reaches from it
        let from = places.first().map(|(at, ..)| *at).or_else(|| {
            along.iter().copied().min_by(|p, q| {
                frame.local(*p)[2]
                    .abs()
                    .total_cmp(&frame.local(*q)[2].abs())
            })
        });
        let reach = from.map_or(0.0, |from| {
            outline
                .iter()
                .map(|p| dot(sub(*p, from), sub(*p, from)).sqrt())
                .fold(0.0, f64::max)
        });
        let mut bbox = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        for p in along.iter().chain(&outline) {
            for i in 0..3 {
                bbox[0][i] = bbox[0][i].min(p[i] - reach);
                bbox[1][i] = bbox[1][i].max(p[i] + reach);
            }
        }
        b.bbox = Some(bbox);
        b.order = self.built.len() + 1;
        self.built.push((number, b));
        if matches!(operation, Operation::New | Operation::Join) {
            for c in corners(&bbox) {
                self.grow(c);
            }
        }
        Ok(())
    }

    /// A loft: a body through the profiles of several sketches, in their order.
    /// Docs: FORMAT.md "Loft", MAPPING.md "Loft".
    fn loft(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let m = self.m;
        let enum_value = |i: usize, t: &str| match self.prop(properties, i, t).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        if enum_value(1, n::OPERATION) == Some(5) {
            return Err("it makes a surface, and surfaces are not carried over".into());
        }
        let Some(Body::LoftSections { sections }) =
            self.prop(properties, 0, n::LOFT_SECTIONS).map(|r| &r.body)
        else {
            return Err("its sections could not be read".into());
        };
        let given = |i: usize| properties.get(i).is_some_and(|&p| p != 0);
        // what SolidCraft's loft cannot be told, each named
        let mut not: Vec<String> = Vec::new();
        match enum_value(10, n::LOFT_KIND) {
            Some(0) if given(7) => not.push("it follows guide rails".into()),
            Some(0) => {}
            Some(1) => not.push("it follows a centre line".into()),
            Some(2) => not.push(
                "the areas of its sections are set along a centre line (an area loft)".into(),
            ),
            other => not.push(format!(
                "what it follows (setting {}) is not known",
                other.map_or("missing".to_string(), |v| v.to_string())
            )),
        }
        if given(8) {
            not.push(
                "the points at which its sections are joined are set by hand (point mapping)"
                    .into(),
            );
        }
        match self.prop(properties, 9, n::BOOLEAN).map(|r| &r.body) {
            Some(Body::Boolean { value: false }) => {}
            Some(Body::Boolean { value: true }) => {
                not.push("it is a closed loop (its last section is joined to its first)".into())
            }
            _ => not.push("whether it is a closed loop could not be read".into()),
        }
        // the sections: each the profile of a 2D sketch, with no condition
        let mut patches: Vec<u32> = Vec::new();
        let (mut points, mut model, mut conditions) = (0, 0, Vec::new());
        for (place, &section) in sections.iter().enumerate() {
            let Some(Body::LoftSection {
                condition, weight, ..
            }) = m.get_as(section, n::LOFT_SECTION).map(|r| &r.body)
            else {
                return Err(format!("its section {} could not be read", place + 1));
            };
            match m.get_as(*condition, n::LOFT_CONDITION).map(|r| &r.body) {
                Some(Body::Enum { value: 0 }) => {}
                Some(Body::Enum { value }) => conditions.push(format!(
                    "section {} has condition {value} with the weight {}",
                    place + 1,
                    text(self.parameter_value(*weight).unwrap_or(0.0))
                )),
                _ => {
                    return Err(format!(
                        "the condition of its section {} could not be read",
                        place + 1
                    ))
                }
            }
            let patch = m.records().find_map(|r| match &r.body {
                Body::LoftSectionPatch { section: s, patch } if *s == section => Some(*patch),
                _ => None,
            });
            let Some(patch) = patch else {
                points += 1;
                continue;
            };
            let drawn = m.of_type(&[n::BOUND]).any(|r| match &r.body {
                Body::Bound {
                    sketch, patch: p, ..
                } => *p == patch && m.type_of(*sketch) == Some(n::SKETCH),
                _ => false,
            });
            if drawn {
                patches.push(patch);
            } else {
                model += 1;
            }
        }
        if points > 0 {
            not.push(format!(
                "{} a point",
                if points == 1 {
                    "one of its sections is".to_string()
                } else {
                    format!("{points} of its sections are")
                }
            ));
        }
        if model > 0 {
            not.push(format!(
                "{} taken from the model (a face or edges of the body, or curves of a 3D sketch) and not from a profile of a 2D sketch",
                if model == 1 { "one of its sections is".to_string() } else { format!("{model} of its sections are") }
            ));
        }
        if !conditions.is_empty() {
            not.push(format!(
                "its faces leave a section in a given direction ({}; 0 would be free)",
                conditions.join(", ")
            ));
        }
        if !not.is_empty() {
            return Err(format!(
                "{}, which SolidCraft's loft does not have",
                not.join("; ")
            ));
        }
        if patches.len() < 2 {
            return Err("it has fewer than two sections".into());
        }
        let operation = self.operation(properties, 1)?;

        let mut out: Vec<LoftSection> = Vec::new();
        let mut first: Option<Built> = None;
        let mut bbox = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        let mut holes: Option<usize> = None;
        let mut outlines: Vec<Vec<bool>> = Vec::new();
        for (place, &patch) in patches.iter().enumerate() {
            let bounds: Vec<(u32, &[u32])> = m
                .of_type(&[n::BOUND])
                .filter_map(|r| match &r.body {
                    Body::Bound {
                        loops,
                        sketch,
                        patch: p,
                    } if *p == patch => Some((*sketch, loops.as_slice())),
                    _ => None,
                })
                .collect();
            let Some(&(sketch, _)) = bounds.first() else {
                return Err(format!(
                    "the profile of its section {} was not found",
                    place + 1
                ));
            };
            let slot = self.need_sketch(sketch)?;
            let st = std::mem::take(&mut self.sketches[slot]);
            let mut b = Built::new(name, Kind::Loft);
            b.sketch = st.number;
            let frame = st.frame();
            b.frame = Some(frame);
            let profiles = self.profiles(&st, &bounds, &mut b);
            // the pieces of its outline, round or straight; pieces of one circle are one
            let mut round: Vec<bool> = Vec::new();
            for &(_, loops) in &bounds {
                for &l in loops {
                    let Some(Body::Loop { items, outer: true }) =
                        m.get_as(l, n::LOOP).map(|r| &r.body)
                    else {
                        continue;
                    };
                    let Ok((pieces, _)) =
                        self.profile_loop(&st, items, &mut HashMap::new(), "profile")
                    else {
                        continue;
                    };
                    let mut last: Option<(V2, f64)> = None;
                    for piece in &pieces {
                        let circle = match piece {
                            Piece::Arc { c, r, .. } => Some((*c, *r)),
                            Piece::Line(..) => None,
                            // (a spline or an ellipse: round, and never one piece with its neighbour)
                            Piece::Free { .. } => Some(([f64::NAN; 2], f64::NAN)),
                        };
                        let same = |a: (V2, f64), b: (V2, f64)| {
                            hypot(a.0[0] - b.0[0], a.0[1] - b.0[1]) <= 1e-7 * a.1.max(1.0)
                                && (a.1 - b.1).abs() <= 1e-7 * a.1.max(1.0)
                        };
                        if !matches!((circle, last), (Some(a), Some(b)) if same(a, b)) {
                            round.push(circle.is_some());
                        }
                        last = circle;
                    }
                    // the outline is closed: its last piece may go on in its first
                    if round.len() > 1 {
                        if let (Some(Piece::Arc { c, r, .. }), Some(b)) = (pieces.first(), last) {
                            let a = (*c, *r);
                            if hypot(a.0[0] - b.0[0], a.0[1] - b.0[1]) <= 1e-7 * a.1.max(1.0)
                                && (a.1 - b.1).abs() <= 1e-7 * a.1.max(1.0)
                            {
                                round.pop();
                            }
                        }
                    }
                }
            }
            outlines.push(round);
            let sketch_name = st.name.clone();
            self.sketches[slot] = st;
            let profiles = profiles.map_err(|why| format!("{why} (section {})", place + 1))?;
            if b.slivers > 0 {
                return Err(format!(
                    "{} of the regions of sketch {sketch_name} are too thin to tell whether they belong to its section {}",
                    b.slivers,
                    place + 1
                ));
            }
            if out.iter().any(|s| s.sketch == sketch_name) {
                return Err(format!(
                    "two of its sections are drawn in one sketch ({sketch_name})"
                ));
            }
            if b.outer.len() != 1 {
                return Err(format!(
                    "its section {} is not one outline (it has {} in sketch {sketch_name})",
                    place + 1,
                    b.outer.len()
                ));
            }
            if *holes.get_or_insert(b.holes.len()) != b.holes.len() {
                return Err("its sections do not have the same number of holes".into());
            }
            for p in b.outer.iter().flatten() {
                let w = frame.world(p[0], p[1], 0.0);
                for i in 0..3 {
                    bbox[0][i] = bbox[0][i].min(w[i]);
                    bbox[1][i] = bbox[1][i].max(w[i]);
                }
            }
            out.push(LoftSection {
                sketch: sketch_name,
                profiles,
            });
            first.get_or_insert(b);
        }
        // SolidCraft's loft joins the points of two pieces by the curves' own parameters,
        // Inventor's by the length along them: the same for two lines and for two arcs of one
        // angle, not for a line and an arc (MAPPING.md "Loft")
        for (k, pair) in outlines.windows(2).enumerate() {
            let (a, b) = (&pair[0], &pair[1]);
            let alike = if a.len() == b.len() {
                let n = a.len();
                (0..n).any(|turn| {
                    (0..n).all(|i| a[i] == b[(i + turn) % n])
                        || (0..n).all(|i| a[i] == b[(n + turn - i) % n])
                })
            } else {
                !a.iter().chain(b).any(|round| *round)
            };
            if !alike {
                return Err(format!(
                    "between its sections {} and {} a straight piece of one outline faces a round \
                     piece of the other (the outlines have {} and {} pieces): SolidCraft's loft \
                     joins the points of such pieces otherwise than Inventor's, and the body \
                     would not be the file's",
                    k + 1,
                    k + 2,
                    a.len(),
                    b.len()
                ));
            }
        }
        let Some(mut b) = first else {
            return Err("it has no sections".into());
        };
        b.operation = Some(operation);
        b.bbox = Some(bbox);
        b.order = self.built.len() + 1;
        self.built.push((number, b));
        if matches!(operation, Operation::New | Operation::Join) {
            for c in corners(&bbox) {
                self.grow(c);
            }
        }
        self.out.steps.push(Step::Loft(Loft {
            name: name.to_string(),
            sections: out,
            operation,
        }));
        Ok(())
    }

    fn prop(&self, properties: &[u32], i: usize, type_id: &str) -> Option<&'a Record> {
        let number = *properties.get(i)?;
        if number == 0 {
            return None;
        }
        self.m.get_as(number, type_id)
    }

    /// An extrude or a revolve: finds the sketch of its profile and converts it on that.
    fn profiled(&mut self, number: u32, properties: &[u32], name: &str, kind: Kind) -> R<()> {
        let m = self.m;
        let patch = properties
            .iter()
            .copied()
            .find(|&p| p != 0 && m.type_of(p) == Some(n::PATCH))
            .unwrap_or(0);
        let bounds: Vec<(u32, &[u32])> = m
            .of_type(&[n::BOUND])
            .filter_map(|r| match &r.body {
                Body::Bound {
                    loops,
                    sketch,
                    patch: p,
                } if *p == patch => Some((*sketch, loops.as_slice())),
                _ => None,
            })
            .collect();
        let Some(&(sketch, _)) = bounds.first() else {
            return Err("its profile was not found".into());
        };
        let slot = self.need_sketch(sketch)?;
        let st = std::mem::take(&mut self.sketches[slot]);
        let result = if kind == Kind::Revolve {
            self.revolve_on(&st, number, properties, name, &bounds)
        } else {
            self.extrude_on(&st, number, properties, name, &bounds)
        };
        self.sketches[slot] = st;
        result
    }

    fn extrude_on(
        &mut self,
        st: &SketchState,
        number: u32,
        properties: &[u32],
        name: &str,
        bounds: &[(u32, &[u32])],
    ) -> R<()> {
        let frame = st.frame();
        let mut b = Built::new(name, Kind::Extrude);
        b.sketch = st.number;
        b.frame = Some(frame);
        let profiles = self.profiles(st, bounds, &mut b)?;
        if b.slivers > 0 {
            self.lose(
                "degraded",
                name,
                format!(
                    "{} of the regions of sketch {} too thin to place a point in left out of the profile of {name}; whether the file has them in it is not known",
                    b.slivers, st.name
                ),
                "profile-sliver",
            );
        }
        let operation = self.operation(properties, 0)?;
        b.operation = Some(operation);

        let enum_value = |i: usize, t: &str| match self.prop(properties, i, t).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        let flag = |i: usize| {
            matches!(
                self.prop(properties, i, n::BOOLEAN).map(|r| &r.body),
                Some(Body::Boolean { value: true })
            )
        };
        let symmetric = flag(7);
        b.sign = if flag(3) { -1 } else { 1 };
        let extent = enum_value(6, n::EXTENT);
        let direction = if symmetric {
            Direction::Symmetric
        } else if (b.sign < 0) != st.flip {
            Direction::Negative
        } else {
            Direction::Positive
        };

        let mut distance = None;
        let mut pname = None;
        let mut pname2 = None;
        let mut distance2 = None;
        let mut extent_loss = None;
        let mut to: Option<V3> = None;
        let mut from: Option<V3> = None;
        let mut range: Option<(f64, f64)> = None;
        let mut direction = direction;
        // the range of the walls where the end is a face picked on the body
        let mut measured: Option<(f64, f64)> = None;
        if matches!(extent, Some(1 | 2 | 12)) {
            // 12: the distance counts from a plane or face, not from the sketch plane
            // (FORMAT.md "Extrude")
            let start = if extent == Some(12) {
                if symmetric {
                    return Err(
                        "it is symmetric and starts at a plane, which is not understood".into(),
                    );
                }
                Some(self.extent_plane(properties, 8, 17, None, &frame, "starts")?)
            } else {
                None
            };
            let pnum = properties.get(4).copied().unwrap_or(0);
            let Some(p) = self.parameter(pnum) else {
                return Err("its distance has no parameter".into());
            };
            pname = Some(p.to_string());
            distance = Some(self.parameter_value(pnum).unwrap_or(0.0).abs() * 10.0);
            // a second extent: the other side of the sketch plane has a length of its own
            // (FORMAT.md "Extrude", "A second side")
            if let Some(second) = enum_value(29, n::EXTENT) {
                let pnum2 = properties.get(27).copied().unwrap_or(0);
                let value2 = self.parameter_value(pnum2).map(|v| v * 10.0);
                let (Some(p2), Some(d2)) = (self.parameter(pnum2), value2) else {
                    return Err("the distance on its second side has no parameter".into());
                };
                if second != 1 || symmetric {
                    return Err(format!(
                        "the extent of its second side (kind {second}) is not supported"
                    ));
                }
                let tapered = |i: usize| {
                    let t = properties.get(i).copied().unwrap_or(0);
                    t != 0 && self.parameter_value(t).unwrap_or(0.0).abs() > 1e-12
                };
                if tapered(5) || tapered(28) {
                    return Err(
                        "it has a taper and a length of its own on each side, which is not understood"
                            .into(),
                    );
                }
                if d2 <= 0.0 || distance.unwrap_or(0.0) <= 0.0 {
                    return Err("one of the distances of its two sides is not above 0".into());
                }
                pname2 = Some(p2.to_string());
                distance2 = Some(d2);
            }
            if let Some((at, what, kind)) = start {
                let d = distance.unwrap_or(0.0);
                if d <= 0.0 {
                    return Err("its distance is not above 0".into());
                }
                let Some(pick) = b.picks.first() else {
                    return Err("its profile has no region".into());
                };
                let d2 = distance2.unwrap_or(0.0);
                range = Some(if b.sign < 0 {
                    (at - d, at + d2)
                } else {
                    (at - d2, at + d)
                });
                from = Some(vec3(frame.world(self.beside(&frame, &b), pick[1], at)));
                extent_loss = Some(format!(
                    "{name} starts at {what} ({} mm from sketch {}) and goes its distance from there; the start is given as the plane through a fixed point and no longer follows {kind}",
                    num(at),
                    st.name
                ));
            }
        } else if matches!(extent, Some(6 | 7)) {
            // 7: up to a plane; 6: from one plane to another (FORMAT.md "Extrude")
            if symmetric {
                return Err("it is symmetric and ends at a plane, which is not understood".into());
            }
            let from_plane = if extent == Some(6) {
                Some(self.extent_plane(properties, 8, 17, None, &frame, "starts")?)
            } else {
                None
            };
            let mut on_face = None;
            let (to_at, to_what, to_kind) = match self.extent_plane(
                properties,
                11,
                18,
                Some(12),
                &frame,
                "ends",
            ) {
                Ok(plane) => plane,
                // the face is not read from the feature: where its walls end in the
                // file's body (FORMAT.md "What an extrude's step shows")
                Err(why) if extent == Some(7) => {
                    match self.step_end(number, &frame, st.flip, 0, &b.picks) {
                            Ok(StepEnd::Flat(h)) => (
                                h,
                                "a face that is not read from the feature, where its walls end in the file".to_string(),
                                "that face",
                            ),
                            Ok(StepEnd::Face(at, walls, up)) => {
                                on_face = Some((at, walls, up));
                                (0.0, String::new(), "")
                            }
                            Err(step) => return Err(format!("{why} ({step})")),
                        }
                }
                Err(why) => return Err(why),
            };
            if let Some((at, walls, up)) = on_face {
                b.sign = if up { 1 } else { -1 };
                direction = if (b.sign < 0) != st.flip {
                    Direction::Negative
                } else {
                    Direction::Positive
                };
                measured = Some(walls);
                to = Some(vec3(at));
                extent_loss = Some(format!(
                    "{name} ends at a face that is not read from the feature; it now ends at the face its walls end on in the file"
                ));
            } else {
                let from_at = from_plane.as_ref().map_or(0.0, |p| p.0);
                if (to_at - from_at).abs() < 1e-6 {
                    return Err(format!(
                        "it ends at {to_what}, which is the plane it starts in"
                    ));
                }
                let Some(pick) = b.picks.first() else {
                    return Err("its profile has no region".into());
                };
                b.sign = if to_at < from_at { -1 } else { 1 };
                direction = if (b.sign < 0) != st.flip {
                    Direction::Negative
                } else {
                    Direction::Positive
                };
                range = Some((from_at.min(to_at), from_at.max(to_at)));
                // points of the planes beside everything the body can reach, so that SolidCraft
                // takes the plane through each and no face that happens to lie there
                let beside = self.beside(&frame, &b);
                to = Some(vec3(frame.world(beside, pick[1], to_at)));
                from = from_plane
                    .as_ref()
                    .map(|p| vec3(frame.world(beside, pick[1], p.0)));
                extent_loss = Some(match &from_plane {
                    None => format!(
                        "{name} ends at {to_what} ({} mm from sketch {}); it is given as the plane through a fixed point and no longer follows {to_kind}",
                        num(to_at.abs()),
                        st.name
                    ),
                    Some((_, from_what, from_kind)) => format!(
                        "{name} runs from {from_what} to {to_what} ({} and {} mm from sketch {}); both are given as planes through fixed points and no longer follow {from_kind} and {to_kind}",
                        num(from_at),
                        num(to_at),
                        st.name
                    ),
                });
            }
        } else {
            let kind = extent.map_or("unknown".to_string(), |v| v.to_string());
            // 4: up to the next face of the body. SolidCraft has no such extent; where the
            // walls end in the file's body says what it came to (FORMAT.md "What an
            // extrude's step shows", MAPPING.md "Extrude")
            let mut why_not = None;
            if extent == Some(4) {
                let end = if symmetric {
                    Err("it is symmetric".to_string())
                } else {
                    self.step_end(number, &frame, st.flip, b.sign, &b.picks)
                };
                match (end, b.picks.first()) {
                    (Ok(StepEnd::Flat(h)), Some(pick)) if h.abs() > 1e-6 => {
                        b.sign = if h < 0.0 { -1 } else { 1 };
                        direction = if (b.sign < 0) != st.flip {
                            Direction::Negative
                        } else {
                            Direction::Positive
                        };
                        range = Some((h.min(0.0), h.max(0.0)));
                        to = Some(vec3(frame.world(self.beside(&frame, &b), pick[1], h)));
                        extent_loss = Some(format!(
                            "{name} ends at the next face of the body ({} mm from sketch {}); it is given as the plane through a fixed point and no longer follows the body",
                            num(h.abs()),
                            st.name
                        ));
                    }
                    (Ok(StepEnd::Face(at, walls, _)), _) => {
                        measured = Some(walls);
                        to = Some(vec3(at));
                        extent_loss = Some(format!(
                            "{name} ends at the next face of the body; it now ends at the face that is next in the file, also when another comes to lie before it"
                        ));
                    }
                    (Ok(StepEnd::Flat(_)), _) => {
                        why_not = Some("its walls end in its sketch plane in the file".to_string())
                    }
                    (Err(why), _) => why_not = Some(why),
                }
            }
            if to.is_none() {
                if self.body.is_none() {
                    return Err(if extent == Some(5) {
                        "it goes through all of a body, and there is none".into()
                    } else {
                        format!("its extent (kind {kind}) is not supported")
                    });
                }
                if let Some(why) = why_not {
                    // a stand-in. Later picks are still taken from the final body: where through
                    // all happens to equal the file's extent the part rebuilds exact (socket
                    // screws), and where it does not the check says so
                    extent_loss = Some(format!(
                        "{name} ends at the next face of the body, and where that is cannot be given to SolidCraft ({why}); it now goes through all"
                    ));
                } else if extent != Some(5) {
                    return Err(format!("its extent (kind {kind}) is not supported"));
                }
            }
        }
        if let Some(message) = extent_loss {
            self.lose("degraded", name, message, "extrude-extent");
        }
        let taper_no = properties.get(5).copied().unwrap_or(0);
        let taper = match self.parameter(taper_no) {
            Some(p)
                if taper_no != 0 && self.parameter_value(taper_no).unwrap_or(0.0).abs() > 1e-12 =>
            {
                Some(p.to_string())
            }
            _ => None,
        };

        // the range it covers along the sketch normal
        b.exact_range = (distance.is_some() || range.is_some()) && measured.is_none();
        b.two_sided = distance2.is_some();
        (b.low, b.high) = match distance {
            _ if range.is_some() => range.unwrap_or_default(),
            _ if measured.is_some() => measured.unwrap_or_default(),
            Some(d) if distance2.is_some() => {
                let d2 = distance2.unwrap_or(0.0);
                if b.sign < 0 {
                    (-d, d2)
                } else {
                    (-d2, d)
                }
            }
            Some(d) if symmetric => (-d / 2.0, d / 2.0),
            Some(d) if b.sign < 0 => (-d, 0.0),
            Some(d) => (0.0, d),
            None => {
                let (lo, hi) = self.body_range(&frame);
                if symmetric {
                    (lo.min(0.0), hi.max(0.0))
                } else if b.sign < 0 {
                    (lo.min(0.0), 0.0)
                } else {
                    (0.0, hi.max(0.0))
                }
            }
        };
        self.out.steps.push(Step::Extrude(Extrude {
            name: name.to_string(),
            sketch: st.name.clone(),
            profiles,
            operation,
            direction,
            distance: pname,
            distance2: pname2,
            to,
            from,
            taper,
        }));
        b.order = self.built.len() + 1;
        let corners: Vec<V3> = b
            .outer
            .iter()
            .flatten()
            .flat_map(|p| {
                [
                    frame.world(p[0], p[1], b.low),
                    frame.world(p[0], p[1], b.high),
                ]
            })
            .collect();
        let mut bbox = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        for c in &corners {
            for i in 0..3 {
                bbox[0][i] = bbox[0][i].min(c[i]);
                bbox[1][i] = bbox[1][i].max(c[i]);
            }
        }
        b.bbox = Some(bbox);
        self.built.push((number, b));
        if matches!(operation, Operation::New | Operation::Join) {
            for c in corners {
                self.grow(c);
            }
        }
        Ok(())
    }

    /// Docs: FORMAT.md "Revolve", MAPPING.md "Revolve".
    fn revolve_on(
        &mut self,
        st: &SketchState,
        number: u32,
        properties: &[u32],
        name: &str,
        bounds: &[(u32, &[u32])],
    ) -> R<()> {
        let frame = st.frame();
        let mut b = Built::new(name, Kind::Revolve);
        b.sketch = st.number;
        b.frame = Some(frame);
        let profiles = self.profiles(st, bounds, &mut b)?;
        if b.slivers > 0 {
            self.lose(
                "degraded",
                name,
                format!(
                    "{} of the regions of sketch {} too thin to place a point in left out of the profile of {name}; whether the file has them in it is not known",
                    b.slivers, st.name
                ),
                "profile-sliver",
            );
        }
        let operation = self.operation(properties, 0)?;
        b.operation = Some(operation);

        // the axis: a line in the part, which must lie in the sketch plane
        let Some(Body::Axis { origin, direction }) =
            self.prop(properties, 2, n::AXIS).map(|r| &r.body)
        else {
            return Err("its axis could not be read".into());
        };
        let origin = mul(*origin, 10.0);
        let Some(dir) = geom::unit(*direction) else {
            return Err("its axis has no direction".into());
        };
        let off = |p: V3| {
            let d = sub(p, origin);
            let across = sub(d, mul(dir, dot(d, dir)));
            dot(across, across).sqrt()
        };
        let size = b
            .outer
            .iter()
            .flatten()
            .map(|p| off(frame.world(p[0], p[1], 0.0)))
            .fold(1.0, f64::max);
        let tol = 1e-9 * size;
        if frame.local(origin)[2].abs() > tol || dot(dir, frame.normal).abs() > 1e-9 {
            return Err(format!(
                "its axis does not lie in the plane of sketch {}",
                st.name
            ));
        }
        // a line of the sketch on the axis; the drawn one the axis was taken from first
        let mut on_axis: Vec<(u8, &String)> = Vec::new();
        for &e in &st.entities {
            let (Some(id), Some(ln)) = (st.ids.get(&e), self.line(e)) else {
                continue;
            };
            let Some((p, q)) = self.ends_of(&ln) else {
                continue;
            };
            let p = frame.world(p.x * 10.0, p.y * 10.0, 0.0);
            let q = frame.world(q.x * 10.0, q.y * 10.0, 0.0);
            if off(p) > tol || off(q) > tol || near(p, q, 1e3 * tol) {
                continue;
            }
            let end = add(origin, mul(*direction, 10.0));
            let source = (near(p, origin, tol) && near(q, end, tol))
                || (near(q, origin, tol) && near(p, end, tol));
            let projected = ln.reference || self.links.contains_key(&e);
            on_axis.push((if projected { 2 } else { !source as u8 }, id));
        }
        on_axis.sort_by_key(|(rank, _)| *rank);
        let world = [
            ("X", [1.0, 0.0, 0.0]),
            ("Y", [0.0, 1.0, 0.0]),
            ("Z", [0.0, 0.0, 1.0]),
        ]
        .into_iter()
        .find(|(_, a)| {
            (dot(dir, *a).abs() - 1.0).abs() < 1e-12 && near(origin, mul(*a, dot(origin, *a)), tol)
        });
        let axis = match (on_axis.first(), world) {
            (Some((_, id)), _) => RevolveAxis::SketchLine((*id).clone()),
            (None, Some((name, _))) => RevolveAxis::World(name),
            (None, None) => RevolveAxis::Free {
                origin,
                direction: dir,
            },
        };

        let enum_value = |i: usize, t: &str| match self.prop(properties, i, t).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        // properties 9, 10 and 12 have one value in nearly every revolve; what another means
        // is not known
        let flag = |i: usize| match self.prop(properties, i, n::BOOLEAN).map(|r| &r.body) {
            Some(Body::Boolean { value }) => Some(*value),
            _ => None,
        };
        let odd = [
            (9, enum_value(9, n::REVOLVE_SETTING) != Some(0)),
            (10, flag(10) != Some(true)),
            (12, flag(12) != Some(false)),
        ];
        if let Some((i, _)) = odd.iter().find(|(_, off)| *off) {
            return Err(format!(
                "it has a setting (property {i}) with a value that is not understood"
            ));
        }
        let extent = enum_value(3, n::EXTENT);
        let (angle, direction) = match extent {
            Some(3) => (None, Direction::Positive),
            Some(1) => {
                let pnum = properties.get(4).copied().unwrap_or(0);
                let Some(p) = self.parameter(pnum) else {
                    return Err("its angle has no parameter".into());
                };
                let side = enum_value(5, n::REVOLVE_SIDE);
                let direction = match side {
                    Some(2 | 3) => Direction::Symmetric,
                    Some(side @ (0 | 1)) => {
                        // side 0 turns right-handed about the stored axis direction, side 1
                        // the other way; SolidCraft counts from the sketch normal
                        let c = geom::interior_point(&b.outer[0], &b.holes, &|_| true, 0.0)
                            .unwrap_or(b.outer[0][0]);
                        let d = sub(frame.world(c[0], c[1], 0.0), origin);
                        let radial = sub(d, mul(dir, dot(d, dir)));
                        let lift = dot(cross(dir, radial), frame.normal);
                        if lift.abs() <= tol {
                            return Err("its profile lies on its axis".into());
                        }
                        if ((side == 0) == (lift > 0.0)) != st.flip {
                            Direction::Positive
                        } else {
                            Direction::Negative
                        }
                    }
                    _ => {
                        return Err(format!(
                            "the side its angle turns to (kind {}) is not known",
                            side.map_or("missing".to_string(), |v| v.to_string())
                        ))
                    }
                };
                (Some(p.to_string()), direction)
            }
            _ => {
                return Err(format!(
                    "its extent (kind {}) is not supported",
                    extent.map_or("unknown".to_string(), |v| v.to_string())
                ))
            }
        };

        self.out.steps.push(Step::Revolve(Revolve {
            name: name.to_string(),
            sketch: st.name.clone(),
            profiles,
            operation,
            axis,
            angle,
            direction,
        }));
        // the box of the full turn (a part of a turn stays inside it)
        b.order = self.built.len() + 1;
        let mut bbox = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        let mut corners = Vec::new();
        for p in b.outer.iter().flatten() {
            let w = frame.world(p[0], p[1], 0.0);
            let centre = add(origin, mul(dir, dot(sub(w, origin), dir)));
            let r = off(w);
            let reach: V3 = [0, 1, 2].map(|i| r * (1.0 - dir[i] * dir[i]).max(0.0).sqrt());
            corners.push(sub(centre, reach));
            corners.push(add(centre, reach));
        }
        for c in &corners {
            for i in 0..3 {
                bbox[0][i] = bbox[0][i].min(c[i]);
                bbox[1][i] = bbox[1][i].max(c[i]);
            }
        }
        b.bbox = Some(bbox);
        self.built.push((number, b));
        if matches!(operation, Operation::New | Operation::Join) {
            for c in corners {
                self.grow(c);
            }
        }
        Ok(())
    }

    /// The profile as one point inside each region of the sketch that belongs to it (in the
    /// SolidCraft sketch); fills `b.outer` and `b.holes`. Docs: MAPPING.md "Profiles".
    fn profiles(&self, st: &SketchState, bounds: &[(u32, &[u32])], b: &mut Built) -> R<Vec<V2>> {
        let m = self.m;
        let mut loops = Vec::new();
        for &(sketch, items) in bounds {
            if sketch != st.number {
                return Err("its profile spans several sketches".into());
            }
            for &l in items {
                let Some(Body::Loop { items, outer }) = m.get_as(l, n::LOOP).map(|r| &r.body)
                else {
                    return Err("a loop of its profile could not be read".into());
                };
                let (pieces, poly) = self.profile_loop(st, items, &mut b.pieces, "profile")?;
                if *outer {
                    b.outer.push(poly);
                } else {
                    b.holes.push(poly);
                }
                loops.push(regions::Loop {
                    pieces,
                    outer: *outer,
                });
            }
        }
        if loops.is_empty() {
            return Err("its profile is empty".into());
        }
        if b.outer.is_empty() {
            return Err("its profile has no outer loop".into());
        }
        let curves: Vec<Shape> = st.shapes.iter().map(|(_, shape)| shape.clone()).collect();
        let (picks, slivers) = regions::picks_and_slivers(&curves, &loops)
            .map_err(|why| format!("{why} (sketch {})", st.name))?;
        b.slivers = slivers;
        b.picks = picks.clone();
        Ok(picks
            .into_iter()
            .map(|p| st.at(p[0] / 10.0, p[1] / 10.0))
            .collect())
    }

    /// The operation of an extrude or revolve (property 0) or of a sweep (2); a cut or
    /// intersect needs a body.
    fn operation(&self, properties: &[u32], at: usize) -> R<Operation> {
        let op = match self.prop(properties, at, n::OPERATION).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        let operation = match op {
            Some(1) => Operation::New,
            Some(2) => Operation::Cut,
            Some(3) => Operation::Join,
            Some(4) => Operation::Intersect,
            _ => {
                return Err(format!(
                    "its operation ({}) is not known",
                    op.map_or("missing".to_string(), |v| v.to_string())
                ))
            }
        };
        if matches!(operation, Operation::Cut | Operation::Intersect) && self.body.is_none() {
            let verb = if operation == Operation::Cut {
                "cut"
            } else {
                "intersect"
            };
            return Err(format!(
                "there is no body for it to {verb}, because earlier features were not carried over"
            ));
        }
        Ok(operation)
    }

    /// One loop of a profile (`what`), or the chain of curves of a path: its pieces end to end
    /// and, of a profile, as a polygon (both in stored sketch mm). `lines` gets the end
    /// points of its lines.
    fn profile_loop(
        &self,
        st: &SketchState,
        items: &[u32],
        lines: &mut HashMap<u32, (u32, u32)>,
        what: &str,
    ) -> R<(Vec<Piece>, Vec<V2>)> {
        let m = self.m;
        let mut pieces: Vec<Piece> = Vec::new();
        for &item in items {
            let Some(Body::EntityReference {
                entity,
                start,
                end,
                forward,
                ..
            }) = m.get_as(item, n::ENTITY_REFERENCE).map(|r| &r.body)
            else {
                return Err(format!("a part of its {what} could not be read"));
            };
            let Some(&node) = self.attributes.get(&(st.number, *entity)) else {
                return Err(format!(
                    "a curve of its {what} was not found in sketch {}",
                    st.name
                ));
            };
            // SolidCraft knows the regions of the curves it was given: the curve must be one
            if !st.ids.contains_key(&node) {
                let t = m.type_of(node).unwrap_or("?");
                if self.circle(node).is_some_and(|c| !c.closed && !c.reference) {
                    return Err(format!(
                        "its {what} uses an arc of sketch {} that is not carried over",
                        st.name
                    ));
                }
                if matches!(t, n::LINE | n::CIRCLE) {
                    return Err(format!(
                        "its {what} uses a projected curve of sketch {} that is not carried over",
                        st.name
                    ));
                }
                return Err(format!(
                    "its {what} uses a sketch curve of type {t}, which is not carried over"
                ));
            }
            // the piece of the curve the loop runs along: between two points of the sketch
            let found = |e: u32| {
                self.attributes
                    .get(&(st.number, e))
                    .copied()
                    .filter(|&p| p != 0)
            };
            let mut ends = found(*start).zip(found(*end));
            let mut pts = ends.and_then(|(p, q)| Some((self.point(p)?, self.point(q)?)));
            let mm = |p: Point| [p.x * 10.0, p.y * 10.0];
            if let Some(flat) = st.free.get(&node) {
                let (lo, hi) = flat.range();
                let whole = |forward: bool| {
                    let piece = Piece::whole(flat);
                    if forward {
                        piece
                    } else {
                        piece.reversed()
                    }
                };
                let Some((p, q)) = pts else {
                    pieces.push(whole(*forward));
                    continue;
                };
                let size = (flat.bbox[2] - flat.bbox[0]).max(flat.bbox[3] - flat.bbox[1]);
                let on = |p: Point| {
                    let (t, d) = flat.nearest(mm(p), lo, hi);
                    (d <= 1e-6 * size).then_some(t)
                };
                let (Some(mut from), Some(mut to)) = (on(p), on(q)) else {
                    return Err(format!(
                        "a point of its {what} does not lie on the curve it is said to end"
                    ));
                };
                let piece = |from: f64, to: f64| Piece::Free {
                    c: flat.clone(),
                    from,
                    to,
                };
                if !flat.closed() {
                    if (to - from).abs() <= 1e-12 * (hi - lo) {
                        return Err(format!("a piece of a curve of its {what} has no length"));
                    }
                    pieces.push(piece(from, to));
                    continue;
                }
                // around a closed curve: forward is the way its parameter rises
                let seam = 1e-9 * (hi - lo);
                if hypot(p.x - q.x, p.y - q.y) * 10.0 <= 1e-9 * size {
                    if (from - lo).abs() <= seam || (from - hi).abs() <= seam {
                        pieces.push(whole(*forward));
                    } else if what == "path" {
                        return Err("its path runs around a closed curve from a point that is not where the curve starts".into());
                    } else if *forward {
                        pieces.extend([piece(from, hi), piece(lo, from)]);
                    } else {
                        pieces.extend([piece(from, lo), piece(hi, from)]);
                    }
                    continue;
                }
                if *forward {
                    if (from - hi).abs() <= seam {
                        from = lo;
                    }
                    if (to - lo).abs() <= seam {
                        to = hi;
                    }
                } else {
                    if (from - lo).abs() <= seam {
                        from = hi;
                    }
                    if (to - hi).abs() <= seam {
                        to = lo;
                    }
                }
                if (to > from) == *forward {
                    pieces.push(piece(from, to));
                } else if what == "path" {
                    return Err("its path runs across the point where a closed curve starts".into());
                } else if *forward {
                    pieces.extend([piece(from, hi), piece(lo, to)]);
                } else {
                    pieces.extend([piece(from, lo), piece(hi, to)]);
                }
                continue;
            }
            if let Some(circle) = self.circle(node) {
                let c = self
                    .point(circle.center)
                    .ok_or_else(|| format!("a circle of its {what} has no centre"))?;
                let (c, r) = (mm(c), circle.radius * 10.0);
                if pts.is_none() && !circle.closed {
                    // the whole arc, which runs counter-clockwise from its first end
                    pts = match circle.ends {
                        [a, b, ..] => self.point(*a).zip(self.point(*b)),
                        _ => None,
                    };
                    if !*forward {
                        pts = pts.map(|(p, q)| (q, p));
                    }
                    if pts.is_none() {
                        return Err(format!("an arc of its {what} has no end points"));
                    }
                }
                let turn = if *forward { TAU } else { -TAU };
                pieces.push(match pts.map(|(p, q)| (mm(p), mm(q))) {
                    Some((p, q)) if hypot(p[0] - q[0], p[1] - q[1]) > 1e-9 * r => {
                        let from = (p[1] - c[1]).atan2(p[0] - c[0]);
                        let to = (q[1] - c[1]).atan2(q[0] - c[0]);
                        let sweep = if *forward {
                            (to - from).rem_euclid(TAU)
                        } else {
                            -(from - to).rem_euclid(TAU)
                        };
                        Piece::Arc { c, r, from, sweep }
                    }
                    // once around, from a point on it or from anywhere
                    Some((p, _)) => Piece::Arc {
                        c,
                        r,
                        from: (p[1] - c[1]).atan2(p[0] - c[0]),
                        sweep: turn,
                    },
                    None => Piece::Arc {
                        c,
                        r,
                        from: 0.0,
                        sweep: turn,
                    },
                });
                continue;
            }
            if pts.is_none() {
                ends = self
                    .line(node)
                    .and_then(|ln| Some((*ln.points.first()?, *ln.points.get(1)?)));
                if !*forward {
                    ends = ends.map(|(p, q)| (q, p));
                }
                pts = ends.and_then(|(p, q)| Some((self.point(p)?, self.point(q)?)));
            }
            let (Some(ends), Some((p, q))) = (ends, pts) else {
                return Err(format!("a line of its {what} has no end points"));
            };
            lines.entry(*entity).or_insert(ends);
            pieces.push(Piece::Line(mm(p), mm(q)));
        }
        if what == "path" {
            return Ok((pieces, Vec::new()));
        }
        // the loop as a polygon, and whether its pieces join
        let mut poly: Vec<V2> = Vec::new();
        let size = pieces
            .iter()
            .flat_map(|p| [p.at(0.0), p.at(0.5)])
            .fold(0.0f64, |s, p| s.max(p[0].abs()).max(p[1].abs()));
        for (i, piece) in pieces.iter().enumerate() {
            let (from, to) = (piece.at(0.0), pieces[(i + 1) % pieces.len()].at(0.0));
            let end = piece.at(1.0);
            if hypot(end[0] - to[0], end[1] - to[1]) > 1e-6 * size.max(1.0) {
                return Err("a loop of its profile is not closed".into());
            }
            let steps = match piece {
                Piece::Line(..) => 1,
                Piece::Arc { sweep, .. } => (sweep.abs() / TAU * 64.0).ceil().max(1.0) as usize,
                Piece::Free { c, from, to } => {
                    let (lo, hi) = c.range();
                    ((c.samples() as f64 * (to - from).abs() / (hi - lo)).ceil() as usize).max(8)
                }
            };
            for k in 0..steps {
                let xy = if k == 0 {
                    from
                } else {
                    piece.at(k as f64 / steps as f64)
                };
                if poly
                    .last()
                    .is_none_or(|l| hypot(l[0] - xy[0], l[1] - xy[1]) > 1e-9)
                {
                    poly.push(xy);
                }
            }
        }
        if poly.len() < 3 {
            return Err("a loop of its profile is not closed".into());
        }
        Ok((pieces, poly))
    }

    fn grow(&mut self, p: V3) {
        match &mut self.body {
            None => self.body = Some([p, p]),
            Some([lo, hi]) => {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
    }

    fn body_corners(&self) -> Vec<V3> {
        let Some(b) = self.body else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(8);
        for i in 0..2 {
            for j in 0..2 {
                for k in 0..2 {
                    out.push([b[i][0], b[j][1], b[k][2]]);
                }
            }
        }
        out
    }

    /// How far the body reaches along the normal of `frame`, in mm from its plane.
    fn body_range(&self, frame: &Frame) -> (f64, f64) {
        let hs: Vec<f64> = self
            .body_corners()
            .into_iter()
            .map(|c| frame.local(c)[2])
            .collect();
        if hs.is_empty() {
            return (0.0, 0.0);
        }
        (
            hs.iter().copied().fold(f64::INFINITY, f64::min),
            hs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    fn fillet(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let m = self.m;
        let Some(Body::FilletSets { sets }) =
            self.prop(properties, 0, n::FILLET_SETS).map(|r| &r.body)
        else {
            return Err("its edge sets could not be read".into());
        };
        let mut made = 0;
        let mut first_reason: Option<String> = None;
        let before = self.edges_before(number);
        // the keys of every edge the feature names, and those located without a name
        let mut listed: HashSet<u32> = HashSet::new();
        for &sn in sets {
            if let Some(Body::FilletSet { edges, .. }) =
                m.get_as(sn, n::FILLET_SET).map(|r| &r.body)
            {
                if let Some(Body::EdgeCollection { items }) =
                    m.get_as(*edges, n::EDGE_COLLECTION).map(|r| &r.body)
                {
                    listed.extend(items.iter().flat_map(|&item| self.edge_keys(item)));
                }
            }
        }
        for &sn in sets {
            let set = match m.get_as(sn, n::FILLET_SET).map(|r| &r.body) {
                Some(Body::FilletSet { edges, radius }) => Some((*edges, *radius)),
                _ => None,
            };
            let items = set.and_then(|(edges, _)| {
                match m.get_as(edges, n::EDGE_COLLECTION).map(|r| &r.body) {
                    Some(Body::EdgeCollection { items }) => Some(items),
                    _ => None,
                }
            });
            let (Some((_, radius)), Some(items)) = (set, items) else {
                self.lose(
                    "dropped",
                    name,
                    format!("an edge set of {name} could not be read"),
                    "edge-name",
                );
                continue;
            };
            let Some(radius) = self.parameter(radius).map(String::from) else {
                self.lose(
                    "dropped",
                    name,
                    format!("an edge set of {name} has no radius parameter"),
                    "edge-name",
                );
                continue;
            };
            let mut edges: Vec<V3> = Vec::new();
            let mut unnamed = 0;
            for &item in items {
                let r = set.map_or(0, |(_, r)| r);
                if matches!(m.get_as(item, n::EDGE_ITEM).map(|r| &r.body), Some(Body::EdgeItem { ids }) if ids.is_empty())
                {
                    unnamed += 1;
                    continue;
                }
                let given = self.given(&before, item);
                if given.kept > 0 {
                    let why = "the file's own body still has the edge after the feature";
                    first_reason.get_or_insert_with(|| why.into());
                    self.lose(
                        "dropped",
                        name,
                        format!("an edge of {name} (radius {radius}) is not rounded: {why}"),
                        "edge-name",
                    );
                }
                if given.kept > 0 || !given.points.is_empty() {
                    for p in given.points {
                        if !edges.contains(&vec3(p)) {
                            edges.push(vec3(p));
                        }
                    }
                    continue;
                }
                let left = self.rounded(number, item, r).or_else(|why| {
                    match self.rounded_between(number, item, r) {
                        Ok(p) => Ok(p),
                        Err(None) => Err(why),
                        Err(Some(between)) if between == why => Err(why),
                        Err(Some(between)) => Err(format!("{between}; and {why}")),
                    }
                });
                match left.or_else(|why| {
                    self.edge_point(item)
                        .map_err(|(code, named)| (code, format!("{named}; and {why}")))
                }) {
                    Err((code, why)) => {
                        let why = match given.why {
                            Some(history) => format!("{why}; and {history}"),
                            None => why,
                        };
                        first_reason.get_or_insert_with(|| why.clone());
                        self.lose(
                            "dropped",
                            name,
                            format!("an edge of {name} (radius {radius}) is not rounded: {why}"),
                            code,
                        )
                    }
                    Ok(p) => {
                        if !edges.contains(&vec3(p)) {
                            edges.push(vec3(p));
                        }
                    }
                }
            }
            if unnamed > 0 {
                let found = self.rounded_unnamed(number, set.map_or(0, |(_, r)| r), &listed);
                for &(key, p) in &found {
                    listed.insert(key);
                    if !edges.contains(&vec3(p)) {
                        edges.push(vec3(p));
                    }
                }
                let (severity, how) = if found.is_empty() {
                    first_reason.get_or_insert_with(|| "its edges have lost their names".into());
                    ("dropped", "they are not rounded".to_string())
                } else {
                    (
                        "degraded",
                        format!(
                            "the {} other edges whose rounds the final body has are rounded in their place",
                            found.len()
                        ),
                    )
                };
                self.lose(
                    severity,
                    name,
                    format!(
                        "{unnamed} edges of {name} (radius {radius}) have lost their names in the file: {how}"
                    ),
                    "edge-name",
                );
            }
            if !edges.is_empty() {
                made += 1;
                let name = if made == 1 {
                    name.to_string()
                } else {
                    format!("{name}_{made}")
                };
                let feature = self.m.get(number).and_then(|r| r.index);
                // asked another way, because SolidCraft refused it as the file has it
                let way = self
                    .fillet_ways
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|&(_, way)| way);
                let fillet = Fillet {
                    name: name.clone(),
                    edges,
                    radius: radius.clone(),
                    tangent_chain: true,
                    feature,
                };
                match way.and_then(|way| fillet.asked(way)) {
                    Some((each, said)) => {
                        self.lose("degraded", &name, said, "fillet-way");
                        self.out.steps.extend(each.into_iter().map(Step::Fillet));
                    }
                    None => self.out.steps.push(Step::Fillet(fillet)),
                }
            }
        }
        if made == 0 {
            return Err(match first_reason {
                Some(why) => format!("none of its edges could be located ({why})"),
                None => "none of its edges could be located".into(),
            });
        }
        self.built.push((number, Built::new(name, Kind::Fillet)));
        Ok(())
    }

    /// The edges that carried an edge id in the file's body just before the fillet or chamfer
    /// `feature` (MAPPING.md "Edges", rule 0); `None` when an earlier feature was lost, so
    /// that the body built here is not that body.
    fn edges_before(&self, feature: u32) -> Option<Result<Vec<GivenEdge>, String>> {
        if self.unfaithful {
            return None;
        }
        Some(match self.m.get(feature).and_then(|r| r.index) {
            Some(index) => (self.given_edges)(index),
            None => Err("the feature could not be read".into()),
        })
    }

    /// The edges of the edge item `item` among those of [`Converter::edges_before`].
    fn given(&self, before: &Option<Result<Vec<GivenEdge>, String>>, item: u32) -> Given {
        let mut out = Given {
            points: Vec::new(),
            kept: 0,
            why: None,
        };
        let edges = match before {
            None => return out,
            Some(Err(why)) => {
                out.why = Some(format!(
                    "the body before the feature cannot be read back from the file ({why})"
                ));
                return out;
            }
            Some(Ok(edges)) => edges,
        };
        let Some(Body::EdgeItem { ids }) = self.m.get_as(item, n::EDGE_ITEM).map(|r| &r.body)
        else {
            return out;
        };
        for &id in ids {
            let key = self
                .by_index
                .get(&(true, id))
                .and_then(|&e| match self.m.get(e)?.body {
                    Body::EdgeId { key } => Some(key),
                    _ => None,
                });
            for edge in edges.iter().filter(|e| e.id == id && Some(e.key) == key) {
                if !edge.worked {
                    out.kept += 1;
                } else if !out.points.contains(&edge.at) {
                    out.points.push(edge.at);
                }
            }
        }
        if out.points.is_empty() && out.kept == 0 {
            out.why =
                Some("no edge of the file's body before the feature stands for its edge id".into());
        }
        out
    }

    /// The name table keys of the edge an edge item stands for.
    fn edge_keys(&self, item: u32) -> Vec<u32> {
        let Some(Body::EdgeItem { ids }) = self.m.get_as(item, n::EDGE_ITEM).map(|r| &r.body)
        else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|&idx| {
                let e = *self.by_index.get(&(true, idx))?;
                match self.m.get(e)?.body {
                    Body::EdgeId { key } => Some(key),
                    _ => None,
                }
            })
            .collect()
    }

    /// The stored solid, when the faces a fillet or chamfer left in it tell where its edges
    /// were on the body built so far; else why not.
    fn final_body(&self) -> Result<&'a Solid, String> {
        if self.unfaithful {
            return Err(
                "an earlier feature is not carried over, so the body is not the one \
                        the file had"
                    .into(),
            );
        }
        self.solid
            .ok_or_else(|| "the final body stored in the file cannot be read".to_string())
    }

    /// A point on the edge `item` of the fillet `feature`, from the round it left in the final
    /// body (MAPPING.md "Edges").
    fn rounded(&self, feature: u32, item: u32, radius: u32) -> Result<V3, String> {
        let solid = self.final_body()?;
        let index = self.m.get(feature).and_then(|r| r.index);
        let radius = self.parameter_value(radius).map(|r| r * 10.0);
        let (Some(index), Some(radius)) = (index, radius) else {
            return Err("the fillet could not be read".into());
        };
        let mut why = "the edge has no name".to_string();
        for key in self.edge_keys(item) {
            match crate::blend::rounded_edge(solid, index, key, radius) {
                Ok(p) => return Ok(p),
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// A point on the edge `item` of the fillet `feature`, when its name says between which
    /// two faces it ran and the round it left in the final body lies against both
    /// (MAPPING.md "Edges").
    ///
    /// The error is `None` when the rule does not apply (the body is not the file's, or the
    /// edge is not named so), else what it stopped at.
    fn rounded_between(&self, feature: u32, item: u32, radius: u32) -> Result<V3, Option<String>> {
        let solid = self.final_body().map_err(|_| None)?;
        let index = self.m.get(feature).and_then(|r| r.index);
        let radius = self.parameter_value(radius).map(|r| r * 10.0);
        let (Some(index), Some(radius)) = (index, radius) else {
            return Err(None);
        };
        let mut why = None;
        for key in self.edge_keys(item) {
            match self.between_named(solid, index, key, radius) {
                Ok(p) => return Ok(p),
                Err(None) => {}
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// The same for the edge with name table key `key` of the fillet with index `index`.
    fn between_named(
        &self,
        solid: &Solid,
        index: u32,
        key: u32,
        radius: f64,
    ) -> Result<V3, Option<String>> {
        let Some(Body::NameEdgeBetween { faces }) = self
            .names
            .get(&key)
            .and_then(|&e| self.m.get(e))
            .map(|r| &r.body)
        else {
            return Err(None);
        };
        let [first, second] = faces[..] else {
            return Err(None);
        };
        let (a, b) = (self.named_surfaces(first), self.named_surfaces(second));
        let mut why = None;
        for (name, found) in [(first, &a), (second, &b)] {
            if found.is_empty() {
                why = Some(format!("where {} lay is not known", self.face_called(name)));
            }
        }
        for sa in &a {
            for sb in &b {
                match crate::blend::rounded_between(solid, index, key, radius, sa, sb) {
                    Ok(p) => return Ok(p),
                    Err(e) => why = Some(e),
                }
            }
        }
        Err(why)
    }

    /// Points on the edges that the fillet `feature` rounded with the radius parameter
    /// `radius` although none of its edge items names them: `unnamed` items of the file
    /// have lost their names (MAPPING.md "Fillet"). The final body names the round of every
    /// edge; those whose key is not in `listed` are located by the round.
    fn rounded_unnamed(&self, feature: u32, radius: u32, listed: &HashSet<u32>) -> Vec<(u32, V3)> {
        let Ok(solid) = self.final_body() else {
            return Vec::new();
        };
        let index = self.m.get(feature).and_then(|r| r.index);
        let radius = self.parameter_value(radius).map(|r| r * 10.0);
        let (Some(index), Some(radius)) = (index, radius) else {
            return Vec::new();
        };
        let mut keys: Vec<u32> = solid
            .faces
            .iter()
            .flat_map(|f| f.blends.iter())
            .filter(|(f, key)| *f == index && !listed.contains(key))
            .map(|&(_, key)| key)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys.into_iter()
            .filter_map(|key| {
                crate::blend::rounded_edge(solid, index, key, radius)
                    .ok()
                    .or_else(|| self.between_named(solid, index, key, radius).ok())
                    .map(|p| (key, p))
            })
            .collect()
    }

    /// A face of the name table in words, for a loss message.
    fn face_called(&self, name: (u32, u32)) -> String {
        let entry = self.table_names.get(&name).copied();
        let by = |makers: &[(u32, u32)]| {
            makers
                .iter()
                .map(|mk| match self.by_index.get(&(false, mk.0)) {
                    Some(&f) => self.name_of(f, "feature "),
                    None => "a feature that is not carried over".to_string(),
                })
                .collect::<Vec<_>>()
                .join(" of ")
        };
        match entry.and_then(|e| self.m.get(e)).map(|r| &r.body) {
            Some(Body::NameFace { makers, kind, .. }) => {
                format!("a face of {} (kind {kind})", by(makers))
            }
            Some(Body::NameBlendFace { makers, .. }) => format!("a face left by {}", by(makers)),
            _ => match entry.and_then(|e| self.m.type_of(e)) {
                Some(t) => format!("a face named by an entry of type {t}"),
                None => "a face without a name".to_string(),
            },
        }
    }

    /// The surfaces a face with the name (name table, key) may lie on: the surface of the
    /// faces of the final body with that name, and for a face an extrude made the surface
    /// its sketch gives. The caller checks them against the body.
    fn named_surfaces(&self, name: (u32, u32)) -> Vec<Surface> {
        let mut out: Vec<Surface> = Vec::new();
        let Some(entry) = self.table_names.get(&name).and_then(|&e| self.m.get(e)) else {
            return out;
        };
        let Some(solid) = self.solid else { return out };
        let mut keep = |s: Surface| {
            if !out.contains(&s) {
                out.push(s);
            }
        };
        match &entry.body {
            Body::NameBlendFace { makers, keys } => {
                let (&[(feature, _)], &[key]) = (&makers[..], &keys[..]) else {
                    return out;
                };
                for f in solid
                    .faces
                    .iter()
                    .filter(|f| f.blends.contains(&(feature, key)))
                {
                    keep(solid.surfaces[f.surface].clone());
                }
            }
            Body::NameFace {
                makers,
                entity,
                kind,
            } => {
                let same = |name: &FaceName| {
                    name.entity == *entity
                        && name.kind == *kind
                        && name.makers.len() == makers.len()
                        && name
                            .makers
                            .iter()
                            .zip(makers)
                            .all(|(x, y)| x.0 == y.0 && x.1 == y.1 as i32)
                };
                for f in solid.faces.iter().filter(|f| f.made.iter().any(same)) {
                    keep(solid.surfaces[f.surface].clone());
                }
                match makers[..] {
                    [(feature, _)] => {
                        if let Some(s) = self.extruded_surface(feature, *entity, *kind) {
                            keep(s);
                        }
                    }
                    // the copy a mirror made
                    [(mirror, 2), (feature, _)] => {
                        let s = self.extruded_surface(feature, *entity, *kind);
                        if let Some(s) = s.and_then(|s| self.mirror_image(mirror, s)) {
                            keep(s);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        out
    }

    /// A plane or cylinder as the mirror with index `mirror` copies it.
    fn mirror_image(&self, mirror: u32, surface: Surface) -> Option<Surface> {
        let f = *self.by_index.get(&(false, mirror))?;
        self.built(f).filter(|b| b.kind == Kind::Mirror)?;
        let Body::Mirror { plane, .. } = &self.m.get_as(f, n::MIRROR)?.body else {
            return None;
        };
        let Body::Plane {
            origin,
            dir_u,
            dir_v,
        } = &self.m.get_as(*plane, n::PLANE)?.body
        else {
            return None;
        };
        let normal = geom::unit(cross(*dir_u, *dir_v))?;
        let origin = mul(*origin, 10.0);
        let vector = |v: V3| sub(v, mul(normal, 2.0 * dot(v, normal)));
        let point = |p: V3| sub(p, mul(normal, 2.0 * dot(sub(p, origin), normal)));
        match surface {
            Surface::Plane {
                origin: o,
                normal: n,
                u,
            } => Some(Surface::Plane {
                origin: point(o),
                normal: vector(n),
                u: vector(u),
            }),
            Surface::Cone {
                centre,
                axis,
                major,
                radius,
                ratio,
                sine,
                cosine,
            } => Some(Surface::Cone {
                centre: point(centre),
                axis: vector(axis),
                major: vector(major),
                radius,
                ratio,
                sine,
                cosine,
            }),
            _ => None,
        }
    }

    /// The surface of the face that the extrude with index `feature` made from the sketch
    /// entity `entity` (FORMAT.md section 5, face kinds): the plane a line sweeps, the
    /// cylinder a circle or arc sweeps, the plane of a cap.
    fn extruded_surface(&self, feature: u32, entity: u32, kind: u32) -> Option<Surface> {
        let b = self
            .by_index
            .get(&(false, feature))
            .and_then(|&f| self.built(f))
            .filter(|b| b.kind == Kind::Extrude)?;
        let frame = b.frame?;
        let cap = |h: f64| Surface::Plane {
            origin: frame.world(0.0, 0.0, h),
            normal: frame.normal,
            u: frame.x,
        };
        let (far, start) = if b.sign > 0 {
            (b.high, b.low)
        } else {
            (b.low, b.high)
        };
        match kind {
            12 if entity == 0 => Some(cap(far)),
            // two sides: the far end of the second side; no cap in the sketch plane
            4108 if entity == 0 && b.two_sided => Some(cap(start)),
            4 if entity == 0 && b.two_sided => None,
            4 if entity == 0 => Some(cap(start)),
            4108 if entity == 0 => Some(cap(b.low)),
            20 | 4116 => {
                let node = self.attributes.get(&(b.sketch, entity)).copied()?;
                if let Some(c) = self.circle(node) {
                    let centre = self.point(c.center)?;
                    let radius = c.radius * 10.0;
                    return (radius > 0.0).then(|| Surface::Cone {
                        centre: frame.world(centre.x * 10.0, centre.y * 10.0, 0.0),
                        axis: frame.normal,
                        major: mul(frame.x, radius),
                        radius,
                        ratio: 1.0,
                        sine: 0.0,
                        cosine: 1.0,
                    });
                }
                let ln = self.line(node)?;
                let (p, q) = self.ends_of(&ln)?;
                let origin = frame.world(p.x * 10.0, p.y * 10.0, 0.0);
                let along = sub(frame.world(q.x * 10.0, q.y * 10.0, 0.0), origin);
                let normal = geom::unit(cross(along, frame.normal))?;
                Some(Surface::Plane {
                    origin,
                    normal,
                    u: frame.normal,
                })
            }
            _ => None,
        }
    }

    /// Whether the first of the two faces of `cut` (on `solid`) looks upwards more than the
    /// second at the place where SolidCraft compares them, when that place is known
    /// (MAPPING.md "Chamfer"): the edge runs all the way round between a flat face and a
    /// circular cylinder, SolidCraft compares at the middle of its own edge, and that lies
    /// across the axis from the seam of the cylinder it built.
    fn first_up_across_seam(&self, solid: &Solid, cut: &crate::blend::Between) -> Option<bool> {
        use crate::blend::{outward, LEAD};
        if !cut.whole {
            return None;
        }
        let [a, b] = cut.faces;
        let surface = |face: usize| &solid.surfaces[solid.faces[face].surface];
        let (round, flat, round_first) = match (surface(a), surface(b)) {
            (Surface::Cone { .. }, Surface::Plane { .. }) => (a, b, true),
            (Surface::Plane { .. }, Surface::Cone { .. }) => (b, a, false),
            _ => return None,
        };
        let Surface::Cone {
            centre,
            axis,
            radius,
            ratio,
            sine,
            ..
        } = surface(round)
        else {
            return None;
        };
        if *sine != 0.0 || (ratio - 1.0).abs() > 1e-12 {
            return None;
        }
        let axis = geom::unit(*axis)?;
        let radius = radius.abs();
        let flat_out = outward(solid, flat, cut.at)?;
        let slack = 1e-6 * (1.0 + radius);
        let on_axis = |p: V3| {
            let d = sub(p, *centre);
            let off = sub(d, mul(axis, dot(d, axis)));
            dot(off, off).sqrt() <= slack
        };
        // for each cylinder SolidCraft built there: whether the round face looks up more
        let mut round_up: Vec<bool> = Vec::new();
        // an extruded sketch circle: the edge starts where the circle does, on the sketch's x
        let extruded: Vec<&str> = self
            .out
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Extrude(x) => Some(x.sketch.as_str()),
                _ => None,
            })
            .collect();
        for step in &self.out.steps {
            let Step::Sketch(sketch) = step else { continue };
            let f = &sketch.frame;
            if !extruded.contains(&sketch.name.as_str()) || dot(f.normal, axis).abs() < 1.0 - 1e-9 {
                continue;
            }
            for item in &sketch.items {
                let Item::Circle {
                    center_at,
                    radius: r,
                    construction: false,
                    ..
                } = item
                else {
                    continue;
                };
                let middle = f.world(center_at[0], center_at[1], 0.0);
                if (r - radius).abs() > slack || !on_axis(middle) {
                    continue;
                }
                let across = sub(*centre, mul(f.x, radius));
                let lead = outward(solid, round, across)?[2] - flat_out[2];
                if lead.abs() <= LEAD {
                    return None;
                }
                round_up.push(lead > 0.0);
            }
        }
        // the wall of a hole drilled level, ending in a face across it: the seam is in its
        // upper half, so the wall looks upwards where the two are compared and the face not
        for &(at, direction, r) in &self.hole_walls {
            if direction[2].abs() > 1e-9
                || dot(direction, axis).abs() < 1.0 - 1e-9
                || (r - radius).abs() > slack
                || !on_axis(at)
            {
                continue;
            }
            let side = geom::unit(cross(axis, [0.0, 0.0, 1.0]))?;
            let wall = outward(solid, round, add(*centre, mul(side, radius)))?;
            if dot(flat_out, axis).abs() < 1.0 - 1e-9 || dot(wall, side) >= 0.0 {
                return None;
            }
            round_up.push(true);
        }
        let up = *round_up.first()?;
        round_up
            .iter()
            .all(|&x| x == up)
            .then_some(up == round_first)
    }

    /// Whether the first of the two faces beside the edge `cut` (on `solid`) is the one
    /// SolidCraft takes as the first of a chamfer: the one that looks upwards more where it
    /// compares them (MAPPING.md "Chamfer"). Else why that cannot be told.
    fn taken_first(&self, solid: &Solid, cut: &crate::blend::Between) -> Result<bool, String> {
        cut.first_looks_up_more()
            .or_else(|| self.first_up_across_seam(solid, cut))
            .ok_or_else(|| {
                format!(
                    "which of its two faces SolidCraft takes first cannot be told ({})",
                    match cut.lead {
                        Some((low, high)) if high - low <= 1e-6 => "both look upwards alike",
                        Some(_) =>
                            "which of them looks upwards more changes along the edge, and \
                             where SolidCraft compares them is not known",
                        None => "how its faces look upwards is not worked out",
                    }
                )
            })
    }

    /// For the edge with its middle at `at` on the bodies the file had before a chamfer:
    /// whether SolidCraft must be told to take the other face, so that the first distance
    /// lies on the face the chamfer names (one of the face ids `named`; FORMAT.md
    /// "Chamfer"). The error is `None` when the named face is not found beside the edge, else
    /// why SolidCraft's choice cannot be told.
    fn flip_for_named(
        &self,
        before: &[Solid],
        named: &[u32],
        at: V3,
    ) -> Result<bool, Option<String>> {
        let (solid, edge) = before
            .iter()
            .find_map(|s| crate::blend::edge_at(s, at).map(|e| (s, e)))
            .ok_or(None)?;
        let is_named = |face: usize| {
            solid.faces[face]
                .matched
                .iter()
                .any(|(id, _)| named.contains(id))
        };
        let edge = match (is_named(edge.faces[0]), is_named(edge.faces[1])) {
            (true, false) => edge,
            (false, true) => edge.turned(),
            _ => return Err(None),
        };
        self.taken_first(solid, &edge)
            .map(|first| !first)
            .map_err(Some)
    }

    fn chamfer(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let m = self.m;
        let Some(Body::EdgeCollection { items }) = self
            .prop(properties, 0, n::EDGE_COLLECTION)
            .map(|r| &r.body)
        else {
            return Err("its edges could not be read".into());
        };
        let kind = match self.prop(properties, 4, n::CHAMFER_KIND).map(|r| &r.body) {
            Some(Body::Enum { value }) if *value <= 2 => *value,
            Some(Body::Enum { value }) => {
                return Err(format!("its kind ({value}) is not understood"))
            }
            _ => return Err("its kind could not be read".into()),
        };
        for i in [5, 6] {
            match self.prop(properties, i, n::BOOLEAN).map(|r| &r.body) {
                Some(Body::Boolean { value: true }) => {}
                _ => return Err(format!("it has a setting ({i}) that is not understood")),
            }
        }
        let parameter = |i: usize| {
            let p = *properties.get(i)?;
            Some((self.parameter(p)?.to_string(), self.parameter_value(p)?))
        };
        let Some((distance, d)) = parameter(2) else {
            return Err("it has no distance parameter".into());
        };
        let d = d * 10.0;
        // (name, value) of the second distance or the angle
        let (distance2, angle) = match kind {
            0 => (None, None),
            1 => (
                None,
                Some(parameter(10).ok_or("it has no angle parameter")?),
            ),
            _ => (
                Some(parameter(3).ok_or("it has no second distance parameter")?),
                None,
            ),
        };
        if self.unfaithful {
            self.final_body()?;
        }
        let solid = self.final_body();
        let before = self.edges_before(number);
        let Some(index) = m.get(number).and_then(|r| r.index) else {
            return Err("it could not be read".into());
        };
        // the bodies as the chamfer's own step left them: they have every face it cut, also
        // those that later features took away or cut back
        let (earlier, after): (Vec<Solid>, Vec<Solid>) = if self.unfaithful {
            Default::default()
        } else {
            (self.around)(index)
                .map(|a| (a.before, a.after))
                .unwrap_or_default()
        };
        // the face the feature names: the one its first distance lies on
        let mut named: Vec<u32> = Vec::new();
        if let Some(Body::FaceCollection { items }) = self
            .prop(properties, 1, n::FACE_COLLECTION)
            .map(|r| &r.body)
        {
            for &item in items {
                if let Some(Body::FaceItem { ids }) = m.get_as(item, n::FACE_ITEM).map(|r| &r.body)
                {
                    named.extend(ids.iter().copied());
                }
            }
        }
        let fits = |a: f64, b: f64| (a - b).abs() <= 1e-6 * (1.0 + a.abs().max(b.abs()));
        // two distances that are one: no face needs to be the first
        let alike = kind == 2 && distance2.as_ref().is_some_and(|(_, v)| fits(d, v * 10.0));
        // edges by whether the first face is the one that looks upwards less
        let mut edges: [Vec<V3>; 2] = [Vec::new(), Vec::new()];
        let mut lost: Vec<(&'static str, String)> = Vec::new();
        for &item in items {
            let given = self.given(&before, item);
            if given.kept > 0 {
                lost.push((
                    "edge-name",
                    "the file's own body still has the edge after the feature".into(),
                ));
                if given.points.is_empty() {
                    continue;
                }
            }
            // the cut the chamfer left: on the body just after the feature, else the final one
            let keys = self.edge_keys(item);
            let measured = after.iter().chain(solid.iter().copied()).find_map(|s| {
                keys.iter()
                    .find_map(|&key| crate::blend::cut_edge(s, index, key).ok())
                    .map(|cuts| (s, cuts))
            });
            let found = match measured {
                Some(found) => Ok(found),
                None => Err(match &solid {
                    Err(why) => why.clone(),
                    Ok(s) => keys
                        .last()
                        .and_then(|&key| crate::blend::cut_edge(s, index, key).err())
                        .unwrap_or_else(|| "the edge has no name".to_string()),
                }),
            };
            let (body, cuts) = match found {
                Ok(found) => found,
                // equal distances on both faces: the edge is all the command needs
                Err(_) if (kind == 0 || alike) && !given.points.is_empty() => {
                    for p in given.points {
                        let p = vec3(p);
                        if !edges[0].contains(&p) && !edges[1].contains(&p) {
                            edges[0].push(p);
                        }
                    }
                    continue;
                }
                // the cut cannot be measured: the face the feature names is the first
                Err(why) if !given.points.is_empty() => {
                    for p in given.points {
                        match self.flip_for_named(&earlier, &named, p) {
                            Ok(flip) => {
                                let p = vec3(p);
                                if !edges[0].contains(&p) && !edges[1].contains(&p) {
                                    edges[flip as usize].push(p);
                                }
                            }
                            Err(Some(taken)) => lost.push(("edge-kind", taken)),
                            Err(None) => lost.push((
                                "edge-kind",
                                format!(
                                    "which of its two faces has the first distance cannot \
                                     be told ({why}; and the face the feature names for it \
                                     is not found beside the edge on the body before it)"
                                ),
                            )),
                        }
                    }
                    continue;
                }
                Err(why) => {
                    lost.push((
                        "edge-name",
                        match given.why {
                            Some(history) => format!("{why}; and {history}"),
                            None => why,
                        },
                    ));
                    continue;
                }
            };
            // which of the two faces has the stored distance: the first face
            let first = |x: &crate::blend::CutSide, y: &crate::blend::CutSide| match kind {
                0 => fits(x.distance, d) && fits(y.distance, d),
                1 => {
                    fits(x.distance, d)
                        && angle
                            .as_ref()
                            .is_some_and(|(_, v)| (x.angle - v).abs() < 1e-6)
                }
                _ => {
                    fits(x.distance, d)
                        && distance2
                            .as_ref()
                            .is_some_and(|(_, v)| fits(y.distance, v * 10.0))
                }
            };
            // the pair of faces whose cut is the one the parameters give
            let Some(cut) = cuts
                .iter()
                .find(|c| first(&c.faces[0], &c.faces[1]) || first(&c.faces[1], &c.faces[0]))
                .or(cuts.first())
            else {
                continue;
            };
            let [a, b] = cut.faces;
            let flip = match (first(&a, &b), first(&b, &a)) {
                (false, false) => {
                    lost.push((
                        "edge-kind",
                        format!(
                            "the cut in the file's body ({} and {} mm along its faces, at {} \
                             and {} deg to them) is not what its parameters give",
                            text(num(a.distance)),
                            text(num(b.distance)),
                            text(num(a.angle.to_degrees())),
                            text(num(b.angle.to_degrees()))
                        ),
                    ));
                    continue;
                }
                // either face may be the first: the cut is the same
                (true, true) => false,
                // SolidCraft takes the face that looks upwards more as the first
                (a_first, _) => match self.taken_first(body, &cut.between()) {
                    Ok(a_taken) => a_first != a_taken,
                    Err(why) => {
                        lost.push(("edge-kind", why));
                        continue;
                    }
                },
            };
            // the edge itself where the history has it, else where the cut says it was
            let at = if given.points.is_empty() {
                vec![cut.at]
            } else {
                given.points
            };
            for p in at {
                let p = vec3(p);
                if !edges[0].contains(&p) && !edges[1].contains(&p) {
                    edges[flip as usize].push(p);
                }
            }
        }
        let first_reason = lost.first().map(|(_, why)| why.clone());
        for (code, why) in lost {
            self.lose(
                "dropped",
                name,
                format!("an edge of {name} is not cut: {why}"),
                code,
            );
        }
        let mut made = 0;
        for (flip, edges) in edges.into_iter().enumerate() {
            if edges.is_empty() {
                continue;
            }
            made += 1;
            let name = if made == 1 {
                name.to_string()
            } else {
                format!("{name}_{made}")
            };
            self.out.steps.push(Step::Chamfer(Chamfer {
                name,
                edges,
                distance: distance.clone(),
                distance2: distance2.as_ref().map(|(n, _)| n.clone()),
                angle: angle.as_ref().map(|(n, _)| n.clone()),
                flip: flip == 1,
            }));
        }
        if made == 0 {
            return Err(match first_reason {
                Some(why) => format!("none of its edges could be located ({why})"),
                None => "none of its edges could be located".into(),
            });
        }
        self.built.push((number, Built::new(name, Kind::Chamfer)));
        Ok(())
    }

    /// A rectangular or circular pattern (FORMAT.md "Patterns", MAPPING.md "Patterns").
    fn pattern(
        &mut self,
        number: u32,
        circular: bool,
        features: &[u32],
        head: &[u32],
        tail: &[u32],
        name: &str,
    ) -> R<()> {
        let m = self.m;
        if features.is_empty() {
            return Err("it repeats no feature (a pattern of a whole solid)".into());
        }
        let mut sources = Vec::new();
        let mut aside = Vec::new();
        for &f in features {
            match self.made.get(&f) {
                Some(names) if !names.is_empty() => sources.extend(names.iter().cloned()),
                // a source that makes no geometry leaves nothing to repeat (MAPPING.md *Mirror*)
                _ if self.no_geometry(f).is_some() => aside.push(f),
                _ => {
                    let other = self.name_of(f, "feature ");
                    return Err(format!("it repeats {other}, which is not carried over"));
                }
            }
        }
        if sources.is_empty() {
            let other = self.name_of(features[0], "feature ");
            return Err(format!("it repeats {other}, which is not carried over"));
        }
        for f in aside {
            let (other, why) = (self.name_of(f, "feature "), self.no_geometry(f));
            self.out.losses.push(source_left_out(
                name,
                &other,
                why.as_deref(),
                "pattern-source",
            ));
        }
        // copies the pattern leaves out: SolidCraft's patterns make every copy
        let left_out = head
            .iter()
            .find_map(|&r| match &m.get_as(r, n::LEFT_OUT_COPIES)?.body {
                Body::LeftOutCopies { copies } if !copies.is_empty() => Some(copies.clone()),
                _ => None,
            });
        if let Some(copies) = left_out {
            let places: Vec<String> = copies
                .iter()
                .take(6)
                .map(|&(second, first)| {
                    if circular {
                        format!("{second}")
                    } else {
                        format!("{first} along the first direction and {second} along the second")
                    }
                })
                .collect();
            self.lose(
                "degraded",
                name,
                format!(
                    "{name} leaves out {} of its copies in the part (the original counted as \
                     1: {}{}); SolidCraft's pattern cannot leave copies out and makes them \
                     all, so the body has more of them than the part",
                    copies.len(),
                    places.join("; "),
                    if copies.len() > places.len() {
                        "; ..."
                    } else {
                        ""
                    }
                ),
                "pattern-skipped",
            );
        }
        // a flag: `None` when the reference is empty
        let flag = |r: u32| match m.get_as(r, n::BOOLEAN).map(|x| &x.body) {
            Some(Body::Boolean { value }) => Ok(Some(*value)),
            None if r == 0 => Ok(None),
            _ => Err("one of its settings could not be read".to_string()),
        };
        // a count: the number, and the name of its parameter when that is a plain number;
        // else the number itself, and the name of the parameter it no longer follows
        let count = |r: u32| -> R<(u32, String, Option<String>)> {
            let Some(Body::IntParameter { value }) = m.get_as(r, n::INT_PARAMETER).map(|x| &x.body)
            else {
                return Err("its count could not be read".into());
            };
            let linked = m
                .of_type(&[n::INT_LINK])
                .find_map(|l| match l.body {
                    Body::IntLink { parameter, int } if int == r => Some(parameter),
                    _ => None,
                })
                .and_then(|p| self.parameter(p));
            let plain = linked.filter(|name| {
                self.out
                    .parameters
                    .iter()
                    .any(|p| p.name == *name && p.plain(&self.out.parameters))
            });
            Ok(match (plain, linked) {
                (Some(name), _) => (*value, name.to_string(), None),
                (None, other) => (*value, value.to_string(), other.map(String::from)),
            })
        };
        let mut unlinked: Vec<String> = Vec::new();
        let measure = |r: u32, quantity: Quantity, what: &str| -> R<(f64, String)> {
            let (Some(value), Some(name)) = (self.parameter_value(r), self.parameter(r)) else {
                return Err(format!("its {what} has no parameter"));
            };
            if !self
                .out
                .parameters
                .iter()
                .any(|p| p.name == name && p.quantity == quantity)
            {
                return Err(format!("the parameter of its {what} has another unit"));
            }
            Ok((value, name.to_string()))
        };
        let type_at = |i: usize| tail.get(i).and_then(|&r| m.type_of(r));
        let boxes: Vec<[V3; 2]> = features
            .iter()
            .filter_map(|&f| self.built(f).and_then(|b| b.bbox))
            .collect();
        let mut reach: Vec<V3> = Vec::new();
        let kind = if circular {
            let Some(k) = (0..tail.len()).find(|&i| {
                type_at(i) == Some(n::INT_PARAMETER)
                    && type_at(i + 1) == Some(n::PARAMETER)
                    && type_at(i + 2) == Some(n::AXIS)
            }) else {
                return Err("its count, angle and axis were not found".into());
            };
            let (copies, count, loose) = count(tail[k])?;
            unlinked.extend(loose);
            let (signed, angle) = measure(tail[k + 1], Quantity::Angle, "angle")?;
            let Some(Body::Axis { origin, direction }) = m.get(tail[k + 2]).map(|r| &r.body) else {
                return Err("its axis could not be read".into());
            };
            let (origin, direction) = (mul(*origin, 10.0), unit(*direction)?);
            let Some(incremental) = flag(head.get(3).copied().unwrap_or(0))? else {
                return Err("whether its angle is the whole angle is not stored".into());
            };
            let mut flags = tail[k + 4..].iter().map(|&r| flag(r));
            let reversed = flags.next().transpose()?.flatten().unwrap_or(false);
            for other in flags {
                if other? == Some(true) {
                    return Err("it has a setting that is not understood".into());
                }
            }
            if copies < 1 || signed == 0.0 {
                return Err(format!(
                    "its count {copies} or angle {signed} is not positive"
                ));
            }
            // a negative angle turns the other way, in the file and in SolidCraft
            let value = signed.abs();
            // the turn from one copy to the next, and the angle SolidCraft is given
            let whole = (value - TAU).abs() < 1e-9;
            let (step, angle) = if incremental {
                let total = value * (f64::from(copies) - 1.0);
                if (value * f64::from(copies) - TAU).abs() < 1e-9 {
                    (value, None)
                } else if total < TAU - 1e-9 {
                    (value, Some(format!("{angle} * ({count} - 1)")))
                } else {
                    return Err("its copies go round more than once".into());
                }
            } else if whole {
                (TAU / f64::from(copies), Some(angle))
            } else if value < TAU {
                (value / (f64::from(copies) - 1.0).max(1.0), Some(angle))
            } else {
                return Err(format!("its angle {value} is more than a full turn"));
            };
            let reversed = reversed && !(whole && !incremental) && angle.is_some();
            let sign = if reversed != (signed < 0.0) {
                -1.0
            } else {
                1.0
            };
            for b in &boxes {
                for corner in corners(b) {
                    let r = sub(corner, origin);
                    let along = mul(direction, dot(r, direction));
                    let (u, v) = (sub(r, along), cross(direction, sub(r, along)));
                    for i in 1..copies.min(720) {
                        let t = sign * step * f64::from(i);
                        reach.push(add(
                            origin,
                            add(along, add(mul(u, t.cos()), mul(v, t.sin()))),
                        ));
                    }
                }
            }
            PatternKind::Circular {
                origin: vec3(origin),
                direction: vec3(direction),
                count,
                angle,
                reversed,
            }
        } else {
            let Some(k) = (0..tail.len()).find(|&i| {
                type_at(i) == Some(n::INT_PARAMETER) && type_at(i + 2) == Some(n::PARAMETER)
            }) else {
                return Err("its counts and spacings were not found".into());
            };
            if tail.len() < k + 6 {
                return Err("it is shorter than a pattern".into());
            }
            let mut rows = Vec::new();
            let mut offsets = vec![[0.0; 3]];
            for d in 0..2 {
                if tail[k + d] == 0 {
                    continue;
                }
                let (copies, count, loose) = count(tail[k + d])?;
                unlinked.extend(loose);
                let (value, spacing) = measure(tail[k + 2 + d], Quantity::Length, "spacing")?;
                let at = tail[k + 4 + d];
                let vector = match m.get(at).map(|r| &r.body) {
                    Some(Body::EdgeDirection { reversed, vector }) => match flag(*reversed)? {
                        Some(true) => mul(*vector, -1.0),
                        _ => *vector,
                    },
                    _ => match m.direction(at) {
                        Some(vector) => vector,
                        None => {
                            return Err(format!(
                                "its direction is of a kind that is not read ({})",
                                m.type_of(at).unwrap_or("none")
                            ))
                        }
                    },
                };
                let direction = unit(vector)?;
                let mut flags = (0..)
                    .map_while(|j| tail.get(k + 6 + 2 * j + d))
                    .map(|&r| flag(r));
                let extent = flags.next().transpose()?.flatten().unwrap_or(false);
                for other in flags {
                    if other? == Some(true) {
                        return Err("it has a setting that is not understood".into());
                    }
                }
                if copies < 1 || value <= 0.0 {
                    return Err(format!(
                        "its count {copies} or spacing {value} is not positive"
                    ));
                }
                // the parameter is the whole length of the row: divide it among the gaps
                let (step, spacing) = if extent && copies > 1 {
                    (
                        value / (f64::from(copies) - 1.0),
                        format!("{spacing} / ({count} - 1)"),
                    )
                } else {
                    (value, spacing)
                };
                let far = mul(direction, 10.0 * step * (f64::from(copies) - 1.0));
                offsets = offsets.iter().flat_map(|&o| [o, add(o, far)]).collect();
                rows.push(PatternRow {
                    direction: vec3(direction),
                    count,
                    spacing,
                });
            }
            for b in &boxes {
                for corner in corners(b) {
                    reach.extend(offsets.iter().map(|&o| add(corner, o)));
                }
            }
            let mut rows = rows.into_iter();
            let Some(first) = rows.next() else {
                return Err("it has no direction".into());
            };
            PatternKind::Rectangular {
                first,
                second: rows.next(),
            }
        };
        self.copies_join(&sources);
        self.copies_named(name, &sources);
        self.out.steps.push(Step::Pattern(Pattern {
            name: name.to_string(),
            features: sources,
            kind,
        }));
        self.built.push((number, Built::new(name, Kind::Pattern)));
        for parameter in unlinked {
            self.lose(
                "degraded",
                name,
                format!("a count of {name} is written as a number; it no longer follows parameter {parameter}"),
                "pattern-count",
            );
        }
        for p in reach {
            self.grow(p);
        }
        Ok(())
    }

    fn mirror(&mut self, number: u32, features: &[u32], plane: u32, name: &str) -> R<()> {
        let mut sources = Vec::new();
        for &f in features {
            match self.built(f).map(|b| b.name.clone()) {
                None => {
                    let other = self.name_of(f, "feature ");
                    let why = self.no_geometry(f);
                    self.out.losses.push(source_left_out(
                        name,
                        &other,
                        why.as_deref(),
                        "mirror-source",
                    ));
                }
                Some(source) => {
                    sources.push(source);
                    sources.extend(self.built(f).map(|b| b.more.clone()).unwrap_or_default());
                }
            }
        }
        if sources.is_empty() {
            return Err("none of the features it mirrors is carried over".into());
        }
        let Some(Body::Plane {
            origin,
            dir_u,
            dir_v,
        }) = self.m.get_as(plane, n::PLANE).map(|r| &r.body)
        else {
            return Err("its mirror plane could not be read".into());
        };
        let normal = unit(cross(*dir_u, *dir_v))?;
        let origin = mul(*origin, 10.0);
        let mut named = None;
        if dot(origin, normal).abs() < 1e-9 {
            for (key, axis) in [
                ("XY", [0.0, 0.0, 1.0]),
                ("XZ", [0.0, 1.0, 0.0]),
                ("YZ", [1.0, 0.0, 0.0]),
            ] {
                if (dot(normal, axis).abs() - 1.0).abs() < 1e-9 {
                    named = Some(MirrorPlane::Origin(key));
                }
            }
        }
        let plane = named.unwrap_or(MirrorPlane::Free {
            origin: vec3(origin),
            normal: vec3(normal),
        });
        self.copies_join(&sources);
        self.copies_named(name, &sources);
        self.out.steps.push(Step::Mirror(Mirror {
            name: name.to_string(),
            features: sources,
            plane,
        }));
        self.built.push((number, Built::new(name, Kind::Mirror)));
        // the body now reaches as far on the other side
        for corner in self.body_corners() {
            self.grow(sub(
                corner,
                mul(normal, 2.0 * dot(sub(corner, origin), normal)),
            ));
        }
        Ok(())
    }

    /// Where a hole drills: the normal of its plane, its centres (mm) and, when they are sketch
    /// points, the sketch's name and their ids. Converts that sketch if needed.
    #[allow(clippy::type_complexity)]
    fn hole_centres(
        &mut self,
        properties: &[u32],
    ) -> R<(
        V3,
        Vec<V3>,
        Option<(String, Vec<String>)>,
        Option<(usize, Vec<V2>)>,
    )> {
        let m = self.m;
        let at = |i: usize| properties.get(i).copied().unwrap_or(0);
        // the centres: sketch points, or the origin of the hole's own frame
        let Some(Body::Transform { matrix: t }) =
            self.prop(properties, 8, n::TRANSFORM).map(|r| &r.body)
        else {
            return Err("its placement could not be read".into());
        };
        let col = |j: usize| [t[0][j], t[1][j], t[2][j]];
        let mut normal = unit(col(2))?;
        let mut centres: Vec<V3> = vec![mul(col(3), 10.0)];
        let mut points = None;
        let mut flats = None;
        if at(7) != 0 {
            let Some(Body::HoleCentres { points: list }) =
                self.prop(properties, 7, n::HOLE_CENTRES).map(|r| &r.body)
            else {
                return Err("its centre points could not be read".into());
            };
            let mut sketch = 0;
            for &p in list {
                match m.get(p).map(|r| &r.body) {
                    Some(Body::Point { sketch: s, .. }) if sketch == 0 || sketch == *s => {
                        sketch = *s
                    }
                    _ => return Err("one of its centres is not a point of its sketch".into()),
                }
            }
            if list.is_empty() {
                return Err("it has no centre point".into());
            }
            let slot = self.need_sketch(sketch)?;
            let st = &self.sketches[slot];
            let frame = st.frame();
            normal = frame.normal;
            centres.clear();
            let mut ids = Vec::new();
            let mut seen = Vec::new();
            for &p in list {
                let (Some(id), Some(at)) = (st.ids.get(&p), self.point(p)) else {
                    return Err(format!(
                        "one of its centre points was not carried over with sketch {}",
                        st.name
                    ));
                };
                if !ids.contains(id) {
                    ids.push(id.clone());
                    centres.push(frame.world(at.x * 10.0, at.y * 10.0, 0.0));
                    seen.push(st.at(at.x, at.y));
                }
            }
            points = Some((st.name.clone(), ids));
            flats = Some((slot, seen));
        } else if m.type_of(at(21)) != Some(n::HOLE_PLACEMENT) {
            return Err("it has neither centre points nor a placement".into());
        }
        Ok((normal, centres, points, flats))
    }

    /// What lies behind the plane of a hole at each of its `centres`, on the bodies the file
    /// had just before the hole feature `number` ([`crate::drill`]); `None` when that is not
    /// known: an earlier feature was lost (the body built here is not the file's) or the
    /// bodies before the hole cannot be read from the history kept with the stored solid.
    fn hole_starts(
        &self,
        number: u32,
        centres: &[V3],
        direction: V3,
        radius: f64,
    ) -> Option<Vec<Start>> {
        if self.unfaithful {
            return None;
        }
        let index = self.m.get(number).and_then(|r| r.index)?;
        let around = (self.around)(index).ok()?;
        if !around.left_out.is_empty() || around.before.is_empty() {
            return None;
        }
        let bodies = Bodies::of(&around.before);
        Some(
            centres
                .iter()
                .map(|&c| bodies.start(c, direction, radius))
                .collect(),
        )
    }

    /// A plain hole as a cut of circles drawn into its sketch about its centres, when the
    /// sketch can take them: it holds no curve that bounds a region (a circle would divide
    /// the regions an earlier feature picked), and the new circles neither touch each other
    /// nor the circles of an earlier hole made this way. Returns the profile points.
    fn hole_circles(
        &mut self,
        slot: usize,
        ids: &[String],
        flats: &[V2],
        diameter: &str,
        radius: f64,
    ) -> Option<Vec<V2>> {
        let st = &self.sketches[slot];
        if !st.shapes.is_empty() {
            return None;
        }
        let name = st.name.clone();
        let apart =
            |a: V2, ra: f64, b: V2, rb: f64| (a[0] - b[0]).hypot(a[1] - b[1]) > ra + rb + 1e-6;
        let earlier = self.hole_cuts.get(&name).cloned().unwrap_or_default();
        for (i, &c) in flats.iter().enumerate() {
            if earlier.iter().any(|&(o, r)| !apart(c, radius, o, r))
                || flats[..i].iter().any(|&o| !apart(c, radius, o, radius))
            {
                return None;
            }
        }
        let items = self.out.steps.iter_mut().find_map(|s| match s {
            Step::Sketch(s) if s.name == name => Some(&mut s.items),
            _ => None,
        })?;
        let mut count = items
            .iter()
            .filter(|i| matches!(i, Item::Circle { .. } | Item::ProjectedCircle { .. }))
            .count();
        for (id, &at) in ids.iter().zip(flats) {
            count += 1;
            let circle = format!("c{count}");
            items.push(Item::Circle {
                id: circle.clone(),
                center: Place::Id(id.clone()),
                center_at: at,
                radius: num(radius),
                construction: false,
            });
            items.push(Item::Constraint(Constraint::Dimension {
                entities: vec![circle],
                measure: Some(Measure::Diameter),
                parameter: diameter.to_string(),
                value: radius * 2.0,
            }));
        }
        self.hole_cuts
            .entry(name)
            .or_default()
            .extend(flats.iter().map(|&c| (c, radius)));
        Some(flats.to_vec())
    }

    /// Docs: FORMAT.md "Hole", MAPPING.md "Hole".
    fn hole(&mut self, number: u32, properties: &[u32], name: &str) -> R<()> {
        let m = self.m;
        let placed = self.hole_centres(properties)?;
        let at = |i: usize| properties.get(i).copied().unwrap_or(0);
        let enum_value = |i: usize, t: &str| match self.prop(properties, i, t).map(|r| &r.body) {
            Some(Body::Enum { value }) => Some(*value),
            _ => None,
        };
        let flag = |i: usize| {
            matches!(
                self.prop(properties, i, n::BOOLEAN).map(|r| &r.body),
                Some(Body::Boolean { value: true })
            )
        };
        let parameter = |i: usize, what: &str| {
            self.parameter(at(i))
                .map(String::from)
                .ok_or_else(|| format!("its {what} has no parameter"))
        };
        let value = |i: usize| self.parameter_value(at(i)).unwrap_or(0.0);

        if flag(27) {
            return Err(
                "its start is extended back through the material in front of it, which \
                 SolidCraft's hole does not do"
                    .into(),
            );
        }
        if flag(26) || at(22) != 0 || at(23) != 0 {
            return Err("it has a setting (property 22, 23 or 26) that is not understood".into());
        }
        let diameter = parameter(1, "diameter")?;
        if value(1) <= 0.0 {
            return Err("its diameter is not positive".into());
        }
        let form = match enum_value(0, n::HOLE_KIND) {
            Some(0) => HoleForm::Plain,
            Some(1) => HoleForm::Countersink {
                diameter: parameter(3, "countersink diameter")?,
                angle: parameter(5, "countersink angle")?,
            },
            Some(2) => HoleForm::Counterbore {
                diameter: parameter(3, "counterbore diameter")?,
                depth: parameter(4, "counterbore depth")?,
            },
            Some(3) => return Err("it is a spotface hole, which SolidCraft's hole has not".into()),
            other => {
                return Err(format!(
                    "its kind ({}) is not understood",
                    other.map_or("unknown".to_string(), |v| v.to_string())
                ))
            }
        };

        let (normal, centres, points, flats) = placed;
        let along = flag(17);
        let direction = if along { normal } else { mul(normal, -1.0) };
        // the radius of the hole and of its counterbore, mm
        let (bore, wide) = (value(1) * 5.0, value(3) * 5.0);
        let start = centres[0];

        let blind = |i: usize| {
            let tip = value(i);
            (tip > 1e-9 && tip < std::f64::consts::PI - 1e-9).then(|| parameter(i, "drill point"))
        };
        let (end, tip_angle) = match enum_value(9, n::EXTENT) {
            Some(5) => (HoleEnd::Through, None),
            Some(1) => {
                if value(2) <= 0.0 {
                    return Err("its depth is not positive".into());
                }
                (
                    HoleEnd::Depth(parameter(2, "depth")?),
                    blind(6).transpose()?,
                )
            }
            Some(7) => {
                let Some(Body::Plane {
                    origin,
                    dir_u,
                    dir_v,
                }) = self.prop(properties, 13, n::PLANE).map(|r| &r.body)
                else {
                    return Err(if m.type_of(at(14)) == Some(n::HOLE_END_FACE) {
                        "it ends at a face, which is not read yet".into()
                    } else {
                        "the plane it ends at could not be read".into()
                    });
                };
                let across = unit(cross(*dir_u, *dir_v))?;
                let depth = dot(sub(mul(*origin, 10.0), start), direction);
                if dot(across, direction).abs() < 1.0 - 1e-9 || depth < 1e-6 {
                    return Err(
                        "the plane it ends at does not lie across its axis in front of it".into(),
                    );
                }
                (
                    HoleEnd::To(vec3(add(start, mul(direction, depth)))),
                    blind(6).transpose()?,
                )
            }
            other => {
                return Err(format!(
                    "its extent (kind {}) is not supported",
                    other.map_or("unknown".to_string(), |v| v.to_string())
                ))
            }
        };

        // where the body lies along the hole, from the plane it starts in
        let reach: Vec<f64> = self
            .body_corners()
            .into_iter()
            .map(|c| dot(sub(c, start), direction))
            .collect();
        if reach.is_empty() {
            return Err("there is no body to drill".into());
        }
        let near_end = reach.iter().copied().fold(f64::INFINITY, f64::min);
        let far_end = reach.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if far_end < 1e-6 {
            return Err("it runs away from the body".into());
        }
        // Inventor drills from the plane of the centres, SolidCraft from where the axis
        // enters the body: another hole when a centre is in the air (MAPPING.md "Hole")
        let plain = form == HoleForm::Plain && tip_angle.is_none();
        let starts = match &points {
            Some(_) => self.hole_starts(number, &centres, direction, bore),
            None => None,
        };
        let off = near_end > 1e-6 && end != HoleEnd::Through;
        // how far above the body the first centre that is drilled otherwise lies
        let other = starts.as_ref().and_then(|starts| {
            starts.iter().find_map(|s| match *s {
                Start::Air {
                    enters: Some(gap),
                    beside,
                } if !plain || beside || matches!(end, HoleEnd::Depth(_)) => Some(gap),
                _ => None,
            })
        });
        if off || other.is_some() {
            let above = match other {
                Some(gap) => format!("{} mm above the body", text(gap)),
                None => "off the body".to_string(),
            };
            let cut = match (&points, &flats, &end) {
                (Some((sketch, ids)), Some((slot, at)), HoleEnd::Through | HoleEnd::Depth(_))
                    if plain =>
                {
                    self.hole_circles(*slot, ids, at, &diameter, bore)
                        .map(|profiles| (sketch.clone(), profiles, self.sketches[*slot].flip))
                }
                _ => None,
            };
            if let Some((sketch, profiles, flip)) = cut {
                self.out.steps.push(Step::Extrude(Extrude {
                    name: name.to_string(),
                    sketch,
                    profiles,
                    operation: Operation::Cut,
                    direction: if along != flip {
                        Direction::Positive
                    } else {
                        Direction::Negative
                    },
                    distance: match &end {
                        HoleEnd::Depth(depth) => Some(depth.clone()),
                        _ => None,
                    },
                    distance2: None,
                    to: None,
                    from: None,
                    taper: None,
                }));
                self.lose(
                    "degraded",
                    name,
                    format!(
                        "{name} is drilled from the plane of its sketch, which lies {above} at \
                         a centre; SolidCraft's hole starts where it enters the body, so \
                         {name} is a cut of circles of its diameter in that sketch: the same \
                         body, not a hole feature"
                    ),
                    "hole-as-cut",
                );
                if let Some(thread) = self.threads.get(&number).cloned() {
                    self.lose(
                        "degraded",
                        name,
                        format!(
                            "the thread {thread} of {name} is not carried over; the hole keeps \
                             its drilled diameter"
                        ),
                        "hole-thread",
                    );
                }
                self.built.push((number, Built::new(name, Kind::Hole)));
                return Ok(());
            }
            if off {
                return Err(
                    "it starts off the body: SolidCraft measures a hole's depth from the \
                     body's surface, Inventor from the plane of the hole"
                        .into(),
                );
            }
            self.lose(
                "degraded",
                name,
                format!(
                    "{name} is drilled from the plane of its sketch, which lies {above} at a \
                     centre; SolidCraft's hole starts where it enters the body: its depths \
                     count from there and what stands beside it above that face stays, so the \
                     body is not the file's"
                ),
                "hole-start",
            );
        }

        // the cylinders SolidCraft will make, for a chamfer on their rims; not those of a
        // countersunk hole or one with a drill point, which SolidCraft builds another way
        let radii = match form {
            HoleForm::Plain if tip_angle.is_none() => vec![bore],
            HoleForm::Counterbore { .. } if tip_angle.is_none() => vec![bore, wide],
            _ => Vec::new(),
        };
        let known = if points.is_none() { 1 } else { centres.len() };
        for &centre in &centres[..known] {
            for &radius in &radii {
                self.hole_walls.push((centre, direction, radius));
            }
        }
        let make = |name: String, points: Option<(String, Vec<String>)>, single: bool, at: V3| {
            Step::Hole(Hole {
                name,
                points,
                single,
                position: vec3(at),
                direction: vec3(direction),
                diameter: diameter.clone(),
                end: end.clone(),
                tip_angle: tip_angle.clone(),
                form: form.clone(),
            })
        };
        let mut b = Built::new(name, Kind::Hole);
        match points {
            None => {
                self.lose(
                    "degraded",
                    name,
                    format!(
                        "{name} was placed by other geometry of the part (distances from edges, \
                         a round edge or a point); it is now fixed where it was"
                    ),
                    "hole-placement",
                );
                self.out
                    .steps
                    .push(make(name.to_string(), None, false, start));
            }
            Some((sketch, ids)) if ids.len() == 1 => {
                self.out
                    .steps
                    .push(make(name.to_string(), Some((sketch, ids)), true, start));
            }
            // all of the body lies in front of the plane: SolidCraft drills every point into it
            Some(points) if near_end > -1e-6 => {
                self.out
                    .steps
                    .push(make(name.to_string(), Some(points), false, start));
            }
            // material on both sides: one hole for each point, each with its direction
            Some((sketch, ids)) => {
                for (i, (id, at)) in ids.into_iter().zip(centres).enumerate() {
                    let part = if i == 0 {
                        name.to_string()
                    } else {
                        format!("{name}_{}", i + 1)
                    };
                    if i > 0 {
                        b.more.push(part.clone());
                    }
                    self.out
                        .steps
                        .push(make(part, Some((sketch.clone(), vec![id])), true, at));
                }
            }
        }
        if matches!(end, HoleEnd::To(_)) {
            self.lose(
                "degraded",
                name,
                format!(
                    "{name} ends at a plane of the part; it now ends at a fixed point of that plane"
                ),
                "hole-extent",
            );
        }
        if let Some(thread) = self.threads.get(&number).cloned() {
            self.lose(
                "degraded",
                name,
                format!(
                    "the thread {thread} of {name} is not carried over; the hole keeps its \
                     drilled diameter"
                ),
                "hole-thread",
            );
        }
        self.built.push((number, b));
        Ok(())
    }

    // driver ------------------------------------------------------------------------------------
    pub(crate) fn run(mut self) -> Output {
        self.parameters();
        self.features();
        let sketches: Vec<u32> = self.m.of_type(&[n::SKETCH]).map(|r| r.number).collect();
        for number in sketches {
            let _ = self.need_sketch(number);
        }
        let late = std::mem::take(&mut self.sketches_3d);
        self.out.steps.extend(late.into_iter().map(Step::Sketch));
        self.out
    }
}

/// A value like `1.5 mm` in mm.
fn mm_value(text: &str) -> Option<f64> {
    text.trim()
        .strip_suffix("mm")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
}

/// Whether a flat sheet base lies on the side of its sketch plane that `flip` is false for,
/// from where the stored solid lies across the plane (`lo` to `hi`, mm, along the plane's
/// normal): `Some(false)` when the thickness lies above the plane, `Some(true)` when below it.
/// `None` when the solid is no flat sheet on the plane: a thickness that is not the sheet's,
/// or a sheet off the plane.
fn sheet_side(lo: f64, hi: f64, thickness: f64) -> Option<bool> {
    let tol: f64 = 0.02;
    if ((hi - lo) - thickness).abs() >= tol.max(thickness * 0.01) {
        None
    } else if lo.abs() < tol {
        Some(false)
    } else if hi.abs() < tol {
        Some(true)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_solidcraft_keeps_for_itself_are_not_parameter_names() {
        for name in ["pi", "PI", "sin", "mm", "in", "log10"] {
            assert!(!valid_name(name), "{name}");
        }
        for name in ["Pi", "e", "Width", "d0", "MM", "p_pi"] {
            assert!(valid_name(name), "{name}");
        }
    }

    #[test]
    fn outer_loops_that_touch_are_one_piece() {
        let square = |x: f64| vec![[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]];
        assert!(super::connected(&[square(0.0)]));
        // sharing an edge, overlapping
        assert!(super::connected(&[square(0.0), square(10.0)]));
        assert!(super::connected(&[square(0.0), square(5.0), square(12.0)]));
        // apart, or meeting at a corner only: SolidCraft makes two bodies of them
        assert!(!super::connected(&[square(0.0), square(10.5)]));
        let corner = vec![[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]];
        assert!(!super::connected(&[square(0.0), corner]));
        assert!(!super::connected(&[]));
    }

    #[test]
    fn a_source_that_makes_no_geometry_is_no_lost_feature() {
        let lost = source_left_out("Mirror1", "Extrusion3", None, "mirror-source");
        assert_eq!((lost.severity, lost.code), ("dropped", "mirror-source"));
        assert_eq!(
            lost.message,
            "Mirror1 does not mirror Extrusion3, which is not carried over"
        );
        let aside = source_left_out(
            "Mirror2",
            "Work Plane1",
            Some("it is a work feature and makes no geometry"),
            "mirror-source",
        );
        assert_eq!(
            (aside.severity, aside.subject.as_str()),
            ("degraded", "Mirror2")
        );
        assert!(
            aside.message.contains("Work Plane1") && aside.message.contains("it is a work feature"),
            "{}",
            aside.message
        );
        let pattern = source_left_out(
            "Rectangular Pattern3",
            "Thread1",
            Some(SUPPRESSED),
            "pattern-source",
        );
        assert_eq!(
            (pattern.severity, pattern.code),
            ("degraded", "pattern-source")
        );
        assert!(
            pattern.message.contains("does not repeat Thread1"),
            "{}",
            pattern.message
        );
        // the plugin's rule: only the lost source makes the mirror a lost feature
        let none: [FeatureNote; 0] = [];
        assert_eq!(
            crate::oracle::lost_features(&none, [&lost, &aside, &pattern]),
            ["Mirror1"]
        );
        assert!(crate::oracle::lost_that_count(&none, [&aside, &pattern]).is_empty());
    }

    #[test]
    fn sheet_loss_codes_have_titles() {
        for code in ["sheet-base", "sheet-k-factor"] {
            let loss = Loss {
                severity: "degraded",
                subject: "Plate1".into(),
                message: "note".into(),
                code,
            };
            assert!(!loss.title().is_empty(), "{code}");
        }
    }

    /// Runs `check` on a converter over an empty model.
    fn with_converter(check: impl FnOnce(&mut Converter)) {
        with_nodes(&[], check);
    }

    /// As [`with_converter`], on a model of nodes that have a type and no data.
    fn with_nodes(types: &[&str], check: impl FnOnce(&mut Converter)) {
        let raw: Vec<crate::container::RawNode> = types
            .iter()
            .enumerate()
            .map(|(i, t)| crate::container::RawNode {
                number: i as u32 + 1,
                type_id: t.to_string(),
                data: Vec::new(),
            })
            .collect();
        let layout = crate::layouts::Layout::for_year(2024);
        let model = Model::new(&raw, &layout);
        let as_made = |_: u32| -> Result<Solid, String> { Err("none".into()) };
        let before_shell = |_: u32| -> Result<Vec<Solid>, String> { Err("none".into()) };
        let given_edges = |_: u32| -> Result<Vec<GivenEdge>, String> { Err("none".into()) };
        let edges_then = |_: Option<u32>| -> Result<Vec<IdEdge>, String> { Err("none".into()) };
        let around = |_: u32| -> Result<Around, String> { Err("none".into()) };
        let inert = HashSet::new();
        let mut c = Converter::new(
            &model,
            None,
            &as_made,
            &before_shell,
            &given_edges,
            &edges_then,
            &around,
            &[],
            &[],
            &inert,
        );
        check(&mut c);
    }

    fn length(name: &str, expression: &str) -> Parameter {
        Parameter {
            name: name.into(),
            expression: expression.into(),
            quantity: Quantity::Length,
            literal: true,
        }
    }

    #[test]
    fn the_sheet_rule_takes_the_styles_own_parameters_only() {
        with_converter(|c| {
            // a sketch dimension called radius, and a thickness of something else
            c.out.parameters.push(length("radius", "12 mm"));
            c.out.parameters.push(length("plate_thickness", "9 mm"));
            c.out.parameters.push(length("d4", "5 mm"));
            let none = c.sheet_rule_sizes();
            assert!(none.thickness.is_none() && none.bend_radius.is_none());
            c.out.parameters.push(length("Thickness", "2 mm"));
            c.out.parameters.push(length("BendRadius", "3 mm"));
            let sizes = c.sheet_rule_sizes();
            assert_eq!(sizes.thickness.as_deref(), Some("2 mm"));
            assert_eq!(sizes.bend_radius.as_deref(), Some("3 mm"));
        });
    }

    #[test]
    fn a_missing_bend_radius_is_not_the_thickness() {
        with_converter(|c| {
            c.out.parameters.push(length("Thickness", "2 mm"));
            let sizes = c.sheet_rule_sizes();
            assert_eq!(sizes.thickness.as_deref(), Some("2 mm"));
            assert!(sizes.bend_radius.is_none());
        });
    }

    #[test]
    fn only_the_first_sheet_base_is_carried_over_as_a_living_base() {
        with_converter(|c| {
            c.tree.insert(1, (n::CLASS_SHEET_PLATE.to_string(), Vec::new()));
            c.tree.insert(2, (n::CLASS_SHEET_PLATE.to_string(), Vec::new()));
            // Face 3 owns Plate 4, an entry of it
            c.tree
                .insert(3, (n::CLASS_SHEET_FACE.to_string(), vec![4]));
            c.tree.insert(4, (n::CLASS_SHEET_PLATE.to_string(), Vec::new()));
            let steps = c.out.steps.len();
            // a Plate that is an entry of a Face is no base of its own
            let why = c.sheet(4, "Plate1_2").unwrap_err();
            assert!(why.contains("entry of a Face"), "{why}");
            c.sheet_base = Some(1);
            // a Plate that is not of the first base is a lost feature, nothing written
            let why = c.sheet(2, "Plate2").unwrap_err();
            assert!(why.contains("second sheet-metal base"), "{why}");
            assert_eq!(c.out.steps.len(), steps);
            assert!(c.out.losses.is_empty());
            assert!(c.out.living_base.is_none());
        });
    }

    #[test]
    fn a_face_or_a_flange_is_a_lost_feature_never_taken_as_in_the_body() {
        with_converter(|c| {
            c.tree
                .insert(1, (n::CLASS_SHEET_FACE.to_string(), Vec::new()));
            c.tree
                .insert(2, (n::CLASS_SHEET_FLANGE.to_string(), Vec::new()));
            c.tree
                .insert(3, (n::CLASS_SHEET_CONTOUR_FLANGE.to_string(), Vec::new()));
            c.grow([0.0, 0.0, 0.0]);
            c.grow([1.0, 1.0, 1.0]);
            let steps = c.out.steps.len();
            c.unfaithful = false;
            for (number, name) in [(1, "Face1"), (2, "Flange1"), (3, "Contour Flange1")] {
                let why = c.sheet(number, name).unwrap_err();
                assert!(why.contains("not a Plate"), "{why}");
            }
            assert_eq!(c.out.steps.len(), steps);
            assert!(c.out.losses.is_empty());
        });
    }

    /// Without a living base asked for, a sheet-metal feature is a feature of a kind that is
    /// not carried over, as before this crate read sheet metal at all.
    #[test]
    fn a_sheet_feature_is_a_lost_feature_unless_a_living_base_is_asked_for() {
        with_converter(|c| {
            c.tree.insert(1, (n::CLASS_SHEET_PLATE.to_string(), Vec::new()));
            let record = Record {
                number: 1,
                type_id: String::new(),
                index: None,
                body: Body::Feature {
                    properties: Vec::new(),
                },
            };
            assert!(c.kind_of(&record).is_none());
            c.living_sheet = true;
            assert!(matches!(c.kind_of(&record), Some(Kind::Sheet)));
        });
    }

    #[test]
    fn a_base_on_an_earlier_body_or_without_the_files_solid_is_a_lost_feature() {
        with_converter(|c| {
            c.tree
                .insert(1, (n::CLASS_SHEET_PLATE.to_string(), Vec::new()));
            // no sizes of the style: not carried over
            let why = c.sheet(1, "Plate1").unwrap_err();
            assert!(why.contains("bend radius"), "{why}");
            c.out.parameters.push(length("Thickness", "2 mm"));
            c.out.parameters.push(length("BendRadius", "3 mm"));
            // no solid of the file after it
            let why = c.sheet(1, "Plate1").unwrap_err();
            assert!(why.contains("could not be read"), "{why}");
            // an earlier feature made a body
            c.grow([0.0, 0.0, 0.0]);
            c.grow([1.0, 1.0, 1.0]);
            let why = c.sheet(1, "Plate1").unwrap_err();
            assert!(why.contains("features before it"), "{why}");
            assert!(c.out.steps.is_empty());
            assert!(c.sheet_base.is_none() && c.out.living_base.is_none());
        });
    }

    #[test]
    fn the_part_root_is_no_owner_of_a_sheet_group() {
        // node 1 is the root and holds every top-level entry: the base (2) and a later Plate (3)
        with_nodes(&[n::ROOT, n::FEATURE, n::FEATURE], |c| {
            c.tree.insert(1, (String::new(), vec![2, 3]));
            c.tree
                .insert(2, (n::CLASS_SHEET_PLATE.to_string(), Vec::new()));
            c.tree
                .insert(3, (n::CLASS_SHEET_PLATE.to_string(), Vec::new()));
            assert_eq!(c.sheet_group(3), vec![3]);
            c.sheet_base = Some(2);
            // a base of its own, not "an entry of the base already carried over"
            let why = c.sheet(3, "Plate2").unwrap_err();
            assert!(why.contains("second sheet-metal base"), "{why}");
        });
    }

    #[test]
    fn the_side_of_a_sheet_base_is_where_the_solid_lies_across_its_plane() {
        // the thickness above the plane, below it
        assert_eq!(sheet_side(0.0, 2.0, 2.0), Some(false));
        assert_eq!(sheet_side(-2.0, 0.0, 2.0), Some(true));
        // a solid that is not the sheet (thicker, folded), or a sheet off the plane
        assert_eq!(sheet_side(0.0, 9.0, 2.0), None);
        assert_eq!(sheet_side(1.0, 3.0, 2.0), None);
    }
}

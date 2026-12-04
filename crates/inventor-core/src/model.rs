//! The neutral model: what a part says, resolved and ordered, before any SolidCraft wording.
//! The converter fills it; each writer turns it into one output format.

use crate::container::Release;
use crate::geom::{Frame, V2, V3};
use crate::nodes::Health;

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub release: Release,
    /// How well the layout of this release is known (`verified`, `untested`, ...).
    pub layout: String,
    pub health: Health,
    pub counts: Counts,
    /// In an order in which each parameter comes after those its expression names.
    pub parameters: Vec<Parameter>,
    /// The parameters that hold a text, in the file's order.
    pub text_parameters: Vec<TextParameter>,
    /// Sketches and features in the order they are built.
    pub steps: Vec<Step>,
    /// Every feature the file has, in its order, carried over or not.
    pub features: Vec<FeatureNote>,
    pub losses: Vec<Loss>,
    /// Bounding box (mm) of the solid stored in the file.
    pub file_bbox: Option<[V3; 2]>,
    /// By the name of a step: the body it makes and the bodies it works on, where the file
    /// says so and it matters (a part whose features name more than one body).
    pub bodies: std::collections::BTreeMap<String, StepBodies>,
    /// The design's metadata from the file properties (`document.metadata`: SolidCraft's
    /// design properties and `com.autodesk.inventor`); empty when there is none.
    pub metadata: serde_json::Map<String, serde_json::Value>,
    /// The properties of the one component the part becomes, from the file properties, as
    /// `component.metadata.set` takes them (`part_number`, `description`, `revision`,
    /// `material`, `properties`: {name: text}); empty when there is none.
    pub component: serde_json::Map<String, serde_json::Value>,
    /// The part's Inventor appearance (`appearance`); none when it was not asked for.
    pub appearance: Option<crate::appearance::Found>,
    /// The part converted again with its first sheet-metal Plate carried over as a living
    /// base, when the file's solid and sketch allow one. This part has that Plate as a lost
    /// feature; the check gives the other only when it measures equal to the file's solid.
    pub living_sheet: Option<Box<LivingSheet>>,
}

/// The bodies of one step in a part of several bodies (MAPPING.md "Several bodies").
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StepBodies {
    /// The name of the body the step makes (a feature that makes a new body).
    pub makes: Option<String>,
    /// The names of the bodies the step cuts, joins to, intersects or drills, when they are
    /// not simply every body it reaches. Each is made by an earlier step with that name.
    pub works_on: Vec<String>,
}

/// Features of the part by kind, carried over or not.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Counts {
    pub extrude: usize,
    pub revolve: usize,
    pub fillet: usize,
    pub chamfer: usize,
    pub mirror: usize,
    pub hole: usize,
    pub pattern: usize,
    /// Features that bring in a finished body (imported or derived).
    pub import: usize,
    pub shell: usize,
    pub sweep: usize,
    pub loft: usize,
    pub split: usize,
    pub unsupported: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeatureNote {
    pub name: String,
    /// `extrude`, `revolve`, `fillet`, `chamfer`, `mirror`, `hole`, `pattern`, `import`, `shell`,
    /// `sweep`, `loft`, `sheet`, `other`, or `suppressed` for a feature the file has switched off
    /// (left out; the body is the same without it).
    pub kind: &'static str,
    /// Why it is not carried over; `None` when it is.
    pub lost: Option<String>,
    /// The `index` of its node in the design segment: the number by which the history kept
    /// with the stored solid names the feature. `None` when it could not be read.
    pub index: Option<u32>,
    /// For a feature that is not carried over: what the history kept with the stored solid
    /// says it did to the solids of the part (docs/inventor/MAPPING.md "A lost feature that left the
    /// solid as it was").
    pub solid: Option<SolidEffect>,
}

pub use crate::brep::SolidEffect;

/// Something that is not carried over exactly.
#[derive(Debug, Clone, PartialEq)]
pub struct Loss {
    /// `info`, `degraded` or `dropped`.
    pub severity: &'static str,
    pub subject: String,
    pub message: String,
    pub code: &'static str,
}

impl Loss {
    /// One line that says what this kind of loss is, the same for every item of its code.
    pub fn title(&self) -> &'static str {
        match self.code {
            "param-name" => "Parameter renamed",
            "appearance" => "Inventor appearance as the colour",
            "appearance-unknown" => "Inventor appearance without a colour",
            "param-formula" => "Parameter formula replaced by its value",
            "param-text" => "Text parameter not carried over",
            "sketch3d" => "3D sketch carried over without its constraints",
            "sketch-face" => "Sketch detached from its face",
            "sketch-entity" => "Sketch geometry not carried over",
            "sketch-error" => "Sketch not carried over",
            "projection" => "Projected geometry not carried over",
            "constraint-kind" => "Sketch constraint not carried over",
            "constraint-ref" => "Sketch constraint lost its geometry",
            "constraint-mismatch" => "Sketch constraint disagrees with the geometry",
            "constraint-refused" => "Sketch constraint refused by SolidCraft",
            "sketch-refused" => "Sketch refused by SolidCraft",
            "feature-refused" => "Feature refused by SolidCraft",
            "fillet-way" => "Fillet asked of SolidCraft another way",
            "feature-kind" => "Feature kind not carried over",
            "body-import" => "Body brought in whole, without its source",
            "sheet-base" => "Sheet metal built as a living base from its sketch",
            "sheet-k-factor" => "Sheet metal unfold factor not read from the file",
            "profile-sliver" => "Thin region left out of a profile",
            "pattern-count" => "Pattern count no longer follows its parameter",
            "feature-aside" => "Entry without effect on the body not carried over",
            "feature-error" => "Feature not carried over",
            "feature-departs" => "Feature builds another body than in the file",
            "feature-bodies" => "Feature works on every body it reaches",
            "pattern-skipped" => "Pattern makes copies the part leaves out",
            "extrude-extent" => "Extrusion extent replaced",
            "edge-name" | "edge-kind" => "Edge not found",
            "mirror-source" => "Mirror source not carried over",
            "pattern-source" => "Pattern source set aside",
            "suppressed" => "Suppressed feature left out",
            "hole-thread" => "Thread of a hole not carried over",
            "hole-placement" => "Hole detached from the geometry that placed it",
            "hole-extent" => "Hole detached from the plane it ends at",
            "hole-as-cut" => "Hole made as a cut",
            "hole-start" => "Hole starts on the body, not in its plane",
            "exact-body" => "Exact body instead of the feature history",
            "history-exact" => "Feature history equals the stored solid",
            "history-kept" => "Feature history kept although it does not match",
            "features-left-out" => "Features left out that did not change the solid",
            "history-import-only" => "Body brought in whole, no feature rebuilt",
            "history-unchecked" => "Feature history not checked against the stored solid",
            "no-solid" => "No solid body in the part",
            "property-type" => "File property of a kind that is not carried over",
            "property-text" => "File property text not read exactly",
            "property-too-large" => "File property too large for the design",
            "property-not-mapped" => "File property kept under its Inventor name only",
            "properties-unreadable" => "File properties that cannot be read",
            "properties-not-imported" => "File properties not imported",
            "property-not-found" => "iProperty not found for a mapped field",
            "mapping-file-used" => "iProperties mapped by the mapping file",
            "mapping-file-invalid" => "Mapping file not used",
            "component-name" => "Component named otherwise",
            "occurrence-suppressed" => "Suppressed occurrence not placed",
            "occurrence-mirrored" => "Mirrored occurrence not placed",
            "occurrence-no-placement" => "Occurrence without a placement",
            "occurrence-no-document" => "Occurrence without a document",
            "occurrence-unknown" => "Occurrence of an unknown document",
            "occurrence-other-document" => "Occurrence of another kind of document",
            "occurrence-pattern" => "Pattern of occurrences placed as plain occurrences",
            "occurrence-grounded-presumed" => "Occurrence grounded by a presumed flag",
            "part-no-solid" => "Part without a stored solid that can be carried over",
            "part-solid-refused" => "Part whose solid SolidCraft does not import",
            "part-over-budget" => "Part left out: the assembly is too large for the plugin",
            "part-as-surfaces" => "Part whose solid SolidCraft brings in as surfaces",
            "assembly-unchecked" => "Design not opened in SolidCraft before it was handed over",
            "assembly-checked" => "Design opened in SolidCraft before it was handed over",
            "assembly-empty" => "No part placed",
            "files-unread" => "Files SolidCraft did not give the plugin",
            "part-not-found" => "File not found",
            "part-not-reachable" => "File not reachable",
            "part-ambiguous" => "File of an ambiguous name",
            "document-inside" => "Document kept inside the assembly",
            "assembly-unread" => "Sub-assembly not read",
            "assembly-cycle" => "Sub-assembly that contains itself",
            "assembly-parts-as-solids" => "Parts placed as their stored solids",
            "design-over-open-limit" => "Design larger than SolidCraft opens by default",
            "assembly-part-histories" => "Parts with their feature history",
            "part-history-kept" => "Feature history kept although it does not match",
            "part-history-items" => "Items of the parts' own histories",
            "part-history-differs" => "Part as its stored solid: the history does not match",
            "part-history-lost-features" => "Part as its stored solid: a feature was lost",
            "part-history-combined" => {
                "Part as its stored solid: the history fails beside the other parts"
            }
            "part-history-over-budget" => {
                "Part as its stored solid: no time or memory left for its history"
            }
            "part-history-unchecked" => {
                "Part as its stored solid: the history could not be checked"
            }
            "part-history-bodies" => "Part as its stored solid: its features name bodies",
            "part-history-unread" => "Part as its stored solid: the history could not be read",
            "part-history-none" => "Part whose history is a body brought in whole",
            "part-history-cancelled" => "Part as its stored solid: the import was ended",
            "assembly-constraints" => "Constraints and joints of the assembly",
            "assembly-constraint-not-imported" => "Assembly constraint not imported",
            "assembly-constraints-nested" => {
                "Constraints and joints inside sub-assemblies not imported"
            }
            "assembly-constraint-not-satisfied" => {
                "Assembly constraint that does not hold in the file"
            }
            "assembly-constraint-suppressed" => "Suppressed assembly constraint",
            "assembly-constraint-refused" => "Assembly constraint SolidCraft does not make",
            "assembly-joint-limits" => "Joint written without its limits",
            "assembly-joint-value" => {
                "Joint written where its parts stand, not at its stored value"
            }
            "assembly-features" => "Features of the assembly that cannot be read",
            "assembly-feature-not-imported" => "Assembly feature not imported",
            "assembly-feature-as-solid" => "Assembly feature placed as the solid it made",
            "assembly-weld-as-solid" => "Weld placed as part of the weldment's bead solid",
            "weld-beads-not-placed" => "Weld beads of a weldment not placed",
            "assembly-reference-geometry" => "Work geometry and sketches of the assembly",
            "assembly-work-geometry" => {
                "Work geometry of the assembly as fixed construction geometry"
            }
            "sketches-hidden" => "Sketches hidden or shown as in Inventor",
            "assembly-properties" => "Assembly properties not imported",
            _ => "Not carried over",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantity {
    Length,
    Angle,
    Number,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub name: String,
    /// A value with its unit (`240 mm`, `33 deg`, `2`) or the name of another parameter.
    pub expression: String,
    pub quantity: Quantity,
    /// The expression is the parameter's own value, not a reference.
    pub literal: bool,
}

/// A parameter whose value is a text, not a number.
#[derive(Debug, Clone, PartialEq)]
pub struct TextParameter {
    pub name: String,
    pub text: String,
}

impl Parameter {
    /// Whether SolidCraft has it as a number without a unit: a plain number that is its own
    /// value or a formula (which comes to one: MAPPING.md "Parameters"), not the name of
    /// one of `all`, whose unit it would have.
    pub fn plain(&self, all: &[Parameter]) -> bool {
        self.quantity == Quantity::Number
            && (self.literal || !all.iter().any(|p| p.name == self.expression))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Sketch(Sketch),
    Extrude(Extrude),
    Revolve(Revolve),
    Fillet(Fillet),
    Chamfer(Chamfer),
    Mirror(Mirror),
    Hole(Hole),
    Pattern(Pattern),
    Import(Import),
    Shell(Shell),
    Sweep(Sweep),
    Loft(Loft),
    Split(Split),
    Remove(Remove),
    /// Sheet metal rule (thickness, bend radius) for the sheet steps after it.
    SheetRule(SheetRule),
    /// A living flat sheet base built from its sketch.
    SheetBase(SheetBase),
}

/// A sheet metal rule written before the sheet steps that use it.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetRule {
    pub name: String,
    /// Thickness with unit, e.g. `2 mm`.
    pub thickness: String,
    /// Inside bend radius with unit, e.g. `2 mm`.
    pub bend_radius: String,
}

/// A part converted with its first sheet-metal Plate carried over as a living flat base.
#[derive(Debug, Clone, PartialEq)]
pub struct LivingSheet {
    /// The Plate (its name in [`Part::features`]).
    pub base: String,
    /// The whole part converted that way, features after the base included.
    pub part: Part,
}

/// `sheet.flange` of the base type: a flat sheet from the regions of its sketch.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SheetBase {
    pub name: String,
    pub sketch: Option<String>,
    /// A point in each region of the sketch the base is made of.
    pub profiles: Vec<V2>,
    /// The thickness goes to the other side of the sketch plane.
    pub flip: bool,
}

/// A finished body that a feature brings into the part (an imported file, a body derived
/// from another part), as it was when it came in.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub name: String,
    /// Where the command script reads the body from, relative to the script: the program
    /// that runs the script writes `step` there first.
    pub file: String,
    /// The body as STEP text.
    pub step: String,
}

impl Part {
    /// The bodies the steps bring in whole, in their order.
    pub fn imports(&self) -> impl Iterator<Item = &Import> {
        self.steps.iter().filter_map(|s| match s {
            Step::Import(i) => Some(i),
            _ => None,
        })
    }

    /// Whether the body comes from imports alone: no feature that makes or shapes a body is
    /// rebuilt. Such a part equals its stored solid without any history being checked.
    pub fn import_only(&self) -> bool {
        self.imports().next().is_some()
            && self
                .steps
                .iter()
                .all(|s| matches!(s, Step::Import(_) | Step::Sketch(_)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SketchPlane {
    /// An origin plane: `XY`, `XZ` or `YZ`.
    Origin(&'static str),
    /// The body face through this point.
    Face(V3),
    /// A free plane given by the sketch frame.
    Free,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sketch {
    pub name: String,
    pub plane: SketchPlane,
    /// Origin and axes of the sketch coordinates used by its items, in the part.
    pub frame: Frame,
    pub items: Vec<Item>,
    /// The curves and points of a 3D sketch, in the part (mm). A sketch with any is a 3D
    /// sketch: it rests on the XY plane and has no items.
    pub wires: Vec<Wire>,
    /// Whether the file shows the sketch (`layouts::SKETCH_SHOWN`); none for a sketch the
    /// file does not hold as one.
    pub shown: Option<bool>,
}

/// A curve or a point of a 3D sketch, in the part (mm).
#[derive(Debug, Clone, PartialEq)]
pub enum Wire {
    Line { a: V3, b: V3 },
    /// From `start` through `through` to `end`, counter-clockwise about `normal`.
    Arc {
        start: V3,
        through: V3,
        end: V3,
        centre: V3,
        normal: V3,
        radius: f64,
    },
    Point(V3),
}

/// A position in a sketch: an existing point by its id, or coordinates for a new one.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Id(String),
    At(V2),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProjectionSource {
    /// An origin axis: `X`, `Y` or `Z`.
    Axis(&'static str),
    /// The body edge through this point.
    Edge(V3),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArcSource {
    /// The arc `curve` of the earlier sketch `sketch`.
    Sketch { sketch: String, curve: String },
    /// The body edge through this point.
    Edge(V3),
}

/// The parts of a sketch in the order they are made. Curves get the ids `l1`, `l2`, ... (lines,
/// projections), `c1`, ... (circles) and `a1`, ... (arcs); their points `l1.start`, `l1.end`,
/// `c1.center`, `a1.start`, `a1.end`, `a1.center`. Positions (`*_at`, `ends`) are always given,
/// also where a `Place` names an existing point.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Line {
        id: String,
        a: Place,
        b: Place,
        ends: [V2; 2],
        construction: bool,
    },
    Projection {
        id: String,
        source: ProjectionSource,
        ends: [V2; 2],
        construction: bool,
        /// The body whose edge it is, when the part has several and the file says which.
        body: Option<String>,
    },
    Point {
        id: String,
        at: V2,
    },
    Circle {
        id: String,
        center: Place,
        center_at: V2,
        radius: f64,
        construction: bool,
    },
    /// From `start` to `end` around `center`, counter-clockwise unless `clockwise`.
    Arc {
        id: String,
        center: Place,
        start: Place,
        end: Place,
        center_at: V2,
        start_at: V2,
        end_at: V2,
        clockwise: bool,
        construction: bool,
    },
    /// An arc of an earlier sketch or of a body edge projected into this one, counter-clockwise
    /// from `start_at` to `end_at`. Its points get the ids SolidCraft gives projected points:
    /// `p1`, `p2`, ... through the sketch, here centre, start, end.
    ProjectedArc {
        id: String,
        source: ArcSource,
        center_at: V2,
        start_at: V2,
        end_at: V2,
        construction: bool,
        /// The body whose edge it is, when the part has several and the file says which.
        body: Option<String>,
    },
    /// A circular body edge projected into this sketch as a whole circle; `at` is a point on
    /// the edge. Its centre gets the next projected point id (`p<n>`).
    ProjectedCircle {
        id: String,
        at: V3,
        center_at: V2,
        radius: f64,
        construction: bool,
        /// The body whose edge it is, when the part has several and the file says which.
        body: Option<String>,
    },
    /// A whole ellipse: centre, the end of one half-axis and the other half-axis' length.
    /// Its points get the next two ids `p<n>` (centre, end of the half-axis); id `e<n>`.
    Ellipse {
        id: String,
        center_at: V2,
        major_at: V2,
        minor_radius: f64,
        construction: bool,
    },
    /// Exactly this B-spline: `points.len() + degree + 1` knots, the first and the last
    /// `degree + 1` equal; `weights` (one per point, with degree 2 only) or none. A point
    /// given by position gets the next id `p<n>`; id `s<n>`.
    Spline {
        id: String,
        degree: usize,
        knots: Vec<f64>,
        weights: Vec<f64>,
        points: Vec<(Place, V2)>,
        construction: bool,
    },
    /// The curve `curve`, made just before, stays where it is (`sketch.constraint.fix`): it
    /// stands for a projected curve whose source could not be named.
    Fix {
        curve: String,
    },
    Constraint(Constraint),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    Distance,
    Horizontal,
    Vertical,
    Angle,
    Diameter,
    Radius,
}

/// Constraints name points and curves by id.
#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
    /// Two points, or a point and a curve it lies on.
    Coincident {
        a: String,
        b: String,
    },
    /// A line along the sketch's x (`vertical` false) or y axis.
    LineDirection {
        line: String,
        vertical: bool,
    },
    /// Two points on one line along the sketch's x (`vertical` false) or y axis.
    PointsAligned {
        a: String,
        b: String,
        vertical: bool,
    },
    Parallel {
        a: String,
        b: String,
    },
    Perpendicular {
        a: String,
        b: String,
    },
    Equal {
        a: String,
        b: String,
    },
    Tangent {
        a: String,
        b: String,
    },
    Concentric {
        a: String,
        b: String,
    },
    /// Two points mirrored about a line.
    Symmetric {
        a: String,
        b: String,
        line: String,
    },
    /// Two lines, circles or arcs mirrored about a line; `points` are the pairs of their
    /// points that mirror onto each other (line ends, centres).
    SymmetricCurves {
        a: String,
        b: String,
        line: String,
        points: Vec<(String, String)>,
    },
    Midpoint {
        point: String,
        line: String,
    },
    /// A dimension driven by a parameter. `measure` is `None` where the entities leave no
    /// choice (point to line, line to line). `value` is what the parameter comes to, in mm or
    /// radians. It becomes a driven (reference) dimension where it would over-constrain.
    Dimension {
        entities: Vec<String>,
        measure: Option<Measure>,
        parameter: String,
        value: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    New,
    Cut,
    Join,
    Intersect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Positive,
    Negative,
    Symmetric,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Extrude {
    pub name: String,
    /// Name of the sketch.
    pub sketch: String,
    /// The profile: one point (in the sketch, mm) inside each region of the sketch that
    /// belongs to it.
    pub profiles: Vec<V2>,
    pub operation: Operation,
    pub direction: Direction,
    /// The parameter that gives the distance (the whole distance when symmetric); `None`
    /// when it goes through all or to `to`.
    pub distance: Option<String>,
    /// The parameter that gives the distance on the other side of the sketch plane, for an
    /// extrude with a length of its own on each side (SolidCraft's Two Sides).
    pub distance2: Option<String>,
    /// A point (part mm) of the plane the extrude ends in, or a point on the face of the body
    /// it ends on (SolidCraft's To Object); then `distance` is `None` and it does not go
    /// through all.
    pub to: Option<V3>,
    /// A point (part mm) of the plane the extrude starts in instead of the sketch plane
    /// (SolidCraft's From Object), with `to` or with `distance` (which then counts from that
    /// plane, `distance2` the other way).
    pub from: Option<V3>,
    pub taper: Option<String>,
}

/// The line a revolve turns about.
#[derive(Debug, Clone, PartialEq)]
pub enum RevolveAxis {
    /// The id of a line of the profile's sketch.
    SketchLine(String),
    /// `X`, `Y` or `Z`: an origin axis.
    World(&'static str),
    /// Any other line in the part (mm, unit direction).
    Free { origin: V3, direction: V3 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Revolve {
    pub name: String,
    /// Name of the sketch.
    pub sketch: String,
    /// The profile: one point (in the sketch, mm) inside each region of the sketch that
    /// belongs to it.
    pub profiles: Vec<V2>,
    pub operation: Operation,
    pub axis: RevolveAxis,
    /// The parameter that gives the angle (the whole angle when symmetric); `None` for a
    /// full turn.
    pub angle: Option<String>,
    /// Positive: the profile turns off the sketch plane to the side of the sketch normal.
    pub direction: Direction,
}

/// A profile carried along a path.
#[derive(Debug, Clone, PartialEq)]
pub struct Sweep {
    pub name: String,
    /// Name of the profile's sketch.
    pub sketch: String,
    /// The profile: one point (in the sketch, mm) inside each region of the sketch that
    /// belongs to it.
    pub profiles: Vec<V2>,
    pub operation: Operation,
    /// Name of the sketch the path is drawn in.
    pub path_sketch: String,
    /// The ids of the path's curves in that sketch, end to end; each is used whole.
    pub path: Vec<String>,
}

/// A body through the profiles of several sketches, in their order.
#[derive(Debug, Clone, PartialEq)]
pub struct Loft {
    pub name: String,
    pub sections: Vec<LoftSection>,
    pub operation: Operation,
}

/// One section of a loft.
#[derive(Debug, Clone, PartialEq)]
pub struct LoftSection {
    /// Name of the section's sketch.
    pub sketch: String,
    /// The profile: one point (in the sketch, mm) inside each region of the sketch that
    /// belongs to it.
    pub profiles: Vec<V2>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fillet {
    pub name: String,
    /// A point on each edge.
    pub edges: Vec<V3>,
    /// The parameter that gives the radius.
    pub radius: String,
    /// Whether the edges that run on smoothly from a picked edge are rounded with it
    /// (SolidCraft's own rule when nothing is said); `false`: exactly the picked edges.
    pub tangent_chain: bool,
    /// The `index` of the feature in the file: the stored solid's history has the body as it
    /// was just after the step of the feature with that index.
    pub feature: Option<u32>,
}

/// Another way to ask SolidCraft for a fillet it refuses as the file has it (docs/inventor/MAPPING.md
/// "A fillet SolidCraft refuses, asked for another way"). It is used only where the body
/// after it was measured equal to the file's body after the fillet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilletWay {
    /// Exactly the edges the file names, without the edges that run on smoothly from them.
    PickedOnly,
    /// One fillet for each edge, in the file's order.
    EdgeByEdge,
}

impl Fillet {
    /// The fillet asked `way`: the fillets to build in its place, and the loss that says so
    /// (code `fillet-way`, degraded). `None` when the way asks nothing else than the fillet
    /// itself (one fillet for each edge of a fillet with one edge).
    pub fn asked(&self, way: FilletWay) -> Option<(Vec<Fillet>, String)> {
        let name = &self.name;
        match way {
            FilletWay::EdgeByEdge if self.edges.len() > 1 => {
                let each = self.edges.iter().enumerate().map(|(i, &edge)| Fillet {
                    name: if i == 0 {
                        name.clone()
                    } else {
                        format!("{name} edge {}", i + 1)
                    },
                    edges: vec![edge],
                    radius: self.radius.clone(),
                    tangent_chain: true,
                    feature: self.feature,
                });
                let said = format!(
                    "{name} is built as {} fillets, one for each edge in the file's order: SolidCraft could not build them as one; the body after them was measured equal to the file's body after the fillet",
                    self.edges.len()
                );
                Some((each.collect(), said))
            }
            FilletWay::EdgeByEdge => None,
            FilletWay::PickedOnly => {
                let said = format!(
                    "{name} rounds exactly the edges the file names and not those that run on smoothly from them: SolidCraft could not build it with them; the body after it was measured equal to the file's body after the fillet"
                );
                Some((
                    vec![Fillet {
                        tangent_chain: false,
                        ..self.clone()
                    }],
                    said,
                ))
            }
        }
    }
}

impl Part {
    /// The part with the fillet step named `fillet` asked `way` ([`Fillet::asked`]), as the
    /// converter writes it when it is told the way (`import_with`), without reading the file
    /// again; the loss stands last. `None` when there is no such step or the way asks
    /// nothing else.
    pub fn with_fillet_asked(&self, fillet: &str, way: FilletWay) -> Option<Part> {
        let at = self
            .steps
            .iter()
            .position(|s| matches!(s, Step::Fillet(f) if f.name == fillet))?;
        let Step::Fillet(asked) = &self.steps[at] else {
            return None;
        };
        let (each, said) = asked.asked(way)?;
        let mut part = self.clone();
        part.steps
            .splice(at..=at, each.into_iter().map(Step::Fillet));
        part.losses.push(Loss {
            severity: "degraded",
            subject: fillet.to_string(),
            message: said,
            code: "fillet-way",
        });
        Some(part)
    }
}

impl Step {
    /// The name of the sketch or feature.
    pub fn name(&self) -> &str {
        match self {
            Step::Sketch(s) => &s.name,
            Step::Extrude(s) => &s.name,
            Step::Revolve(s) => &s.name,
            Step::Fillet(s) => &s.name,
            Step::Chamfer(s) => &s.name,
            Step::Mirror(s) => &s.name,
            Step::Hole(s) => &s.name,
            Step::Pattern(s) => &s.name,
            Step::Import(s) => &s.name,
            Step::Shell(s) => &s.name,
            Step::Sweep(s) => &s.name,
            Step::Loft(s) => &s.name,
            Step::Split(s) => &s.name,
            Step::Remove(s) => &s.name,
            Step::SheetRule(s) => &s.name,
            Step::SheetBase(s) => &s.name,
        }
    }

    /// The sketches and features this one is built from, by name: the sketches of a
    /// profile, a path or hole centres, the features a mirror or pattern repeats.
    pub fn needs(&self) -> Vec<&str> {
        match self {
            Step::Extrude(s) => vec![&s.sketch],
            Step::Revolve(s) => vec![&s.sketch],
            Step::Sweep(s) => vec![&s.sketch, &s.path_sketch],
            Step::Loft(s) => s
                .sections
                .iter()
                .map(|section| section.sketch.as_str())
                .collect(),
            Step::Hole(s) => s.points.iter().map(|(sketch, _)| sketch.as_str()).collect(),
            Step::Mirror(s) => s.features.iter().map(String::as_str).collect(),
            Step::Pattern(s) => s.features.iter().map(String::as_str).collect(),
            Step::Remove(s) => vec![&s.split],
            Step::SheetBase(s) => s.sketch.iter().map(String::as_str).collect(),
            Step::Sketch(_)
            | Step::Fillet(_)
            | Step::Chamfer(_)
            | Step::Import(_)
            | Step::Shell(_)
            | Step::Split(_)
            | Step::SheetRule(_) => Vec::new(),
        }
    }
}

/// A body divided in two at a plane (MAPPING.md "Split").
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub name: String,
    /// The name of the body that is divided. The piece on the side `normal` points to keeps it.
    pub body: String,
    /// A point of the plane (mm) and its normal (a unit vector).
    pub origin: V3,
    pub normal: V3,
    /// The name of the piece on the other side.
    pub piece: String,
}

/// Bodies taken out of the part: the piece a split that trims a solid cuts off.
#[derive(Debug, Clone, PartialEq)]
pub struct Remove {
    pub name: String,
    /// The names of the bodies.
    pub bodies: Vec<String>,
    /// The name of the split that made them.
    pub split: String,
}

/// A body hollowed out to a wall.
#[derive(Debug, Clone, PartialEq)]
pub struct Shell {
    pub name: String,
    /// A point on each face that is removed; none: the body stays closed around a hollow.
    pub faces: Vec<V3>,
    /// The parameter that gives the wall's thickness.
    pub thickness: String,
    /// The wall is put on the outside of the body's faces, not on the inside.
    pub outside: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chamfer {
    pub name: String,
    /// A point on each edge.
    pub edges: Vec<V3>,
    /// The parameter that gives how far the cut reaches along the first face (along both when
    /// nothing else is given).
    pub distance: String,
    /// The parameter for the second face, or
    pub distance2: Option<String>,
    /// the parameter for the angle between the first face and the cut.
    pub angle: Option<String>,
    /// The first face is the one of the two that looks upwards less.
    pub flip: bool,
}

/// The shape of a hole at its start.
#[derive(Debug, Clone, PartialEq)]
pub enum HoleForm {
    Plain,
    /// Parameters: diameter and depth of the wider cylinder at the start.
    Counterbore {
        diameter: String,
        depth: String,
    },
    /// Parameters: diameter of the cone at the start and its full angle.
    Countersink {
        diameter: String,
        angle: String,
    },
}

/// Where a hole ends.
#[derive(Debug, Clone, PartialEq)]
pub enum HoleEnd {
    Through,
    /// The parameter that gives the depth of the full-diameter cylinder.
    Depth(String),
    /// A point (mm): the hole ends in the plane through it across its axis.
    To(V3),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hole {
    pub name: String,
    /// Name of the sketch and the ids of the points in it that are the centres; `None` for a
    /// hole at `position` alone.
    pub points: Option<(String, Vec<String>)>,
    /// One sketch point, drilled along `direction` whatever lies around it. Otherwise the
    /// holes at sketch points run into the material beside the sketch plane.
    pub single: bool,
    /// The (first) centre and the way the hole runs, in the part (mm, unit vector).
    pub position: V3,
    pub direction: V3,
    /// The parameter that gives the diameter.
    pub diameter: String,
    pub end: HoleEnd,
    /// The parameter that gives the full angle of the drill point; `None` for a flat bottom.
    pub tip_angle: Option<String>,
    pub form: HoleForm,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MirrorPlane {
    Origin(&'static str),
    Free { origin: V3, normal: V3 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mirror {
    pub name: String,
    /// Names of the mirrored features.
    pub features: Vec<String>,
    pub plane: MirrorPlane,
}

/// One direction of a rectangular pattern: the copies stand `spacing` apart along `direction`.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternRow {
    /// A unit vector in the part.
    pub direction: V3,
    /// How many there are along it, the original included: a parameter name or a number.
    pub count: String,
    /// The distance from one to the next: an expression of parameters.
    pub spacing: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatternKind {
    Rectangular {
        first: PatternRow,
        second: Option<PatternRow>,
    },
    /// Copies turned about the line through `origin` (mm) along `direction` (a unit vector),
    /// by the right-hand rule, or the other way when `reversed`.
    Circular {
        origin: V3,
        direction: V3,
        count: String,
        /// The angle from the first to the last; `None` for a full turn shared out evenly.
        angle: Option<String>,
        reversed: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub name: String,
    /// Names of the repeated features.
    pub features: Vec<String>,
    pub kind: PatternKind,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn line(id: &str, a: Place, b: Place, ends: [V2; 2]) -> Item {
        Item::Line {
            id: id.into(),
            a,
            b,
            ends,
            construction: false,
        }
    }

    fn id(s: &str) -> Place {
        Place::Id(s.into())
    }

    /// A hand-made part: a 40 x 20 plate with one rounded corner, 5 thick, and a rounded edge.
    pub(crate) fn sample() -> Part {
        let frame = Frame {
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        };
        let items = vec![
            line(
                "l1",
                Place::At([0.0, 0.0]),
                Place::At([40.0, 0.0]),
                [[0.0, 0.0], [40.0, 0.0]],
            ),
            line(
                "l2",
                id("l1.end"),
                Place::At([40.0, 15.0]),
                [[40.0, 0.0], [40.0, 15.0]],
            ),
            line(
                "l3",
                Place::At([35.0, 20.0]),
                Place::At([0.0, 20.0]),
                [[35.0, 20.0], [0.0, 20.0]],
            ),
            line(
                "l4",
                id("l3.end"),
                id("l1.start"),
                [[0.0, 20.0], [0.0, 0.0]],
            ),
            Item::Arc {
                id: "a1".into(),
                center: Place::At([35.0, 15.0]),
                start: id("l2.end"),
                end: id("l3.start"),
                center_at: [35.0, 15.0],
                start_at: [40.0, 15.0],
                end_at: [35.0, 20.0],
                clockwise: false,
                construction: false,
            },
            Item::Constraint(Constraint::LineDirection {
                line: "l1".into(),
                vertical: false,
            }),
            Item::Constraint(Constraint::Tangent {
                a: "l2".into(),
                b: "a1".into(),
            }),
            Item::Constraint(Constraint::Dimension {
                entities: vec!["l1.start".into(), "l1.end".into()],
                measure: Some(Measure::Horizontal),
                parameter: "width".into(),
                value: 40.0,
            }),
        ];
        Part {
            release: Release {
                major: 28,
                year: 2024,
                schema: 0,
            },
            layout: "verified".into(),
            health: Health::default(),
            counts: Counts {
                extrude: 1,
                fillet: 1,
                ..Counts::default()
            },
            parameters: vec![
                Parameter {
                    name: "width".into(),
                    expression: "40 mm".into(),
                    quantity: Quantity::Length,
                    literal: true,
                },
                Parameter {
                    name: "thick".into(),
                    expression: "5 mm".into(),
                    quantity: Quantity::Length,
                    literal: true,
                },
                Parameter {
                    name: "depth".into(),
                    expression: "thick".into(),
                    quantity: Quantity::Length,
                    literal: false,
                },
                Parameter {
                    name: "count".into(),
                    expression: "3".into(),
                    quantity: Quantity::Number,
                    literal: true,
                },
            ],
            text_parameters: Vec::new(),
            steps: vec![
                Step::Sketch(Sketch {
                    name: "Sketch1".into(),
                    plane: SketchPlane::Origin("XY"),
                    frame,
                    items,
                    wires: Vec::new(),
                    shown: None,
                }),
                Step::Extrude(Extrude {
                    name: "Extrusion1".into(),
                    sketch: "Sketch1".into(),
                    profiles: vec![[20.0, 10.0]],
                    operation: Operation::New,
                    direction: Direction::Positive,
                    distance: Some("depth".into()),
                    distance2: None,
                    to: None,
                    from: None,
                    taper: None,
                }),
                Step::Fillet(Fillet {
                    name: "Fillet1".into(),
                    edges: vec![[0.0, 0.0, 2.5]],
                    radius: "thick".into(),
                    tangent_chain: true,
                    feature: None,
                }),
            ],
            features: vec![
                FeatureNote {
                    name: "Extrusion1".into(),
                    kind: "extrude",
                    lost: None,
                    index: None,
                    solid: None,
                },
                FeatureNote {
                    name: "Fillet1".into(),
                    kind: "fillet",
                    lost: None,
                    index: None,
                    solid: None,
                },
            ],
            losses: Vec::new(),
            file_bbox: None,
            bodies: Default::default(),
            metadata: Default::default(),
            component: Default::default(),
            appearance: None,
            living_sheet: None,
        }
    }

    /// The sample part with a revolve of `Sketch1` in place of its solid features.
    pub(crate) fn revolved(axis: RevolveAxis, angle: Option<&str>, direction: Direction) -> Part {
        let mut part = sample();
        part.steps.retain(|s| matches!(s, Step::Sketch(_)));
        part.steps.push(Step::Revolve(Revolve {
            name: "Revolution1".into(),
            sketch: "Sketch1".into(),
            profiles: vec![[5.0, 2.0]],
            operation: Operation::New,
            axis,
            angle: angle.map(str::to_string),
            direction,
        }));
        part
    }
}

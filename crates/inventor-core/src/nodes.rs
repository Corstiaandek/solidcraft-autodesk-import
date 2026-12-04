//! Decoders for the node types of the design segment (docs/inventor/FORMAT.md sections 3 to 5).
//!
//! Each decoder turns the bytes of one node into a [`Record`]. A decoder that runs past the
//! node's end or meets an unexpected list marker fails; the node then counts as failed.

use std::collections::{BTreeMap, BTreeSet};

use crate::container::{Cursor, RawNode};
use crate::curve::Nurbs;
use crate::layouts::Layout;
use crate::Error;

pub const POINT: &str = "ce52df35";
pub const LINE: &str = "ce52df3a";
pub const CIRCLE: &str = "ce52df3b";
/// An ellipse or a piece of one, a spline through fit points, any other curve as a spline.
pub const ELLIPSE: &str = "4507d460";
pub const FIT_SPLINE: &str = "f9372fd4";
pub const CURVE: &str = "317b7346";
pub const SKETCH: &str = "90874d11";
pub const TRANSFORM: &str = "90874d18";
pub const FACE_PLACEMENT: &str = "90874d23";
pub const PARAMETER: &str = "90874d26";
pub const FORMULA_NUMBER: &str = "f8a77a04";
pub const FORMULA_PARAMETER: &str = "f8a77a05";
pub const UNIT: &str = "f8a779fd";
/// A text parameter and the operators of a formula: read by `formula`, not decoded here.
pub const TEXT_PARAMETER: &str = "8367b125";
pub const FORMULA_ADD: &str = "f8a77a06";
pub const FORMULA_SUBTRACT: &str = "f8a77a07";
pub const FORMULA_MULTIPLY: &str = "f8a77a08";
pub const FORMULA_DIVIDE: &str = "f8a77a09";
pub const FORMULA_NEGATE: &str = "f8a77a0c";
pub const FORMULA_GROUP: &str = "f8a77a0d";
/// The arc or circle of a 3D sketch (its points are `WORK_POINT`, its lines `AXIS`): read
/// by `sketch3d`, not decoded here.
pub const ARC_3D: &str = "9e43716a";
/// A line of a 3D sketch that names the point at its middle too (the segments of a route).
pub const LINE_3D_MIDDLE: &str = "c1a45d98";
pub const ENTITY_ATTRIBUTE: &str = "90874d15";
pub const PROJECTION_LINK: &str = "64de16f3";
pub const LABEL: &str = "2b48a42b";
pub const FEATURE: &str = "90874d91";
pub const MIRROR: &str = "fad9a9b5";
/// Pattern features (FORMAT.md "Patterns").
pub const RECTANGULAR_PATTERN: &str = "20673244";
pub const CIRCULAR_PATTERN: &str = "06977131";
/// The part itself; its label lists the history (FORMAT.md "History").
pub const ROOT: &str = "90874d16";
/// The end-of-part marker in the history.
pub const END_OF_PART: &str = "8f41fd24";
pub const FOLDER: &str = "3c7f67aa";
pub const ORIGIN: &str = "2b241309";
pub const BODY: &str = "90874d47";
pub const WORK_POINT: &str = "ce52df3e";
pub const UCS: &str = "4aca204d";
pub const ANNOTATIONS: &str = "b8cb3560";
pub const SKETCH_3D: &str = "3ae9d8da";
pub const DECAL: &str = "7f936baa";
pub const UNNAMED_FOLDER: &str = "26287e96";
/// An entry made by an add-in (FORMAT.md "Client features").
pub const CLIENT_FEATURE: &str = "4ef32ef0";
/// Label classes (the first four bytes of the class id after the name).
pub const CLASS_THREAD: &str = "0619aa28";
pub const CLASS_TAGGING: &str = "e899dbdf";
/// Features that bring in a finished body: from an imported file, from another part.
pub const CLASS_BASE: &str = "2d11a90c";
pub const CLASS_DERIVED_BODY: &str = "eecb298e";
/// Sheet metal (FORMAT.md "History"): Face (parent of Plate), Plate, Flange, Contour Flange.
pub const CLASS_SHEET_FACE: &str = "c4c14b90";
pub const CLASS_SHEET_PLATE: &str = "c65f5855";
pub const CLASS_SHEET_FLANGE: &str = "c3dddc08";
pub const CLASS_SHEET_CONTOUR_FLANGE: &str = "a03874b0";
/// Flat-pattern Definition1 under a second root: not part of the folded history.
pub const CLASS_FLAT_PATTERN: &str = "aaf21093";
/// A-Side Definition: does not change the solid.
pub const CLASS_A_SIDE_DEFINITION: &str = "cadc79f0";
/// The history entry of an imported file and the holder of its base feature below it.
pub const IMPORTED_FILE: &str = "fbc6c635";
pub const BASE_HOLDER: &str = "c2ef1cc7";
/// A whole number with a name (a pattern's count), and the node tying it to its parameter.
pub const INT_PARAMETER: &str = "bb1dd5df";
pub const INT_LINK: &str = "17b3e814";
/// A pattern direction taken from an edge.
pub const EDGE_DIRECTION: &str = "a244457b";
pub const PLANE: &str = "ce52df42";
pub const FACE_SURFACE: &str = "151280f0";
pub const FACE_ITEM: &str = "509fb5cc";
pub const FACE_ID: &str = "03aa812c";
pub const OPERATION: &str = "729abe28";
pub const EXTENT: &str = "92637d29";
pub const BOOLEAN: &str = "90874d28";
pub const DIRECTION: &str = "ce52df40";
pub const AXIS: &str = "8ef06c89";
pub const REVOLVE_SIDE: &str = "c7a06ac2";
pub const REVOLVE_SETTING: &str = "cefd3973";
pub const PATCH: &str = "22947391";
pub const BOUND: &str = "f9884c43";
/// Sweep features (FORMAT.md "Sweep"): the path, the node that ties its loop and sketch to
/// it (laid out as a profile's bound), and three settings.
pub const PATH: &str = "a477243b";
pub const PATH_BOUND: &str = "424eb7d7";
pub const SWEEP_KIND: &str = "a29c84b7";
pub const SWEEP_ORIENTATION: &str = "31f02eed";
pub const SWEEP_SETTING: &str = "5cb011e2";
/// Loft features (FORMAT.md "Loft"): the list of sections (also of rails or of the centre
/// line), one section, the node that ties a section to the patch of its profile, the
/// condition at a section, what the loft follows, and the points mapped by hand.
pub const LOFT_SECTIONS: &str = "312f9e50";
pub const LOFT_SECTION: &str = "4b3150e8";
pub const LOFT_SECTION_PATCH: &str = "4fd0dc2a";
pub const LOFT_CONDITION: &str = "3c6c1c6c";
pub const LOFT_KIND: &str = "e0e3e202";
pub const LOFT_POINT_MAP: &str = "04b1fcf0";
/// What a patch lists for a section taken from the body or a 3D sketch.
pub const LOFT_MODEL_CURVES: &str = "fc203f47";
pub const LOOP: &str = "a3277869";
pub const ENTITY_REFERENCE: &str = "90874d13";
pub const FILLET_SETS: &str = "1b48e9da";
pub const FILLET_SET: &str = "aad64116";
pub const CHAMFER_KIND: &str = "7daa0032";
/// Hole features (FORMAT.md "Hole"): the kind, the list of centre points, the placement of a
/// hole without centre points, the face a hole ends at, and the note of a tapped hole.
pub const HOLE_KIND: &str = "43cd7c11";
pub const HOLE_CENTRES: &str = "936522b1";
pub const HOLE_PLACEMENT: &str = "7256922c";
pub const HOLE_END_FACE: &str = "509fb5cc";
pub const THREAD_NOTE: &str = "a4087e1f";
/// Shell features (FORMAT.md "Shell"): the side the wall is put on, the faces that are
/// removed, and the faces with a thickness of their own.
pub const SHELL_SIDE: &str = "b3a169e4";
pub const FACE_COLLECTION: &str = "24bcb2f1";
pub const THICKNESS_SETS: &str = "eff2257a";
pub const EDGE_COLLECTION: &str = "90874d51";
/// The copies a pattern leaves out (FORMAT.md "Patterns").
pub const LEFT_OUT_COPIES: &str = "8d6ef0be";
/// The bodies a feature works on: the body it makes (operation new body), or the bodies it
/// cuts, joins to or intersects (FORMAT.md "The bodies a feature works on").
pub const BODIES: &str = "0e6870ae";
/// A Split (FORMAT.md "Split"): what it does, the kind of its tool, the side a trim removes
/// and the body it works on.
pub const SPLIT_KIND: &str = "b8e19019";
pub const SPLIT_TOOL: &str = "b8e19017";
pub const SPLIT_SIDE: &str = "402a8f9f";
pub const SPLIT_BODY: &str = "d5daaa83";
pub const EDGE_ITEM: &str = "375c6982";
pub const EDGE_ID: &str = "90874d53";
pub const NAME_TABLE: &str = "cce92042";
pub const NAME_ENTRY: &str = "9bb4281c";
/// Laid out like `NAME_ENTRY` (FORMAT.md section 5).
pub const NAME_ENTRY_F4: &str = "f4360d18";
/// An edge named as the place where two named faces meet.
pub const NAME_EDGE_BETWEEN: &str = "bf32e0a6";
/// A face named by the sketch entity that made it; the two types are laid out alike.
pub const NAME_FACE: &str = "56a95f20";
pub const NAME_FACE_06: &str = "0645c2a5";
/// The face a fillet or chamfer left, named by the edge it worked on (two layouts).
pub const NAME_BLEND_FACE: &str = "0bdc96e0";
pub const NAME_BLEND_FACE_8E: &str = "8e5d4198";

pub const COINCIDENT: &str = "90874d94";
pub const PARALLEL: &str = "90874d95";
pub const PERPENDICULAR: &str = "90874d96";
pub const TANGENT: &str = "90874d97";
pub const HORIZONTAL: &str = "90874d98";
pub const VERTICAL: &str = "90874d99";
pub const EQUAL_LENGTH: &str = "c681c2e0";
pub const EQUAL_RADIUS: &str = "442c7dd0";
pub const CENTER_TIE: &str = "e1108c00";
pub const MIDPOINT: &str = "21e870bf";
pub const OFFSET: &str = "4e4b14bc";
pub const SYMMETRIC: &str = "0ddd7c10";
pub const SAME_X: &str = "64da5250";
pub const SAME_Y: &str = "8f55a3c0";
pub const DISTANCE: &str = "11058558";
pub const ANGLE: &str = "590d0a10";
pub const DIAMETER: &str = "74df96e0";
pub const RADIUS: &str = "671bb700";
pub const POINT_DISTANCE: &str = "00acc000";

/// What a unit with a single factor of this type measures (values are stored in cm and radians
/// whatever the unit).
pub fn unit_kind(factor_type: &str) -> Option<&'static str> {
    match factor_type {
        "624120bc" | "f8a779f5" | "f8a779f6" => Some("length"),
        "5c30cdf0" | "5c30cdf6" => Some("angle"),
        "5f9d0022" => Some("number"),
        _ => None,
    }
}

/// As [`unit_kind`] for the unit of a number inside a formula, where `5f9d0023` is the
/// factor of a number without a unit (`2 ul`; FORMAT.md "Formulas").
pub fn formula_unit_kind(factor_type: &str) -> Option<&'static str> {
    match factor_type {
        "5f9d0023" => Some("number"),
        other => unit_kind(other),
    }
}

/// How many entity references follow the header of a plain constraint.
pub fn constraint_arity(type_id: &str) -> Option<usize> {
    match type_id {
        COINCIDENT | PARALLEL | PERPENDICULAR | EQUAL_LENGTH | EQUAL_RADIUS | CENTER_TIE
        | MIDPOINT | TANGENT | SAME_X | SAME_Y => Some(2),
        SYMMETRIC => Some(3),
        HORIZONTAL | VERTICAL => Some(1),
        OFFSET => Some(4),
        _ => None,
    }
}

pub fn is_dimension(type_id: &str) -> bool {
    matches!(
        type_id,
        DISTANCE | ANGLE | DIAMETER | RADIUS | POINT_DISTANCE
    )
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// A type without a decoder.
    Undecoded,
    Unit {
        over: Vec<u32>,
        under: Vec<u32>,
    },
    Parameter {
        name: String,
        unit: u32,
        formula: u32,
        value: f64,
    },
    FormulaNumber,
    FormulaParameter {
        operand: u32,
    },
    Sketch {
        entities: Vec<u32>,
        transform: u32,
    },
    Transform {
        matrix: [[f64; 4]; 4],
    },
    FacePlacement {
        transform: u32,
    },
    Point {
        sketch: u32,
        x: f64,
        y: f64,
        reference: bool,
    },
    Line {
        sketch: u32,
        points: Vec<u32>,
        construction: bool,
        reference: bool,
    },
    /// A circle (`closed`) or an arc, which runs counter-clockwise from the first to the second of `ends`.
    Circle {
        sketch: u32,
        ends: Vec<u32>,
        center: u32,
        radius: f64,
        closed: bool,
        construction: bool,
        reference: bool,
    },
    /// An ellipse (`closed`) or a piece of one between the first two of `points`. A point of
    /// it: centre + radii[0] cos t · direction + radii[1] sin t · (direction turned a quarter
    /// to the left).
    Ellipse {
        sketch: u32,
        points: Vec<u32>,
        center: u32,
        direction: [f64; 2],
        radii: [f64; 2],
        closed: bool,
        construction: bool,
        reference: bool,
    },
    /// A spline (`FIT_SPLINE`, `CURVE`). `curve` is `None` when the node holds no geometry:
    /// it is then kept in the sketch's curve store under `stored`.
    Spline {
        sketch: u32,
        points: Vec<u32>,
        curve: Option<Nurbs>,
        /// the part of the curve's parameters that is the curve
        range: [f64; 2],
        stored: u32,
        construction: bool,
        reference: bool,
    },
    EntityAttribute {
        owner: u32,
        entity_number: u32,
    },
    ProjectionLink {
        curve: u32,
        edge_item: u32,
    },
    Label {
        owner: u32,
        name: String,
        /// Where the owner stands in the history (rising along it).
        position: u32,
        /// The entries shown below the owner in the browser, in order.
        children: Vec<u32>,
        /// The first four bytes of the class id after the name, as hex; zeros when there is none.
        class: String,
    },
    Feature {
        properties: Vec<u32>,
    },
    Mirror {
        features: Vec<u32>,
        plane: u32,
    },
    /// A rectangular or circular pattern: the features it repeats, the six references after
    /// them and the references after the byte that follows those.
    Pattern {
        features: Vec<u32>,
        head: Vec<u32>,
        tail: Vec<u32>,
    },
    IntParameter {
        value: u32,
    },
    IntLink {
        parameter: u32,
        int: u32,
    },
    /// A direction along an edge: `vector` runs along the edge, `reversed` is the boolean
    /// that turns the direction round.
    EdgeDirection {
        reversed: u32,
        vector: [f64; 3],
    },
    Plane {
        origin: [f64; 3],
        dir_u: [f64; 3],
        dir_v: [f64; 3],
    },
    Enum {
        value: u32,
    },
    Boolean {
        value: bool,
    },
    Direction,
    /// A line in the part: a point on it (cm) and its direction (any length).
    Axis {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    Patch,
    Bound {
        loops: Vec<u32>,
        sketch: u32,
        patch: u32,
    },
    Loop {
        items: Vec<u32>,
        /// An outer loop (the outline of a region); otherwise a hole.
        outer: bool,
    },
    EntityReference {
        entity: u32,
        start: u32,
        end: u32,
        /// The loop runs along the curve in the curve's own direction.
        forward: bool,
        sketch: u32,
    },
    FilletSets {
        sets: Vec<u32>,
    },
    FilletSet {
        edges: u32,
        radius: u32,
    },
    EdgeCollection {
        items: Vec<u32>,
    },
    /// The faces a shell removes: face items.
    FaceCollection {
        items: Vec<u32>,
    },
    /// The sets of faces to which a shell gives a thickness of their own.
    ThicknessSets {
        sets: Vec<u32>,
    },
    /// The bodies a feature works on: body nodes.
    Bodies {
        bodies: Vec<u32>,
    },
    /// The sections of a loft, in order (also its rails, or its centre line).
    LoftSections {
        sections: Vec<u32>,
    },
    /// One section of a loft: its condition (an enumeration), and the parameters of the
    /// weight and the angle that go with it.
    LoftSection {
        condition: u32,
        weight: u32,
        angle: u32,
    },
    /// Ties a section of a loft to the patch that holds its profile.
    LoftSectionPatch {
        section: u32,
        patch: u32,
    },
    /// The copies a pattern does not make: (place along direction 2, place along direction
    /// 1), from 1; a circular pattern has (place, 1).
    LeftOutCopies {
        copies: Vec<(u32, u32)>,
    },
    /// The sketch points a hole feature drills at.
    HoleCentres {
        points: Vec<u32>,
    },
    /// The thread of a tapped hole: the hole feature and the designation (`M4x0.7`).
    ThreadNote {
        owner: u32,
        designation: String,
    },
    EdgeItem {
        ids: Vec<u32>,
    },
    EdgeId {
        key: u32,
    },
    /// The faces an extrude ends at: `index` values of face ids.
    FaceItem {
        ids: Vec<u32>,
    },
    /// A face id: the name table (node number) and key of the face.
    FaceId {
        table: u32,
        key: u32,
    },
    NameTable {
        entries: Vec<(u32, u32)>,
    },
    NameEntry {
        makers: Vec<(u32, u32)>,
        entity: u32,
        kind: u32,
    },
    /// An edge where two faces meet: for each face (name table node, key).
    NameEdgeBetween {
        faces: Vec<(u32, u32)>,
    },
    /// A face made from a sketch entity.
    NameFace {
        makers: Vec<(u32, u32)>,
        entity: u32,
        kind: u32,
    },
    /// The face a fillet or chamfer left where the edges with these keys were.
    NameBlendFace {
        makers: Vec<(u32, u32)>,
        keys: Vec<u32>,
    },
    /// A constraint or dimension. `parameter` is the header field with its top bit cleared;
    /// it is a node reference only when `parameter_is_ref`.
    Constraint {
        parameter: u32,
        parameter_is_ref: bool,
        items: Vec<u32>,
    },
}

/// A decoded node.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub number: u32,
    pub type_id: String,
    /// The index field of header A, for types that start with it.
    pub index: Option<u32>,
    pub body: Body,
}

impl Record {
    /// The sketch a sketch entity, profile bound or entity reference belongs to.
    pub fn sketch(&self) -> Option<u32> {
        match self.body {
            Body::Point { sketch, .. }
            | Body::Line { sketch, .. }
            | Body::Circle { sketch, .. }
            | Body::Ellipse { sketch, .. }
            | Body::Spline { sketch, .. }
            | Body::Bound { sketch, .. }
            | Body::EntityReference { sketch, .. } => Some(sketch),
            _ => None,
        }
    }
}

fn err<T>(message: String) -> Result<T, Error> {
    Err(Error::Format(message))
}

struct Reader<'a> {
    c: Cursor<'a>,
    layout: &'a Layout,
    index: Option<u32>,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], layout: &'a Layout) -> Self {
        Reader {
            c: Cursor::new(data),
            layout,
            index: None,
        }
    }

    fn skip(&mut self, n: usize) -> Result<(), Error> {
        self.c.skip(n)
    }

    fn u32(&mut self) -> Result<u32, Error> {
        self.c.u32()
    }

    fn f64(&mut self) -> Result<f64, Error> {
        self.c.f64()
    }

    fn reference(&mut self) -> Result<u32, Error> {
        Ok(self.c.u32()? & 0x7FFF_FFFF)
    }

    /// Fails unless the node has been read to its end.
    fn done(&self) -> Result<(), Error> {
        if self.c.pos == self.c.data.len() {
            Ok(())
        } else {
            err(format!(
                "{} bytes left over",
                self.c.data.len() - self.c.pos
            ))
        }
    }

    fn list_count(&mut self, kind: u16) -> Result<usize, Error> {
        let k = self.c.u16()?;
        self.c.u16()?;
        let n = self.c.u32()? as usize;
        if k != kind {
            return err(format!("list of kind {k} where kind {kind} was expected"));
        }
        if n > self.c.data.len() {
            return err(format!(
                "list of {n} items in a node of {} bytes",
                self.c.data.len()
            ));
        }
        if n > 0 {
            self.skip(match k {
                2 | 6 => 8,
                3 | 8 => 4,
                _ => return err(format!("list of unknown kind {k}")),
            })?;
        }
        Ok(n)
    }

    fn refs(&mut self, kind: u16) -> Result<Vec<u32>, Error> {
        let n = self.list_count(kind)?;
        (0..n).map(|_| self.reference()).collect()
    }

    /// What follows the points of an ellipse or spline (FORMAT.md "Sketch").
    fn after_curve_points(&mut self) -> Result<(), Error> {
        if !self.layout.curve_counted {
            return self.refs(2).map(|_| ());
        }
        let lists = self.u32()?;
        self.u32()?;
        match lists {
            0 => Ok(()),
            1 => {
                self.refs(2)?;
                self.refs(2).map(|_| ())
            }
            n => err(format!("{n} pairs of lists after the points of a curve")),
        }
    }

    /// An array: count, room, size of an item (8), then the numbers.
    fn numbers(&mut self, per_item: usize) -> Result<Vec<f64>, Error> {
        let (count, room, size) = (self.u32()? as usize, self.u32()? as usize, self.u32()?);
        if size != 8 || room < count || count * per_item * 8 > self.c.data.len() {
            return err(format!(
                "an array of {count} items of {size} bytes with room for {room}"
            ));
        }
        (0..count * per_item).map(|_| self.f64()).collect()
    }

    /// A spline as a curve node stores it: the curve and the range of its parameters in use.
    fn nurbs(&mut self) -> Result<(Nurbs, [f64; 2]), Error> {
        let degree = self.u32()? as usize;
        self.f64()?;
        let knots = self.numbers(1)?;
        let weights = self.numbers(1)?;
        let points = self.numbers(2)?.chunks(2).map(|p| [p[0], p[1]]).collect();
        self.f64()?;
        self.skip(8)?;
        let range = [self.f64()?, self.f64()?];
        Ok((
            Nurbs {
                degree,
                knots,
                weights,
                points,
            },
            range,
        ))
    }

    /// A reader positioned `distance` bytes before the end of the node.
    fn at_end(&self, distance: usize) -> Result<Reader<'a>, Error> {
        let len = self.c.data.len();
        if distance > len {
            return err(format!("node of {len} bytes is shorter than {distance}"));
        }
        Ok(Reader::new(&self.c.data[len - distance..], self.layout))
    }

    fn head_a(&mut self) -> Result<(), Error> {
        self.skip(6)?;
        self.reference()?; // first attribute
        self.u32()?; // flags
        self.skip(self.layout.content_pad)?;
        self.reference()?; // parent
        self.index = Some(self.u32()?);
        Ok(())
    }

    fn head_b(&mut self) -> Result<(), Error> {
        self.head_a()?;
        self.skip(self.layout.header_pad)
    }

    /// Header B and the entity flags: (construction, reference).
    fn head_bf(&mut self) -> Result<(bool, bool), Error> {
        self.head_b()?;
        let flags = self.u32()?;
        Ok((flags & 0x0008_0000 != 0, flags & 0x40 != 0))
    }

    fn head_as(&mut self) -> Result<(), Error> {
        self.head_a()?;
        self.u32().map(|_| ())
    }

    /// The constraint header: (parameter field without its top bit, whether the top bit was set).
    fn head_constraint(&mut self) -> Result<(u32, bool), Error> {
        self.head_a()?;
        self.u32()?;
        self.reference()?;
        for _ in 0..self.list_count(6)? {
            self.reference()?;
            self.f64()?;
        }
        for _ in 0..self.list_count(6)? {
            self.reference()?;
            self.reference()?;
        }
        let raw = self.u32()?;
        Ok((raw & 0x7FFF_FFFF, raw & 0x8000_0000 != 0))
    }
}

fn three(v: &[f64]) -> [f64; 3] {
    [v[0], v[1], v[2]]
}

fn decode(type_id: &str, r: &mut Reader) -> Result<Option<Body>, Error> {
    let lp = r.layout.content_pad;
    Ok(Some(match type_id {
        UNIT => {
            r.skip(6)?;
            let mut lists = Vec::new();
            for _ in 0..2 {
                lists.push(r.refs(3)?);
            }
            let under = lists.pop().unwrap_or_default();
            Body::Unit {
                over: lists.pop().unwrap_or_default(),
                under,
            }
        }
        PARAMETER => {
            r.head_b()?;
            let name = r.c.text16()?;
            r.skip(4)?;
            let unit = r.reference()?;
            let formula = r.reference()?;
            r.f64()?;
            Body::Parameter {
                name,
                unit,
                formula,
                value: r.f64()?,
            }
        }
        FORMULA_NUMBER => {
            r.skip(6)?;
            r.reference()?;
            r.f64()?;
            r.c.u16()?;
            Body::FormulaNumber
        }
        FORMULA_PARAMETER => {
            r.skip(6)?;
            r.reference()?;
            Body::FormulaParameter {
                operand: r.reference()?,
            }
        }
        SKETCH => {
            r.head_as()?;
            r.u32()?;
            let entities = r.refs(8)?;
            let transform = r.reference()?;
            r.reference()?;
            Body::Sketch {
                entities,
                transform,
            }
        }
        TRANSFORM => {
            r.head_b()?;
            let (m1, m2) = (r.c.u16()?, r.c.u16()?);
            let mut matrix = [[0.0; 4]; 4];
            for j in 0..16 {
                let (a, b) = (m1 >> j & 1, m2 >> j & 1);
                matrix[j / 4][j % 4] = match (a, b) {
                    (1, 0) => 1.0,
                    (0, 0) => r.f64()?,
                    (1, _) => -1.0,
                    _ => 0.0,
                };
            }
            Body::Transform { matrix }
        }
        FACE_PLACEMENT => {
            r.head_as()?;
            r.reference()?;
            Body::FacePlacement {
                transform: r.reference()?,
            }
        }
        POINT => {
            let (_, reference) = r.head_bf()?;
            let sketch = r.reference()?;
            let (x, y) = (r.f64()?, r.f64()?);
            r.refs(2)?;
            r.refs(2)?;
            Body::Point {
                sketch,
                x,
                y,
                reference,
            }
        }
        LINE => {
            let (construction, reference) = r.head_bf()?;
            let sketch = r.reference()?;
            Body::Line {
                sketch,
                points: r.refs(2)?,
                construction,
                reference,
            }
        }
        CIRCLE => {
            let (construction, reference) = r.head_bf()?;
            let sketch = r.reference()?;
            let ends = r.refs(2)?.into_iter().take(2).filter(|&n| n != 0).collect();
            let mut e = r.at_end(13)?;
            let center = e.reference()?;
            let radius = e.f64()?;
            Body::Circle {
                sketch,
                ends,
                center,
                radius,
                closed: e.c.u8()? == 1,
                construction,
                reference,
            }
        }
        ELLIPSE => {
            let (construction, reference) = r.head_bf()?;
            let sketch = r.reference()?;
            let points = r.refs(2)?;
            r.after_curve_points()?;
            let center = r.reference()?;
            let direction = [r.f64()?, r.f64()?];
            let radii = [r.f64()?, r.f64()?];
            let closed = r.c.u8()? == 1;
            r.done()?;
            Body::Ellipse {
                sketch,
                points,
                center,
                direction,
                radii,
                closed,
                construction,
                reference,
            }
        }
        FIT_SPLINE => {
            let (construction, reference) = r.head_bf()?;
            let sketch = r.reference()?;
            let points = r.refs(2)?;
            r.after_curve_points()?;
            // the handles at its two ends, the order of its points along it
            for _ in 0..2 {
                r.reference()?;
                r.skip(10)?;
            }
            for _ in 0..r.list_count(2)? {
                r.u32()?;
            }
            r.skip(8)?;
            // the curve as it is; what follows (the curve once more, as it was fitted, and
            // the directions at its ends) is not read
            let (curve, range) = r.nurbs()?;
            Body::Spline {
                sketch,
                points,
                curve: Some(curve),
                range,
                stored: 0,
                construction,
                reference,
            }
        }
        CURVE => {
            let (construction, reference) = r.head_bf()?;
            let sketch = r.reference()?;
            let points = r.refs(2)?;
            r.after_curve_points()?;
            let kind = r.u32()?;
            r.u32()?;
            let stored = r.u32()?;
            let (curve, range) = if kind & 1 == 0 {
                let (curve, range) = r.nurbs()?;
                r.numbers(1)?;
                (Some(curve), range)
            } else {
                (None, [0.0; 2])
            };
            r.done()?;
            Body::Spline {
                sketch,
                points,
                curve,
                range,
                stored,
                construction,
                reference,
            }
        }
        ENTITY_ATTRIBUTE => {
            r.skip(14 + lp)?;
            let owner = r.reference()?;
            Body::EntityAttribute {
                owner,
                entity_number: r.at_end(8)?.u32()?,
            }
        }
        PROJECTION_LINK => {
            r.head_a()?;
            r.skip(4)?;
            let curve = r.reference()?;
            r.reference()?;
            Body::ProjectionLink {
                curve,
                edge_item: r.reference()?,
            }
        }
        LABEL => {
            r.skip(14 + lp)?;
            let owner = r.reference()?;
            r.skip(8)?;
            let position = r.u32()?;
            let children = r.refs(2)?;
            let name = r.c.text16()?;
            let class = match r.c.take(4) {
                Ok(b) => b.iter().map(|x| format!("{x:02x}")).collect(),
                Err(_) => "00000000".to_string(),
            };
            Body::Label {
                owner,
                name,
                position,
                children,
                class,
            }
        }
        FEATURE => {
            r.head_as()?;
            r.u32()?;
            Body::Feature {
                properties: r.refs(2)?,
            }
        }
        MIRROR => {
            r.head_as()?;
            r.u32()?;
            r.refs(2)?;
            r.u32()?;
            let features = r.refs(2)?;
            Body::Mirror {
                features,
                plane: r.at_end(4)?.reference()?,
            }
        }
        RECTANGULAR_PATTERN | CIRCULAR_PATTERN => {
            r.head_as()?;
            r.u32()?;
            r.refs(2)?;
            r.u32()?;
            let features = r.refs(2)?;
            let head = (0..6).map(|_| r.reference()).collect::<Result<_, _>>()?;
            r.skip(1)?;
            let mut tail = Vec::new();
            while let Ok(x) = r.reference() {
                tail.push(x);
            }
            Body::Pattern {
                features,
                head,
                tail,
            }
        }
        INT_PARAMETER => {
            r.head_b()?;
            r.c.text16()?;
            r.u32()?;
            Body::IntParameter { value: r.u32()? }
        }
        INT_LINK => {
            r.head_a()?;
            r.u32()?;
            Body::IntLink {
                parameter: r.reference()?,
                int: r.reference()?,
            }
        }
        EDGE_DIRECTION => {
            r.head_as()?;
            let reversed = r.reference()?;
            let mut e = r.at_end(57)?;
            let v = (0..3).map(|_| e.f64()).collect::<Result<Vec<_>, _>>()?;
            Body::EdgeDirection {
                reversed,
                vector: three(&v),
            }
        }
        PLANE => {
            let mut e = r.at_end(72)?;
            let v = (0..9).map(|_| e.f64()).collect::<Result<Vec<_>, _>>()?;
            Body::Plane {
                origin: three(&v[0..3]),
                dir_u: three(&v[3..6]),
                dir_v: three(&v[6..9]),
            }
        }
        // the surface of a face an extrude ends at: a plane when tagged 1, 25 (FORMAT.md
        // "Extrude"); other surfaces are not read
        FACE_SURFACE => {
            let mut e = r.at_end(81)?;
            if e.c.u8()? != 1 || e.c.u32()? != 25 {
                return Ok(Some(Body::Undecoded));
            }
            let mut e = r.at_end(72)?;
            let v = (0..9).map(|_| e.f64()).collect::<Result<Vec<_>, _>>()?;
            Body::Plane {
                origin: three(&v[0..3]),
                dir_u: three(&v[3..6]),
                dir_v: three(&v[6..9]),
            }
        }
        OPERATION | EXTENT | REVOLVE_SIDE | REVOLVE_SETTING | CHAMFER_KIND | HOLE_KIND
        | SHELL_SIDE | SWEEP_KIND | SWEEP_ORIENTATION | SWEEP_SETTING | SPLIT_KIND | SPLIT_TOOL
        | LOFT_CONDITION | LOFT_KIND => {
            r.head_b()?;
            r.c.u16()?;
            Body::Enum {
                value: r.c.u16()? as u32,
            }
        }
        BOOLEAN | SPLIT_SIDE => Body::Boolean {
            value: r.at_end(1)?.c.u8()? != 0,
        },
        DIRECTION => {
            r.at_end(24)?;
            Body::Direction
        }
        AXIS => {
            let mut e = r.at_end(49)?;
            let v = (0..6).map(|_| e.f64()).collect::<Result<Vec<_>, _>>()?;
            Body::Axis {
                origin: three(&v[0..3]),
                direction: three(&v[3..6]),
            }
        }
        PATCH => Body::Patch,
        BOUND | PATH_BOUND => {
            r.head_as()?;
            let loops = r.refs(2)?;
            let mut e = r.at_end(8)?;
            Body::Bound {
                loops,
                sketch: e.reference()?,
                patch: e.reference()?,
            }
        }
        LOOP => {
            r.skip(10)?;
            let outer = r.u32()? & 0x8 != 0;
            r.skip(lp)?;
            Body::Loop {
                items: r.refs(2)?,
                outer,
            }
        }
        ENTITY_REFERENCE => {
            r.skip(18 + lp)?;
            let entity = r.u32()?;
            r.skip(8)?;
            let start = r.u32()?;
            r.skip(8)?;
            let end = r.u32()?;
            r.skip(4)?;
            let forward = r.c.u8()? == 1;
            Body::EntityReference {
                entity,
                start,
                end,
                forward,
                sketch: r.reference()?,
            }
        }
        FILLET_SETS => {
            r.head_b()?;
            Body::FilletSets { sets: r.refs(2)? }
        }
        FILLET_SET => {
            r.head_b()?;
            Body::FilletSet {
                edges: r.reference()?,
                radius: r.reference()?,
            }
        }
        EDGE_COLLECTION => {
            r.head_b()?;
            Body::EdgeCollection { items: r.refs(2)? }
        }
        HOLE_CENTRES => {
            r.head_b()?;
            Body::HoleCentres { points: r.refs(2)? }
        }
        // a chamfer has one too (the face of its first distance): one that is laid out
        // differently is left undecoded, not counted as failed
        FACE_COLLECTION => {
            r.head_b()?;
            match r.refs(2) {
                Ok(items) => Body::FaceCollection { items },
                Err(_) => Body::Undecoded,
            }
        }
        THICKNESS_SETS => {
            r.head_b()?;
            Body::ThicknessSets { sets: r.refs(2)? }
        }
        LEFT_OUT_COPIES => {
            r.head_a()?;
            // before the list: no u32 0xFFFFFFFF (files up to 2018), one (2019) or two (2022)
            let mut kind = r.c.u16()?;
            let mut empty = 0;
            while (kind, r.c.u16()?) == (0xFFFF, 0xFFFF) && empty < 4 {
                kind = r.c.u16()?;
                empty += 1;
            }
            let n = r.c.u32()? as usize;
            if kind != 4 || n > r.c.data.len() {
                Body::Undecoded
            } else {
                if n > 0 {
                    r.skip(8)?;
                }
                let mut copies = Vec::with_capacity(n);
                for _ in 0..n {
                    copies.push((r.c.u32()?, r.c.u32()?));
                }
                Body::LeftOutCopies { copies }
            }
        }
        LOFT_SECTIONS => {
            r.head_b()?;
            let sections = r.refs(2)?;
            r.done()?;
            Body::LoftSections { sections }
        }
        LOFT_SECTION => {
            r.head_b()?;
            r.reference()?;
            r.skip(1)?;
            let condition = r.reference()?;
            let weight = r.reference()?;
            let angle = r.reference()?;
            // u32 0, an empty list of kind 7, a u32, a boolean (none on a rail)
            r.skip(20)?;
            r.done()?;
            Body::LoftSection {
                condition,
                weight,
                angle,
            }
        }
        LOFT_SECTION_PATCH => {
            r.head_a()?;
            r.skip(4)?;
            let section = r.reference()?;
            let patch = r.reference()?;
            r.done()?;
            Body::LoftSectionPatch { section, patch }
        }
        SPLIT_BODY => {
            r.head_b()?;
            match r.refs(2) {
                Ok(bodies) => Body::Bodies { bodies },
                Err(_) => Body::Undecoded,
            }
        }
        BODIES => {
            r.head_b()?;
            match r.refs(2) {
                Ok(bodies) => Body::Bodies { bodies },
                Err(_) => Body::Undecoded,
            }
        }
        THREAD_NOTE => {
            r.skip(14 + lp)?;
            let owner = r.reference()?;
            r.skip(8)?;
            r.c.text16()?;
            Body::ThreadNote {
                owner,
                designation: r.c.text16()?,
            }
        }
        EDGE_ITEM => {
            r.head_b()?;
            let n = r.list_count(2)?;
            Body::EdgeItem {
                ids: (0..n).map(|_| r.u32()).collect::<Result<_, _>>()?,
            }
        }
        EDGE_ID => {
            r.head_a()?;
            Body::EdgeId {
                key: r.at_end(4)?.reference()?,
            }
        }
        FACE_ITEM => {
            r.head_b()?;
            let n = r.list_count(2)?;
            Body::FaceItem {
                ids: (0..n).map(|_| r.u32()).collect::<Result<_, _>>()?,
            }
        }
        // from the end: reference; n × (reference table, u32 key); u32 n; (reference table,
        // u32 key of the face) (FORMAT.md "Extrude")
        FACE_ID => {
            r.head_a()?;
            let data = r.c.data;
            let len = data.len();
            let u = |k: usize| u32::from_le_bytes([data[k], data[k + 1], data[k + 2], data[k + 3]]);
            let mut found = Vec::new();
            let mut n = 0;
            while 16 + 8 * n <= len {
                let q = len - 8 - 8 * n;
                if u(q) as usize == n {
                    let refs: Vec<u32> = std::iter::once(u(q - 8))
                        .chain((0..n).map(|i| u(q + 4 + 8 * i)))
                        .collect();
                    if refs
                        .iter()
                        .all(|r| r & 0x8000_0000 != 0 && r & 0x7FFF_FFFF == refs[0] & 0x7FFF_FFFF)
                    {
                        found.push((u(q - 8) & 0x7FFF_FFFF, u(q - 4)));
                    }
                }
                n += 1;
            }
            match found[..] {
                [(table, key)] => Body::FaceId { table, key },
                _ => Body::Undecoded,
            }
        }
        NAME_TABLE => {
            r.skip(6)?;
            r.reference()?;
            r.u32()?;
            let n = r.u32()?;
            let mut entries: Vec<(u32, u32)> = Vec::new();
            for _ in 0..n {
                let key = r.u32()?;
                let value = r.reference()?;
                match entries.iter_mut().find(|(k, _)| *k == key) {
                    Some(e) => e.1 = value,
                    None => entries.push((key, value)),
                }
            }
            Body::NameTable { entries }
        }
        NAME_ENTRY | NAME_ENTRY_F4 => {
            r.skip(6)?;
            r.u32()?;
            r.refs(2)?;
            r.skip(28)?;
            r.skip(17)?;
            let n = r.list_count(2)?;
            let makers = (0..n)
                .map(|_| Ok((r.u32()?, r.u32()?)))
                .collect::<Result<Vec<_>, Error>>()?;
            for _ in 0..r.u32()? {
                r.skip(9)?;
            }
            let n = r.list_count(2)?;
            r.skip(n.saturating_mul(8))?;
            r.skip(12)?;
            Body::NameEntry {
                makers,
                entity: r.u32()?,
                kind: r.u32()?,
            }
        }
        NAME_EDGE_BETWEEN => {
            r.skip(6)?;
            r.u32()?;
            r.refs(2)?;
            r.skip(28)?;
            r.skip(17)?;
            let n = r.list_count(2)?;
            r.skip(n.saturating_mul(8))?;
            for _ in 0..r.u32()? {
                r.skip(9)?;
            }
            let n = r.u32()?;
            if n > 16 {
                return err(format!("an edge between {n} faces"));
            }
            let faces = (0..n)
                .map(|_| Ok((r.reference()?, r.u32()?)))
                .collect::<Result<Vec<_>, Error>>()?;
            r.done()?;
            Body::NameEdgeBetween { faces }
        }
        NAME_FACE | NAME_FACE_06 | NAME_BLEND_FACE | NAME_BLEND_FACE_8E => {
            r.skip(6)?;
            r.u32()?;
            r.refs(2)?;
            r.skip(28)?;
            let n = r.list_count(2)?;
            let makers = (0..n)
                .map(|_| Ok((r.u32()?, r.u32()?)))
                .collect::<Result<Vec<_>, Error>>()?;
            let steps = r.u32()? as usize;
            if steps > 64 {
                return err(format!("a face name with {steps} steps"));
            }
            r.skip(steps * 8)?;
            match type_id {
                NAME_FACE | NAME_FACE_06 => {
                    r.u32()?;
                    Body::NameFace {
                        makers,
                        entity: r.u32()?,
                        kind: r.u32()?,
                    }
                }
                NAME_BLEND_FACE => {
                    let key = r.u32()?;
                    r.done()?;
                    Body::NameBlendFace {
                        makers,
                        keys: vec![key],
                    }
                }
                _ => {
                    // how many edges were blended as one, then their keys
                    let along = r.c.u8()?;
                    let n = r.u32()?;
                    if n > 64 {
                        return err(format!("a blend face of {n} edges"));
                    }
                    let keys = (0..n).map(|_| r.u32()).collect::<Result<Vec<_>, Error>>()?;
                    Body::NameBlendFace {
                        makers,
                        keys: if along == 1 { keys } else { Vec::new() },
                    }
                }
            }
        }
        DISTANCE | ANGLE => {
            let (parameter, parameter_is_ref) = r.head_constraint()?;
            r.u32()?;
            Body::Constraint {
                parameter,
                parameter_is_ref,
                items: vec![r.reference()?, r.reference()?],
            }
        }
        POINT_DISTANCE => {
            // the header's parameter field is not a reference here; the parameter follows the points
            r.head_constraint()?;
            let items = vec![r.reference()?, r.reference()?];
            Body::Constraint {
                parameter: r.reference()?,
                parameter_is_ref: true,
                items,
            }
        }
        DIAMETER | RADIUS => {
            let (parameter, parameter_is_ref) = r.head_constraint()?;
            Body::Constraint {
                parameter,
                parameter_is_ref,
                items: vec![r.at_end(20)?.reference()?],
            }
        }
        _ => match constraint_arity(type_id) {
            Some(count) => {
                let (parameter, parameter_is_ref) = r.head_constraint()?;
                Body::Constraint {
                    parameter,
                    parameter_is_ref,
                    items: (0..count)
                        .map(|_| r.reference())
                        .collect::<Result<_, _>>()?,
                }
            }
            None => return Ok(None),
        },
    }))
}

/// Health of the decoding: how much of the design segment was understood.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Health {
    pub nodes: usize,
    pub decoded: usize,
    pub failed: usize,
    pub failed_types: Vec<String>,
    pub unnamed_types: usize,
}

/// All nodes of the design segment, decoded where a layout is known.
pub struct Model<'a> {
    pub layout: &'a Layout,
    raw: &'a [RawNode],
    records: Vec<Option<Record>>,
    /// node number -> message
    pub failed: BTreeMap<u32, String>,
    unnamed: BTreeSet<String>,
}

impl<'a> Model<'a> {
    /// The bytes of the first node of the type `type_id`, decoded or not.
    pub fn bytes_of(&self, type_id: &str) -> Option<&'a [u8]> {
        self.raw
            .iter()
            .find(|n| n.type_id == type_id)
            .map(|n| n.data.as_slice())
    }

    pub fn new(raw: &'a [RawNode], layout: &'a Layout) -> Self {
        let mut records = Vec::with_capacity(raw.len());
        let mut failed = BTreeMap::new();
        let mut unnamed = BTreeSet::new();
        for n in raw {
            let mut r = Reader::new(&n.data, layout);
            records.push(match decode(&n.type_id, &mut r) {
                Ok(Some(body)) => Some(Record {
                    number: n.number,
                    type_id: n.type_id.clone(),
                    index: r.index,
                    body,
                }),
                Ok(None) => {
                    unnamed.insert(n.type_id.clone());
                    Some(Record {
                        number: n.number,
                        type_id: n.type_id.clone(),
                        index: None,
                        body: Body::Undecoded,
                    })
                }
                Err(Error::Format(e)) => {
                    failed.insert(n.number, format!("{}: {e}", n.type_id));
                    None
                }
            });
        }
        Model {
            layout,
            raw,
            records,
            failed,
            unnamed,
        }
    }

    /// The decoded record with that node number, or `None`.
    pub fn get(&self, number: u32) -> Option<&Record> {
        let r = self
            .records
            .get((number as usize).checked_sub(1)?)?
            .as_ref()?;
        (r.body != Body::Undecoded).then_some(r)
    }

    /// The decoded record with that node number when it is of the given type.
    pub fn get_as(&self, number: u32, type_id: &str) -> Option<&Record> {
        self.get(number).filter(|r| r.type_id == type_id)
    }

    pub fn type_of(&self, number: u32) -> Option<&'a str> {
        Some(
            self.raw
                .get((number as usize).checked_sub(1)?)?
                .type_id
                .as_str(),
        )
    }

    /// Whether a feature node is switched off: bit 0x4 of the flags of its header A
    /// (FORMAT.md "Features that are not in the body").
    pub fn switched_off(&self, number: u32) -> bool {
        (number as usize)
            .checked_sub(1)
            .and_then(|i| self.raw.get(i))
            .and_then(|n| n.data.get(10))
            .is_some_and(|flags| flags & 0x04 != 0)
    }

    /// Whether the file shows a sketch (2D or 3D): bit [`layouts::SKETCH_SHOWN`] of the flags
    /// of its header A (FORMAT.md "Sketch", "Shown or hidden"). None when the node is not there.
    pub fn sketch_shown(&self, number: u32) -> Option<bool> {
        let data = &self.raw.get((number as usize).checked_sub(1)?)?.data;
        let flags = u32::from_le_bytes(data.get(10..14)?.try_into().ok()?);
        Some(flags & crate::layouts::SKETCH_SHOWN != 0)
    }

    /// The numbers of the nodes of a type, decoded or not, in node order.
    pub fn numbers_of<'s>(&'s self, type_id: &'s str) -> impl Iterator<Item = u32> + 's {
        self.raw
            .iter()
            .filter(move |n| n.type_id == type_id)
            .map(|n| n.number)
    }

    /// The bytes of a node as they lie in the file, decoded or not.
    pub fn bytes(&self, number: u32) -> Option<&'a [u8]> {
        Some(self.raw.get((number as usize).checked_sub(1)?)?.data.as_slice())
    }

    /// The `index` (header A) of a node that has no decoder, such as a body node.
    pub fn index_of(&self, number: u32) -> Option<u32> {
        let n = self.raw.get((number as usize).checked_sub(1)?)?;
        let at = self.layout.head_a() - 4;
        Some(u32::from_le_bytes(n.data.get(at..at + 4)?.try_into().ok()?))
    }

    /// The vector of a direction node (`ce52df40`).
    pub fn direction(&self, number: u32) -> Option<[f64; 3]> {
        let n = self.raw.get((number as usize).checked_sub(1)?)?;
        if n.type_id != DIRECTION {
            return None;
        }
        let mut r = Reader::new(&n.data, self.layout).at_end(24).ok()?;
        let v = (0..3)
            .map(|_| r.f64())
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        Some(three(&v))
    }

    /// Every record, decoded or not, in node order.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.iter().flatten()
    }

    /// The decoded records of the given types, in node order.
    pub fn of_type<'s>(&'s self, types: &'s [&str]) -> impl Iterator<Item = &'s Record> + 's {
        self.records()
            .filter(move |r| r.body != Body::Undecoded && types.contains(&r.type_id.as_str()))
    }

    /// Whether a type has a decoder.
    pub fn known_type(type_id: &str) -> bool {
        const KNOWN: [&str; 70] = [
            ELLIPSE,
            FIT_SPLINE,
            CURVE,
            LOFT_SECTIONS,
            LOFT_SECTION,
            LOFT_SECTION_PATCH,
            LOFT_CONDITION,
            LOFT_KIND,
            SPLIT_KIND,
            SPLIT_TOOL,
            SPLIT_SIDE,
            SPLIT_BODY,
            LEFT_OUT_COPIES,
            BODIES,
            PATH_BOUND,
            SWEEP_KIND,
            SWEEP_ORIENTATION,
            SWEEP_SETTING,
            SHELL_SIDE,
            FACE_COLLECTION,
            THICKNESS_SETS,
            RECTANGULAR_PATTERN,
            CIRCULAR_PATTERN,
            INT_PARAMETER,
            INT_LINK,
            EDGE_DIRECTION,
            CHAMFER_KIND,
            UNIT,
            PARAMETER,
            FORMULA_NUMBER,
            FORMULA_PARAMETER,
            SKETCH,
            TRANSFORM,
            FACE_PLACEMENT,
            POINT,
            LINE,
            CIRCLE,
            ENTITY_ATTRIBUTE,
            PROJECTION_LINK,
            LABEL,
            FEATURE,
            MIRROR,
            PLANE,
            FACE_SURFACE,
            FACE_ITEM,
            FACE_ID,
            OPERATION,
            EXTENT,
            BOOLEAN,
            DIRECTION,
            AXIS,
            REVOLVE_SIDE,
            REVOLVE_SETTING,
            PATCH,
            BOUND,
            LOOP,
            ENTITY_REFERENCE,
            FILLET_SETS,
            FILLET_SET,
            EDGE_COLLECTION,
            EDGE_ITEM,
            EDGE_ID,
            NAME_TABLE,
            NAME_ENTRY,
            NAME_ENTRY_F4,
            NAME_EDGE_BETWEEN,
            NAME_FACE,
            NAME_FACE_06,
            NAME_BLEND_FACE,
            NAME_BLEND_FACE_8E,
        ];
        KNOWN.contains(&type_id) || is_dimension(type_id) || constraint_arity(type_id).is_some()
    }

    /// The sketch of a sketch curve of a type that has no decoder, read from the shared header.
    pub fn sketch_by_header(&self, number: u32) -> Option<u32> {
        let n = self.raw.get((number as usize).checked_sub(1)?)?;
        let mut r = Reader::new(&n.data, self.layout);
        r.head_bf().ok()?;
        r.reference().ok()
    }

    /// The entity references of a constraint of a type without a decoder, read after the
    /// constraint header: `count` references, or `None` when the node is too short.
    pub fn constraint_refs(
        &self,
        number: u32,
        skip: usize,
        count: usize,
    ) -> Option<(u32, bool, Vec<u32>)> {
        let n = self.raw.get((number as usize).checked_sub(1)?)?;
        let mut r = Reader::new(&n.data, self.layout);
        let (parameter, is_ref) = r.head_constraint().ok()?;
        r.skip(skip).ok()?;
        let items = (0..count)
            .map(|_| r.reference())
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        Some((parameter, is_ref, items))
    }

    pub fn health(&self) -> Health {
        let undecoded = self.records().filter(|r| r.body == Body::Undecoded).count();
        let failed_types: BTreeSet<&str> = self
            .failed
            .keys()
            .filter_map(|&k| self.type_of(k))
            .collect();
        Health {
            nodes: self.raw.len(),
            decoded: self.raw.len() - self.failed.len() - undecoded,
            failed: self.failed.len(),
            failed_types: failed_types.into_iter().map(String::from).collect(),
            unnamed_types: self.unnamed.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::RawNode;
    use crate::layouts::Layout;

    fn node(type_id: &str, hex: &str) -> RawNode {
        let data = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        RawNode {
            number: 1,
            type_id: type_id.into(),
            data,
        }
    }

    /// The nodes of sketch curves, put together here field by field (FORMAT.md "Ellipses and
    /// splines"): header BF, sketch, points, the curve tail of the release, then the curve.
    fn curve_node(type_id: &str, year: u32, tail: &[u8]) -> RawNode {
        let l = Layout::for_year(year);
        let mut d = vec![0u8; 6];
        let word = |d: &mut Vec<u8>, v: u32| d.extend(v.to_le_bytes());
        word(&mut d, 0x8000_0009); // first attribute
        word(&mut d, 0x0002_0200);
        d.extend(vec![0; l.content_pad]);
        word(&mut d, 0x8000_0003);
        word(&mut d, 7); // index
        d.extend(vec![0xff; l.header_pad]);
        word(&mut d, 0x0008_0040); // construction, reference
        word(&mut d, 0x8000_0020); // sketch
        d.extend([2, 0, 0, 0x30]);
        word(&mut d, 2);
        d.extend([0u8; 8]);
        word(&mut d, 0x8000_0021);
        word(&mut d, 0x8000_0022);
        if l.curve_counted {
            word(&mut d, 1);
            word(&mut d, 0);
            d.extend([2, 0, 0, 0x30, 0, 0, 0, 0]);
            d.extend([2, 0, 0, 0x30, 1, 0, 0, 0]);
            d.extend([0u8; 8]);
            word(&mut d, 0x8000_0030);
        } else {
            d.extend([2, 0, 0, 0x30, 0, 0, 0, 0]);
        }
        d.extend(tail);
        RawNode {
            number: 1,
            type_id: type_id.into(),
            data: d,
        }
    }

    fn numbers(count: u32, values: &[f64]) -> Vec<u8> {
        let mut d = Vec::new();
        for v in [count, count + 1, 8] {
            d.extend(v.to_le_bytes());
        }
        d.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        d
    }

    fn spline_block() -> Vec<u8> {
        let mut d = 2u32.to_le_bytes().to_vec();
        d.extend(1e-9f64.to_le_bytes());
        d.extend(numbers(6, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        d.extend(numbers(3, &[1.0, 0.5, 1.0]));
        d.extend(numbers(3, &[0.0, 0.0, 1.0, 2.0, 3.0, 0.0]));
        d.extend(1e-12f64.to_le_bytes());
        d.extend([1, 0, 0, 0, 1, 0, 0, 0]);
        d.extend([0.0f64, 1.0].iter().flat_map(|v| v.to_le_bytes()));
        d
    }

    #[test]
    fn reads_ellipses_and_splines() {
        let curve = Nurbs {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            weights: vec![1.0, 0.5, 1.0],
            points: vec![[0.0, 0.0], [1.0, 2.0], [3.0, 0.0]],
        };
        for year in [2016, 2019, 2020, 2022, 2024] {
            let layout = Layout::for_year(year);
            // an ellipse: centre, direction, the two half-axes, closed
            let mut tail = 0x8000_0023u32.to_le_bytes().to_vec();
            tail.extend([0.6f64, 0.8, 4.0, 2.5].iter().flat_map(|v| v.to_le_bytes()));
            tail.push(0);
            let raw = [curve_node(ELLIPSE, year, &tail)];
            let m = Model::new(&raw, &layout);
            let want = Body::Ellipse {
                sketch: 0x20,
                points: vec![0x21, 0x22],
                center: 0x23,
                direction: [0.6, 0.8],
                radii: [4.0, 2.5],
                closed: false,
                construction: true,
                reference: true,
            };
            assert_eq!(
                m.get(1).map(|r| &r.body),
                Some(&want),
                "{year}: {:?}",
                m.failed
            );
            assert_eq!(m.get(1).and_then(|r| r.index), Some(7));

            // a spline with fit points: two handles, the order of its points, 8 bytes, the curve
            let mut tail = vec![0u8; 28];
            tail.extend([2, 0, 0, 0x30, 2, 0, 0, 0]);
            tail.extend([0u8; 8]);
            tail.extend([0, 0, 0, 0, 1, 0, 0, 0]);
            tail.extend([0u8; 8]);
            tail.extend(spline_block());
            tail.extend([9u8; 40]); // what follows the curve is not read
            let raw = [curve_node(FIT_SPLINE, year, &tail)];
            let m = Model::new(&raw, &layout);
            let spline = |curve: Option<Nurbs>, stored: u32| Body::Spline {
                sketch: 0x20,
                points: vec![0x21, 0x22],
                range: if curve.is_some() {
                    [0.0, 1.0]
                } else {
                    [0.0; 2]
                },
                curve,
                stored,
                construction: true,
                reference: true,
            };
            assert_eq!(
                m.get(1).map(|r| &r.body),
                Some(&spline(Some(curve.clone()), 0)),
                "{year}: {:?}",
                m.failed
            );

            // any other curve: in the node (kind 4), or in the store under a number (kind 5)
            let mut tail = [4u32, 0, 0]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<u8>>();
            tail.extend(spline_block());
            tail.extend(numbers(0, &[]));
            let raw = [curve_node(CURVE, year, &tail)];
            let m = Model::new(&raw, &layout);
            assert_eq!(
                m.get(1).map(|r| &r.body),
                Some(&spline(Some(curve.clone()), 0)),
                "{year}: {:?}",
                m.failed
            );
            let tail: Vec<u8> = [5u32, 0, 0x850]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            let raw = [curve_node(CURVE, year, &tail)];
            let m = Model::new(&raw, &layout);
            assert_eq!(
                m.get(1).map(|r| &r.body),
                Some(&spline(None, 0x850)),
                "{year}: {:?}",
                m.failed
            );
        }
    }

    /// The bytes of `M178-1001.ipt` (2017, 2022) and `Motherboard PCB.ipt` (2019), FORMAT.md
    /// "Patterns".
    #[test]
    fn reads_the_copies_a_pattern_leaves_out() {
        let cases = [
            (2017, "00000000e7020000000000020000030000809c0000000400003002000000000000000000000002000000020000000300000002000000", vec![(2, 2), (3, 2)]),
            (2019, "00000000199e00000000000200000300008089210000ffffffff040000300100000000000000000000000100000003000000", vec![(1, 3)]),
            (2022, "00000000e7020000000000020000030000809c000000ffffffffffffffff0400003002000000000000000000000002000000020000000300000002000000", vec![(2, 2), (3, 2)]),
            (2017, "00000000e7020000000000020000030000809c0000000400003000000000", vec![]),
        ];
        for (year, hex, copies) in cases {
            let (raw, layout) = ([node(LEFT_OUT_COPIES, hex)], Layout::for_year(year));
            let m = Model::new(&raw, &layout);
            assert_eq!(
                m.get(1).map(|r| &r.body),
                Some(&Body::LeftOutCopies { copies }),
                "{year}"
            );
        }
    }

    /// `Arm - effector hinge.ipt` (2016), the list of `Extrusion8`; `FlagPunch_Source.ipt`
    /// (2019), `1604946903179.ipt` (2021) and `5P.00.01.01-IB-VTP-Rudder-Split.ipt` (2024):
    /// from 2019 the header pad lies before the list (FORMAT.md "The bodies a feature works
    /// on").
    #[test]
    fn reads_the_bodies_a_feature_works_on() {
        let cases = [
            (2016, "00000000ac16000000000000000003000080b90000000200003001000000010000000000000042020080", vec![578]),
            (2019, "00000000110900000000000000004102008008000000ffffffff020000300100000001000000000000009b020080", vec![667]),
            (2021, "00000000a2050000000000000000030000805a000000ffffffffc6090000020000300100000001000000000000000a000080", vec![10]),
            (2024, "00000000b93b0000000002000000000000000300008092010000fffffffff30a0000020000300200000002000000100000007a0000807b000080", vec![122, 123]),
        ];
        for (year, hex, bodies) in cases {
            let (raw, layout) = ([node(BODIES, hex)], Layout::for_year(year));
            let m = Model::new(&raw, &layout);
            assert_eq!(
                m.get(1).map(|r| &r.body),
                Some(&Body::Bodies { bodies }),
                "{year}"
            );
        }
    }
    /// The list of sections, one section and the node that ties it to its patch, from
    /// `Talon for encoder.ipt` (2019) and `Wednsday02-09-2026.ipt` (2026): FORMAT.md "Loft".
    #[test]
    fn reads_the_sections_of_a_loft() {
        let cases = [
            (
                2019,
                "000000000a03000000000000000003000080c2000000ffffffff02000030020000000200000000000000bc000080c6000080",
                "000000001803600400800042002103000080c9000000ffffffff6104008000ba000080bd000080be00008000000000070000300000000001000000bb000080",
                "000000003303000000000002000003000080cc000000ffffffffbc000080b7000080",
                (vec![188, 198], (186, 189, 190), (188, 183)),
            ),
            (
                2026,
                "00000000fa000000000000000000000000000300008048000000ffffffffbd0b0000020000300200000002000000100000005700008061000080",
                "000000000801980000800042002100000000030000804f000000ffffffffbd0b000099000080005500008058000080590000800000000007000030000000000100000056000080",
                "0000000023010000000000020000000000000300008052000000ffffffff5700008052000080",
                (vec![87, 97], (85, 88, 89), (87, 82)),
            ),
        ];
        for (year, list, section, tie, (sections, (condition, weight, angle), (of, patch))) in cases
        {
            let layout = Layout::for_year(year);
            let raw = [node(LOFT_SECTIONS, list)];
            assert_eq!(
                Model::new(&raw, &layout).get(1).map(|r| &r.body),
                Some(&Body::LoftSections { sections }),
                "{year}"
            );
            let raw = [node(LOFT_SECTION, section)];
            assert_eq!(
                Model::new(&raw, &layout).get(1).map(|r| &r.body),
                Some(&Body::LoftSection {
                    condition,
                    weight,
                    angle
                }),
                "{year}"
            );
            let raw = [node(LOFT_SECTION_PATCH, tie)];
            assert_eq!(
                Model::new(&raw, &layout).get(1).map(|r| &r.body),
                Some(&Body::LoftSectionPatch { section: of, patch }),
                "{year}"
            );
        }
    }
}

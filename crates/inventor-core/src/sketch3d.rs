//! What a 3D sketch `3ae9d8da` holds (FORMAT.md "3D sketches"): its points, lines and arcs
//! in the part's coordinates, and how many entities of each other kind. Read from the bytes of
//! the nodes; `nodes` decodes the types of points and lines for the work geometry they
//! also are.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::TAU;

use crate::geom::{add, cross, dot, mul, sub, V3};
use crate::layouts;
use crate::model::Wire;
use crate::nodes::{self as n, Model};

/// How far (mm) the end points of a line or an arc may lie from where its own numbers put
/// them.
const APART: f64 = 1e-5;

/// The types of curves and planes of a 3D sketch that are not read, and what they are.
const UNREAD_GEOMETRY: [(&str, &str); 4] = [
    ("7c44abde", "spline"),
    ("0b86ad43", OTHER_CURVE),
    ("9e43716b", OTHER_CURVE),
    (n::PLANE, "plane"),
];
const OTHER_CURVE: &str = "curve of a kind that is not read";

/// A 3D sketch as read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Read {
    /// Lines, arcs and the points no curve names, in the order of the sketch's list (mm).
    pub wires: Vec<Wire>,
    /// What was not read, by what it is, with its count: curves of other kinds, and lines
    /// and arcs whose numbers do not fit their end points.
    pub unread: BTreeMap<&'static str, usize>,
    /// How many constraints and dimensions the sketch has (every entity that is no geometry).
    pub constraints: usize,
}

fn norm(v: V3) -> f64 {
    dot(v, v).sqrt()
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn u32(&self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.0.get(at..at + 4)?.try_into().ok()?))
    }
    fn reference(&self, at: usize) -> Option<u32> {
        Some(self.u32(at)? & 0x7FFF_FFFF)
    }
    fn f64(&self, at: usize) -> Option<f64> {
        Some(f64::from_le_bytes(self.0.get(at..at + 8)?.try_into().ok()?))
    }
    fn v3(&self, at: usize) -> Option<V3> {
        let v = [self.f64(at)?, self.f64(at + 8)?, self.f64(at + 16)?];
        v.iter().all(|x| x.is_finite()).then_some(v)
    }
    /// A list of references of `kind` at `at`: the references and where the list ends.
    fn list(&self, at: usize, kind: u16) -> Option<(Vec<u32>, usize)> {
        if self.0.get(at..at + 2)? != kind.to_le_bytes() {
            return None;
        }
        let count = self.u32(at + 4)? as usize;
        let first = at + 8 + if count == 0 { 0 } else if kind == 8 { 4 } else { 8 };
        let end = first.checked_add(count.checked_mul(4)?)?;
        if end > self.0.len() {
            return None;
        }
        let refs = (0..count).map(|i| self.reference(first + 4 * i)).collect::<Option<_>>()?;
        Some((refs, end))
    }
}

/// The entities of the 3D sketch `number`, or `None` when its own node does not read.
pub fn read(m: &Model, number: u32) -> Option<Read> {
    let l = m.layout;
    let own = Bytes(m.bytes(number)?);
    let (entities, end) = own.list(l.head_a() + 4 + layouts::SKETCH3D_LIST_AT, 8)?;
    if end + layouts::SKETCH3D_TAIL != own.0.len() {
        return None;
    }
    // where an entity's geometry starts, when the entity is of this sketch
    let start = |b: &Bytes| {
        let at = l.head_b() + layouts::SKETCH3D_SKETCH_AT;
        (b.reference(at)? == number).then_some(at + 4 + l.sketch3d_extra())
    };
    let mm = |v: V3| mul(v, 10.0);
    // the points: where they are, and whether a curve names them
    let mut points: HashMap<u32, (V3, bool)> = HashMap::new();
    for &e in &entities {
        if m.type_of(e) != Some(n::WORK_POINT) {
            continue;
        }
        let point = (|| {
            let b = Bytes(m.bytes(e)?);
            let at = start(&b)?;
            let p = b.v3(at)?;
            let (ends, at) = b.list(at + 24, 2)?;
            let (centres, at) = b.list(at, 2)?;
            (at == b.0.len()).then_some((mm(p), ends.is_empty() && centres.is_empty()))
        })();
        if let Some(point) = point {
            points.insert(e, point);
        }
    }
    let at_point = |p: Option<&u32>, v: V3| {
        p.and_then(|p| points.get(p)).is_some_and(|(q, _)| norm(sub(*q, v)) <= APART)
    };
    let mut out = Read::default();
    let mut named: HashSet<u32> = HashSet::new();
    for &e in &entities {
        let kind = m.type_of(e).unwrap_or("");
        let wire = match kind {
            n::WORK_POINT => match points.get(&e) {
                Some((p, true)) => Ok(Some(Wire::Point(*p))),
                Some(_) => Ok(None),
                None => Err("point that does not read"),
            },
            n::AXIS | n::LINE_3D_MIDDLE => (|| {
                let b = Bytes(m.bytes(e)?);
                let (ends, at) = b.list(start(&b)?, 2)?;
                let (a, v) = (mm(b.v3(at)?), mm(b.v3(at + 24)?));
                // the last byte: 1 on a line between two points
                if at + 49 != b.0.len() || b.0[at + 48] != 1 || norm(v) <= APART {
                    return None;
                }
                let z = add(a, v);
                (at_point(ends.first(), a) && at_point(ends.get(1), z)).then(|| {
                    named.extend(ends);
                    Wire::Line { a, b: z }
                })
            })()
            .map(Some)
            .ok_or("line without two end points where its numbers put them"),
            n::ARC_3D => (|| {
                const ODD: &str = "arc without two end points where its numbers put them";
                let b = Bytes(m.bytes(e).ok_or(ODD)?);
                let (ends, at) = start(&b).and_then(|at| b.list(at, 2)).ok_or(ODD)?;
                let v = |k: usize| b.v3(at + 24 * k).ok_or(ODD);
                let f = |k: usize| b.f64(at + 72 + 8 * k).ok_or(ODD);
                let (centre, normal, x) = (mm(v(0)?), v(1)?, v(2)?);
                let (radius, from, to) = (f(0)? * 10.0, f(1)?, f(2)?);
                let sweep = to - from;
                let frame = (norm(normal) - 1.0).abs() < 1e-9
                    && (norm(x) - 1.0).abs() < 1e-9
                    && dot(normal, x).abs() < 1e-9;
                if at + 100 != b.0.len()
                    || !frame
                    || !(radius.is_finite() && radius > APART)
                    || !(sweep.is_finite() && sweep > 0.0)
                {
                    return Err(ODD);
                }
                if sweep >= TAU - 1e-9 {
                    return Err("circle");
                }
                let y = cross(normal, x);
                let on = |t: f64| add(centre, add(mul(x, radius * t.cos()), mul(y, radius * t.sin())));
                let (start, end) = (on(from), on(to));
                if !(at_point(ends.first(), start) && at_point(ends.get(1), end)) {
                    return Err(ODD);
                }
                named.extend(ends);
                named.extend(b.reference(at + 96));
                Ok(Some(Wire::Arc {
                    start,
                    through: on(from + sweep / 2.0),
                    end,
                    centre,
                    normal,
                    radius,
                }))
            })(),
            _ => match UNREAD_GEOMETRY.iter().find(|(t, _)| *t == kind) {
                Some((_, what)) => Err(*what),
                None => {
                    out.constraints += 1;
                    Ok(None)
                }
            },
        };
        match wire {
            Ok(Some(w)) => out.wires.push(w),
            Ok(None) => {}
            Err(what) => *out.unread.entry(what).or_default() += 1,
        }
    }
    // a point whose own lists are empty but that a curve read here names is an end all the same
    out.wires.retain(|w| match w {
        Wire::Point(p) => !named
            .iter()
            .any(|e| points.get(e).is_some_and(|(q, _)| q == p)),
        _ => true,
    });
    Some(out)
}

/// The points along an arc that SolidCraft keeps beside it for drawing: its ends and enough
/// between them to stay within 0.001 mm of the arc.
pub fn arc_points(w: &Wire) -> Vec<V3> {
    let Wire::Arc {
        start,
        through,
        end,
        centre,
        normal,
        radius,
    } = w
    else {
        return Vec::new();
    };
    let x = mul(sub(*start, *centre), 1.0 / radius);
    let y = cross(*normal, x);
    let angle = |p: V3| {
        let d = sub(p, *centre);
        dot(d, y).atan2(dot(d, x)).rem_euclid(TAU)
    };
    let sweep = match angle(*end) {
        a if a > 1e-12 => a,
        _ => TAU,
    };
    let step = 2.0 * (1.0 - 0.001 / radius).clamp(-1.0, 1.0).acos();
    let count = ((sweep / step.max(1e-4)).ceil() as usize).clamp(2, 4096);
    let mut out: Vec<V3> = (0..=count)
        .map(|i| {
            let t = sweep * i as f64 / count as f64;
            add(*centre, add(mul(x, radius * t.cos()), mul(y, radius * t.sin())))
        })
        .collect();
    // the ends and the middle exactly as the arc has them
    out[0] = *start;
    out[count] = *end;
    if count % 2 == 0 {
        out[count / 2] = *through;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::tests::{nodes, B};
    use crate::layouts::Layout;

    /// The head of an entity of the sketch in node 1: header B, flags, a u32, the sketch, and
    /// what releases from 2018 have after it.
    fn entity(l: &Layout) -> B {
        B::head(l).u32(0).u32(0).r(1).zeros(l.sketch3d_extra())
    }

    fn v(b: B, p: V3) -> B {
        p.iter().fold(b, |b, &x| b.f64(x))
    }

    /// A sketch as the files have it: the ends of a line and of an arc, the arc's centre, a
    /// point of its own, a constraint, a spline, a circle and a line whose second end lies
    /// elsewhere. Coordinates in cm.
    fn sketch(l: &Layout) -> Vec<crate::container::RawNode> {
        let point = |p: V3, ends: &[u32], centres: &[u32]| {
            (n::WORK_POINT, v(entity(l), p).list(2, ends).list(2, centres))
        };
        let line = |ends: &[u32], a: V3, d: V3| (n::AXIS, v(v(entity(l).list(2, ends), a), d).u8(1));
        let arc = |ends: &[u32], from: f64, to: f64| {
            let b = v(v(v(entity(l).list(2, ends), [1.0, 1.0, 0.5]), [0.0, 0.0, 1.0]), [-1.0, 0.0, 0.0]);
            (n::ARC_3D, b.f64(0.2).f64(from).f64(to).r(6))
        };
        nodes(vec![
            (
                n::SKETCH_3D,
                B::default()
                    .zeros(l.head_a())
                    .u32(0xFFFF_FFFF)
                    .u32(3)
                    .list(8, &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14])
                    .zeros(layouts::SKETCH3D_TAIL),
            ),
            point([0.0, 0.0, 0.0], &[8, 13], &[]),
            point([1.0, 2.0, 3.0], &[8], &[]),
            point([0.8, 1.0, 0.5], &[9], &[]),
            point([1.2, 1.0, 0.5], &[9], &[]),
            point([1.0, 1.0, 0.5], &[], &[9]),
            point([4.0, 5.0, 6.0], &[], &[]),
            line(&[2, 3], [0.0, 0.0, 0.0], [1.0, 2.0, 3.0]),
            arc(&[4, 5], 0.0, std::f64::consts::PI),
            ("c5538931", B::default().zeros(75)),
            ("7c44abde", B::default().zeros(600)),
            arc(&[], 0.0, TAU),
            line(&[2, 7], [0.0, 0.0, 0.0], [1.0, 2.0, 3.0]),
            // a line of a route: the same with the point at its middle
            (n::LINE_3D_MIDDLE, line(&[4, 5, 6], [0.8, 1.0, 0.5], [0.4, 0.0, 0.0]).1),
        ])
    }

    #[test]
    fn a_sketch_gives_its_lines_arcs_and_free_points() {
        for year in [2013, 2017, 2018, 2019, 2021, 2024, 2026] {
            let l = Layout::for_year(year);
            let raw = sketch(&l);
            let m = Model::new(&raw, &l);
            let r = read(&m, 1).unwrap();
            let near = |a: V3, b: V3| norm(sub(a, b)) < 1e-9;
            let [Wire::Point(free), Wire::Line { a, b }, Wire::Arc { start, through, end, centre, normal, radius }, Wire::Line { a: from, b: to }] =
                r.wires.as_slice()
            else {
                panic!("{year}: {:?}", r.wires);
            };
            assert!(near(*free, [40.0, 50.0, 60.0]));
            assert!(near(*from, [8.0, 10.0, 5.0]) && near(*to, [12.0, 10.0, 5.0]));
            assert!(near(*a, [0.0; 3]) && near(*b, [10.0, 20.0, 30.0]));
            // counter-clockwise about +z from the left end: through the lower side
            assert!(near(*start, [8.0, 10.0, 5.0]) && near(*end, [12.0, 10.0, 5.0]));
            assert!(near(*through, [10.0, 8.0, 5.0]) && near(*centre, [10.0, 10.0, 5.0]));
            assert!(near(*normal, [0.0, 0.0, 1.0]) && (radius - 2.0).abs() < 1e-12);
            assert_eq!(r.constraints, 1);
            let unread: Vec<(&str, usize)> = r.unread.iter().map(|(k, n)| (*k, *n)).collect();
            assert_eq!(
                unread,
                [("circle", 1), ("line without two end points where its numbers put them", 1), ("spline", 1)]
            );
        }
    }

    #[test]
    fn a_sketch_of_another_layout_gives_nothing() {
        // the bytes of 2019 read as 2016: no entity names the sketch where it should, so
        // none is taken
        let raw = sketch(&Layout::for_year(2019));
        let old = Layout::for_year(2016);
        let r = read(&Model::new(&raw, &old), 1).unwrap();
        assert!(r.wires.is_empty());
        assert_eq!(r.unread.values().sum::<usize>(), 12);
        // an entity list that ends past the node
        let l = Layout::for_year(2016);
        let mut raw = sketch(&l);
        raw[0].data.truncate(60);
        assert_eq!(read(&Model::new(&raw, &l), 1), None);
    }

    #[test]
    fn an_arc_is_shown_by_points_that_stay_on_it() {
        let arc = Wire::Arc {
            start: [8.0, 10.0, 5.0],
            through: [10.0, 8.0, 5.0],
            end: [12.0, 10.0, 5.0],
            centre: [10.0, 10.0, 5.0],
            normal: [0.0, 0.0, 1.0],
            radius: 2.0,
        };
        let shown = arc_points(&arc);
        // 3.6 degrees a step keeps a chord of radius 2 within 0.001 mm
        assert_eq!(shown.len(), 51);
        assert_eq!((shown[0], shown[25], shown[50]), ([8.0, 10.0, 5.0], [10.0, 8.0, 5.0], [12.0, 10.0, 5.0]));
        for p in &shown {
            assert!((norm(sub(*p, [10.0, 10.0, 5.0])) - 2.0).abs() < 1e-12 && p[1] <= 10.0);
        }
        assert!(arc_points(&Wire::Point([0.0; 3])).is_empty());
    }

    /// The 3D sketch of a fixture: five lines, after every other step, and the part is told.
    #[test]
    fn the_3d_sketch_of_a_fixture_is_carried_over() {
        let path = format!(
            "{}/../../tests/fixtures/nist/INV_nist_ftc_11_asme1_2021.ipt",
            env!("CARGO_MANIFEST_DIR")
        );
        let part = crate::import(&std::fs::read(path).unwrap(), None).unwrap();
        let Some(crate::model::Step::Sketch(s)) = part.steps.last() else {
            panic!("the last step is no sketch");
        };
        assert_eq!(s.name, "3D Sketch1");
        assert!(s.items.is_empty() && s.wires.len() == 5);
        assert!(s.wires.iter().all(|w| matches!(w, Wire::Line { .. })));
        let said: Vec<&str> = part
            .losses
            .iter()
            .filter(|l| l.code == "sketch3d")
            .map(|l| l.message.as_str())
            .collect();
        assert_eq!(said, ["3D Sketch1 is carried over as a 3D sketch with 5 lines, each where the file has it; nothing holds them there; its 14 constraints and dimensions are not carried over"]);
    }
}

//! The regions of a sketch that make up a profile (docs/inventor/MAPPING.md "Profiles").
//!
//! The curves of a sketch cut its plane into regions. A profile is given by closed loops of
//! curve pieces; this module finds the regions that lie in it and a point inside each.

use crate::curve::Flat;
use crate::geom::{hypot, Shape, V2};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::rc::Rc;

/// A piece of a sketch curve with a direction.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Line(V2, V2),
    /// From the angle `from` (radians) by `sweep`: counter-clockwise when positive, at most a
    /// full turn either way.
    Arc {
        c: V2,
        r: f64,
        from: f64,
        sweep: f64,
    },
    /// A spline from its parameter `from` to `to`, which may be the smaller one.
    Free {
        c: Rc<Flat>,
        from: f64,
        to: f64,
    },
}

/// A closed loop of a profile: its pieces end to end, and whether it is an outer loop (the
/// outline of a region) or an inner one (a hole).
#[derive(Debug, Clone, PartialEq)]
pub struct Loop {
    pub pieces: Vec<Piece>,
    pub outer: bool,
}

fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn dist(a: V2, b: V2) -> f64 {
    hypot(a[0] - b[0], a[1] - b[1])
}

impl Piece {
    fn of(shape: &Shape) -> Piece {
        match *shape {
            Shape::Segment(a, b) => Piece::Line(a, b),
            Shape::Circle(c, r) => Piece::Arc {
                c,
                r,
                from: 0.0,
                sweep: TAU,
            },
            Shape::Arc(c, r, from, to) => Piece::Arc {
                c,
                r,
                from,
                sweep: (to - from).min(TAU),
            },
            Shape::Free(ref c) => Piece::whole(c),
        }
    }

    /// A spline from its start to its end.
    pub fn whole(c: &Rc<Flat>) -> Piece {
        let (from, to) = c.range();
        Piece::Free {
            c: c.clone(),
            from,
            to,
        }
    }

    fn full(&self) -> bool {
        matches!(self, Piece::Arc { sweep, .. } if sweep.abs() >= TAU - 1e-12)
    }

    pub fn at(&self, t: f64) -> V2 {
        match *self {
            Piece::Line(a, b) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t],
            Piece::Arc { c, r, from, sweep } => {
                let a = from + sweep * t;
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            }
            Piece::Free { ref c, from, to } => c.at(from + (to - from) * t),
        }
    }

    fn length(&self) -> f64 {
        match *self {
            Piece::Line(a, b) => dist(a, b),
            Piece::Arc { r, sweep, .. } => r * sweep.abs(),
            Piece::Free { ref c, from, to } => c.length(from, to),
        }
    }

    /// Unit direction of travel at `t`.
    fn tangent(&self, t: f64) -> V2 {
        match *self {
            Piece::Line(a, b) => {
                let l = dist(a, b).max(f64::MIN_POSITIVE);
                [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
            }
            Piece::Arc { from, sweep, .. } => {
                let a = from + sweep * t;
                let s = sweep.signum();
                [-a.sin() * s, a.cos() * s]
            }
            Piece::Free { ref c, from, to } => {
                let d = c.tangent(from + (to - from) * t);
                if to < from {
                    [-d[0], -d[1]]
                } else {
                    d
                }
            }
        }
    }

    /// Positive when it bends to the left of its direction of travel (a spline: where it starts).
    fn curvature(&self) -> f64 {
        match *self {
            Piece::Line(..) => 0.0,
            Piece::Arc { r, sweep, .. } => sweep.signum() / r,
            Piece::Free { ref c, from, to } => {
                c.curvature(from) * if to < from { -1.0 } else { 1.0 }
            }
        }
    }

    fn part(&self, t0: f64, t1: f64) -> Piece {
        match *self {
            Piece::Line(..) => Piece::Line(self.at(t0), self.at(t1)),
            Piece::Arc { c, r, from, sweep } => Piece::Arc {
                c,
                r,
                from: from + sweep * t0,
                sweep: sweep * (t1 - t0),
            },
            Piece::Free { ref c, from, to } => Piece::Free {
                c: c.clone(),
                from: from + (to - from) * t0,
                to: from + (to - from) * t1,
            },
        }
    }

    pub fn reversed(&self) -> Piece {
        match *self {
            Piece::Line(a, b) => Piece::Line(b, a),
            Piece::Arc { c, r, from, sweep } => Piece::Arc {
                c,
                r,
                from: from + sweep,
                sweep: -sweep,
            },
            Piece::Free { ref c, from, to } => Piece::Free {
                c: c.clone(),
                from: to,
                to: from,
            },
        }
    }

    /// Where along the supporting line or circle `p` lies, measured like [`Piece::at`]; may be
    /// outside 0..1.
    fn along(&self, p: V2) -> f64 {
        match *self {
            Piece::Line(a, b) => {
                let d = sub(b, a);
                let l2 = d[0] * d[0] + d[1] * d[1];
                if l2 == 0.0 {
                    return 0.0;
                }
                ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2
            }
            Piece::Arc { c, from, sweep, .. } => {
                let a = (p[1] - c[1]).atan2(p[0] - c[0]);
                let turned = ((a - from) * sweep.signum()).rem_euclid(TAU);
                turned / sweep.abs()
            }
            // (of a spline: the nearest point of the piece itself)
            Piece::Free { ref c, from, to } => (c.nearest(p, from, to).0 - from) / (to - from),
        }
    }

    /// The parameter (0..1) of `p` when it lies on the piece within `tol`.
    fn param(&self, p: V2, tol: f64) -> Option<f64> {
        let len = self.length();
        if len <= 0.0 {
            return None;
        }
        let slack = tol / len;
        match *self {
            Piece::Line(..) => {
                let t = self.along(p);
                (t >= -slack && t <= 1.0 + slack && dist(self.at(t), p) <= tol)
                    .then(|| t.clamp(0.0, 1.0))
            }
            Piece::Arc { c, r, sweep, .. } => {
                if (dist(p, c) - r).abs() > tol {
                    return None;
                }
                let t = self.along(p);
                if t <= 1.0 + slack {
                    Some(t.min(1.0))
                } else if (TAU / sweep.abs() - t) <= slack {
                    // just before the start
                    Some(0.0)
                } else {
                    None
                }
            }
            Piece::Free { ref c, from, to } => {
                let (t, d) = c.nearest(p, from, to);
                (d <= tol).then(|| ((t - from) / (to - from)).clamp(0.0, 1.0))
            }
        }
    }

    fn distance(&self, p: V2) -> f64 {
        match *self {
            Piece::Line(..) => dist(self.at(self.along(p).clamp(0.0, 1.0)), p),
            Piece::Arc { c, r, .. } => {
                if self.along(p) <= 1.0 {
                    (dist(p, c) - r).abs()
                } else {
                    dist(self.at(0.0), p).min(dist(self.at(1.0), p))
                }
            }
            Piece::Free { ref c, from, to } => c.nearest(p, from, to).1,
        }
    }

    /// Its share of the signed area of a loop (Green's theorem).
    fn area(&self) -> f64 {
        match *self {
            Piece::Line(a, b) => (a[0] * b[1] - b[0] * a[1]) / 2.0,
            Piece::Arc { c, r, from, sweep } => {
                let to = from + sweep;
                (r * r * sweep + r * c[0] * (to.sin() - from.sin())
                    - r * c[1] * (to.cos() - from.cos()))
                    / 2.0
            }
            Piece::Free { ref c, from, to } => c.area(from, to),
        }
    }

    /// Where the ray from `o` along the unit direction `d` meets the line or circle the piece
    /// lies on: (distance along the ray, parameter on the piece). The parameter is within
    /// 0..1 on the piece itself; just before the start of an arc it is negative.
    fn hits(&self, o: V2, d: V2, out: &mut Vec<(f64, f64)>) {
        match *self {
            Piece::Line(a, b) => {
                let e = sub(b, a);
                let den = d[0] * e[1] - d[1] * e[0];
                if den.abs() < 1e-14 * hypot(e[0], e[1]) {
                    return;
                }
                let w = sub(a, o);
                out.push((
                    (w[0] * e[1] - w[1] * e[0]) / den,
                    (w[0] * d[1] - w[1] * d[0]) / den,
                ));
            }
            Piece::Arc { c, r, sweep, .. } => {
                let w = sub(o, c);
                let half = w[0] * d[0] + w[1] * d[1];
                let disc = half * half - (w[0] * w[0] + w[1] * w[1] - r * r);
                if disc <= 0.0 {
                    return;
                }
                let turn = TAU / sweep.abs();
                for t in [-half - disc.sqrt(), -half + disc.sqrt()] {
                    let mut s = self.along([o[0] + t * d[0], o[1] + t * d[1]]);
                    if s > (1.0 + turn) / 2.0 {
                        s -= turn;
                    }
                    out.push((t, if self.full() { s.clamp(0.0, 0.5) } else { s }));
                }
            }
            // the whole spline: beyond the piece the parameter is outside 0..1
            Piece::Free { ref c, from, to } => {
                for u in c.zeros(&|p| (p[0] - o[0]) * d[1] - (p[1] - o[1]) * d[0], None) {
                    let p = c.at(u);
                    out.push((
                        (p[0] - o[0]) * d[0] + (p[1] - o[1]) * d[1],
                        (u - from) / (to - from),
                    ));
                }
            }
        }
    }

    /// (min x, min y, max x, max y) of the curve it lies on, a little more or exactly.
    fn bounds(&self) -> [f64; 4] {
        match *self {
            Piece::Line(a, b) => [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[0].max(b[0]),
                a[1].max(b[1]),
            ],
            Piece::Arc { c, r, .. } => [c[0] - r, c[1] - r, c[0] + r, c[1] + r],
            Piece::Free { ref c, .. } => c.bbox,
        }
    }
}

/// The points two pieces' supporting lines or circles have in common. Curves that touch
/// within `touch` meet in the one point between them.
fn meet(p: &Piece, q: &Piece, touch: f64) -> Vec<V2> {
    match (p, q) {
        (Piece::Free { c, .. }, Piece::Free { c: other, .. }) => c.meets(other, touch),
        (Piece::Free { c, .. }, &Piece::Line(a, b)) => {
            let len = dist(a, b).max(f64::MIN_POSITIVE);
            let n = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
            let off = |x: V2| (x[0] - a[0]) * n[0] + (x[1] - a[1]) * n[1];
            let slope = |_: V2, d: V2| d[0] * n[0] + d[1] * n[1];
            // on the line itself: the foot of the point of the spline
            c.zeros(&off, Some((touch, &slope)))
                .into_iter()
                .map(|u| {
                    let x = c.at(u);
                    let h = off(x);
                    [x[0] - h * n[0], x[1] - h * n[1]]
                })
                .collect()
        }
        (Piece::Free { c, .. }, &Piece::Arc { c: m, r, .. }) => {
            let off = |x: V2| dist(x, m) - r;
            let slope = |x: V2, d: V2| {
                let l = dist(x, m).max(f64::MIN_POSITIVE);
                ((x[0] - m[0]) * d[0] + (x[1] - m[1]) * d[1]) / l
            };
            c.zeros(&off, Some((touch, &slope)))
                .into_iter()
                .map(|u| {
                    // on the circle itself
                    let x = c.at(u);
                    let l = dist(x, m).max(f64::MIN_POSITIVE);
                    [m[0] + (x[0] - m[0]) * r / l, m[1] + (x[1] - m[1]) * r / l]
                })
                .collect()
        }
        (_, Piece::Free { .. }) => meet(q, p, touch),
        (&Piece::Line(a, b), &Piece::Line(c, d)) => {
            let (e, f) = (sub(b, a), sub(d, c));
            let den = e[0] * f[1] - e[1] * f[0];
            if den.abs() <= 1e-12 * hypot(e[0], e[1]) * hypot(f[0], f[1]) {
                return Vec::new();
            }
            let w = sub(c, a);
            let t = (w[0] * f[1] - w[1] * f[0]) / den;
            vec![[a[0] + e[0] * t, a[1] + e[1] * t]]
        }
        (Piece::Line(..), &Piece::Arc { c, r, .. }) => {
            let foot = p.at(p.along(c));
            let h = dist(foot, c);
            if h > r + touch {
                Vec::new()
            } else if h >= r - touch {
                vec![foot]
            } else {
                let k = (r * r - h * h).sqrt();
                let t = p.tangent(0.0);
                vec![
                    [foot[0] - t[0] * k, foot[1] - t[1] * k],
                    [foot[0] + t[0] * k, foot[1] + t[1] * k],
                ]
            }
        }
        (Piece::Arc { .. }, Piece::Line(..)) => meet(q, p, touch),
        (&Piece::Arc { c: c1, r: r1, .. }, &Piece::Arc { c: c2, r: r2, .. }) => {
            let d = dist(c1, c2);
            if d <= touch.min(1e-12) || d > r1 + r2 + touch || d < (r1 - r2).abs() - touch {
                return Vec::new();
            }
            let u = [(c2[0] - c1[0]) / d, (c2[1] - c1[1]) / d];
            if d >= r1 + r2 - touch {
                let k = (d + r1 - r2) / 2.0;
                return vec![[c1[0] + u[0] * k, c1[1] + u[1] * k]];
            }
            if d <= (r1 - r2).abs() + touch {
                // one inside the other, touching on the far side of the smaller one's centre
                let k = if r1 > r2 {
                    (r1 + d + r2) / 2.0
                } else {
                    -(r1 + r2 - d) / 2.0
                };
                return vec![[c1[0] + u[0] * k, c1[1] + u[1] * k]];
            }
            let x = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
            let k = (r1 * r1 - x * x).max(0.0).sqrt();
            let m = [c1[0] + u[0] * x, c1[1] + u[1] * x];
            vec![
                [m[0] - u[1] * k, m[1] + u[0] * k],
                [m[0] + u[1] * k, m[1] - u[0] * k],
            ]
        }
    }
}

/// Is `p` inside the closed loop? Counted along rays in several directions; the majority
/// decides, so a ray through a corner does not.
fn inside(pieces: &[Piece], p: V2) -> bool {
    let mut votes = 0;
    let mut hits = Vec::new();
    for angle in [0.377, 1.913, 3.301, 4.397, 5.711] {
        let d = [f64::cos(angle), f64::sin(angle)];
        hits.clear();
        for piece in pieces {
            piece.hits(p, d, &mut hits);
        }
        // the end of a piece is the start of the next: counted there
        if hits
            .iter()
            .filter(|(t, s)| *t > 0.0 && (0.0..1.0).contains(s))
            .count()
            % 2
            == 1
        {
            votes += 1;
        }
    }
    votes >= 3
}

fn loop_area(pieces: &[Piece]) -> f64 {
    pieces.iter().map(Piece::area).sum()
}

/// Does the point lie in the profile? It does when the smallest loop around it is an outer
/// one: a hole takes away what lies in it, and an outer loop inside a hole is material again.
fn in_profile(loops: &[(f64, &Loop)], p: V2) -> bool {
    loops
        .iter()
        .filter(|(_, l)| inside(&l.pieces, p))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .is_some_and(|(_, l)| l.outer)
}

struct Edge {
    piece: Piece,
    from: usize,
    to: usize,
}

/// One point inside every region of a sketch that all of whose curves close into loops, with
/// the regions filled and the loops inside them holes (even and odd depth), and the number of
/// slivers left out. For a sheet-metal Plate or Face whose profile the file keeps no loops
/// of. An error where the curves do not close into loops one by one (a curve that is open, a
/// point where three meet, a spline).
pub fn closed_picks(curves: &[Shape]) -> Result<(Vec<V2>, usize), String> {
    let mut loose: Vec<Piece> = Vec::new();
    let mut loops: Vec<Vec<Piece>> = Vec::new();
    for shape in curves {
        match shape {
            Shape::Free(_) => return Err("a spline is in the sketch".into()),
            Shape::Circle(..) => loops.push(vec![Piece::of(shape)]),
            _ => {
                let piece = Piece::of(shape);
                if piece.length() > 1e-6 {
                    loose.push(piece);
                }
            }
        }
    }
    let tol = 1e-4;
    while let Some(first) = loose.pop() {
        let start = first.at(0.0);
        let mut at = first.at(1.0);
        let mut chain = vec![first];
        while dist(at, start) > tol {
            let next: Vec<usize> = (0..loose.len())
                .filter(|&i| dist(loose[i].at(0.0), at) <= tol || dist(loose[i].at(1.0), at) <= tol)
                .collect();
            let [i] = next.as_slice() else {
                return Err("its curves do not close into loops one by one".into());
            };
            let piece = loose.swap_remove(*i);
            let piece = if dist(piece.at(0.0), at) <= tol {
                piece
            } else {
                piece.reversed()
            };
            at = piece.at(1.0);
            chain.push(piece);
        }
        loops.push(chain);
    }
    if loops.is_empty() {
        return Err("its sketch has no closed loop".into());
    }
    let marked: Vec<Loop> = (0..loops.len())
        .map(|i| {
            let p = loops[i][0].at(0.5);
            let depth = (0..loops.len())
                .filter(|&j| j != i && inside(&loops[j], p))
                .count();
            Loop {
                pieces: loops[i].clone(),
                outer: depth % 2 == 0,
            }
        })
        .collect();
    picks_and_slivers(curves, &marked)
}

/// One point inside every region of the sketch that lies in the profile. `curves` are all the
/// curves that bound regions (the profile's own among them), `loops` the profile.
pub fn picks(curves: &[Shape], loops: &[Loop]) -> Result<Vec<V2>, String> {
    picks_and_slivers(curves, loops).map(|(points, _)| points)
}

/// As [`picks`], with the number of regions left out as slivers: regions with an area in which
/// no point keeps its distance from the curves, so that it is not known whether they belong
/// to the profile.
pub fn picks_and_slivers(curves: &[Shape], loops: &[Loop]) -> Result<(Vec<V2>, usize), String> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for piece in loops.iter().flat_map(|l| &l.pieces) {
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let p = piece.at(t);
            for i in 0..2 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
    }
    let size = hypot(hi[0] - lo[0], hi[1] - lo[1]);
    if !(size.is_finite() && size > 0.0) {
        return Err("its profile has no size".into());
    }
    let tol = 1e-7 * size;
    let touch = 1e-6 * size;
    // what lies well outside the profile's box bounds none of its regions
    let reach = |p: &Piece| {
        let b = p.bounds();
        (0..2).all(|i| b[i + 2] >= lo[i] - touch && b[i] <= hi[i] + touch)
    };
    let prims: Vec<Piece> = curves
        .iter()
        .map(Piece::of)
        .filter(|p| p.length() > tol && reach(p))
        .collect();

    // where each curve is cut: its ends, the ends of others on it, and where it meets others
    let mut vertices: Vec<V2> = Vec::new();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let cell = 4.0 * tol;
    let mut vertex = |p: V2| -> usize {
        let key = ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &v in grid.get(&(key.0 + dx, key.1 + dy)).into_iter().flatten() {
                    if dist(vertices[v], p) <= 2.0 * tol {
                        return v;
                    }
                }
            }
        }
        vertices.push(p);
        grid.entry(key).or_default().push(vertices.len() - 1);
        vertices.len() - 1
    };
    let mut cuts: Vec<Vec<(f64, usize)>> = vec![Vec::new(); prims.len()];
    for (i, p) in prims.iter().enumerate() {
        if !p.full() {
            cuts[i].push((0.0, vertex(p.at(0.0))));
            cuts[i].push((1.0, vertex(p.at(1.0))));
        }
    }
    // a point that cuts two curves lies on both within 2 touch (and that far past an end at
    // most), so two curves whose boxes are further apart than that have none: most pairs of
    // a large sketch, and each pair costs square roots otherwise
    let boxes: Vec<[f64; 4]> = prims
        .iter()
        .map(|p| {
            let reach = 16.0 * touch;
            let b = p.bounds();
            [b[0] - reach, b[1] - reach, b[2] + reach, b[3] + reach]
        })
        .collect();
    let apart =
        |a: &[f64; 4], b: &[f64; 4]| a[0] > b[2] || b[0] > a[2] || a[1] > b[3] || b[1] > a[3];
    crate::budget::spend(prims.len() * prims.len() / 64);
    for i in 0..prims.len() {
        for j in 0..prims.len() {
            if i == j || apart(&boxes[i], &boxes[j]) {
                continue;
            }
            crate::budget::spend(1);
            let (p, q) = (&prims[i], &prims[j]);
            let mut points = Vec::new();
            if !q.full() {
                points.push(q.at(0.0));
                points.push(q.at(1.0));
            }
            if j > i {
                points.extend(meet(p, q, touch));
            }
            for x in points {
                if let (Some(t), Some(s)) = (p.param(x, 2.0 * touch), q.param(x, 2.0 * touch)) {
                    let v = vertex(x);
                    cuts[i].push((t, v));
                    cuts[j].push((s, v));
                }
            }
        }
    }
    let mut edges: Vec<Edge> = Vec::new();
    let mut seen: HashMap<(usize, usize), Vec<V2>> = HashMap::new();
    for (i, p) in prims.iter().enumerate() {
        let c = &mut cuts[i];
        if p.full() {
            for cut in c.iter_mut() {
                cut.0 = cut.0.rem_euclid(1.0);
            }
            if c.is_empty() {
                c.push((0.0, vertex(p.at(0.0))));
            }
        }
        c.sort_by(|a, b| a.0.total_cmp(&b.0));
        c.dedup_by(|b, a| a.1 == b.1 && (b.0 - a.0) * p.length() <= 4.0 * tol);
        if p.full() {
            let first = c[0];
            if c.len() > 1
                && c[c.len() - 1].1 == first.1
                && (1.0 - c[c.len() - 1].0) * p.length() <= 4.0 * tol
            {
                c.pop();
            }
            c.push((first.0 + 1.0, first.1));
        }
        for w in c.windows(2) {
            let part = p.part(w[0].0, w[1].0);
            if part.length() <= 2.0 * tol {
                continue;
            }
            // a curve drawn twice in the same place bounds regions once
            let key = (w[0].1.min(w[1].1), w[0].1.max(w[1].1));
            let mid = part.at(0.5);
            let same = seen.entry(key).or_default();
            if same.iter().any(|m| dist(*m, mid) <= 4.0 * tol) {
                continue;
            }
            same.push(mid);
            edges.push(Edge {
                piece: part,
                from: w[0].1,
                to: w[1].1,
            });
        }
    }

    // half-edge 2e runs along edge e, 2e + 1 against it; around each vertex they are sorted
    // counter-clockwise by the direction they leave in, then by how they bend
    let half = |h: usize| {
        let e = &edges[h / 2];
        if h % 2 == 0 {
            e.piece.clone()
        } else {
            e.piece.reversed()
        }
    };
    let origin = |h: usize| {
        if h % 2 == 0 {
            edges[h / 2].from
        } else {
            edges[h / 2].to
        }
    };
    let mut around: Vec<Vec<(f64, f64, usize)>> = vec![Vec::new(); vertices.len()];
    for h in 0..2 * edges.len() {
        let piece = half(h);
        let t = piece.tangent(0.0);
        around[origin(h)].push((t[1].atan2(t[0]), piece.curvature(), h));
    }
    let mut place = vec![(0usize, 0usize); 2 * edges.len()];
    for (v, list) in around.iter_mut().enumerate() {
        if list.is_empty() {
            continue;
        }
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        // start after the widest gap, so that equal directions are neighbours in the list
        let n = list.len();
        let gap = |k: usize| (list[(k + 1) % n].0 - list[k].0).rem_euclid(TAU);
        let widest = (0..n)
            .max_by(|&a, &b| gap(a).total_cmp(&gap(b)))
            .unwrap_or(0);
        list.rotate_left((widest + 1) % n);
        let mut k = 0;
        while k < n {
            let mut end = k + 1;
            while end < n && (list[end].0 - list[end - 1].0).rem_euclid(TAU) < 1e-6 {
                end += 1;
            }
            list[k..end].sort_by(|a, b| a.1.total_cmp(&b.1));
            k = end;
        }
        for (k, item) in list.iter().enumerate() {
            place[item.2] = (v, k);
        }
    }
    // the region on the left of a half-edge goes on with the half-edge that leaves its end
    // next clockwise from the way back
    let next = |h: usize| {
        let (v, k) = place[h ^ 1];
        let list = &around[v];
        list[(k + list.len() - 1) % list.len()].2
    };

    let sized: Vec<(f64, &Loop)> = loops
        .iter()
        .map(|l| (loop_area(&l.pieces).abs(), l))
        .collect();
    let mut done = vec![false; 2 * edges.len()];
    let mut out = Vec::new();
    let mut slivers = 0;
    let mut hits = Vec::new();
    for start in 0..2 * edges.len() {
        if done[start] {
            continue;
        }
        let mut ring = Vec::new();
        let mut h = start;
        while !done[h] {
            done[h] = true;
            ring.push(h);
            h = next(h);
        }
        // a ring that runs clockwise is the outside of what it encloses, not a region
        let area: f64 = ring.iter().map(|&h| half(h).area()).sum();
        if area <= tol * size {
            continue;
        }
        // candidates: half-way from a boundary piece to whatever lies opposite it
        let step = ring.len().div_ceil(24);
        let mut best: Option<(f64, V2)> = None;
        let mut within = None;
        for &h in ring.iter().step_by(step) {
            let piece = half(h);
            for t in [0.5, 0.21, 0.79] {
                let m = piece.at(t);
                let along = piece.tangent(t);
                let n = [-along[1], along[0]];
                hits.clear();
                crate::budget::spend(prims.len());
                for p in &prims {
                    let from = hits.len();
                    p.hits(m, n, &mut hits);
                    // a little past its ends too: the ray must not slip through a corner
                    let slack = 4.0 * tol / p.length();
                    for hit in &mut hits[from..] {
                        if hit.1 < -slack || hit.1 > 1.0 + slack {
                            hit.0 = f64::NEG_INFINITY;
                        }
                    }
                }
                let Some(far) = hits
                    .iter()
                    .map(|(t, _)| *t)
                    .filter(|t| *t > 16.0 * tol)
                    .min_by(f64::total_cmp)
                else {
                    continue;
                };
                let p = [m[0] + n[0] * far / 2.0, m[1] + n[1] * far / 2.0];
                // the nearest curve: one whose box is further away than the nearest so far is not it
                let mut clear = f64::INFINITY;
                for (q, b) in prims.iter().zip(&boxes) {
                    let dx = (b[0] - p[0]).max(p[0] - b[2]).max(0.0);
                    let dy = (b[1] - p[1]).max(p[1] - b[3]).max(0.0);
                    if dx.max(dy) > clear {
                        continue;
                    }
                    crate::budget::spend(1);
                    clear = clear.min(q.distance(p));
                }
                if clear <= 8.0 * tol {
                    continue;
                }
                if within.is_none() {
                    within = Some(in_profile(&sized, p));
                }
                if within == Some(false) {
                    break;
                }
                if best.is_none_or(|(c, _)| clear > c) {
                    best = Some((clear, p));
                }
            }
            if within == Some(false) {
                break;
            }
        }
        if let (Some(true), Some((_, p))) = (within, best) {
            out.push(p);
        }
        if within.is_none() {
            slivers += 1;
        }
    }
    if out.is_empty() {
        return Err("no region of its sketch lies in its profile".into());
    }
    Ok((out, slivers))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Shape> {
        let c = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        (0..4)
            .map(|i| Shape::Segment(c[i], c[(i + 1) % 4]))
            .collect()
    }

    fn ring(shapes: &[Shape], outer: bool) -> Loop {
        Loop {
            pieces: shapes.iter().map(Piece::of).collect(),
            outer,
        }
    }

    #[test]
    fn closed_picks_fill_the_loops_of_a_sketch_that_has_none() {
        // a square with a round hole: one region, the point outside the hole
        let mut curves = square(0.0, 0.0, 10.0, 10.0);
        curves.push(Shape::Circle([5.0, 5.0], 2.0));
        let (got, slivers) = closed_picks(&curves).unwrap();
        assert_eq!((got.len(), slivers), (1, 0));
        assert!(hypot(got[0][0] - 5.0, got[0][1] - 5.0) > 2.0);
        // two squares apart: a region each
        let mut two = square(0.0, 0.0, 4.0, 4.0);
        two.extend(square(10.0, 0.0, 14.0, 4.0));
        assert_eq!(closed_picks(&two).unwrap().0.len(), 2);
        // an open chain, a point where three curves meet and a spline are no loops
        let open = vec![
            Shape::Segment([0.0, 0.0], [10.0, 0.0]),
            Shape::Segment([10.0, 0.0], [10.0, 10.0]),
        ];
        assert!(closed_picks(&open).is_err());
        let mut tee = square(0.0, 0.0, 10.0, 10.0);
        tee.push(Shape::Segment([0.0, 0.0], [5.0, 5.0]));
        assert!(closed_picks(&tee).is_err());
        assert!(closed_picks(&[]).is_err());
    }

    #[test]
    fn a_square_with_a_hole() {
        let mut curves = square(0.0, 0.0, 10.0, 10.0);
        let hole = [Shape::Circle([5.0, 5.0], 2.0)];
        curves.extend(hole.clone());
        let got = picks(&curves, &[ring(&curves[..4], true), ring(&hole, false)]).unwrap();
        assert_eq!(got.len(), 1);
        assert!(hypot(got[0][0] - 5.0, got[0][1] - 5.0) > 2.0);
        // without the hole loop the disc belongs to it too
        assert_eq!(
            picks(&curves, &[ring(&curves[..4], true)]).unwrap().len(),
            2
        );
        // the disc alone
        let got = picks(&curves, &[ring(&hole, true)]).unwrap();
        assert_eq!(got.len(), 1);
        assert!(hypot(got[0][0] - 5.0, got[0][1] - 5.0) < 2.0);
    }

    #[test]
    fn loops_that_overlap_are_one_area() {
        // a rectangle with a circle on each end: five regions, all in the profile
        let mut curves = square(-40.0, -20.0, 40.0, 20.0);
        let (a, b) = (
            [Shape::Circle([-40.0, 0.0], 20.0)],
            [Shape::Circle([40.0, 0.0], 20.0)],
        );
        curves.extend(a.clone());
        curves.extend(b.clone());
        let loops = [ring(&a, true), ring(&b, true), ring(&curves[..4], true)];
        assert_eq!(picks(&curves, &loops).unwrap().len(), 5);
        assert_eq!(picks(&curves, &loops[..1]).unwrap().len(), 2);
    }

    #[test]
    fn a_piece_of_a_circle_between_two_lines() {
        // a half ring: two half circles about the origin and a line through it
        let curves = [
            Shape::Arc([0.0, 0.0], 10.0, std::f64::consts::PI, TAU),
            Shape::Arc([0.0, 0.0], 8.0, std::f64::consts::PI, TAU),
            Shape::Segment([0.0, 0.0], [-10.0, 0.0]),
            Shape::Segment([0.0, 0.0], [10.0, 0.0]),
        ];
        let half_ring = Loop {
            pieces: vec![
                Piece::of(&curves[0]),
                Piece::Line([10.0, 0.0], [8.0, 0.0]),
                Piece::of(&curves[1]).reversed(),
                Piece::Line([-8.0, 0.0], [-10.0, 0.0]),
            ],
            outer: true,
        };
        let disc = Loop {
            pieces: vec![
                Piece::Line([0.0, 0.0], [-8.0, 0.0]),
                Piece::of(&curves[1]),
                Piece::Line([8.0, 0.0], [0.0, 0.0]),
            ],
            outer: false,
        };
        let got = picks(&curves, &[half_ring, disc]).unwrap();
        assert_eq!(got.len(), 1);
        let r = hypot(got[0][0], got[0][1]);
        assert!(r > 8.0 && r < 10.0 && got[0][1] < 0.0);
    }

    #[test]
    fn a_line_touching_a_circle_makes_no_sliver() {
        let mut curves = square(0.0, 0.0, 10.0, 10.0);
        curves.push(Shape::Circle([5.0, 3.0], 3.0));
        let got = picks(&curves, &[ring(&curves[..4], true)]).unwrap();
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn a_curve_across_the_profile_gives_two_regions() {
        let mut curves = square(0.0, 0.0, 10.0, 10.0);
        curves.push(Shape::Segment([5.0, -2.0], [5.0, 12.0]));
        curves.push(Shape::Segment([20.0, 0.0], [30.0, 0.0]));
        let got = picks(&curves, &[ring(&curves[..4], true)]).unwrap();
        assert_eq!(got.len(), 2);
        assert!(got.iter().any(|p| p[0] < 5.0) && got.iter().any(|p| p[0] > 5.0));
    }

    #[test]
    fn an_ellipse_and_a_spline_bound_regions_as_they_are() {
        use crate::curve::Nurbs;
        use std::f64::consts::TAU;
        // an ellipse (40 x 20) with a line across it: two regions, both in the profile
        let ellipse = Rc::new(Flat::new(Nurbs::ellipse(
            [0.0, 0.0],
            [1.0, 0.0],
            40.0,
            20.0,
            0.0,
            TAU,
        )));
        let curves = [
            Shape::Free(ellipse.clone()),
            Shape::Segment([0.0, -30.0], [0.0, 30.0]),
        ];
        let outline = Loop {
            pieces: vec![Piece::whole(&ellipse)],
            outer: true,
        };
        let got = picks(&curves, &[outline]).unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(
            got.iter().any(|p| p[0] < -1.0) && got.iter().any(|p| p[0] > 1.0),
            "{got:?}"
        );
        for p in &got {
            assert!(
                (p[0] / 40.0).powi(2) + (p[1] / 20.0).powi(2) < 1.0,
                "{got:?}"
            );
        }
        // a parabola over a line: one region, between the two
        let arch = Rc::new(Flat::new(Nurbs {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            weights: vec![],
            points: vec![[0.0, 0.0], [5.0, 10.0], [10.0, 0.0]],
        }));
        let curves = [
            Shape::Free(arch.clone()),
            Shape::Segment([10.0, 0.0], [0.0, 0.0]),
        ];
        let outline = Loop {
            pieces: curves.iter().map(Piece::of).collect(),
            outer: true,
        };
        let got = picks(&curves, &[outline]).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        let (x, y) = (got[0][0], got[0][1]);
        assert!(y > 0.0 && y < 0.2 * x * (10.0 - x), "{got:?}");
    }

    #[test]
    fn two_circles_apart() {
        let a = [Shape::Circle([152.4, 0.0], 19.05)];
        let b = [Shape::Circle([0.0, 0.0], 28.575)];
        let curves = [a[0].clone(), b[0].clone()];
        let loops = [
            Loop {
                pieces: vec![Piece::of(&a[0]).reversed()],
                outer: true,
            },
            Loop {
                pieces: vec![Piece::of(&b[0]).reversed()],
                outer: true,
            },
        ];
        assert_eq!(picks(&curves, &loops).unwrap().len(), 2);
    }
}

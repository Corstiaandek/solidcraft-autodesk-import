//! Where a rebuilt history departs from the history kept with the stored solid
//! (docs/inventor/MAPPING.md "Where a rebuild departs"): the file keeps its bodies as they were after
//! each feature's own step, SolidCraft gives the rebuilt bodies with the timeline rolled to
//! each feature, and the two are compared feature by feature with the check's own rule
//! (`oracle::verdict`). Used by `autodesk2sc --depart` (tools/depart.py) and, for a part that
//! differs although nothing is lost, to name the feature in a loss item.

use std::path::Path;
use std::process::Command;

use inventor_core::model::{
    Direction, HoleEnd, HoleForm, MirrorPlane, Operation, Part, PatternKind, RevolveAxis, Step,
};
use inventor_core::oracle::{self, Measure, Tolerance, Verdict};
use serde_json::{json, Value};

use super::{asked, evaluated, failure, pretty, CLI};

/// What a look at a part works with.
pub struct Ctx<'a> {
    pub folder: &'a Path,
    pub cache: Option<&'a Path>,
    /// The part's name (its files in `folder` are named by it).
    pub name: &'a str,
    pub source: &'a inventor_core::Source,
    /// The STEP texts the script reads from files of its own.
    pub beside: &'a [u8],
}

/// How far the features are compared.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    /// As few as tell a feature after which the bodies are equal from one after which they
    /// are not (halving): what a loss item needs.
    Halving,
    /// Each feature in the file's order up to the first after which they differ.
    First,
    /// Every feature.
    All,
}

/// The names of the script's features (`solid.*` commands), in its order. `Err` when two
/// timeline entries share a name: `timeline.roll_to` could not tell them apart.
fn feature_names(script: &[Value]) -> Result<Vec<String>, String> {
    let named = |c: &Value, feature: bool| {
        let command = c["command"].as_str()?;
        let wanted = match feature {
            true => command.starts_with("solid."),
            false => command == "sketch.create" || command == "file.insert_step",
        };
        c["params"]["name"]
            .as_str()
            .filter(|_| wanted)
            .map(str::to_string)
    };
    let features: Vec<String> = script.iter().filter_map(|c| named(c, true)).collect();
    let others: Vec<String> = script.iter().filter_map(|c| named(c, false)).collect();
    for (i, name) in features.iter().enumerate() {
        if features[..i].contains(name) || others.contains(name) {
            return Err(format!("two timeline entries are named {name}"));
        }
    }
    Ok(features)
}

/// The script with, after its last command, a `timeline.roll_to` and an `inspect.measure`
/// for each of `names`.
fn with_rolls(script: &[Value], names: &[String]) -> Vec<Value> {
    let mut all = script.to_vec();
    for name in names {
        all.push(json!({ "command": "timeline.roll_to", "params": { "feature": name } }));
        all.push(json!({ "command": "inspect.measure", "params": {} }));
    }
    all
}

/// The measure replies of a `solidcraft-cli run --results` output for a script made by
/// [`with_rolls`] with `count` names: the result of every second of its last commands.
fn roll_replies(output: &Value, count: usize) -> Option<Vec<Value>> {
    let results = output.as_array()?;
    let rolls = results.get(results.len().checked_sub(2 * count)?..)?;
    Some(rolls.chunks(2).map(|pair| pair[1].clone()).collect())
}

/// The rebuilt bodies after each feature of `script`: the script is run once more, then the
/// timeline is rolled to each feature in turn and measured, all in one run of
/// `solidcraft-cli` (kept in the answer cache like every other answer).
fn rolled(ctx: &Ctx<'_>, script: &[Value]) -> Result<Vec<(String, Value)>, String> {
    let names = feature_names(script)?;
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let all = pretty(&Value::Array(with_rolls(script, &names)));
    let mut content = all.clone();
    content.extend_from_slice(ctx.beside);
    let answer = asked(ctx.cache, ctx.folder, "run script rolled", &content, || {
        let file = format!("{}.rolls.json", ctx.name);
        if let Err(e) = std::fs::write(ctx.folder.join(&file), &all) {
            return (json!({ "error": format!("{file}: {e}") }), false);
        }
        let run = Command::new(CLI)
            .current_dir(ctx.folder)
            .args(["run", &file, "--results", "--quiet"])
            .output();
        let _ = std::fs::remove_file(ctx.folder.join(&file));
        match run {
            Err(e) => (json!({ "error": format!("{CLI}: {e}") }), false),
            Ok(out) => {
                let ran = out.status.code().is_some();
                let replies = serde_json::from_slice::<Value>(&out.stdout)
                    .ok()
                    .filter(|_| out.status.success())
                    .and_then(|output| roll_replies(&output, names.len()));
                match replies {
                    Some(replies) => (json!({ "replies": replies }), ran),
                    None => (json!({ "error": failure(&out.stderr, &out.stdout) }), ran),
                }
            }
        }
    });
    match (answer["error"].as_str(), answer["replies"].as_array()) {
        (None, Some(replies)) if replies.len() == names.len() => {
            Ok(names.into_iter().zip(replies.iter().cloned()).collect())
        }
        (error, _) => Err(error.unwrap_or("no measures").chars().take(300).collect()),
    }
}

/// The file's bodies just after the step of the feature with the index `feature`, measured
/// by SolidCraft from their STEP texts (all bodies of that moment together), with how far
/// they may be from the true part; or why there is nothing to compare with.
fn stored_after(ctx: &Ctx<'_>, feature: u32) -> Result<(Measure, Tolerance), String> {
    let (bodies, left_out) = ctx
        .source
        .bodies_after(feature, ctx.name)
        .map_err(|why| why.join(", "))?;
    if !left_out.is_empty() {
        return Err(format!(
            "a body the file had after its step cannot be carried over ({})",
            left_out.join(", ")
        ));
    }
    if bodies.is_empty() {
        return Err("the file had no solid body after its step".into());
    }
    let mut replies = Vec::new();
    for body in &bodies {
        let file = format!("{}.probe.step", ctx.name);
        std::fs::write(ctx.folder.join(&file), &body.step).map_err(|e| format!("{file}: {e}"))?;
        let reply = evaluated(ctx.folder, &file, body.step.as_bytes(), ctx.cache);
        let _ = std::fs::remove_file(ctx.folder.join(&file));
        let reply = reply.map_err(|e| {
            format!("SolidCraft cannot measure the file's body after its step: {e}")
        })?;
        replies.push(
            serde_json::from_str::<Value>(reply.as_str().unwrap_or(""))
                .map_err(|e| e.to_string())?,
        );
    }
    let measure = Measure::from_reply(&together(&replies))
        .ok_or("SolidCraft finds no body in the file's bodies after its step")?;
    let solids = bodies.iter().map(|b| b.solids).sum();
    let faces = bodies.iter().map(|b| b.faces).sum();
    let why = oracle::unusable(&measure, solids, faces);
    if !why.is_empty() {
        return Err(format!(
            "the file's body after its step is no reference: {}",
            why.join(", ")
        ));
    }
    let tolerance = bodies.iter().fold(Tolerance::default(), |t, b| Tolerance {
        mm: t.mm.max(b.tolerance.mm),
        approximated_mm3: t.approximated_mm3 + b.tolerance.approximated_mm3,
        gap_mm: t.gap_mm.max(b.tolerance.gap_mm),
        edge_off_mm: t.edge_off_mm.max(b.tolerance.edge_off_mm),
    });
    Ok((
        measure.with_pieces(bodies.iter().map(|b| b.pieces).sum()),
        tolerance,
    ))
}

/// Several measure replies as one: their bodies, warnings and timelines one after the other.
fn together(replies: &[Value]) -> Value {
    let all = |key: &str| -> Vec<Value> {
        let lists = replies
            .iter()
            .filter_map(|r| r.get(key).and_then(Value::as_array));
        lists.flatten().cloned().collect()
    };
    let open: u64 = replies
        .iter()
        .filter_map(|r| {
            r.pointer("/total/open_bodies_skipped")
                .and_then(Value::as_u64)
        })
        .sum();
    json!({ "bodies": all("bodies"), "warnings": all("warnings"), "timeline": all("timeline"),
            "total": { "open_bodies_skipped": open } })
}

/// The error of the first body of a measure reply that SolidCraft cannot measure.
fn unmeasured(reply: &Value) -> Option<String> {
    let bodies = reply["bodies"].as_array()?;
    bodies
        .iter()
        .find_map(|b| b["error"].as_str().map(str::to_string))
}

/// A parameter with what it comes to: `d3 (10 mm)`; names are followed three deep.
fn valued(part: &Part, name: &str) -> String {
    let mut expression = name;
    for _ in 0..3 {
        match part.parameters.iter().find(|p| p.name == expression) {
            Some(p) if p.expression != expression => expression = &p.expression,
            _ => break,
        }
    }
    if expression == name {
        name.to_string()
    } else {
        format!("{name} ({expression})")
    }
}

/// The main inputs of a step, for a reader who wants to know what was asked of SolidCraft.
fn inputs(part: &Part, step: &Step) -> Value {
    let v = |name: &String| valued(part, name);
    let opt = |name: &Option<String>| name.as_ref().map(v);
    let operation = |o: Operation| match o {
        Operation::New => "new",
        Operation::Cut => "cut",
        Operation::Join => "join",
        Operation::Intersect => "intersect",
    };
    let direction = |d: Direction| match d {
        Direction::Positive => "positive",
        Direction::Negative => "negative",
        Direction::Symmetric => "symmetric",
    };
    match step {
        Step::Sketch(_) => json!({}),
        Step::Extrude(e) => {
            let extent = match (&e.distance, &e.to, &e.from) {
                (Some(_), _, Some(_)) => "distance from a plane",
                (Some(_), _, None) if e.distance2.is_some() => "two distances",
                (Some(_), _, None) => "distance",
                (None, Some(_), Some(_)) => "from a plane to a plane or face",
                (None, Some(_), None) => "to a plane or face",
                (None, None, _) => "through all",
            };
            json!({ "operation": operation(e.operation), "direction": direction(e.direction), "extent": extent,
                    "distance": opt(&e.distance), "distance2": opt(&e.distance2), "to": e.to, "from": e.from,
                    "taper": opt(&e.taper), "sketch": e.sketch, "regions": e.profiles.len() })
        }
        Step::Revolve(r) => {
            let axis = match &r.axis {
                RevolveAxis::SketchLine(line) => format!("sketch line {line}"),
                RevolveAxis::World(axis) => format!("origin axis {axis}"),
                RevolveAxis::Free { .. } => "a line in the part".to_string(),
            };
            json!({ "operation": operation(r.operation), "direction": direction(r.direction), "axis": axis,
                    "angle": opt(&r.angle).unwrap_or_else(|| "full turn".into()), "sketch": r.sketch, "regions": r.profiles.len() })
        }
        Step::Loft(s) => {
            json!({ "operation": operation(s.operation), "sections": s.sections.iter().map(|x| x.sketch.clone()).collect::<Vec<_>>() })
        }
        Step::Sweep(s) => {
            json!({ "operation": operation(s.operation), "sketch": s.sketch, "regions": s.profiles.len(),
                                  "path_sketch": s.path_sketch, "path_curves": s.path.len() })
        }
        Step::Fillet(f) => {
            json!({ "radius": v(&f.radius), "edges": f.edges.len(), "tangent_chain": f.tangent_chain })
        }
        Step::Chamfer(c) => {
            json!({ "distance": v(&c.distance), "distance2": opt(&c.distance2), "angle": opt(&c.angle),
                                    "flip": c.flip, "edges": c.edges.len() })
        }
        Step::Mirror(m) => {
            let plane = match &m.plane {
                MirrorPlane::Origin(plane) => format!("origin plane {plane}"),
                MirrorPlane::Free { .. } => "a plane in the part".to_string(),
            };
            json!({ "features": m.features, "plane": plane })
        }
        Step::Hole(h) => {
            let end = match &h.end {
                HoleEnd::Through => "through".to_string(),
                HoleEnd::Depth(depth) => format!("depth {}", v(depth)),
                HoleEnd::To(_) => "to a plane".to_string(),
            };
            let form = match &h.form {
                HoleForm::Plain => "plain".to_string(),
                HoleForm::Counterbore { diameter, depth } => {
                    format!("counterbore {} deep {}", v(diameter), v(depth))
                }
                HoleForm::Countersink { diameter, angle } => {
                    format!("countersink {} angle {}", v(diameter), v(angle))
                }
            };
            json!({ "diameter": v(&h.diameter), "end": end, "form": form, "tip_angle": opt(&h.tip_angle),
                    "centres": h.points.as_ref().map_or(1, |(_, points)| points.len()), "single": h.single })
        }
        Step::Pattern(p) => match &p.kind {
            PatternKind::Rectangular { first, second } => {
                let row = |r: &inventor_core::model::PatternRow| json!({ "count": v(&r.count), "spacing": r.spacing, "direction": r.direction });
                json!({ "features": p.features, "pattern": "rectangular", "first": row(first), "second": second.as_ref().map(row) })
            }
            PatternKind::Circular {
                count,
                angle,
                reversed,
                ..
            } => {
                json!({ "features": p.features, "pattern": "circular", "count": v(count),
                        "angle": opt(angle).unwrap_or_else(|| "full turn".into()), "reversed": reversed })
            }
        },
        Step::Import(i) => json!({ "file": i.file }),
        Step::Shell(s) => {
            json!({ "thickness": v(&s.thickness), "faces_removed": s.faces.len(), "outside": s.outside })
        }
        Step::Split(s) => {
            json!({ "body": s.body, "origin": s.origin, "normal": s.normal, "piece": s.piece })
        }
        Step::Remove(r) => json!({ "bodies": r.bodies }),
        Step::SheetRule(r) => {
            json!({ "thickness": r.thickness, "bend_radius": r.bend_radius })
        }
        Step::SheetBase(f) => json!({ "sketch": f.sketch, "regions": f.profiles.len(), "flip": f.flip }),
    }
}

/// Whether the step named `step` can be of the feature named `feature`: itself, a further
/// step of it (`NAME_2`: a fillet's second radius, a chamfer's other side, a hole's second
/// centre) or one of the fillets a fillet was asked as (`NAME edge 2`).
fn of_feature(step: &str, feature: &str) -> bool {
    let Some(rest) = step.strip_prefix(feature) else {
        return false;
    };
    let rest = match rest.strip_prefix('_') {
        Some(more) => match more.trim_start_matches(|c: char| c.is_ascii_digit()) {
            after if after.len() < more.len() => after,
            _ => return false,
        },
        None => rest,
    };
    rest.is_empty() || rest.starts_with(" edge ")
}

/// The feature a step belongs to, as its place in `part.features`: the one of that name, or
/// else the first it can be a further step of ([`of_feature`]).
fn owner(part: &Part, step: &str) -> Option<usize> {
    let by = |test: &dyn Fn(&str) -> bool| part.features.iter().position(|f| test(&f.name));
    by(&|name| name == step).or_else(|| by(&|name| of_feature(step, name)))
}

/// One feature of the part, in the file's order.
struct Row {
    name: String,
    kind: &'static str,
    index: Option<u32>,
    /// `built`, `left out` (SolidCraft refused it), `partly left out` (some of its steps),
    /// `not carried over` or `not in the design` (carried over as no step).
    status: &'static str,
    inputs: Value,
    /// The rebuilt bodies after it (after the last feature built before it when it is not
    /// built itself); `None` while nothing is built.
    built: Option<Measure>,
    /// SolidCraft's error for a rebuilt body it cannot measure there.
    unmeasured: Option<String>,
    /// Why the rebuilt bodies after it are not known.
    unknown: Option<String>,
    looked: Option<Looked>,
}

/// A feature compared, or why it cannot be.
enum Looked {
    Skipped(String),
    Compared {
        stored: Measure,
        verdict: Verdict,
        differences: Vec<String>,
        note: Option<String>,
    },
}

impl Looked {
    fn differs(&self) -> Option<bool> {
        match self {
            Looked::Skipped(_) => None,
            Looked::Compared { verdict, .. } => Some(*verdict == Verdict::Differs),
        }
    }
}

/// The rows of a part: every feature the file has, with the rebuilt bodies after it.
fn rows(part: &Part, measures: &[(String, Value)]) -> Vec<Row> {
    let mut current: (Option<Measure>, Option<String>) = (None, None);
    // whether a body was brought in since the last measure
    let mut after_import = false;
    let mut out = Vec::new();
    for (place, note) in part.features.iter().enumerate() {
        let own: Vec<&(String, Value)> = measures
            .iter()
            .filter(|(name, _)| owner(part, name) == Some(place))
            .collect();
        let steps: Vec<&Step> = part
            .steps
            .iter()
            .filter(|s| !matches!(s, Step::Sketch(_)) && owner(part, s.name()) == Some(place))
            .collect();
        let step = steps.first().copied();
        let mut unknown = None;
        if let Some((_, reply)) = own.last() {
            current = (Measure::from_reply(reply), unmeasured(reply));
            after_import = false;
        } else if matches!(step, Some(Step::Import(_))) {
            unknown = Some("a body brought in whole is not rolled to".to_string());
            after_import = true;
        } else if after_import {
            // it keeps the bodies of the feature before it, and those were not measured
            unknown = Some("it is not built, and the bodies before it (with a body brought in whole, which is not rolled to) are not measured".to_string());
        }
        let status = match (&note.lost, own.len(), step) {
            (Some(_), _, _) => "not carried over",
            (None, 0, Some(Step::Import(_))) => "built",
            (None, 0, None) => "not in the design",
            (None, 0, Some(_)) => "left out",
            (None, built, _) if built < steps.len() => "partly left out",
            (None, _, _) => "built",
        };
        out.push(Row {
            name: note.name.clone(),
            kind: note.kind,
            index: note.index,
            status,
            inputs: step.map_or(json!({}), |s| inputs(part, s)),
            built: current.0.clone(),
            unmeasured: current.1.clone(),
            unknown,
            looked: None,
        });
    }
    out
}

/// The comparison of the rebuilt bodies after `row` with the file's bodies after its step.
fn look_at(ctx: &Ctx<'_>, row: &Row) -> Looked {
    if let Some(why) = &row.unknown {
        return Looked::Skipped(why.clone());
    }
    let Some(index) = row.index else {
        return Looked::Skipped("the feature's number in the file could not be read".into());
    };
    match stored_after(ctx, index) {
        Err(why) => Looked::Skipped(why),
        Ok((stored, tolerance)) => {
            let (verdict, mut differences) =
                oracle::verdict(&stored, row.built.as_ref(), &tolerance);
            if let Some(error) = &row.unmeasured {
                differences.push(format!(
                    "SolidCraft cannot measure a body ({})",
                    error.chars().take(160).collect::<String>()
                ));
            }
            let verdict = if row.unmeasured.is_some() {
                Verdict::Differs
            } else {
                verdict
            };
            let note = oracle::note(&stored, row.built.as_ref(), verdict);
            Looked::Compared {
                stored,
                verdict,
                differences,
                note,
            }
        }
    }
}

/// Every feature of a part with the rebuilt bodies after it, and what was compared so far.
pub struct Walk {
    rows: Vec<Row>,
}

/// Where the two histories part ways, as far as a look went.
pub struct Parting {
    /// The last feature compared equal before `at`, when there is one.
    equal_after: Option<usize>,
    /// The first feature compared after `equal_after` that differs; `None`: every feature
    /// that can be compared is equal, so the bodies part ways after the last of them.
    at: Option<usize>,
    mode: Mode,
}

impl Walk {
    /// The features of `part` (as it was converted last) with the bodies the rebuild of
    /// `script` (the script as it ran) has after each. `Err`: why those could not be had.
    pub fn new(ctx: &Ctx<'_>, part: &Part, script: &[Value]) -> Result<Walk, String> {
        Ok(Walk {
            rows: rows(part, &rolled(ctx, script)?),
        })
    }

    /// Looks for the feature at which the rebuild departs from the history kept with the
    /// stored solid; what was compared before is not compared again.
    pub fn find(&mut self, ctx: &Ctx<'_>, mode: Mode) -> Parting {
        let rows = &mut self.rows;
        let (mut equal_after, mut at) = (None, None);
        match mode {
            Mode::First | Mode::All => {
                for i in 0..rows.len() {
                    if rows[i].looked.is_none() {
                        rows[i].looked = Some(look_at(ctx, &rows[i]));
                    }
                    match rows[i].looked.as_ref().and_then(Looked::differs) {
                        Some(true) if at.is_none() => at = Some(i),
                        Some(false) if at.is_none() => equal_after = Some(i),
                        _ => {}
                    }
                    if at.is_some() && mode == Mode::First {
                        break;
                    }
                }
            }
            Mode::Halving => {
                // between `equal_after` and `at` (the part's end while `None`) lie the
                // features not looked at yet
                loop {
                    let (low, high) = (equal_after.map_or(0, |i| i + 1), at.unwrap_or(rows.len()));
                    let open: Vec<usize> =
                        (low..high).filter(|&i| rows[i].looked.is_none()).collect();
                    let Some(&i) = open.get(open.len() / 2) else {
                        break;
                    };
                    let looked = look_at(ctx, &rows[i]);
                    match looked.differs() {
                        Some(true) => at = Some(i),
                        Some(false) => equal_after = Some(i),
                        None => {}
                    }
                    rows[i].looked = Some(looked);
                }
            }
        }
        Parting {
            equal_after,
            at,
            mode,
        }
    }

    /// The features between the last equal one and the one that differs (or the end) that
    /// could not be compared: any of them may be the one that departs.
    fn between(&self, p: &Parting) -> Vec<&Row> {
        let (low, high) = (
            p.equal_after.map_or(0, |i| i + 1),
            p.at.unwrap_or(self.rows.len()),
        );
        let skipped = |r: &&Row| matches!(r.looked, Some(Looked::Skipped(_)));
        self.rows
            .get(low..high)
            .unwrap_or(&[])
            .iter()
            .filter(skipped)
            .collect()
    }

    /// Where the histories part ways, for the report: `at` (the feature after which the
    /// bodies differ, with its kind and the differences; none when it is after the last
    /// feature that can be compared), `equal_after`, `not_compared` (the features between
    /// that have no step of their own to compare).
    pub fn departs(&self, p: &Parting) -> Value {
        let at = p.at.map(|i| &self.rows[i]);
        let differences = match at.and_then(|r| r.looked.as_ref()) {
            Some(Looked::Compared { differences, .. }) => differences.clone(),
            _ => Vec::new(),
        };
        json!({
            "at": at.map(|r| &r.name), "kind": at.map(|r| r.kind), "status": at.map(|r| r.status),
            "differences": differences,
            "equal_after": p.equal_after.map(|i| &self.rows[i].name),
            "not_compared": self.between(p).iter().map(|r| &r.name).collect::<Vec<_>>(),
        })
    }

    /// The loss item for a part that differs although nothing is lost: the feature after
    /// which the rebuilt body is no longer the file's, and by what.
    pub fn loss(&self, p: &Parting) -> inventor_core::model::Loss {
        let names = |rows: &[&Row]| {
            rows.iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let between = self.between(p);
        let own = if between.len() == 1 { "its" } else { "their" };
        let before = match p.equal_after {
            Some(i) => format!("after {} the two are equal", self.rows[i].name),
            None => "no feature before it could be compared".to_string(),
        };
        let unsure = match between.len() {
            0 => String::new(),
            _ => format!(
                "; {} between them cannot be compared (no step of {own} own in that history) and may be the one that departs",
                names(&between)
            ),
        };
        let (subject, message) = match p.at.map(|i| &self.rows[i]) {
            Some(row) => {
                let differences = match &row.looked {
                    Some(Looked::Compared { differences, .. }) => differences.join(", "),
                    _ => String::new(),
                };
                let how = match row.status {
                    "built" => "is carried over, but".to_string(),
                    status => format!("is {status}, and"),
                };
                let message = format!(
                    "feature {} {how} the body SolidCraft builds is not the file's from it on: after it the rebuilt body differs from the body the file kept after the feature's own step ({differences}); {before}{unsure}{}",
                    row.name,
                    unsound(row)
                );
                (row.name.clone(), message)
            }
            None => {
                let last = p.equal_after.map(|i| self.rows[i].name.clone());
                let until = match &last {
                    Some(last) => format!("the rebuilt body equals the file's after {last}"),
                    None => {
                        "no feature could be compared with the history kept with the stored solid"
                            .to_string()
                    }
                };
                let message = match between.len() {
                    0 => format!("{until}, and it differs at the end"),
                    _ => format!(
                        "{until} and differs at the end: {} cannot be compared (no step of {own} own in the history kept with the stored solid), so one of them builds another body than in the file",
                        names(&between)
                    ),
                };
                (
                    between
                        .first()
                        .map(|r| r.name.clone())
                        .or(last)
                        .unwrap_or_default(),
                    message,
                )
            }
        };
        inventor_core::model::Loss {
            severity: "degraded",
            subject,
            message,
            code: "feature-departs",
        }
    }

    /// Everything, for `NAME.depart.json`.
    pub fn to_json(&self, p: &Parting) -> Value {
        let features: Vec<Value> = self
            .rows
            .iter()
            .map(|r| {
                let mut row = json!({ "name": r.name, "kind": r.kind, "status": r.status, "inputs": r.inputs,
                                      "built": r.built.as_ref().map(Measure::to_json) });
                if let Some(error) = &r.unmeasured {
                    row["unmeasured"] = json!(error);
                }
                match &r.looked {
                    None => {}
                    Some(Looked::Skipped(why)) => row["skipped"] = json!(why),
                    Some(Looked::Compared { stored, verdict, differences, note }) => {
                        row["stored"] = stored.to_json();
                        // what SolidCraft says about the file's body as it reads it
                        if !stored.notes.is_empty() {
                            row["stored_notes"] = json!(stored.notes);
                        }
                        row["compared"] = json!(verdict.as_str());
                        row["differences"] = json!(differences);
                        if let Some(note) = note {
                            row["note"] = json!(note);
                        }
                    }
                }
                row
            })
            .collect();
        let mode = match p.mode {
            Mode::Halving => "halving",
            Mode::First => "first",
            Mode::All => "all",
        };
        json!({ "mode": mode, "departs": self.departs(p), "features": features })
    }
}

/// What SolidCraft says against the file's body after the feature of `row`, for the loss
/// item: a body it has to repair, or whose edges lie off their faces, is measured with
/// numbers that can be off themselves (docs/inventor/MAPPING.md "Where a rebuild departs", the
/// causes on the file's side). Empty when it says nothing of the kind.
fn unsound(row: &Row) -> String {
    let Some(Looked::Compared { stored, .. }) = &row.looked else {
        return String::new();
    };
    let said: Vec<&str> = stored
        .notes
        .iter()
        .flat_map(|n| n.split("; "))
        .filter(|n| n.contains("needs repair") || n.contains("lie off their faces"))
        .collect();
    if said.is_empty() {
        return String::new();
    }
    let mut text = said.join("; ");
    if text.len() > 300 {
        let cut = (0..=300)
            .rev()
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(0);
        text.truncate(cut);
        text.push_str("...");
    }
    format!(". The file's body there is not sound for SolidCraft, so its numbers may be the ones that are off: {text}")
}

/// Whether a loss item (as written to the report) says that a feature is not in the design
/// as the file has it: then a rebuild that differs has its reason named already.
pub fn explains(loss: &Value) -> bool {
    let code = loss["code"].as_str().unwrap_or("");
    let lost = matches!(
        code,
        "feature-kind"
            | "feature-error"
            | "feature-refused"
            | "mirror-source"
            | "edge-name"
            | "edge-kind"
            | "sketch-refused"
            | "sketch-error"
    );
    let unchanged = loss["message"]
        .as_str()
        .is_some_and(|m| m.contains("it did not change the solid"));
    // a pattern that makes copies the part leaves out builds another body, and says so
    (loss["severity"] == "dropped" && lost && !unchanged) || code == "pattern-skipped"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part() -> Part {
        let path = format!(
            "{}/../../tests/fixtures/bar.ipt",
            env!("CARGO_MANIFEST_DIR")
        );
        inventor_core::import(&std::fs::read(path).unwrap(), None).unwrap()
    }

    fn reply(volume: f64) -> Value {
        json!({ "bodies": [{ "volume_mm3": volume, "area_mm2": 6.0 * volume.powf(2.0 / 3.0), "faces": 6, "closed": true,
                             "bbox": { "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, volume] },
                             "center_of_mass": [0.5, 0.5, volume / 2.0], "kernel": { "faces": 6, "shells": 1 } }] })
    }

    #[test]
    fn rolls_are_asked_for_each_feature_and_read_back() {
        let script = inventor_core::script::write(&part(), "p");
        let names = feature_names(&script).unwrap();
        assert!(names.len() >= 5, "{names:?}");
        let all = with_rolls(&script, &names);
        assert_eq!(all.len(), script.len() + 2 * names.len());
        assert_eq!(
            all[script.len()],
            json!({ "command": "timeline.roll_to", "params": { "feature": names[0] } })
        );
        assert_eq!(all[script.len() + 1]["command"], "inspect.measure");
        // the results of a run: one for every command, the measures are every second of the last
        let mut results: Vec<Value> = vec![json!({}); script.len()];
        for i in 0..names.len() {
            results.push(json!({ "marker": i }));
            results.push(reply(i as f64 + 1.0));
        }
        let replies = roll_replies(&Value::Array(results), names.len()).unwrap();
        assert_eq!(replies.len(), names.len());
        assert_eq!(replies[2], reply(3.0));
        assert_eq!(roll_replies(&json!([{}]), 3), None);
        // two entries of one name cannot be rolled to
        let mut twice = script.clone();
        twice.push(
            script
                .iter()
                .find(|c| c["command"] == "solid.fillet")
                .unwrap()
                .clone(),
        );
        assert!(feature_names(&twice).is_err());
    }

    #[test]
    fn a_feature_left_out_keeps_the_bodies_of_the_one_before() {
        let part = part();
        let script = inventor_core::script::write(&part, "p");
        let names = feature_names(&script).unwrap();
        assert_eq!(
            names[..4],
            ["Extrusion1", "Extrusion6", "Fillet1", "Fillet1_2"]
        );
        // every feature but the second is measured
        let measures: Vec<(String, Value)> = names
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 1)
            .map(|(i, name)| (name.clone(), reply(i as f64 + 1.0)))
            .collect();
        let all = rows(&part, &measures);
        assert_eq!(all.len(), part.features.len());
        let at = |rows: &[Row], name: &str| rows.iter().position(|r| r.name == name).unwrap();
        let (first, second, fillet) = (
            at(&all, "Extrusion1"),
            at(&all, "Extrusion6"),
            at(&all, "Fillet1"),
        );
        assert_eq!(
            (all[first].status, all[second].status, all[fillet].status),
            ("built", "left out", "built")
        );
        assert_eq!(all[second].built, all[first].built);
        // a feature of two steps has the bodies after its last
        assert_eq!(all[fillet].built, Measure::from_reply(&reply(4.0)));
        assert!(
            all[first].inputs.get("extent").is_some(),
            "{}",
            all[first].inputs
        );
        assert_eq!(all[fillet].inputs["radius"], "d204 (20 mm)");
        // one of its two steps is missing
        let partly: Vec<(String, Value)> = measures
            .iter()
            .filter(|(name, _)| name != "Fillet1")
            .cloned()
            .collect();
        assert_eq!(rows(&part, &partly)[fillet].status, "partly left out");
    }

    #[test]
    fn further_steps_belong_to_their_feature() {
        assert!(of_feature("Fillet1", "Fillet1") && of_feature("Fillet1_2", "Fillet1"));
        assert!(
            of_feature("Fillet1 edge 3", "Fillet1") && of_feature("Fillet1_2 edge 3", "Fillet1")
        );
        assert!(
            !of_feature("Fillet12", "Fillet1")
                && !of_feature("Fillet1_b", "Fillet1")
                && !of_feature("Fillet1_", "Fillet1")
        );
        let part = part();
        let place = |name: &str| part.features.iter().position(|f| f.name == name);
        assert_eq!(owner(&part, "Fillet1_2"), place("Fillet1"));
        assert_eq!(owner(&part, "Fillet2"), place("Fillet2"));
        assert_eq!(owner(&part, "Nothing"), None);
    }

    #[test]
    fn several_bodies_are_measured_together() {
        let one = Measure::from_reply(&together(&[reply(1.0), reply(2.0)])).unwrap();
        assert_eq!(one.bodies, 2);
        assert!((one.volume - 3.0).abs() < 1e-12);
        assert_eq!(one.kernel_faces, Some(12));
    }

    #[test]
    fn only_a_lost_feature_explains_a_difference() {
        let loss = |severity: &str, code: &str, message: &str| json!({ "severity": severity, "code": code, "message": message });
        assert!(explains(&loss(
            "dropped",
            "feature-refused",
            "feature Fillet1 is left out"
        )));
        assert!(explains(&loss(
            "dropped",
            "edge-name",
            "an edge of Fillet1 could not be located"
        )));
        assert!(!explains(&loss(
            "dropped",
            "feature-kind",
            "feature Split1 is of a kind ...; it did not change the solid: no step"
        )));
        assert!(explains(&loss(
            "degraded",
            "pattern-skipped",
            "Pattern1 leaves out 2 of its copies in the part"
        )));
        assert!(!explains(&loss(
            "dropped",
            "constraint-kind",
            "a constraint"
        )));
        assert!(!explains(&loss(
            "degraded",
            "extrude-extent",
            "Extrusion2 ends at a face"
        )));
    }

    #[test]
    fn the_loss_names_the_feature_and_what_is_between() {
        let row = |name: &str, looked: Option<Looked>| Row {
            name: name.into(),
            kind: "extrude",
            index: Some(1),
            status: "built",
            inputs: json!({}),
            built: None,
            unmeasured: None,
            unknown: None,
            looked,
        };
        let equal = || Looked::Compared {
            stored: Measure::from_reply(&reply(1.0)).unwrap(),
            verdict: Verdict::Exact,
            differences: vec![],
            note: None,
        };
        let differs = || Looked::Compared {
            stored: Measure::from_reply(&reply(1.0)).unwrap(),
            verdict: Verdict::Differs,
            differences: vec!["volume -1.5%".into()],
            note: None,
        };
        let skipped = || {
            Looked::Skipped(
                "the history kept with the stored solid has no step of this feature".into(),
            )
        };
        let walk = Walk {
            rows: vec![
                row("A", Some(equal())),
                row("P", Some(skipped())),
                row("B", Some(differs())),
                row("C", None),
            ],
        };
        let parting = Parting {
            equal_after: Some(0),
            at: Some(2),
            mode: Mode::Halving,
        };
        let loss = walk.loss(&parting);
        assert_eq!(
            (loss.severity, loss.code, loss.subject.as_str()),
            ("degraded", "feature-departs", "B")
        );
        assert!(
            loss.message.contains("volume -1.5%")
                && loss.message.contains("after A the two are equal"),
            "{}",
            loss.message
        );
        assert!(
            loss.message.contains("; P between them cannot be compared"),
            "{}",
            loss.message
        );
        assert_eq!(walk.departs(&parting)["not_compared"], json!(["P"]));
        // every feature that can be compared is equal: one that cannot is the one
        let walk = Walk {
            rows: vec![row("A", Some(equal())), row("P", Some(skipped()))],
        };
        let parting = Parting {
            equal_after: Some(0),
            at: None,
            mode: Mode::Halving,
        };
        let loss = walk.loss(&parting);
        assert_eq!(loss.subject, "P");
        assert!(
            loss.message
                .contains("equals the file's after A and differs at the end: P cannot be compared"),
            "{}",
            loss.message
        );
        assert_eq!(walk.departs(&parting)["at"], Value::Null);
    }
}

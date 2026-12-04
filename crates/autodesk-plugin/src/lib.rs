//! SolidCraft importer plugin (`craft:plugin@0.2.0`, world `importer-plugin`): reads the
//! Inventor part SolidCraft hands over, writes a design document and returns the loss report.
//!
//! When the solid stored in the part can be carried over, the rebuilt history is checked
//! against it in the host (`evaluate`): both designs are staged and measured with
//! `inspect.measure`. The user gets the history when it equals the stored solid, or matches it
//! within the stored solid's tolerance (some faces stored only as approximations), and no
//! feature was lost that changed the solid or may have (a lost feature of which the stored
//! solid's own history proves that it left the solid as it was is named in the report and
//! does not stand in the way); otherwise the exact body as an import feature with the
//! parameters and sketches (docs/inventor/MAPPING.md "Checking a rebuild"). The report says which.
//! A feature SolidCraft cannot build in the staged history is left out and named, a fillet
//! it refuses is asked another way, a feature that leaves a body it cannot measure is found
//! and left out: the check and its budget are `inventor_core::selfcheck`, shared with
//! `autodesk2sc --as-plugin`; this file gives it the host and words the report.
//! The option `content` (one choice, `Choice`) changes that rule: `history` gives the user
//! the history in that case too, and the report says that it does not match; `exact` stages
//! nothing and does not call `evaluate`: the user gets the exact body at once
//! (`exact-body-chosen`), or, when the part has none to give, what the import gives without
//! the host (`exact-body-unavailable`).
//! When the stored solid cannot be carried over, the user gets the history unchecked and the
//! report's first item says that it could not be compared and why (`history-unchecked`).
//! When the file holds no solid body at all, the history is measured: the item `no-solid`
//! says that nothing could be compared, or that the history builds a solid all the same.

use inventor_core::assembly_design::Content;
use inventor_core::budget::{self, Level, Plan};
use inventor_core::model::{Loss, Part, Step};
use inventor_core::oracle::{self, Measure};
use inventor_core::selfcheck::{self, Checked, Compared};
use inventor_core::status_colors::{self, Status};
use serde_json::{json, Value};

wit_bindgen::generate!({ world: "importer-plugin", path: "../../wit" });

mod assembly;
mod fusion;
#[cfg(all(feature = "probe-alloc", target_arch = "wasm32"))]
mod counting;

use craft::plugin::types::{FieldFailure, PluginError};
use craft::plugin::{control, design, evaluate, log, source};
use exports::craft::plugin::importer::{FileInfo, Guest};

/// The most bytes one host call takes or gives.
const CHUNK: usize = 1 << 20;
/// The title of the option `content` in `autodesk-import/plugin.json`, as the user sees it.
const IMPORT_AS_TITLE: &str = "Feature history";

/// What the user asked the import to give (the option `content`, one choice since
/// 2026-11-22: the two checkboxes it replaces could be set against each other).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Choice {
    /// The history when it equals the stored solid, otherwise the exact body.
    #[default]
    Checked,
    /// The history also when it does not match the stored solid.
    History,
    /// The exact body at once, nothing built or checked.
    Exact,
}

impl Choice {
    /// The values of the option with their titles in the form, the default first.
    const CHOICES: [(&'static str, &'static str, Choice); 3] = [
        ("checked", "Keep if shape is correct", Choice::Checked),
        ("history", "Always keep", Choice::History),
        ("exact", "Leave out (faster)", Choice::Exact),
    ];

    fn of(value: &str) -> Option<Choice> {
        Choice::CHOICES.iter().find(|c| c.0 == value).map(|c| c.2)
    }

    fn title(self) -> &'static str {
        Choice::CHOICES
            .iter()
            .find(|c| c.2 == self)
            .map(|c| c.1)
            .unwrap_or_default()
    }
}
/// The host takes at most 4096 loss items; the last one says how many were left out.
const MAX_ITEMS: usize = 4000;

struct Plugin;

fn refuse(field: &str, reason: impl Into<String>) -> PluginError {
    PluginError::InvalidInput(FieldFailure {
        field: field.into(),
        reason: reason.into(),
    })
}

/// Text the host accepts in a report: printable, at most `max` characters.
fn plain(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() <= max {
        return clean;
    }
    let mut cut: String = clean.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn read_file(size: u64, what: &str) -> Result<Vec<u8>, PluginError> {
    let mut data = Vec::with_capacity(size.min(256 << 20) as usize);
    loop {
        if control::cancelled() {
            return Err(PluginError::Cancelled);
        }
        let chunk = source::read("", data.len() as u64, CHUNK as u32)?;
        if chunk.is_empty() {
            return Ok(data);
        }
        data.extend_from_slice(&chunk);
        if size > 0 {
            control::progress(
                0.3 * (data.len() as f32 / size as f32).min(1.0),
                what,
            );
        }
    }
}

/// The mapping file in the part's folder (MAPPING.md "The user's mapping"): none when it is
/// not there, else its bytes or why they cannot be read. `source.size` answers none for a
/// missing file; a `source.read` of one would end the import (WORKING-NOTES).
fn mapping_file() -> Option<Result<Vec<u8>, String>> {
    let name = inventor_core::iprops::MAPPING_FILE;
    let size = match source::size(name) {
        Ok(None) => return None,
        Ok(Some(size)) => size,
        Err(e) => return Some(Err(format!("{e:?}"))),
    };
    if size > inventor_core::iprops::MAX_MAPPING_BYTES {
        return Some(Err(format!(
            "{size} bytes, larger than the {} bytes a mapping file may have",
            inventor_core::iprops::MAX_MAPPING_BYTES
        )));
    }
    let mut data = Vec::new();
    loop {
        match source::read(name, data.len() as u64, CHUNK as u32) {
            Ok(chunk) if chunk.is_empty() => return Some(Ok(data)),
            Ok(chunk) => data.extend_from_slice(&chunk),
            Err(e) => return Some(Err(format!("{e:?}"))),
        }
        if data.len() as u64 > inventor_core::iprops::MAX_MAPPING_BYTES {
            return Some(Err(format!(
                "larger than the {} bytes a mapping file may have",
                inventor_core::iprops::MAX_MAPPING_BYTES
            )));
        }
    }
}

fn report(checked: &Checked, outcome: &Outcome, plan: &Plan) -> Value {
    let (part, extra) = (&checked.part, &checked.losses);
    let stopped = selfcheck::stopped_loss(checked);
    let too_large = selfcheck::too_large_loss(plan);
    let all: Vec<&Loss> = outcome
        .loss
        .iter()
        .chain(&too_large)
        .chain(&stopped)
        .chain(&part.losses)
        .chain(extra)
        .collect();
    let mut items: Vec<Value> = all
        .iter()
        .take(MAX_ITEMS)
        .map(|l| {
            json!({
                "severity": l.severity,
                "title": l.title(),
                "subject": plain(&l.subject, 256),
                "message": plain(&l.message, 1024),
                "code": l.code,
            })
        })
        .collect();
    if all.len() > MAX_ITEMS {
        items.push(json!({
            "severity": "info",
            "title": "More items than the report holds",
            "subject": "",
            "message": format!("{} more items are not listed", all.len() - MAX_ITEMS),
            "code": "report-cut",
        }));
    }
    let carried = part.features.iter().filter(|f| f.lost.is_none()).count();
    let summary = match outcome.design {
        Design::History | Design::HistoryKept => format!(
            "Inventor {} part: {carried} of {} features carried over, {} items not carried over exactly; {}",
            part.release.year,
            part.features.len(),
            part.losses.len() + extra.len(),
            outcome.words
        ),
        Design::ExactBody => format!(
            "Inventor {} part: the exact body with its parameters and sketches, not the feature history; {}",
            part.release.year, outcome.words
        ),
        Design::SketchesOnly => format!(
            "Inventor {} part: the parameters and sketches only, no body; {}",
            part.release.year, outcome.words
        ),
    };
    let features: Vec<Value> = part
        .features
        .iter()
        .map(|f| match &f.lost {
            None => json!({ "name": plain(&f.name, 200), "kind": f.kind, "status": "carried over" }),
            Some(why) => {
                let mut item = json!({ "name": plain(&f.name, 200), "kind": f.kind, "status": "not carried over", "reason": plain(why, 500) });
                // what the stored solid's history says it did to the solid
                if let Some(effect) = &f.solid {
                    item["solid"] = json!(effect.as_str());
                    item["history"] = json!(plain(&effect.words(), 500));
                }
                item
            }
        })
        .collect();
    json!({
        "summary": plain(&summary, 240),
        "items": items,
        "details": {
            "release": { "year": part.release.year, "major": part.release.major, "schema": part.release.schema },
            "layout": part.layout,
            "decoding": {
                "nodes": part.health.nodes,
                "decoded": part.health.decoded,
                "failed": part.health.failed,
                "failed_types": part.health.failed_types,
                "types_without_decoder": part.health.unnamed_types,
            },
            "features": features,
            "design": match outcome.design {
                Design::History => "feature history",
                Design::HistoryKept => "feature history, kept on request",
                Design::ExactBody => "exact body",
                Design::SketchesOnly => "parameters and sketches only",
            },
            "check": outcome.check,
            "helps": selfcheck::facts(checked),
            "over_budget": plan.facts(),
        },
    })
}

/// The import option `status_colors` (docs/inventor/MAPPING.md "Colours by import result"): off when
/// it is not given.
pub(crate) fn status_colors(options: &Value) -> Result<bool, PluginError> {
    match options.get("status_colors") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(refuse("options.status_colors", "must be true or false")),
    }
}

/// How the part came in, for its colour: none when the design holds no body.
fn part_status(outcome: &Outcome) -> Option<Status> {
    match outcome.design {
        Design::ExactBody => Some(Status::ExactSolid),
        Design::HistoryKept => Some(Status::Differs),
        Design::SketchesOnly => None,
        Design::History => match outcome.loss.first().map(|l| (l.code, l.severity)) {
            Some(("history-exact" | "history-within-tolerance", _)) => Some(Status::Verified),
            // the part's own history is a body brought in whole
            Some(("history-import-only", _)) => Some(Status::ExactSolid),
            // the file holds no solid, and the history builds one, or none
            Some(("no-solid", "degraded")) => Some(Status::Differs),
            Some(("no-solid", _)) => None,
            _ => Some(Status::Unchecked),
        },
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Design {
    History,
    /// The history although it does not match the stored solid: the user asked for it
    /// (`Choice::History`).
    HistoryKept,
    ExactBody,
    /// The parameters and sketches only: the stored solid is too large to be read.
    SketchesOnly,
}

/// Which design the user gets, why, and the check it rests on.
struct Outcome {
    design: Design,
    /// For the summary line.
    words: String,
    /// `details.check` of the report.
    check: Value,
    /// The item that says so, first in the report.
    loss: Vec<Loss>,
}

/// The host's `evaluate` interface as the check's host (`selfcheck::Host`).
struct Evaluate<'a> {
    /// The design with the exact body, staged to measure the stored solid.
    exact: Option<&'a [u8]>,
    name: &'a str,
    /// Whether the staged design's timeline is rolled back.
    rolled: bool,
}

/// One command on the staged design; a reply that is an error is one.
fn run(command: &str, args: &str) -> Result<Value, String> {
    let reply = evaluate::run(command, args).map_err(|e| format!("{e:?}"))?;
    let reply: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    match reply.get("error") {
        Some(e) => Err(e.as_str().map_or_else(|| e.to_string(), str::to_string)),
        None => Ok(reply),
    }
}

fn stage(bytes: &[u8]) -> Result<(), String> {
    for chunk in bytes.chunks(CHUNK) {
        evaluate::stage(chunk).map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

impl selfcheck::Host for Evaluate<'_> {
    fn open(&mut self, _: &Value, bytes: &[u8]) -> Result<(), String> {
        self.rolled = false;
        stage(bytes)
    }

    /// `inspect.measure` gives the bodies; the features with their errors, warnings and
    /// times are `document.inspect`'s (`inspect.measure` has no timeline), put beside them
    /// as `solidcraft-cli eval` prints both.
    fn look(&mut self, after: Option<u64>) -> Result<Value, String> {
        match after {
            Some(id) => {
                run("timeline.roll_to", &json!({ "feature": id }).to_string())?;
                self.rolled = true;
            }
            None if self.rolled => {
                run("timeline.roll_to", "{}")?;
                self.rolled = false;
            }
            None => {}
        }
        let mut reply = run("inspect.measure", "{}")?;
        if let Ok(mut design) = run("document.inspect", r#"{"bodies":false}"#) {
            reply["timeline"] = design["timeline"].take();
        }
        Ok(reply)
    }

    fn solid(&mut self, step: &str, stored: bool) -> Result<Value, String> {
        self.rolled = false;
        match self.exact.filter(|_| stored) {
            Some(exact) => stage(exact)?,
            None => {
                let design = inventor_core::document::body_only(step, self.name);
                stage(&serde_json::to_vec(&design).map_err(|e| e.to_string())?)?;
            }
        }
        self.look(None)
    }

    fn cancelled(&mut self) -> bool {
        control::cancelled()
    }

    /// For a part of an assembly: the features' times of the staged design, nothing measured.
    fn timeline(&mut self) -> Result<Value, String> {
        let mut design = run("document.inspect", r#"{"bodies":false}"#)?;
        Ok(json!({ "timeline": design["timeline"].take() }))
    }
}

/// The first report item when there is no reference: the history is given as it is.
fn history_unchecked_item(why: &str) -> Loss {
    Loss {
        severity: "degraded",
        subject: "feature history".into(),
        message: plain(
            &format!(
                "The rebuilt feature history could not be compared with the solid stored in the part, because that solid cannot be carried over ({why}). The design holds the history as it was rebuilt; it may differ from the part as Inventor stored it"
            ),
            1024,
        ),
        code: "history-unchecked",
    }
}

/// The design for a file that holds no solid body (`oracle::no_solid`): the history, with
/// what the host measured of it (`got`). `given` is the plugin's rule.
fn no_solid(
    part: &Part,
    got: Option<&Measure>,
    given: impl Fn(oracle::Checked) -> oracle::Given,
) -> Outcome {
    let built = oracle::builds_solid(got);
    let rule = given(if built {
        oracle::Checked::SolidWhereNone
    } else {
        oracle::Checked::NoSolid
    });
    debug_assert!(!rule.exact_body());
    let check = json!({ "status": if built { "differs" } else { "no solid" }, "reason": rule.reason(),
                        "rebuilt": got.map(Measure::to_json),
                        "note": "the part holds no solid body, so there is nothing to compare the history with" });
    let (words, item) = match got.filter(|_| built) {
        Some(got) => {
            let what = oracle::solid_where_none(got);
            (
                format!("differs: {what}"),
                Loss {
                    severity: "degraded",
                    subject: "feature history".into(),
                    message: plain(&format!("The part holds no solid body, but the rebuilt history builds one: {what}. It differs from the part as Inventor stored it; there is no stored solid to give in its place, so the design holds the history as it was rebuilt"), 1024),
                    code: "no-solid",
                },
            )
        }
        None => (
            "nothing compared: the part holds no solid body and the history builds none".to_string(),
            Loss {
                severity: "info",
                subject: "feature history".into(),
                message: format!(
                    "The part holds no solid body (only sketches, work features or surfaces), and the rebuilt history builds none either, so nothing could be compared. The design holds the sketches, parameters and whatever else of the part was converted ({} of {} features)",
                    part.features.iter().filter(|f| f.lost.is_none()).count(),
                    part.features.len()
                ),
                code: "no-solid",
            },
        ),
    };
    Outcome {
        design: Design::History,
        words,
        check,
        loss: vec![item],
    }
}

fn exact_body_item(why: &str) -> Loss {
    Loss {
        severity: "dropped",
        subject: "feature history".into(),
        message: format!(
            "The design holds the exact body stored in the part as an imported solid, with the parameters and sketches; the features are not in it, because {why}"
        ),
        code: "exact-body",
    }
}

/// The design for a history that does not stand (`why`): the exact body, or with
/// `keep_history` (`Choice::History`) the history all the same, said so in the first report item.
fn mismatch(why: String, check: Value, keep_history: bool) -> Outcome {
    if !keep_history {
        return Outcome {
            design: Design::ExactBody,
            loss: vec![exact_body_item(&why)],
            words: why,
            check,
        };
    }
    let item = Loss {
        severity: "degraded",
        subject: "feature history".into(),
        message: plain(
            &format!(
                "The design holds the rebuilt feature history because the import option \"{IMPORT_AS_TITLE}\" is \"{}\", although {why}. It is not the part as Inventor stored it. Import again with \"{}\" to get the exact body",
                Choice::History.title(),
                Choice::Checked.title()
            ),
            1024,
        ),
        code: "history-kept",
    };
    Outcome {
        design: Design::HistoryKept,
        words: format!("kept on request, does NOT match the part: {why}"),
        check,
        loss: vec![item],
    }
}

/// The first report item when the user asked for the exact solid only (`Choice::Exact`) and the
/// part has it: nothing was built or measured.
fn exact_body_chosen_item() -> Loss {
    Loss {
        severity: "dropped",
        subject: "feature history".into(),
        message: format!(
            "The design holds the exact body stored in the part as an imported solid, with the parameters and sketches. The feature history was neither built nor checked against it, because the import option \"{IMPORT_AS_TITLE}\" is \"{}\"; import again with another choice to get the features",
            Choice::Exact.title()
        ),
        code: "exact-body-chosen",
    }
}

/// The first report item when the user asked for the exact solid only but the part has none
/// to give (`what`: why): the design is what the import gives without the check.
fn exact_body_unavailable_item(what: &str, given: &str) -> Loss {
    Loss {
        severity: "degraded",
        subject: "feature history".into(),
        message: plain(
            &format!(
                "The import option \"{IMPORT_AS_TITLE}\" is \"{}\", but there is no exact body to give: {what}. The design holds {given}; nothing was measured or compared, so it may differ from the part as Inventor stored it",
                Choice::Exact.title()
            ),
            1024,
        ),
        code: "exact-body-unavailable",
    }
}

/// Words the design the check gives (`checked.given()`): the history or the exact body, why,
/// and the first report items, by what the user chose (`choice`): `History` wants the history
/// also when it does not match, `Exact` the exact body without the check (nothing was staged,
/// `budget::exact_only`).
fn decide(checked: &Checked, choice: Choice) -> Outcome {
    let keep_history = choice == Choice::History;
    let exact_only = choice == Choice::Exact;
    let part = &checked.part;
    // the lost features that stand in the way of the history, and those of which the stored
    // solid's history proves that they left the solid as it was
    let lost = checked.lost_that_count();
    let left_out: Vec<String> = checked
        .lost()
        .into_iter()
        .filter(|name| !lost.contains(name))
        .collect();
    // the rule itself is `oracle::given`, shared with `autodesk2sc --as-plugin` (tools/check.py)
    let given = |checked| oracle::given(checked, !lost.is_empty(), part.import_only());
    let lost_words = || {
        format!(
            "{} feature(s) that changed the solid, or may have, could not be carried over ({})",
            lost.len(),
            plain(&lost.join(", "), 300)
        )
    };
    // for a history that is kept: the features it lacks, in the summary and as an item
    let (without, left_out_item) = if left_out.is_empty() {
        (String::new(), None)
    } else {
        let item = Loss {
            severity: "degraded",
            subject: "feature history".into(),
            message: plain(
                &format!(
                    "{} feature(s) of the part are not carried over; they did not change the solid: {}. The history kept with the solid stored in the part shows that each of them left the solid as it was (it has no step, its step changed no solid of the part, or it only divided faces), so the history is kept without them",
                    left_out.len(),
                    left_out.join(", ")
                ),
                1024,
            ),
            code: "features-left-out",
        };
        (
            format!(
                "; {} feature(s) that did not change the solid are not carried over",
                left_out.len()
            ),
            Some(item),
        )
    };
    let no_reference = |reasons: &[String]| {
        let check = json!({ "status": "no reference", "blocked": reasons, "bbox_only": part.file_bbox,
                "note": "the stored solid cannot be carried over, so the history is not checked; bbox only: the bounding box of the stored vertices is given for a weak comparison" });
        let why = plain(&reasons.join(", "), 300);
        let words = format!("not checked: the stored solid cannot be carried over ({why})");
        let item = history_unchecked_item(&why);
        Outcome {
            design: Design::History,
            words,
            check,
            loss: vec![item],
        }
    };
    if checked.level == Level::SketchesOnly {
        let item = Loss {
            severity: "dropped",
            subject: "feature history".into(),
            message: "The design holds the parameters and sketches of the part only, no body and no features: the solid stored in the part is too large to be read within the memory and the work SolidCraft allows the plugin, so there is neither an exact body to give nor anything to check a rebuilt history against".into(),
            code: "sketches-only",
        };
        return Outcome {
            design: Design::SketchesOnly,
            words: "the stored solid is too large to be read".into(),
            check: json!({ "status": "not checked", "reason": "the stored solid is too large to be read" }),
            loss: vec![item],
        };
    }
    if exact_only {
        let not_checked = |reason: &str| json!({ "status": "not checked", "reason": reason });
        let chosen = "the import option for the exact solid only is on";
        let (what, given) = match &checked.compared {
            Compared::Skipped => {
                return Outcome {
                    design: Design::ExactBody,
                    words: format!("the history was not built or checked: the option \"{IMPORT_AS_TITLE}\" is \"{}\"", Choice::Exact.title()),
                    check: not_checked(chosen),
                    loss: vec![exact_body_chosen_item()],
                }
            }
            Compared::NoReference(reasons) => (
                format!("the solid stored in the part cannot be carried over ({})", plain(&reasons.join(", "), 300)),
                "the rebuilt feature history, not compared with the stored solid",
            ),
            Compared::NoSolid(_) => (
                "the part holds no solid body (only sketches, work features or surfaces)".to_string(),
                "the sketches, parameters and whatever else of the part was converted, not measured",
            ),
            // the check is never run with the option
            Compared::Solid { .. } | Compared::Failed(_) => unreachable!("the check ran although the option is on"),
        };
        return Outcome {
            design: Design::History,
            words: format!(
                "not checked: the option \"{IMPORT_AS_TITLE}\" is \"{}\", but {what}",
                Choice::Exact.title()
            ),
            check: not_checked(chosen),
            loss: vec![exact_body_unavailable_item(&what, given)],
        };
    }
    match &checked.compared {
        // nothing was opened: the part is too large for the check, so the exact body it is
        Compared::Skipped => {
            let why = "the part is too large for the rebuilt history to be checked against the stored solid within the limits SolidCraft sets the plugin".to_string();
            let check =
                json!({ "status": "not checked", "reason": "the part is too large for the check" });
            mismatch(why, check, keep_history)
        }
        Compared::NoReference(why) => no_reference(why),
        // the file holds no solid body: nothing to compare with, but whether the history
        // builds one was measured (it then differs; there is no exact body to give instead)
        Compared::NoSolid(got) => no_solid(part, got.as_ref(), given),
        Compared::Solid {
            want,
            got,
            verdict,
            differences: d,
            note,
        } => {
            let t = checked.tolerance_mm;
            let pieces = note.as_ref().map(|n| format!("; {n}")).unwrap_or_default();
            let check = json!({ "status": verdict.as_str(), "differences": d, "notes": note.iter().collect::<Vec<_>>(), "tolerance_mm": t,
                                "stored": want.to_json(), "rebuilt": got.as_ref().map(Measure::to_json) });
            let given = given(oracle::Checked::Compared(*verdict));
            if given == oracle::Given::HistoryImportOnly {
                // nothing was rebuilt: the part's own history is a body brought in whole
                let names: Vec<&str> = part.imports().map(|i| i.name.as_str()).collect();
                let words = format!(
                    "the body is brought in whole, as in the part; no feature was rebuilt{without}"
                );
                let item = Loss { severity: "info", subject: "feature history".into(),
                    message: plain(&format!("The part's body is not built by features: {} brings it in whole (an imported file or a body derived from another part). The design holds that body as an import; it equals the solid stored in the part, and no feature was rebuilt", names.join(", ")), 1024),
                    code: "history-import-only" };
                Outcome {
                    design: Design::History,
                    words,
                    check,
                    loss: std::iter::once(item).chain(left_out_item).collect(),
                }
            } else if given == oracle::Given::HistoryExact {
                let words = format!("checked: the history equals the stored solid{without}");
                let item = Loss { severity: "info", subject: "feature history".into(),
                    message: format!("The rebuilt history equals the solid stored in the part (bodies, volume, area, bounding box, centre of mass){pieces}"), code: "history-exact" };
                Outcome {
                    design: Design::History,
                    words,
                    check,
                    loss: std::iter::once(item).chain(left_out_item).collect(),
                }
            } else if given == oracle::Given::HistoryWithinTolerance {
                // the stored body holds some faces or edges only as approximations (the reader's
                // tolerance, or the gap SolidCraft finds between its edges and faces); the
                // history builds the true ones, so it is the more exact of the two
                let words = format!(
                    "checked: the history equals the stored solid within its tolerance of {t} mm{without}"
                );
                let item = Loss { severity: "info", subject: "feature history".into(),
                    message: plain(&format!("The rebuilt history equals the solid stored in the part within the stored solid's tolerance of {t} mm ({}{pieces}). The stored solid holds some faces or edges only as approximations, so the history, which builds the true ones, is kept", d.join(", ")), 1024),
                    code: "history-within-tolerance" };
                Outcome {
                    design: Design::History,
                    words,
                    check,
                    loss: std::iter::once(item).chain(left_out_item).collect(),
                }
            } else {
                let why = if given == oracle::Given::ExactBodyLost {
                    lost_words()
                } else {
                    format!(
                        "the rebuilt history differs from the stored solid ({})",
                        d.join(", ")
                    )
                };
                mismatch(why, check, keep_history)
            }
        }
        // The host could not check: fall back to the conservative rule
        Compared::Failed(e) => {
            let check = json!({ "status": "not checked", "reason": e });
            if !given(oracle::Checked::Failed).exact_body() {
                let words = format!(
                    "not checked ({e}); no feature that changes the solid was lost, so the history is kept{without}"
                );
                Outcome {
                    design: Design::History,
                    words,
                    check,
                    loss: left_out_item.into_iter().collect(),
                }
            } else {
                let why = format!(
                    "{} and the history could not be checked ({e})",
                    lost_words()
                );
                mismatch(why, check, keep_history)
            }
        }
    }
}

impl Guest for Plugin {
    fn import_file(_entry: String, file: FileInfo, options: String) -> Result<String, PluginError> {
        let options: Value = if options.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&options).map_err(|e| refuse("options", e.to_string()))?
        };
        // the system by the file's name; a name of no system is read as Inventor's. A
        // Fusion design has one option, `status_colors` (its entry of the manifest)
        if autodesk_core::System::of_file_name(&file.name) == Some(fusion_core::SYSTEM) {
            return fusion::import(&file, status_colors(&options)?);
        }
        // the layout of the release the file names (`autodesk2sc --year` reads it as another)
        let year = None;
        let choice = match options.get("content").filter(|v| !v.is_null()) {
            None => Choice::default(),
            Some(v) => v.as_str().and_then(Choice::of).ok_or_else(|| {
                let choices: Vec<&str> = Choice::CHOICES.iter().map(|c| c.0).collect();
                refuse(
                    "options.content",
                    format!("must be one of {}", choices.join(", ")),
                )
            })?,
        };
        let exact_only = choice == Choice::Exact;
        let colors = status_colors(&options)?;
        // the file properties, and the user's mapping from the file beside the part
        // (MAPPING.md "The user's mapping")
        let mut properties = inventor_core::iprops::Options::of(&options)
            .map_err(|(field, why)| refuse(&field, why))?;
        if properties.reads_mapping() {
            if let Some(read) = mapping_file() {
                properties = properties.with_file(inventor_core::iprops::MAPPING_FILE, read);
            }
        }
        // an assembly: its parts placed, each as the option `content` says for a part
        if assembly::is_assembly(&file.name) {
            let (content, said) = match choice {
                Choice::Checked => (Content::Checked, String::new()),
                Choice::History => (Content::History, String::new()),
                Choice::Exact => (
                    Content::Solids,
                    format!(
                        "the import option \"{IMPORT_AS_TITLE}\" is \"{}\"",
                        Choice::Exact.title()
                    ),
                ),
            };
            return assembly::import(&file, properties, &options, content, &said);
        }
        let limits = budget::Limits::PLUGIN;
        let data = read_file(file.size, "Reading the part")?;
        control::progress(0.35, "Decoding the part");
        // opened once: the conversion, the reference and the bodies of the history all ask it
        let opened = inventor_core::container::PartFile::open(&data, year)
            .map_err(|e| refuse("file", e.to_string()))?;
        let size = data.len();
        drop(data);
        let mut source = inventor_core::Source::of(opened, budget::solid_limit(size, &limits));
        source.set_properties(properties);
        // what is left out of a part that is too large for the plugin's limits: SolidCraft
        // would stop the import and the user would get nothing
        let plan = budget::plan(&source.sizes(size), source.solid_left_out(), &limits);
        if plan.level >= Level::NoProofs {
            source.without_proofs(budget::NO_PROOFS);
        } else if exact_only {
            // what a lost feature did to the solid decides nothing when nothing is checked
            source.without_proofs(budget::NO_PROOFS_CHOSEN);
        }
        if plan.level == Level::SketchesOnly && !source.solid_left_out() {
            source.leave_out_solid();
        }
        // work that does not follow the size is counted, and stops at what the fuel pays for
        budget::allow(Some(plan.work));
        let part = source.import().map_err(|e| refuse("file", e.to_string()))?;
        let name = match file.name.rsplit_once('.') {
            Some((stem, _)) if !stem.is_empty() => stem,
            _ => file.name.as_str(),
        };
        control::progress(0.6, "Reading the stored solid");
        let reference = source.reference(name);
        source.forget_solid();
        let step = reference.as_ref().map_or(0, |r| r.step.len());
        let unread = reference
            .as_ref()
            .is_err_and(|why| why.iter().any(|r| r == budget::TOO_MUCH_WORK));
        let plan = budget::after_solid(
            plan,
            &source.sizes(size),
            step,
            unread,
            budget::over(),
            &limits,
        );
        // the file is asked again only for the body after a fillet SolidCraft refuses
        let source = Some(source).filter(|_| {
            !exact_only
                && part
                    .steps
                    .iter()
                    .any(|s| matches!(s, Step::Fillet(f) if f.feature.is_some()))
        });
        if control::cancelled() {
            return Err(PluginError::Cancelled);
        }
        control::progress(0.75, "Writing the design");
        let mut document = inventor_core::document::write(&part, name);
        if plan.level == Level::SketchesOnly {
            document.json = inventor_core::document::sketches_only(&document.json);
        }
        let exact = |history: &Value| {
            reference
                .as_ref()
                .ok()
                .map(|r| inventor_core::document::exact_body_bytes(history, &r.step, name))
        };
        // (no exact body for a part whose stored solid is left out or does not fit)
        let mut exact_bytes = Some(())
            .filter(|()| plan.level != Level::SketchesOnly)
            .and_then(|()| exact(&document.json));
        control::progress(
            0.85,
            if exact_only {
                "Writing the exact body"
            } else {
                "Checking the history against the stored solid"
            },
        );
        let mut host = Evaluate {
            exact: exact_bytes.as_deref(),
            name,
            rolled: false,
        };
        let mut after = |feature: u32| match &source {
            Some(source) => source.body_after(feature, name),
            None => Err(vec!["the file is no longer at hand".to_string()]),
        };
        // with the option nothing is staged and `evaluate` is not called (`budget::exact_only`)
        let planned = if exact_only {
            budget::exact_only(&plan)
        } else {
            plan.clone()
        };
        let mut checked = selfcheck::planned(
            &planned, part, document, name, &reference, &mut host, &mut after,
        );
        if !exact_only {
            evaluate::reset();
        }
        if control::cancelled() {
            return Err(PluginError::Cancelled);
        }
        let mut outcome = decide(&checked, choice);
        // the part's component coloured by how it came in, and the legend as the second item
        let look = part_status(&outcome).filter(|_| colors);
        if colors {
            let looks: Vec<(u64, Status)> = look
                .into_iter()
                .filter_map(|s| Some((checked.document["components"][0]["id"].as_u64()?, s)))
                .collect();
            status_colors::apply(&mut checked.document, &looks);
            outcome.loss.insert(
                outcome.loss.len().min(1),
                status_colors::item(&looks, name, false),
            );
        }
        // the part's Inventor appearance: what its component got of it, after the legend
        if let Some(found) = &checked.part.appearance {
            let mut told = [inventor_core::appearance::item(found, name)];
            if look.is_some() {
                inventor_core::appearance::replaced_by_status(&mut told);
            }
            let at = outcome.loss.len().min(if colors { 2 } else { 1 });
            let [told] = told;
            outcome.loss.insert(at, told);
        }
        let bytes = if outcome.design == Design::ExactBody && exact_bytes.is_some() {
            // the sketches of the design as it is now: one SolidCraft refused is not in it;
            // and its colour
            if checked.left_out.iter().any(|l| l.sketch) || look.is_some() {
                drop(exact_bytes.take());
                exact_bytes = exact(&checked.document);
            }
            exact_bytes.unwrap_or_default()
        } else {
            drop(exact_bytes);
            serde_json::to_vec(&checked.document).map_err(|e| PluginError::Trap(e.to_string()))?
        };
        for chunk in bytes.chunks(CHUNK) {
            design::write(chunk)?;
        }
        if let Some(line) = autodesk_core::host_log::Logger::default().line(&format!(
            "Inventor {} ({}): {} steps, {} losses; {}",
            checked.part.release.year,
            checked.part.layout,
            checked.part.steps.len(),
            checked.part.losses.len() + checked.losses.len(),
            outcome.words
        )) {
            log::log(log::Level::Info, &line);
        }
        control::progress(1.0, "Done");
        Ok(report(&checked, &outcome, &plan).to_string())
    }
}

export!(Plugin);

#[cfg(test)]
mod tests {
    use super::*;

    fn part() -> Part {
        let path = format!(
            "{}/../../tests/fixtures/verbinder.ipt",
            env!("CARGO_MANIFEST_DIR")
        );
        inventor_core::import(&std::fs::read(path).unwrap(), None).unwrap()
    }

    #[test]
    fn the_limits_are_the_manifests() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../autodesk-import/plugin.json")).unwrap();
        let asked = &manifest["runtime"]["limits"];
        let limits = budget::Limits::PLUGIN;
        assert_eq!(asked["fuel"].as_f64(), Some(limits.fuel));
        assert_eq!(
            asked["memory_mib"].as_f64(),
            Some(limits.memory / 1048576.0)
        );
        assert_eq!(asked["deadline_ms"].as_f64(), Some(limits.deadline_ms));
    }

    #[test]
    fn a_part_too_large_for_the_check_gets_the_exact_body_or_the_sketches() {
        let part = part();
        let plan = |level| Plan {
            level,
            fuel: 0.0,
            ms: 0.0,
            work: 0,
            why: Some("it is large".into()),
        };
        let reference = Ok(inventor_core::Reference {
            step: String::new(),
            solids: 1,
            faces: 6,
            pieces: 1,
            tolerance: oracle::Tolerance::default(),
        });
        struct NoHost;
        impl selfcheck::Host for NoHost {
            fn open(&mut self, _: &Value, _: &[u8]) -> Result<(), String> {
                panic!("nothing is opened")
            }
            fn look(&mut self, _: Option<u64>) -> Result<Value, String> {
                panic!("nothing is looked at")
            }
            fn solid(&mut self, _: &str, _: bool) -> Result<Value, String> {
                panic!("nothing is measured")
            }
        }
        let run = |level| {
            let document = inventor_core::document::write(&part, "verbinder");
            selfcheck::planned(
                &plan(level),
                part.clone(),
                document,
                "verbinder",
                &reference,
                &mut NoHost,
                &mut |_| Err(Vec::new()),
            )
        };
        let exact = run(Level::ExactBody);
        let outcome = decide(&exact, Choice::Checked);
        assert!(outcome.design == Design::ExactBody);
        assert_eq!(outcome.loss[0].code, "exact-body");
        assert!(
            outcome.loss[0]
                .message
                .contains("too large for the rebuilt history to be checked"),
            "{}",
            outcome.loss[0].message
        );
        // the user who asks for the history gets it, said to be unchecked
        assert!(decide(&exact, Choice::History).design == Design::HistoryKept);
        let sketches = run(Level::SketchesOnly);
        let outcome = decide(&sketches, Choice::Checked);
        assert!(outcome.design == Design::SketchesOnly);
        assert_eq!(
            (outcome.loss[0].severity, outcome.loss[0].code),
            ("dropped", "sketches-only")
        );
        let told = report(&sketches, &outcome, &plan(Level::SketchesOnly));
        assert_eq!(told["details"]["design"], "parameters and sketches only");
        assert_eq!(told["details"]["over_budget"]["level"], "sketches only");
        assert_eq!(told["items"][1]["code"], "too-large");
        assert!(told["items"][1]["message"].as_str().unwrap().starts_with("The part is too large for everything an import does: it is large. Left out: the proofs"), "{}", told["items"][1]["message"]);
    }

    #[test]
    fn the_options_are_the_manifests() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../autodesk-import/plugin.json")).unwrap();
        let options = &manifest["runtime"]["entries"][0]["input_schema"]["properties"];
        // what the import gives: one choice, first in the form (`x-solidcraft-field-order:
        // declared`), the default first
        assert_eq!(
            manifest["runtime"]["entries"][0]["input_schema"]["x-solidcraft-field-order"],
            json!("declared")
        );
        assert_eq!(
            options
                .as_object()
                .unwrap()
                .keys()
                .next()
                .map(String::as_str),
            Some("content")
        );
        let content = &options["content"];
        assert_eq!(
            (&content["type"], &content["default"], &content["title"]),
            (&json!("string"), &json!("checked"), &json!(IMPORT_AS_TITLE))
        );
        let choices: Vec<(&str, &str)> = content["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["const"].as_str().unwrap(), c["title"].as_str().unwrap()))
            .collect();
        let ours: Vec<(&str, &str)> = Choice::CHOICES.iter().map(|c| (c.0, c.1)).collect();
        assert_eq!(choices, ours);
        // the titles say what each choice does; the text above the fields says the rule, and
        // the form cuts a choice's title after about 26 characters (WORKING-NOTES)
        assert!(manifest["description"].as_str().unwrap().chars().count() <= 240);
        assert!(
            ours.iter().all(|(_, title)| title.chars().count() <= 24),
            "{ours:?}"
        );
        assert!(content.get("description").is_none());
        assert!(["keep_history", "exact_only"]
            .iter()
            .all(|old| options.get(old).is_none()));
        // the file properties: the choices the plugin takes, with their titles, the default first
        let properties = &options["file_properties"];
        assert_eq!(
            (&properties["type"], &properties["default"]),
            (&json!("string"), &json!("default"))
        );
        let choices: Vec<(&str, &str)> = properties["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["const"].as_str().unwrap(), c["title"].as_str().unwrap()))
            .collect();
        let ours: Vec<(&str, &str)> = inventor_core::iprops::Mode::CHOICES
            .iter()
            .map(|c| (c.0, c.1))
            .collect();
        assert_eq!(choices, ours);
        // one short sentence; the choices are not explained in the tooltip (WORKING-NOTES)
        let description = properties["description"].as_str().unwrap();
        assert!(
            description.contains(inventor_core::iprops::KEY) && !description.contains('\n'),
            "{description}"
        );
        // every option is one the plugin reads (the mapping is a file, MAPPING.md "The user's
        // mapping"); the permission to read it beside the part
        let read = ["content", "file_properties", "status_colors"];
        assert_eq!(
            options
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            read
        );
        assert_eq!(
            manifest["runtime"]["permissions"],
            json!({ "input_folder": true })
        );
        // one entry for each system that imports, in their order, each with its
        // extensions; Inventor's opens parts and assemblies, and an assembly's report names
        // the option its parts follow by its title. Fusion's asks only for the one that
        // applies to exact solids, the same field as Inventor's
        let entries = manifest["runtime"]["entries"].as_array().unwrap();
        let systems: Vec<autodesk_core::System> = autodesk_core::System::ALL
            .into_iter()
            .filter(|s| s.imports())
            .collect();
        assert_eq!(entries.len(), systems.len());
        for (entry, system) in entries.iter().zip(&systems) {
            assert_eq!(entry["extensions"], json!(system.extensions()));
            assert_eq!(entry["kind"], "importer");
        }
        let fusion = entries[1]["input_schema"]["properties"].as_object().unwrap();
        assert_eq!(fusion.keys().collect::<Vec<_>>(), ["status_colors"], "Fusion's options");
        assert_eq!(fusion["status_colors"]["type"], "boolean");
        assert_eq!(fusion["status_colors"]["default"], false);
        let all: Vec<&str> = entries
            .iter()
            .flat_map(|e| e["extensions"].as_array().unwrap())
            .map(|e| e.as_str().unwrap())
            .collect();
        assert_eq!(all, autodesk_core::imported_extensions());
        assert_eq!(
            inventor_core::assembly_import::CONTENT_OPTION_TITLE,
            IMPORT_AS_TITLE
        );
    }

    #[test]
    fn colours_by_status_are_off_unless_asked_and_follow_the_design_given() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../autodesk-import/plugin.json")).unwrap();
        let option =
            &manifest["runtime"]["entries"][0]["input_schema"]["properties"]["status_colors"];
        assert_eq!(
            (&option["type"], &option["default"]),
            (&json!("boolean"), &json!(false))
        );
        assert!(
            !status_colors(&json!({})).unwrap()
                && !status_colors(&json!({ "status_colors": null })).unwrap()
        );
        assert!(status_colors(&json!({ "status_colors": true })).unwrap());
        assert!(status_colors(&json!({ "status_colors": "yes" })).is_err());
        let with = |design, code: &'static str, severity: &'static str| Outcome {
            design,
            words: String::new(),
            check: Value::Null,
            loss: vec![Loss {
                severity,
                subject: String::new(),
                message: String::new(),
                code,
            }],
        };
        let cases = [
            (
                with(Design::History, "history-exact", "info"),
                Some(Status::Verified),
            ),
            (
                with(Design::History, "history-within-tolerance", "info"),
                Some(Status::Verified),
            ),
            (
                with(Design::History, "history-unchecked", "degraded"),
                Some(Status::Unchecked),
            ),
            (
                with(Design::History, "features-left-out", "degraded"),
                Some(Status::Unchecked),
            ),
            (
                with(Design::History, "history-import-only", "info"),
                Some(Status::ExactSolid),
            ),
            (
                with(Design::History, "no-solid", "degraded"),
                Some(Status::Differs),
            ),
            (with(Design::History, "no-solid", "info"), None),
            (
                with(Design::HistoryKept, "history-kept", "degraded"),
                Some(Status::Differs),
            ),
            (
                with(Design::ExactBody, "exact-body", "dropped"),
                Some(Status::ExactSolid),
            ),
            (with(Design::SketchesOnly, "sketches-only", "dropped"), None),
        ];
        for (outcome, want) in &cases {
            assert_eq!(part_status(outcome), *want, "{}", outcome.loss[0].code);
        }
    }

    #[test]
    fn the_exact_solid_only_is_given_without_the_check() {
        let part = part();
        let plan = budget::exact_only(&Plan {
            level: Level::Full,
            fuel: 0.0,
            ms: 0.0,
            work: 0,
            why: None,
        });
        struct NoHost;
        impl selfcheck::Host for NoHost {
            fn open(&mut self, _: &Value, _: &[u8]) -> Result<(), String> {
                panic!("nothing is opened")
            }
            fn look(&mut self, _: Option<u64>) -> Result<Value, String> {
                panic!("nothing is looked at")
            }
            fn solid(&mut self, _: &str, _: bool) -> Result<Value, String> {
                panic!("nothing is measured")
            }
        }
        let run = |reference: &Result<inventor_core::Reference, Vec<String>>| {
            let document = inventor_core::document::write(&part, "verbinder");
            selfcheck::planned(
                &plan,
                part.clone(),
                document,
                "verbinder",
                reference,
                &mut NoHost,
                &mut |_| panic!("no body is asked"),
            )
        };
        let solid = Ok(inventor_core::Reference {
            step: String::new(),
            solids: 1,
            faces: 6,
            pieces: 1,
            tolerance: oracle::Tolerance::default(),
        });
        let checked = run(&solid);
        {
            let outcome = decide(&checked, Choice::Exact);
            assert!(outcome.design == Design::ExactBody);
            assert_eq!(
                (outcome.loss[0].severity, outcome.loss[0].code),
                ("dropped", "exact-body-chosen")
            );
            assert!(outcome.loss[0].message.contains("neither built nor checked against it, because the import option \"Feature history\" is \"Leave out (faster)\""), "{}", outcome.loss[0].message);
            assert_eq!(outcome.check["status"], "not checked");
            let told = report(
                &checked,
                &outcome,
                &Plan {
                    level: Level::Full,
                    fuel: 0.0,
                    ms: 0.0,
                    work: 0,
                    why: None,
                },
            );
            // a choice, not a part too large
            assert!(told["details"]["over_budget"].is_null());
            assert_eq!(told["items"][0]["code"], "exact-body-chosen");
            assert!(told["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["code"] != "too-large"));
        }
        // no stored solid to give: the history as the import gives it without the check
        let none = run(&Err(vec!["malformed stream".into()]));
        let outcome = decide(&none, Choice::Exact);
        assert!(outcome.design == Design::History);
        assert_eq!(
            (outcome.loss[0].severity, outcome.loss[0].code),
            ("degraded", "exact-body-unavailable")
        );
        assert!(outcome.loss[0].message.contains("there is no exact body to give: the solid stored in the part cannot be carried over (malformed stream)"), "{}", outcome.loss[0].message);
        let no_solid = run(&Err(vec![inventor_core::brep::NO_SOLID.into()]));
        let outcome = decide(&no_solid, Choice::Exact);
        assert!(outcome.design == Design::History);
        assert!(
            outcome.loss[0]
                .message
                .contains("the part holds no solid body"),
            "{}",
            outcome.loss[0].message
        );
    }

    #[test]
    fn no_reference_says_the_history_is_not_compared() {
        let item = history_unchecked_item("malformed stream (no ASM BinaryFile4 text)");
        assert_eq!(
            (item.severity, item.code),
            ("degraded", "history-unchecked")
        );
        assert!(item.message.starts_with("The rebuilt feature history could not be compared with the solid stored in the part, because that solid cannot be carried over (malformed stream"), "{}", item.message);
        assert!(
            item.message
                .ends_with("it may differ from the part as Inventor stored it"),
            "{}",
            item.message
        );
    }

    #[test]
    fn a_file_with_no_solid_body_keeps_the_history() {
        let part = part();
        let rule = |checked| oracle::given(checked, false, false);
        let none = no_solid(&part, None, rule);
        assert!(none.design == Design::History);
        assert_eq!(
            (none.loss[0].severity, none.loss[0].code),
            ("info", "no-solid")
        );
        assert!(
            none.loss[0].message.contains("nothing could be compared"),
            "{}",
            none.loss[0].message
        );
        assert_eq!(none.check["status"], "no solid");
        // a solid where the file has none: it differs, and the history is all there is to give
        let solid = Measure::from_reply(&json!({ "bodies": [{ "volume_mm3": 8.0, "area_mm2": 24.0, "faces": 6,
            "center_of_mass": [1.0, 1.0, 1.0], "bbox": { "min": [0.0, 0.0, 0.0], "max": [2.0, 2.0, 2.0] } }] })).unwrap();
        let built = no_solid(&part, Some(&solid), rule);
        assert!(built.design == Design::History);
        assert_eq!(
            (built.loss[0].severity, built.loss[0].code),
            ("degraded", "no-solid")
        );
        assert!(
            built
                .words
                .starts_with("differs: the history builds 1 solid body (8.0000 mm³)"),
            "{}",
            built.words
        );
        assert_eq!(built.check["status"], "differs");
    }
}

//! An assembly as the plugin imports it (docs/inventor/MAPPING.md "Assemblies: the plugin"): the files
//! found and read within the plugin's reach and limits, the design written by
//! `assembly_design`, checked in SolidCraft by `assembly_check`, and the loss report within
//! the limits SolidCraft sets a report. The plugin gives it its host's files and `evaluate`;
//! `autodesk2sc X.iam --as-plugin` gives it the folder on disk and `solidcraft-cli`, so the check
//! measures what the plugin would hand the user.

use serde_json::{json, Value};

use crate::assembly_check::{self, Budget, Checked, Host, Outcome};
use crate::assembly_design::{self, Content, Kept, Plan, Reading, OVER_BUDGET};
use crate::finder::Folder;
use crate::model::Loss;
use crate::status_colors::{self, Status};

/// The title of the plugin's option `content` (`autodesk-import/plugin.json`; a test of the
/// plugin crate keeps the two equal): an assembly's parts follow it, and the report names it.
pub const CONTENT_OPTION_TITLE: &str = "Feature history";

/// What SolidCraft takes of a loss report (WORKING-NOTES "Limits when reading"): at most
/// 4096 items and 1 MiB in all; a message of 1024, a subject of 256, a title of 120 and a
/// code of 128 characters.
pub const MAX_ITEMS: usize = 4000;
pub const MAX_REPORT_BYTES: usize = 1_000_000;
pub const MAX_MESSAGE: usize = 1024;
pub const MAX_SUBJECT: usize = 256;
pub const MAX_TITLE: usize = 120;
pub const MAX_CODE: usize = 128;
pub const MAX_SUMMARY: usize = 240;

/// Text the host accepts in a report: printable, at most `max` characters and bytes.
pub fn plain(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.len() <= max {
        return clean;
    }
    let mut cut = String::new();
    for c in clean.chars() {
        if cut.len() + c.len_utf8() + '…'.len_utf8() > max {
            break;
        }
        cut.push(c);
    }
    cut.push('…');
    cut
}

/// A loss as an item of the report.
pub fn item(l: &Loss) -> Value {
    json!({
        "severity": l.severity,
        "title": plain(l.title(), MAX_TITLE),
        "subject": plain(&l.subject, MAX_SUBJECT),
        "message": plain(&l.message, MAX_MESSAGE),
        "code": plain(l.code, MAX_CODE),
    })
}

/// The report `summary`, `items` (of `losses`, in their order) and `details` within the
/// host's limits: items beyond [`MAX_ITEMS`] are counted in a last item (`report-cut`), and
/// when the whole is larger than [`MAX_REPORT_BYTES`] the lists in `details` go first
/// (`details.cut` names them), then items from the end.
pub fn report(summary: &str, losses: &[&Loss], details: Value) -> Value {
    let cut_item = |left: usize| {
        json!({ "severity": "info", "title": "More items than the report holds", "subject": "",
                "message": format!("{left} more items are not listed"), "code": "report-cut" })
    };
    let mut items: Vec<Value> = losses.iter().take(MAX_ITEMS).map(|l| item(l)).collect();
    if losses.len() > MAX_ITEMS {
        items.push(cut_item(losses.len() - MAX_ITEMS));
    }
    let mut out =
        json!({ "summary": plain(summary, MAX_SUMMARY), "items": items, "details": details });
    let size = |v: &Value| serde_json::to_vec(v).map_or(usize::MAX, |b| b.len());
    if size(&out) <= MAX_REPORT_BYTES {
        return out;
    }
    // the lists of the details first: they repeat what the items say
    let lists: Vec<String> = out["details"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| v.is_array())
        .map(|(k, _)| k.clone())
        .collect();
    for key in &lists {
        out["details"][key] = Value::Null;
    }
    out["details"]["cut"] = json!(lists);
    let mut total = size(&out);
    if total > MAX_REPORT_BYTES {
        let mut items = out["items"]
            .as_array_mut()
            .map(std::mem::take)
            .unwrap_or_default();
        let mut gone = losses.len().saturating_sub(MAX_ITEMS);
        if losses.len() > MAX_ITEMS {
            total -= items.pop().map_or(0, |i| size(&i) + 1);
        }
        // room for the last item that counts them
        let room = MAX_REPORT_BYTES.saturating_sub(300);
        while total > room {
            let Some(last) = items.pop() else { break };
            total -= size(&last) + 1;
            gone += 1;
        }
        items.push(cut_item(gone));
        out["items"] = Value::Array(items);
    }
    out
}

/// What the plugin hands the user for an assembly.
pub struct Imported {
    /// The design (`checked.written.json`) and what the check in SolidCraft found.
    pub checked: Checked,
    /// The loss report, within the host's limits.
    pub report: Value,
    /// Every loss item, in the report's order (the report may hold fewer).
    pub losses: Vec<Loss>,
    /// Per part read or left out: `name`, `file`, and `solids` with `tolerance_mm`, or
    /// `blocked` (why its solid cannot be carried over), or `left_out` (code and words).
    pub parts: Vec<Value>,
    /// The release that saved the assembly.
    pub year: u32,
    /// In a word: `assembly` (opened by SolidCraft), `assembly unchecked`, `nothing placed`.
    pub gives: &'static str,
    /// The stored solids of the parts that come in with their history (the file name as in
    /// `Written::step_files`, the STEP text): not in the design, kept for what checks it.
    pub solids: Vec<(String, String)>,
    /// How each part's component came in (`status_colors`): written into the design only by
    /// [`color_by_status`].
    pub looks: Vec<(u64, Status)>,
}

/// The status of each part's component in `written`, in the document's order: a history of
/// `history_parts` is verified, or differs where it is kept on request; a component with an
/// import feature (a part as its solid, a changed solid, the weld beads) is its exact solid.
pub(crate) fn looks(written: &assembly_design::Written, plan: &Plan) -> Vec<(u64, Status)> {
    let features = written.json["features"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut looks: Vec<(u64, Status)> = Vec::new();
    let mut at = 0;
    for &(i, n) in &written.history_parts {
        let component = features.get(at).and_then(|f| f["component"].as_u64());
        at += n;
        let status = match plan.parts.get(i).map(|p| &p.kept) {
            Some(Kept::History { although: None, .. }) => Status::Verified,
            Some(Kept::History {
                although: Some(_), ..
            }) => Status::Differs,
            _ => continue,
        };
        if let Some(c) = component.filter(|c| looks.iter().all(|(l, _)| l != c)) {
            looks.push((c, status));
        }
    }
    for f in features.iter().filter(|f| f["type"] == "import") {
        if let Some(c) = f["component"]
            .as_u64()
            .filter(|c| looks.iter().all(|(l, _)| l != c))
        {
            looks.push((c, Status::ExactSolid));
        }
    }
    looks
}

/// The import option `status_colors`: each part's component coloured by how it came in, and
/// the legend as the report's second item.
pub fn color_by_status(imported: &mut Imported) {
    status_colors::apply(&mut imported.checked.written.json, &imported.looks);
    let top = imported.checked.written.json["name"]
        .as_str()
        .unwrap_or("")
        .to_string();
    crate::appearance::replaced_by_status(&mut imported.losses);
    let at = imported.losses.len().min(1);
    imported
        .losses
        .insert(at, status_colors::item(&imported.looks, &top, true));
    let summary = imported.report["summary"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let details = imported.report["details"].take();
    imported.report = report(
        &summary,
        &imported.losses.iter().collect::<Vec<_>>(),
        details,
    );
}

/// Imports the assembly at `assembly` in `folder` (the plugin's reach; `wider`: what else is
/// on disk, on the command line) as the plugin does: reads within `reading.limits`, writes
/// the design, checks it with `host` within `budget` (`host` none: not asked, for
/// `why_no_host`). `said_after_reading` gives what the caller has to say once the files are
/// read (files its host could not give). `Err` only when the opened file itself is no
/// assembly that reads.
#[allow(clippy::too_many_arguments)]
pub fn import(
    assembly: &[String],
    folder: &dyn Folder,
    wider: Option<&dyn Folder>,
    reading: &mut Reading,
    host: Option<&mut dyn Host>,
    why_no_host: &str,
    budget: &Budget,
    said_after_reading: &mut dyn FnMut() -> Vec<Loss>,
) -> Result<Imported, String> {
    let (found, plan) = assembly_design::read(assembly, folder, wider, reading);
    let year = match found.assemblies.first().map(|a| &a.document) {
        Some(Ok(document)) => document.year,
        Some(Err(why)) => return Err(why.clone()),
        None => return Err("the file cannot be read".into()),
    };
    drop(found);
    let said = said_after_reading();
    Ok(hand_over(plan, year, said, host, why_no_host, budget))
}

/// The facts of each part of `plan` for a report: `name`, `file`, and `solids` with
/// `tolerance_mm` (with `approximated_mm3` and `gap_mm`: `oracle::Tolerance`), or `blocked`, or `left_out` (`code`, `why`).
pub fn part_facts(plan: &Plan) -> Vec<Value> {
    plan.parts
        .iter()
        .map(|p| {
            let mut v = json!({ "name": p.name, "file": p.file, "bytes": p.bytes, "work": p.work, "solid_bytes": p.solid, "grid_bytes": p.grids,
                "step_bytes": p.step });
            match (&p.left_out, &p.body) {
                (Some(l), _) => v["left_out"] = json!({ "code": l.code, "why": l.message }),
                (None, Ok(b)) => {
                    v["solids"] = json!(b.solids);
                    v["tolerance_mm"] = json!(b.tolerance.mm);
                    v["approximated_mm3"] = json!(b.tolerance.approximated_mm3);
                    v["gap_mm"] = json!(b.tolerance.gap_mm);
                }
                (None, Err(why)) => v["blocked"] = json!(why),
            }
            match (&p.kept, &p.history) {
                (Kept::History { reason, although }, Some(h)) => {
                    v["history"] = json!({ "reason": reason, "although": although, "features": h.features.len(), "parameters": h.params.len(), "prefix": h.prefix,
                        "bytes": h.bytes, "estimated_ms": h.ms.round(), "bodies": h.built.as_ref().map(Vec::len), "items": h.losses.len(), "edge_gap_mm": h.edge_gap });
                }
                (Kept::Solid { code, why }, _) => v["no_history"] = json!({ "code": code, "why": why }),
                _ => {}
            }
            v
        })
        .collect()
}

/// The second half of [`import`], for a plan that is read (or written by hand, for tests):
/// the design checked with `host` and the report. `year`: the release that saved the
/// assembly; `said`: more loss items.
pub fn hand_over(
    mut plan: Plan,
    year: u32,
    said: Vec<Loss>,
    host: Option<&mut dyn Host>,
    why_no_host: &str,
    budget: &Budget,
) -> Imported {
    let mut checked = assembly_check::check(
        &mut plan,
        host,
        why_no_host,
        budget,
        assembly_check::Constraints::ByHand,
    );
    // (the features of the histories are in the design: counted before they are given back)
    let history_features: Vec<usize> = checked.written.history_parts.iter().map(|h| h.1).collect();
    let mut parts = part_facts(&plan);
    for (&(i, _), n) in checked.written.history_parts.iter().zip(history_features) {
        parts[i]["history"]["features"] = json!(n);
    }
    let costs = plan.costs.take();
    let (content, checks_ms) = (plan.content, plan.checks_ms);
    let solids: Vec<(String, String)> = checked
        .written
        .history_parts
        .iter()
        .filter_map(|&(i, _)| {
            Some((
                checked.written.step_files.get(i)?.clone()?,
                std::mem::take(&mut plan.parts[i].body.as_mut().ok()?.step),
            ))
        })
        .collect();
    let looks = looks(&checked.written, &plan);
    drop(plan);
    let totals = checked.written.totals.clone();
    let top = checked.written.json["name"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let n = |key: &str| totals[key].as_u64().unwrap_or(0);
    let refused = checked.refused.len();
    let over_budget = n("parts_over_budget");
    // the first item: what is given, and whether SolidCraft has opened it
    let named_below = |count: usize| {
        format!(
            "{count} part{} whose solid SolidCraft does not import {} left out (named below)",
            if count == 1 { "" } else { "s" },
            if count == 1 { "is" } else { "are" }
        )
    };
    let (gives, words, first) = match &checked.outcome {
        Outcome::Opened => (
            "assembly",
            "opened by SolidCraft before it was handed over".to_string(),
            Loss {
                severity: "info",
                subject: top.clone(),
                message: format!(
                    "SolidCraft opened the design before it was handed over and the solid of every part in it came in ({} bodies placed){}{}",
                    checked.bodies.map_or_else(|| n("bodies_placed").to_string(), |b| b.to_string()),
                    match n("parts_with_history") {
                        0 => String::new(),
                        _ if content == Content::History => String::new(),
                        1 => "; the part with its feature history builds the same bodies there as alone".to_string(),
                        h => format!("; the {h} parts with their feature history build the same bodies there as alone"),
                    },
                    if refused > 0 { format!("; {}", named_below(refused)) } else { String::new() }
                ),
                code: "assembly-checked",
            },
        ),
        Outcome::LeftOutUnopened(why) => (
            "assembly unchecked",
            "the design without the parts SolidCraft refuses was not opened again".to_string(),
            Loss {
                severity: "degraded",
                subject: top.clone(),
                message: format!(
                    "{}. The design without {} was not opened in SolidCraft again before it was handed over: {why}",
                    named_below(refused),
                    if refused == 1 { "it" } else { "them" }
                ),
                code: "assembly-unchecked",
            },
        ),
        Outcome::NothingPlaced => (
            "nothing placed",
            "no part is placed".to_string(),
            Loss {
                severity: "degraded",
                subject: top.clone(),
                message: match n("occurrences") {
                    0 => "The assembly has no occurrences: the design is empty".to_string(),
                    all => format!("None of the assembly's {all} occurrences could be placed (the items below say why): the design holds no body"),
                },
                code: "assembly-empty",
            },
        ),
        Outcome::Unchecked(why) => (
            "assembly unchecked",
            "not opened in SolidCraft before it was handed over".to_string(),
            Loss {
                severity: "degraded",
                subject: top.clone(),
                message: format!(
                    "The design was not opened in SolidCraft before it was handed over: {why}. It holds every part that could be read; when SolidCraft does not import the solid of one of them, that part's import shows as a failed feature and its occurrences are empty"
                ),
                code: "assembly-unchecked",
            },
        ),
    };
    let mut losses = vec![first];
    if !checked.as_surfaces.is_empty() {
        let all = &checked.as_surfaces;
        let names: Vec<&str> = all.iter().take(5).map(|(name, _)| name.as_str()).collect();
        let more = if all.len() > 5 {
            format!(", and {} more", all.len() - 5)
        } else {
            String::new()
        };
        losses.push(Loss {
            severity: "info",
            subject: all[0].0.clone(),
            message: format!(
                "SolidCraft brings the stored solid of {} in as surfaces, not as a closed solid: {}{more} (the first: {}). They are placed as they are; such a body has no volume",
                if all.len() == 1 { "1 part".to_string() } else { format!("{} parts", all.len()) },
                names.join(", "),
                all[0].1
            ),
            code: "part-as-surfaces",
        });
    }
    losses.append(&mut checked.written.losses);
    losses.extend(said);
    let left: u64 = totals["left_out"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(code, _)| code.as_str() != "occurrence-suppressed")
        .filter_map(|(_, v)| v.as_u64())
        .sum();
    let with_history = n("parts_with_history");
    let how = match (content, with_history) {
        (Content::Solids, _) => format!("{} parts as their exact solids", n("parts")),
        (_, h) => format!(
            "{h} parts with their feature history, {} as exact solids",
            n("parts") - h
        ),
    };
    let mut summary = format!(
        "Inventor {year} assembly: {} of {} occurrences placed, {how}; {words}",
        n("placed"),
        n("occurrences")
    );
    if left > 0 {
        summary += &format!("; {left} occurrences left out");
    }
    if over_budget > 0 {
        summary += &format!("; {over_budget} parts left out for the plugin's limits");
    }
    let details = json!({
        "release": { "year": year },
        "design": match content {
            Content::Solids => "assembly, each part as its exact solid",
            Content::Checked => "assembly, each part with its feature history when it gives the stored solid, else as its exact solid",
            Content::History => "assembly, each part with its feature history when it could be read and checked, else as its exact solid",
        },
        "content": match content {
            Content::Solids => "exact",
            Content::Checked => "checked",
            Content::History => "history",
        },
        "totals": totals,
        "budget": costs,
        "check": {
            "outcome": match &checked.outcome {
                Outcome::Opened => "opened",
                Outcome::LeftOutUnopened(_) => "parts left out, not opened again",
                Outcome::NothingPlaced => "nothing placed",
                Outcome::Unchecked(_) => "not opened",
            },
            "why": match &checked.outcome {
                Outcome::LeftOutUnopened(why) | Outcome::Unchecked(why) => json!(plain(why, 500)),
                _ => Value::Null,
            },
            "designs_opened": checked.opened,
            "joints_proof_opened": checked.proof_opened,
            "estimated_ms": checked.estimated_ms.round(),
            "history_checks_ms": checks_ms.round(),
            "history_rounds": checked.history_rounds,
            "history_proofs": checked.history_proofs,
            "bodies": checked.bodies,
            "refused": checked.refused.iter().map(|r| json!({ "name": plain(&r.name, 200), "reason": plain(&r.reason, 500) })).collect::<Vec<_>>(),
            "as_surfaces": checked.as_surfaces.iter().map(|(name, _)| plain(name, 200)).collect::<Vec<_>>(),
        },
        "parts": parts.iter().map(|p| {
            let status = match (p.get("left_out"), p.get("blocked")) {
                (Some(l), _) => l["code"].as_str().unwrap_or(OVER_BUDGET).to_string(),
                (None, Some(_)) => "no solid".to_string(),
                _ if p.get("history").is_some() => "history".to_string(),
                _ => "exact solid".to_string(),
            };
            let mut part = json!({ "name": plain(p["name"].as_str().unwrap_or(""), 200), "file": plain(p["file"].as_str().unwrap_or(""), 300), "status": status });
            if let Some(code) = p.pointer("/no_history/code") {
                part["no_history"] = code.clone();
            }
            part
        }).collect::<Vec<_>>(),
    });
    let report = report(&summary, &losses.iter().collect::<Vec<_>>(), details);
    Imported {
        checked,
        report,
        losses,
        parts,
        year,
        gives,
        solids,
        looks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loss(n: usize, message: String) -> Loss {
        Loss {
            severity: "dropped",
            subject: format!("part {n}"),
            message,
            code: "part-not-found",
        }
    }

    fn within(report: &Value) {
        let items = report["items"].as_array().unwrap();
        assert!(items.len() <= 4096);
        assert!(serde_json::to_vec(report).unwrap().len() <= 1 << 20);
        for i in items {
            let len = |key: &str| i[key].as_str().unwrap().chars().count();
            assert!(
                len("message") <= MAX_MESSAGE
                    && len("subject") <= MAX_SUBJECT
                    && len("title") <= MAX_TITLE
                    && len("code") <= MAX_CODE,
                "{i}"
            );
        }
        assert!(report["summary"].as_str().unwrap().chars().count() <= MAX_SUMMARY);
    }

    #[test]
    fn a_small_report_is_kept_whole() {
        let losses: Vec<Loss> = (0..3).map(|n| loss(n, "not found".into())).collect();
        let r = report(
            "three",
            &losses.iter().collect::<Vec<_>>(),
            json!({ "parts": [1, 2, 3], "totals": { "placed": 3 } }),
        );
        within(&r);
        assert_eq!(r["items"].as_array().unwrap().len(), 3);
        assert_eq!(r["details"]["parts"], json!([1, 2, 3]));
        assert_eq!(r["items"][0]["title"], "File not found");
    }

    #[test]
    fn texts_are_cut_to_what_the_host_takes() {
        let long = loss(0, "ä".repeat(3000));
        let mut odd = loss(1, "a\tb\nc".into());
        odd.subject = "s".repeat(400);
        let r = report(&"x".repeat(500), &[&long, &odd], json!({}));
        within(&r);
        // bytes as well as characters: a message of two-byte letters is cut to 1024 bytes
        assert!(r["items"][0]["message"].as_str().unwrap().len() <= MAX_MESSAGE);
        assert!(r["items"][0]["message"].as_str().unwrap().ends_with('…'));
        assert_eq!(r["items"][1]["message"], "a b c");
    }

    #[test]
    fn more_items_than_the_host_takes_are_counted() {
        let losses: Vec<Loss> = (0..5000).map(|n| loss(n, "not found".into())).collect();
        let r = report("many", &losses.iter().collect::<Vec<_>>(), json!({}));
        within(&r);
        let items = r["items"].as_array().unwrap();
        assert_eq!(items.len(), MAX_ITEMS + 1);
        assert_eq!(
            (&items[MAX_ITEMS]["code"], &items[MAX_ITEMS]["message"]),
            (
                &json!("report-cut"),
                &json!("1000 more items are not listed")
            )
        );
    }

    #[test]
    fn a_report_over_a_megabyte_loses_its_lists_then_its_last_items() {
        // 3000 items of about 1.1 KB and a long list in the details: about 3.5 MB
        let losses: Vec<Loss> = (0..3000).map(|n| loss(n, "m".repeat(1000))).collect();
        let parts: Vec<Value> = (0..3000)
            .map(|n| json!({ "name": format!("part {n}"), "file": "f".repeat(80) }))
            .collect();
        let r = report(
            "large",
            &losses.iter().collect::<Vec<_>>(),
            json!({ "parts": parts, "totals": { "placed": 1 } }),
        );
        within(&r);
        assert!(serde_json::to_vec(&r).unwrap().len() <= MAX_REPORT_BYTES);
        assert_eq!(r["details"]["cut"], json!(["parts"]));
        assert_eq!(r["details"]["totals"]["placed"], 1);
        let items = r["items"].as_array().unwrap();
        let last = items.last().unwrap();
        assert_eq!(last["code"], "report-cut");
        let kept = items.len() - 1;
        assert!(kept > 700 && kept < 3000, "{kept}");
        assert_eq!(
            last["message"],
            format!("{} more items are not listed", 3000 - kept)
        );
        // the first items stay: they say what is given
        assert_eq!(items[0]["subject"], "part 0");
    }
}

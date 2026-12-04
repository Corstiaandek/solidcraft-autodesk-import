//! The plugin opens an assembly (`.iam`; docs/inventor/MAPPING.md "Assemblies: the plugin"): the
//! files it refers to are read through the host's `source` interface (below the opened file's
//! folder only, with the `input_folder` permission), each part comes in as its stored solid,
//! or with its feature history when the option `content` asks for it and the history holds
//! (`inventor_core::assembly_history`), and the design is opened once in the host (`evaluate`) before it is handed over, so that a
//! part whose solid SolidCraft does not import is left out and named instead of standing in
//! the design as a failed feature. The work is `inventor_core::assembly_import`, shared with
//! `autodesk2sc X.iam --as-plugin`; this file gives it the host.

use std::io::Write;

use inventor_core::assembly_check::{self, Budget};
use inventor_core::assembly_design::{Content, Reading};
use inventor_core::finder::{HostFiles, HostSource, PluginReach};
use inventor_core::model::Loss;
use inventor_core::{assembly_history, assembly_import, budget, iprops};
use serde_json::{json, Value};

use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::{control, design, evaluate, log, source};
use crate::exports::craft::plugin::importer::FileInfo;
use crate::{refuse, run, CHUNK};

/// Whether the file SolidCraft hands over is an assembly, by its name.
pub fn is_assembly(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("iam"))
}

/// The host's `source` interface. `inventor_core::finder::HostSource` asks it only what it
/// answers without ending the import (WORKING-NOTES "Assemblies").
struct Files;

impl HostFiles for Files {
    fn resolve(&self, path: &str) -> Result<Option<String>, String> {
        source::resolve(path).map_err(|e| format!("{e:?}"))
    }

    fn size(&self, path: &str) -> Result<Option<u64>, String> {
        source::size(path).map_err(|e| format!("{e:?}"))
    }

    fn read(&self, path: &str, offset: u64, len: u32) -> Result<Vec<u8>, String> {
        if control::cancelled() {
            return Err("the import was cancelled".into());
        }
        source::read(path, offset, len).map_err(|e| format!("{e:?}"))
    }
}

/// Hands what is written to the host in pieces of at most 1 MiB: a design is never held as
/// bytes beside its document.
pub(crate) struct Pieces<F: FnMut(&[u8]) -> Result<(), String>> {
    piece: Vec<u8>,
    give: F,
    bytes: usize,
}

impl<F: FnMut(&[u8]) -> Result<(), String>> Pieces<F> {
    pub(crate) fn new(give: F) -> Self {
        Pieces {
            piece: Vec::with_capacity(CHUNK),
            give,
            bytes: 0,
        }
    }

    fn pass(&mut self) -> std::io::Result<()> {
        if !self.piece.is_empty() {
            (self.give)(&self.piece).map_err(std::io::Error::other)?;
            self.bytes += self.piece.len();
            self.piece.clear();
        }
        Ok(())
    }

    /// Writes `document` through; the bytes handed over.
    pub(crate) fn document(mut self, document: &Value) -> Result<usize, String> {
        serde_json::to_writer(&mut self, document).map_err(|e| e.to_string())?;
        self.end()
    }

    /// Hands the last piece over; the bytes handed over in all.
    pub(crate) fn end(mut self) -> Result<usize, String> {
        self.pass().map_err(|e| e.to_string())?;
        Ok(self.bytes)
    }
}

impl<F: FnMut(&[u8]) -> Result<(), String>> Write for Pieces<F> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let mut rest = data;
        while !rest.is_empty() {
            let room = CHUNK - self.piece.len();
            let (now, later) = rest.split_at(room.min(rest.len()));
            self.piece.extend_from_slice(now);
            rest = later;
            if self.piece.len() == CHUNK {
                self.pass()?;
            }
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The host's `evaluate` interface as the check's host: the design is staged and opened
/// once, its features and the number of its bodies are asked, nothing is measured.
struct Evaluate;

impl assembly_check::Host for Evaluate {
    fn open(&mut self, design: &Value) -> Result<Value, String> {
        evaluate::reset();
        Pieces::new(|piece| evaluate::stage(piece).map_err(|e| format!("{e:?}")))
            .document(design)?;
        let mut features = run("document.inspect", r#"{"bodies":false}"#)?;
        let bodies = run("inspect.measure", r#"{"names_only":true}"#)?;
        Ok(json!({ "timeline": features["timeline"].take(), "body_count": bodies["body_count"] }))
    }

    /// The stand-in design of the joints: a staged design's joints are solved once its
    /// timeline is rolled to the end, not when it is opened (WORKING-NOTES).
    fn settle(&mut self, design: &Value) -> Result<Value, String> {
        evaluate::reset();
        Pieces::new(|piece| evaluate::stage(piece).map_err(|e| format!("{e:?}")))
            .document(design)?;
        run("timeline.roll_to", "{}")?;
        let mut measured = run("inspect.measure", "{}")?;
        let bodies: Vec<Value> = measured["bodies"].as_array_mut().into_iter().flatten().map(|b| json!({ "name": b["name"].take(), "center_of_mass": b["center_of_mass"].take() })).collect();
        Ok(json!({ "bodies": bodies }))
    }

    /// The bodies the parts' histories build: the import features after them rolled back.
    fn history_bodies(&mut self, last: u64) -> Result<Value, String> {
        run("timeline.roll_to", &json!({ "feature": last }).to_string())?;
        let measured = run("inspect.measure", "{}");
        run("timeline.roll_to", "{}")?;
        measured
    }

    fn cancelled(&mut self) -> bool {
        control::cancelled()
    }
}

/// The host's `evaluate` interface for the check of one part's history alone, as for a part
/// that is opened alone.
struct Parts;

impl assembly_history::Hosts for Parts {
    fn with(&mut self, name: &str, check: &mut dyn FnMut(&mut dyn inventor_core::selfcheck::Host)) {
        evaluate::reset();
        check(&mut crate::Evaluate {
            exact: None,
            name,
            rolled: false,
        });
    }

    fn cancelled(&mut self) -> bool {
        control::cancelled()
    }
}

/// For measuring only (feature `probe`, never in the released plugin): each part's solid
/// staged alone, one design per part, in place of the whole design once.
#[cfg(feature = "probe")]
struct EachPart;

#[cfg(feature = "probe")]
impl assembly_check::Host for EachPart {
    fn open(&mut self, design: &Value) -> Result<Value, String> {
        let mut timeline = Vec::new();
        for feature in design["features"].as_array().into_iter().flatten() {
            evaluate::reset();
            let alone = inventor_core::document::body_only(
                feature["step"].as_str().unwrap_or(""),
                feature["name"].as_str().unwrap_or(""),
            );
            Pieces::new(|piece| evaluate::stage(piece).map_err(|e| format!("{e:?}")))
                .document(&alone)?;
            let features = run("document.inspect", r#"{"bodies":false}"#)?;
            let mut first = features["timeline"][0].clone();
            first["id"] = feature["id"].clone();
            timeline.push(first);
        }
        Ok(json!({ "timeline": timeline }))
    }
}

/// The allocator's counts at each part (feature `probe-alloc`): `[part done, memory MiB,
/// live MiB, peak MiB since the part before]`; the last row's peak covers the design.
#[cfg(all(feature = "probe", target_arch = "wasm32"))]
#[allow(unused_variables)]
fn counted_facts(counted: &std::cell::RefCell<Vec<[f64; 4]>>) -> Value {
    #[cfg(feature = "probe-alloc")]
    {
        let mut rows = counted.borrow().clone();
        rows.push(crate::counting::take(
            1_000_000,
            core::arch::wasm32::memory_size(0) as f64 / 16.0,
        ));
        return json!(rows);
    }
    #[allow(unreachable_code)]
    Value::Null
}

/// The plugin's memory now, bytes: its linear memory never shrinks, so this is its
/// highest so far.
pub(crate) fn memory_now() -> f64 {
    #[cfg(target_arch = "wasm32")]
    return core::arch::wasm32::memory_size(0) as f64 * 65536.0;
    #[cfg(not(target_arch = "wasm32"))]
    return 0.0;
}

/// Imports the assembly `file` (the file SolidCraft opened): the design goes to the host,
/// the loss report is returned. `properties`: what the user chose for the iProperties, with
/// the mapping file beside the assembly, which holds for every part of it.
/// `content`: what the parts come in as (the option `content`; `said`: its title and the
/// choice's, for the report when the parts are their solids on request).
pub fn import(
    file: &FileInfo,
    properties: iprops::Options,
    _options: &Value,
    content: Content,
    said: &str,
) -> Result<String, PluginError> {
    let reach = PluginReach {
        source: HostSource::new(Files, &file.name, file.size),
        top: Vec::new(),
    };
    let at = vec![file.name.clone()];
    #[cfg(all(feature = "probe", target_arch = "wasm32"))]
    let grew: std::cell::RefCell<Vec<(usize, f64)>> = Default::default();
    #[cfg(all(feature = "probe", target_arch = "wasm32"))]
    let counted: std::cell::RefCell<Vec<[f64; 4]>> = Default::default();
    let (mut seen, mut second) = (0usize, false);
    let mut progress = |done: usize, of: usize| {
        // where the memory grows: before which part it was how large
        #[cfg(all(feature = "probe", target_arch = "wasm32"))]
        {
            let now = core::arch::wasm32::memory_size(0) as f64 / 16.0;
            if grew.borrow().last().is_none_or(|l| l.1 != now) {
                grew.borrow_mut().push((done, now));
            }
            #[cfg(feature = "probe-alloc")]
            counted.borrow_mut().push(crate::counting::take(done, now));
        }
        // (the parts are gone through a second time when their histories are read)
        second = second || (done == 0 && seen > 0);
        seen += 1;
        let (from, share, what) = match (second, content) {
            (true, _) => (0.45, 0.4, "Checking the parts' feature histories"),
            (false, Content::Solids) => (0.05, 0.6, "Reading the parts"),
            (false, _) => (0.05, 0.4, "Reading the parts"),
        };
        control::progress(from + share * done as f32 / of.max(1) as f32, what);
        !control::cancelled()
    };
    #[allow(unused_mut)]
    let mut parts = Parts;
    let mut reading = Reading {
        properties,
        limits: Some(budget::Limits::PLUGIN),
        progress: &mut progress,
        memory: Some(memory_now),
        constraints: assembly_check::Constraints::ByHand,
        content,
        solids_why: said.to_string(),
        hosts: Some(&mut parts),
        ms: Budget::PLUGIN.ms,
    };
    #[cfg(feature = "probe")]
    if _options["probe_budget"] == "off" {
        reading.limits = None;
    }
    // other limits than the released ones (the copy of the manifest must ask for the same)
    #[cfg(feature = "probe")]
    if let (Some(fuel), Some(mib)) = (
        _options["probe_fuel"]
            .as_str()
            .and_then(|f| f.parse::<f64>().ok()),
        _options["probe_memory_mib"]
            .as_str()
            .and_then(|m| m.parse::<f64>().ok()),
    ) {
        reading.limits = Some(budget::Limits {
            fuel,
            memory: mib * 1048576.0,
            ..budget::Limits::PLUGIN
        });
    }
    // files the host did not give although it named them
    let mut said = || {
        #[cfg(all(feature = "probe", target_arch = "wasm32"))]
        grew.borrow_mut()
            .push((999_999, core::arch::wasm32::memory_size(0) as f64 / 16.0));
        #[cfg(all(feature = "probe-alloc", target_arch = "wasm32"))]
        counted.borrow_mut().push(crate::counting::take(
            999_999,
            core::arch::wasm32::memory_size(0) as f64 / 16.0,
        ));
        let trouble = reach.source.trouble();
        let item = |all: &[String]| {
            Loss {
            severity: "degraded",
            subject: "files".into(),
            message: format!("SolidCraft did not give the plugin {} file(s) it asked for; their parts are left out: {}", all.len(), all.join("; ")),
            code: "files-unread",
        }
        };
        Some(trouble)
            .filter(|t| !t.is_empty())
            .map(|t| item(&t))
            .into_iter()
            .collect()
    };
    control::progress(0.02, "Reading the assembly");
    let mut whole = Evaluate;
    #[allow(unused_mut)]
    let mut host: Option<&mut dyn assembly_check::Host> = Some(&mut whole);
    #[cfg(feature = "probe")]
    let mut each = EachPart;
    #[cfg(feature = "probe")]
    match _options["probe_check"].as_str() {
        Some("none") => host = None,
        Some("each") => host = Some(&mut each),
        _ => {}
    }
    let mut imported = assembly_import::import(
        &at,
        &reach,
        None,
        &mut reading,
        host,
        "the check is switched off",
        &Budget::PLUGIN,
        &mut said,
    )
    .map_err(|why| {
        refuse(
            "file",
            format!(
                "{} cannot be read as an Inventor assembly ({why})",
                file.name
            ),
        )
    })?;
    evaluate::reset();
    if control::cancelled() {
        return Err(PluginError::Cancelled);
    }
    if crate::status_colors(_options)? {
        assembly_import::color_by_status(&mut imported);
    }
    // for measuring only: the plugin's own numbers without SolidCraft opening the design
    #[cfg(all(feature = "probe", target_arch = "wasm32"))]
    if _options["probe_stop"] == "on" {
        let facts = json!({ "memory_mib": core::arch::wasm32::memory_size(0) as f64 / 16.0, "grew": *grew.borrow(), "bytes_read": reach.source.bytes_read(),
            "design_step_bytes": imported.checked.written.step_bytes(), "budget": imported.report["details"]["budget"], "check": imported.report["details"]["check"]["outcome"], "why": imported.report["details"]["check"]["why"],
            "totals": imported.report["details"]["totals"], "summary": imported.report["summary"], "parts": imported.parts, "counted": counted_facts(&counted) });
        return Err(refuse("probe", format!("PROBE{facts}")));
    }
    control::progress(0.9, "Writing the design");
    let bytes = Pieces::new(|piece| design::write(piece).map_err(|e| format!("{e:?}")))
        .document(&imported.checked.written.json)
        .map_err(PluginError::Trap)?;
    if let Some(line) = autodesk_core::host_log::Logger::default().line(&format!(
        "Inventor {} assembly: {} bytes of design, {} bytes read, {} designs opened to check; {}",
        imported.year,
        bytes,
        reach.source.bytes_read(),
        imported.checked.opened,
        imported.report["summary"].as_str().unwrap_or("")
    )) {
        log::log(log::Level::Info, &line);
    }
    control::progress(1.0, "Done");
    #[cfg(all(feature = "probe", target_arch = "wasm32"))]
    let imported = {
        // the plugin's memory never shrinks: its size now is its peak
        let mut imported = imported;
        let end = json!({ "memory_mib": core::arch::wasm32::memory_size(0) as f64 / 16.0, "design_bytes": bytes, "bytes_read": reach.source.bytes_read(), "grew": *grew.borrow(),
            "parts": imported.parts, "counted": counted_facts(&counted), "budget": imported.report["details"]["budget"] });
        imported.report["details"]["probe"] = end;
        imported
    };
    Ok(imported.report.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_assembly_is_told_by_its_name() {
        assert!(is_assembly("Top.iam") && is_assembly("TOP.IAM") && is_assembly("a.b.Iam"));
        assert!(!is_assembly("part.ipt") && !is_assembly("iam") && !is_assembly("top.iam.bak"));
    }

    #[test]
    fn a_design_is_handed_over_in_pieces_of_a_mebibyte() {
        let text = "x".repeat(2 * CHUNK + 5000);
        let document = json!({ "features": [{ "step": text }] });
        let mut pieces: Vec<usize> = Vec::new();
        let mut all = Vec::new();
        let bytes = Pieces::new(|piece| {
            pieces.push(piece.len());
            all.extend_from_slice(piece);
            Ok(())
        })
        .document(&document)
        .unwrap();
        assert_eq!(pieces[..2], [CHUNK, CHUNK]);
        assert!(pieces.iter().all(|&p| p >= 1 && p <= CHUNK));
        assert_eq!(bytes, all.len());
        assert_eq!(serde_json::from_slice::<Value>(&all).unwrap(), document);
        // an error of the host ends it
        let refused = Pieces::new(|_| Err("limit-exceeded".into())).document(&document);
        assert!(refused.unwrap_err().contains("limit-exceeded"));
    }
}

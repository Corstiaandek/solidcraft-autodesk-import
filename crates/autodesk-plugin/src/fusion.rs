//! The plugin opens a Fusion file (`.f3d`, `.f3z`; docs/fusion/MAPPING.md "The plugin's
//! loop"): its exact solids, each confirmed by SolidCraft in the host (`evaluate`) before
//! the design is handed over, within the plugin's limits. The work is
//! `fusion_core::selfcheck`, shared with `autodesk2sc FILE.f3d --as-plugin`; this file gives
//! it the host. A `.f3z` holds its member designs itself, so nothing is read beside the file.

use std::io::Write;

use autodesk_core::budget::Limits;
use fusion_core::selfcheck::{self, Budget, Route};
use serde_json::{json, Value};

use crate::assembly::{memory_now, Pieces};
use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::{control, design, evaluate, log};
use crate::exports::craft::plugin::importer::FileInfo;
use crate::{read_file, refuse, run};

/// Memory the plugin needs beside the file's own bytes to read anything of it.
const BESIDE_THE_FILE: f64 = 16.0 * 1048576.0;

/// The host's `evaluate` interface as the check's host: the bodies' design is staged in
/// pieces and opened once, its features and its bodies are asked.
struct Evaluate;

impl selfcheck::Host for Evaluate {
    fn look(
        &mut self,
        design: &mut dyn FnMut(&mut dyn Write) -> std::io::Result<()>,
    ) -> Result<Value, String> {
        evaluate::reset();
        let mut pieces = Pieces::new(|piece| evaluate::stage(piece).map_err(|e| format!("{e:?}")));
        design(&mut pieces).map_err(|e| e.to_string())?;
        pieces.end()?;
        let mut features = run("document.inspect", r#"{"bodies":false,"sketches":false}"#)?;
        let mut measured = run("inspect.measure", "{}")?;
        Ok(json!({ "timeline": features["timeline"].take(), "bodies": measured["bodies"].take() }))
    }

    fn cancelled(&mut self) -> bool {
        control::cancelled()
    }
}

/// Why a file of `size` bytes is not read at all, when it alone leaves the plugin no
/// memory to work in.
fn too_large(name: &str, size: u64, limits: &Limits) -> Option<String> {
    (size as f64 + BESIDE_THE_FILE > limits.memory).then(|| {
        format!(
            "{name} is {:.0} MB: too large for the {:.0} MB of memory SolidCraft gives a plugin. The command line (autodesk2sc) has no such limit",
            size as f64 / 1e6,
            limits.memory / 1e6
        )
    })
}

/// Imports the Fusion file `file` (the file SolidCraft opened): the design goes to the
/// host, the loss report is returned. `colors`: the option `status_colors`.
pub fn import(file: &FileInfo, colors: bool) -> Result<String, PluginError> {
    let limits = Limits::PLUGIN;
    if let Some(why) = too_large(&file.name, file.size, &limits) {
        return Err(PluginError::Unsupported(why));
    }
    let data = read_file(file.size, "Reading the file")?;
    let name = match file.name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file.name.as_str(),
    };
    let mut progress = |done: f32, what: &str| {
        control::progress(done, what);
        !control::cancelled()
    };
    let mut host = Evaluate;
    let given = selfcheck::import(
        data,
        name,
        Route {
            limits: Some(limits),
            memory: Some(memory_now),
            host: Some(&mut host),
            off: "",
            check: Budget::PLUGIN,
            progress: &mut progress,
            colors,
        },
    )
    .map_err(|e| match e {
        fusion_core::Error::Unsupported(why) => PluginError::Unsupported(why),
        fusion_core::Error::Unreadable(why) => refuse(
            "file",
            format!("{} cannot be read as a Fusion design ({why})", file.name),
        ),
        fusion_core::Error::Cancelled => PluginError::Cancelled,
    })?;
    evaluate::reset();
    if control::cancelled() {
        return Err(PluginError::Cancelled);
    }
    let bytes = Pieces::new(|piece| design::write(piece).map_err(|e| format!("{e:?}")))
        .document(&given.json)
        .map_err(PluginError::Trap)?;
    drop(given.json);
    // the plugin's memory never shrinks: its size now is its highest
    let mut told = given.told;
    told["details"]["budget"]["memory_mib"] = json!((memory_now() / 1048576.0 * 10.0).round() / 10.0);
    told["details"]["design_bytes"] = json!(bytes);
    if let Some(line) = autodesk_core::host_log::Logger::default().line(&format!(
        "Fusion design: {bytes} bytes of design, {} designs staged to check; {}",
        given.checked.staged,
        told["summary"].as_str().unwrap_or("")
    )) {
        log::log(log::Level::Info, &line);
    }
    control::progress(1.0, "Done");
    Ok(told.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_leaves_no_memory_is_refused_with_the_numbers() {
        let limits = Limits::PLUGIN;
        assert!(too_large("a.f3d", 100 << 20, &limits).is_none());
        let why = too_large("big.f3z", 120 << 20, &limits).unwrap();
        assert_eq!(why, "big.f3z is 126 MB: too large for the 134 MB of memory SolidCraft gives a plugin. The command line (autodesk2sc) has no such limit");
    }
}

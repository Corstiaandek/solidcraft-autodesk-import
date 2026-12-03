//! `autodesk2sc ASSEMBLY.iam -o DIR`: the design of an assembly (docs/inventor/MAPPING.md "Assemblies: the
//! design"), with the files found in the project (`--root`), and `autodesk2sc PLAN.json --plan`, the
//! same design from a plan written by hand (tests).

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use inventor_core::assembly_check::{self, Outcome};
use inventor_core::assembly_design::{
    self, AsmDef, Body, Content, PartDef, Plan, PlanOcc, Reading, Target,
};
use inventor_core::occurrences::Placement;
use inventor_core::{assembly_history, assembly_import};
use serde_json::{json, Value};

use crate::{pretty, Args};

/// `solidcraft-cli` as the host of the assembly's check (`assembly_check::Host`): the plugin
/// stages the design through `evaluate` and asks `document.inspect` and `inspect.measure`
/// with names only; here `solidcraft-cli run` opens the same document and runs the same two
/// commands (`--allow-errors`: a design with a failed feature is answered, not refused),
/// through the answer cache.
struct CliHost<'a> {
    folder: &'a Path,
    /// The file the document is written to.
    input: &'a str,
    cache: Option<&'a Path>,
    /// The time spent asking, seconds.
    seconds: &'a std::cell::Cell<f64>,
    /// The check's commands for the design handed over (`--check-also`).
    also: Option<&'a Also>,
}

/// The commands tools/check_assembly.py runs on the design handed over (`--check-also FILE`:
/// `{"commands": [...], "build": ...}`, the last command `joint.list`). The opening that proves
/// the joints runs them in place of `joint.list` alone, as the check runs them (the same
/// commands, `solidcraft-cli run --results` without `--allow-errors`), and their replies go to
/// `NAME.check.json` with the hash of the document opened: the check takes them when its
/// document has that hash, its commands are these and its SolidCraft build is `build`.
pub struct Also {
    commands: Vec<Value>,
    build: Value,
    /// The SHA-256 of the commands and the build: part of the cache's key.
    hash: String,
}

impl Also {
    pub fn read(file: &Path) -> Result<Also, String> {
        let text = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let v: Value =
            serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        let commands = v["commands"].as_array().cloned().unwrap_or_default();
        if commands.last().map(|c| &c["command"]) != Some(&json!("joint.list")) {
            return Err(format!(
                "{}: the commands end with joint.list",
                file.display()
            ));
        }
        let hash = crate::sha256_hex(
            json!({ "commands": commands, "build": v["build"] })
                .to_string()
                .as_bytes(),
        );
        Ok(Also {
            commands,
            build: v["build"].clone(),
            hash,
        })
    }
}

/// The check's commands (`Also`) on the design `input` in `folder` as it is, as the check runs
/// them: `joint.list`'s conflicts (its reply is the last) and `check` (the `replies`, the
/// `seconds` they took, `opened`, the hash of the document, and `commands`, those run). When a
/// body name the check foresaw is not the design's, the check asks next with no body measured
/// (its first command and `joint.list`): so are they asked then. When they do not all answer,
/// `joint.list` alone as [`joints_once`] asks it. And whether the program ran to its end.
fn joints_with_check(
    folder: &Path,
    input: &str,
    commands: &[Value],
    opened: &str,
) -> (Value, bool) {
    let mut asked = check_once(folder, input, commands, opened);
    if let Err((why, true)) = &asked {
        if why.contains("unknown body name") && commands.len() > 2 {
            let fewer = [commands[0].clone(), commands[commands.len() - 1].clone()];
            let first = why.clone();
            asked = check_once(folder, input, &fewer, opened);
            if let Ok(answer) = &mut asked {
                // the check's own run of the first commands fails so too: it asks the next ones
                answer["check"]["failed"] = json!({ "commands": commands, "why": first });
            }
        }
    }
    match asked {
        Ok(answer) => (answer, true),
        // killed: no answer, nothing kept
        Err((why, false)) => (json!({ "error": why }), false),
        Err((why, true)) => {
            let (mut answer, ran) = joints_once(folder, input);
            answer["check_failed"] = json!(why);
            (answer, ran)
        }
    }
}

/// [`joints_with_check`] with `commands` once: the answer, or why not and whether the
/// program ran to its end.
fn check_once(
    folder: &Path,
    input: &str,
    commands: &[Value],
    opened: &str,
) -> Result<Value, (String, bool)> {
    let (script, out) = (
        format!("{input}.check.look.json"),
        format!("{input}.check.out.json"),
    );
    std::fs::write(
        folder.join(&script),
        Value::Array(commands.to_vec()).to_string(),
    )
    .map_err(|e| (format!("{script}: {e}"), true))?;
    let _ = std::fs::remove_file(folder.join(&out));
    let started = Instant::now();
    let run = Command::new(crate::CLI)
        .current_dir(folder)
        .args([
            "run",
            &script,
            "--in",
            input,
            "--results",
            "--json-out",
            &out,
            "--quiet",
        ])
        .output();
    let seconds = started.elapsed().as_secs_f64();
    let replies = std::fs::read(folder.join(&out))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let _ = std::fs::remove_file(folder.join(&script));
    let _ = std::fs::remove_file(folder.join(&out));
    let run = run.map_err(|e| (format!("{}: {e}", crate::CLI), true))?;
    match replies {
        Some(replies)
            if run.status.success()
                && replies.as_array().is_some_and(|a| {
                    a.len() == commands.len() && a[a.len() - 1]["conflicts"].is_array()
                }) =>
        {
            let conflicts = replies[commands.len() - 1]["conflicts"].clone();
            Ok(
                json!({ "conflicts": conflicts, "check": { "replies": replies, "seconds": (seconds * 100.0).round() / 100.0, "opened": opened, "commands": commands } }),
            )
        }
        _ => Err((
            crate::failure(&run.stderr, &run.stdout),
            run.status.code().is_some(),
        )),
    }
}

/// The two commands on the design `input` in `folder`, asked once: the timeline (`id`,
/// `name`, `error`, `warning`, `ms`) and the number of bodies, or why there is no answer;
/// and whether the program ran to its end. With `commands` (constraints to make,
/// `assembly_check::Host::open_with`) they run after the two, then `joint.list` and a save
/// of the document, whose joints are the answer's `constraints`; a command SolidCraft refuses
/// is the answer's `refused`, with the timeline of that opening. At
/// [`assembly_check::CHECKPOINT`] (between the opened assembly's constraints and those of
/// sub-assemblies) `joint.list` and a save run as well: when a command after it is refused,
/// the answer for the commands before it is the refusal's `partial`.
fn look_once(folder: &Path, input: &str, made: &[Value]) -> (Value, bool) {
    let (script, out, saved, saved_before) = (
        format!("{input}.look.json"),
        format!("{input}.look.out.json"),
        format!("{input}.joints.json"),
        format!("{input}.joints.before.json"),
    );
    // the commands to make, and how many come before the checkpoint
    let at = made
        .iter()
        .position(|c| c["command"] == assembly_check::CHECKPOINT);
    let made: Vec<Value> = made
        .iter()
        .filter(|c| c["command"] != assembly_check::CHECKPOINT)
        .cloned()
        .collect();
    let list = || json!({ "command": "joint.list", "params": { "quiet": true } });
    // the program runs in `folder`
    let save = |path: &str| json!({ "command": "file.save", "params": { "path": path, "format": "json", "cache": false } });
    let mut commands = vec![
        json!({ "command": "document.inspect", "params": { "bodies": false } }),
        json!({ "command": "inspect.measure", "params": { "names_only": true } }),
    ];
    if !made.is_empty() {
        match at {
            Some(k) => {
                commands.extend(made[..k].iter().cloned());
                commands.push(list());
                commands.push(save(&saved_before));
                commands.extend(made[k..].iter().cloned());
            }
            None => commands.extend(made.iter().cloned()),
        }
        commands.push(list());
        commands.push(save(&saved));
    }
    let want = commands.len();
    if let Err(e) = std::fs::write(folder.join(&script), Value::Array(commands).to_string()) {
        return (json!({ "error": format!("{script}: {e}") }), false);
    }
    let _ = std::fs::remove_file(folder.join(&out));
    let _ = std::fs::remove_file(folder.join(&saved));
    let _ = std::fs::remove_file(folder.join(&saved_before));
    let run = Command::new(crate::CLI)
        .current_dir(folder)
        .args([
            "run",
            &script,
            "--in",
            input,
            "--results",
            "--json-out",
            &out,
            "--quiet",
            "--allow-errors",
        ])
        .output();
    let replies = std::fs::read(folder.join(&out))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let joints_of = |file: &str| {
        std::fs::read(folder.join(file))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|mut d| d["assembly"]["joints"].take())
    };
    let joints = (!made.is_empty()).then(|| joints_of(&saved)).flatten();
    let joints_before = at.and_then(|_| joints_of(&saved_before));
    let _ = std::fs::remove_file(folder.join(&script));
    let _ = std::fs::remove_file(folder.join(&out));
    let _ = std::fs::remove_file(folder.join(&saved));
    let _ = std::fs::remove_file(folder.join(&saved_before));
    let run = match run {
        Ok(run) => run,
        Err(e) => return (json!({ "error": format!("{}: {e}", crate::CLI) }), false),
    };
    let ran = run.status.code().is_some();
    let slim = |timeline: &Value| -> Vec<Value> {
        timeline.as_array().into_iter().flatten().map(|f| json!({ "id": f["id"], "name": f["name"], "error": f["error"], "warning": f["warning"], "ms": f["ms"] })).collect()
    };
    let answers = |r: &[Value]| -> Vec<Value> {
        r.iter()
            .map(|r| json!({ "joint": r["joint"], "name": r["name"] }))
            .collect()
    };
    let Some(replies) = replies.as_ref().filter(|r| {
        r.as_array().is_some_and(|a| a.len() == want) && r[0].get("timeline").is_some()
    }) else {
        let said = crate::failure(&run.stderr, &run.stdout);
        // "error: step N (assembly.constraint.create): why": the script's command N − 1, the
        // command to make N − 3 (two more after the checkpoint)
        let step = said
            .strip_prefix("error: step ")
            .and_then(|rest| rest.split(' ').next())
            .and_then(|n| n.parse::<usize>().ok());
        let index = step
            .filter(|n| *n >= 3)
            .map(|n| n - 3)
            .and_then(|p| match at {
                Some(k) if p >= k + 2 => Some(p - 2),
                Some(k) if p >= k => None,
                _ => Some(p),
            });
        if let Some(i) = index.filter(|i| *i < made.len()) {
            // the features' times of that opening (the replies before the failed step): what
            // an opening of this design costs (assembly_check: the constraints of sub-assemblies)
            let mut reply = json!({ "refused": { "index": i, "why": said } });
            let results = replies.as_ref().and_then(|r| r["results"].as_array());
            if let Some(timeline) = results
                .and_then(|r| r.first())
                .and_then(|r| r.get("timeline"))
            {
                reply["timeline"] = Value::Array(slim(timeline));
            }
            if let (Some(k), Some(r)) = (at.filter(|k| i >= *k), results.filter(|r| r.len() >= 2)) {
                if let (Some(before), Some(listed)) = (
                    r.get(2..2 + k),
                    r.get(2 + k).filter(|l| l["conflicts"].is_array()),
                ) {
                    reply["body_count"] = r[1]["body_count"].clone();
                    reply["partial"] = json!({ "replies": answers(before), "conflicts": listed["conflicts"], "joints": joints_before.unwrap_or(Value::Null) });
                }
            }
            return (json!({ "reply": reply }), ran);
        }
        return (json!({ "error": said }), ran);
    };
    let timeline: Vec<Value> = slim(&replies[0]["timeline"]);
    let mut reply = json!({ "timeline": timeline, "body_count": replies[1]["body_count"] });
    if !made.is_empty() {
        let (n, a) = (
            made.len(),
            replies.as_array().map(Vec::as_slice).unwrap_or(&[]),
        );
        let (asked, last) = match at {
            Some(k) => ([&a[2..2 + k], &a[4 + k..4 + n]].concat(), 4 + n),
            None => (a[2..2 + n].to_vec(), 2 + n),
        };
        reply["constraints"] = json!({ "replies": answers(&asked), "conflicts": a[last]["conflicts"], "joints": joints.unwrap_or(Value::Null) });
    }
    (json!({ "reply": reply }), ran)
}

/// `joint.list` on the design `input` in `folder` as it is, its joints solved at open: the
/// conflicts, or why there is no answer; and whether the program ran to its end.
fn joints_once(folder: &Path, input: &str) -> (Value, bool) {
    let (script, out) = (
        format!("{input}.joints.look.json"),
        format!("{input}.joints.out.json"),
    );
    let commands = json!([{ "command": "joint.list", "params": { "quiet": true } }]);
    if let Err(e) = std::fs::write(folder.join(&script), commands.to_string()) {
        return (json!({ "error": format!("{script}: {e}") }), false);
    }
    let _ = std::fs::remove_file(folder.join(&out));
    let run = Command::new(crate::CLI)
        .current_dir(folder)
        .args([
            "run",
            &script,
            "--in",
            input,
            "--results",
            "--json-out",
            &out,
            "--quiet",
            "--allow-errors",
        ])
        .output();
    let replies = std::fs::read(folder.join(&out))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let _ = std::fs::remove_file(folder.join(&script));
    let _ = std::fs::remove_file(folder.join(&out));
    let run = match run {
        Ok(run) => run,
        Err(e) => return (json!({ "error": format!("{}: {e}", crate::CLI) }), false),
    };
    let ran = run.status.code().is_some();
    match replies.as_ref().and_then(|r| r[0]["conflicts"].as_array()) {
        Some(list) => (json!({ "conflicts": list }), ran),
        None => (
            json!({ "error": crate::failure(&run.stderr, &run.stdout) }),
            ran,
        ),
    }
}

/// The stand-in design of the plugin's joints in `folder` (`input`), as the plugin opens it:
/// its joints solved (`timeline.roll_to` to the end), then its bodies measured; or why there
/// is no answer; and whether the program ran to its end.
fn settle_once(folder: &Path, input: &str) -> (Value, bool) {
    let (script, out) = (
        format!("{input}.settle.json"),
        format!("{input}.settle.out.json"),
    );
    let commands = json!([{ "command": "timeline.roll_to", "params": {} }, { "command": "inspect.measure", "params": {} }]);
    if let Err(e) = std::fs::write(folder.join(&script), commands.to_string()) {
        return (json!({ "error": format!("{script}: {e}") }), false);
    }
    let _ = std::fs::remove_file(folder.join(&out));
    let run = Command::new(crate::CLI)
        .current_dir(folder)
        .args([
            "run",
            &script,
            "--in",
            input,
            "--results",
            "--json-out",
            &out,
            "--quiet",
            "--allow-errors",
        ])
        .output();
    let replies = std::fs::read(folder.join(&out))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let _ = std::fs::remove_file(folder.join(&script));
    let _ = std::fs::remove_file(folder.join(&out));
    let run = match run {
        Ok(run) => run,
        Err(e) => return (json!({ "error": format!("{}: {e}", crate::CLI) }), false),
    };
    let ran = run.status.code().is_some();
    match replies
        .as_ref()
        .map(|r| &r[1])
        .filter(|m| m.get("bodies").is_some())
    {
        Some(m) => (
            json!({ "measure": { "bodies": m["bodies"].as_array().map(|b| b.iter().map(|b| json!({ "name": b["name"], "center_of_mass": b["center_of_mass"] })).collect::<Vec<_>>()) } }),
            ran,
        ),
        None => (
            json!({ "error": crate::failure(&run.stderr, &run.stdout) }),
            ran,
        ),
    }
}

impl CliHost<'_> {
    fn ask(&mut self, design: &Value, commands: &[Value]) -> Result<Value, String> {
        let bytes = serde_json::to_vec(design).map_err(|e| e.to_string())?;
        std::fs::write(self.folder.join(self.input), &bytes)
            .map_err(|e| format!("{}: {e}", self.input))?;
        let (folder, input) = (self.folder, self.input);
        let started = Instant::now();
        // the commands are part of what is asked: their hash goes into the cache's key
        let what = match commands.is_empty() {
            true => "assembly look".to_string(),
            false => format!(
                "assembly look with constraints {}",
                crate::sha256_hex(Value::Array(commands.to_vec()).to_string().as_bytes())
            ),
        };
        let mut answer = crate::asked(self.cache, folder, &what, &bytes, || {
            look_once(folder, input, commands)
        });
        self.seconds
            .set(self.seconds.get() + started.elapsed().as_secs_f64());
        match answer["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(answer["reply"].take()),
        }
    }
}

impl assembly_check::Host for CliHost<'_> {
    fn settle(&mut self, design: &Value) -> Result<Value, String> {
        let bytes = serde_json::to_vec(design).map_err(|e| e.to_string())?;
        let input = format!("{}.joints-proof.json", self.input);
        std::fs::write(self.folder.join(&input), &bytes).map_err(|e| format!("{input}: {e}"))?;
        let folder = self.folder;
        let started = Instant::now();
        let mut answer = crate::asked(
            self.cache,
            folder,
            "assembly joints on stand-ins",
            &bytes,
            || settle_once(folder, &input),
        );
        self.seconds
            .set(self.seconds.get() + started.elapsed().as_secs_f64());
        let _ = std::fs::remove_file(folder.join(&input));
        match answer["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(answer["measure"].take()),
        }
    }

    /// (the design opened last is in its file)
    fn history_bodies(&mut self, last: u64) -> Result<Value, String> {
        let bytes = std::fs::read(self.folder.join(self.input))
            .map_err(|e| format!("{}: {e}", self.input))?;
        let (folder, input) = (self.folder, self.input);
        let started = Instant::now();
        let mut answer = crate::asked(
            self.cache,
            folder,
            &format!("assembly histories to {last}"),
            &bytes,
            || history_once(folder, input, last),
        );
        self.seconds
            .set(self.seconds.get() + started.elapsed().as_secs_f64());
        match answer["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(answer["measure"].take()),
        }
    }

    fn joint_conflicts(&mut self, design: &Value) -> Result<Vec<Value>, String> {
        let bytes = serde_json::to_vec(design).map_err(|e| e.to_string())?;
        std::fs::write(self.folder.join(self.input), &bytes)
            .map_err(|e| format!("{}: {e}", self.input))?;
        let (folder, input) = (self.folder, self.input);
        let started = Instant::now();
        const AT_OPEN: &str = "assembly joints at open";
        let answer = match self.also {
            // an answer kept without the check's commands serves the proof (the check then
            // opens the design itself or has its own answer kept); a mark on it holds
            Some(also) if !crate::marked(self.cache, AT_OPEN, &bytes) => {
                let what = format!("{AT_OPEN} with the check's commands {}", also.hash);
                let opened = crate::sha256_hex(&bytes);
                match crate::kept(self.cache, &what, &bytes)
                    .or_else(|| crate::kept(self.cache, AT_OPEN, &bytes))
                {
                    Some(answer) => answer,
                    None => crate::asked(self.cache, folder, &what, &bytes, || {
                        joints_with_check(folder, input, &also.commands, &opened)
                    }),
                }
            }
            _ => crate::asked(self.cache, folder, AT_OPEN, &bytes, || {
                joints_once(folder, input)
            }),
        };
        self.seconds
            .set(self.seconds.get() + started.elapsed().as_secs_f64());
        if let Some(also) = self.also {
            // only for the very bytes opened (a kept answer may be of a document that differs in
            // what the cache's key leaves out); when the commands failed, why (the check opens
            // the design itself either way; the proof does not depend on this file)
            let opened = crate::sha256_hex(&bytes);
            let file = format!(
                "{}.check.json",
                input.strip_suffix(".document.json").unwrap_or(input)
            );
            let shared = match (answer.get("check"), answer.get("check_failed")) {
                (Some(check), _) if check["opened"] == json!(opened) => Some(
                    json!({ "document_sha256": opened, "commands": check["commands"], "build": also.build,
                                                                                   "replies": check["replies"], "seconds": check["seconds"], "failed": check["failed"] }),
                ),
                (_, Some(why)) => Some(json!({ "why": why })),
                _ => None,
            };
            if let Some(shared) = shared {
                let _ = std::fs::write(folder.join(&file), shared.to_string());
            }
        }
        match (answer["error"].as_str(), answer["conflicts"].as_array()) {
            (Some(e), _) => Err(e.to_string()),
            (None, Some(list)) => Ok(list.clone()),
            (None, None) => Err("no answer".into()),
        }
    }

    fn open(&mut self, design: &Value) -> Result<Value, String> {
        self.ask(design, &[])
    }
    fn open_with(&mut self, design: &Value, commands: &[Value]) -> Result<Value, String> {
        self.ask(design, commands)
    }
}

/// `solidcraft-cli` as the host of the check of one part's history alone
/// (`assembly_history::Hosts`): the part route's host (`crate::CliHost`), the part's design
/// and its stored solid written beside the assembly's files while they are asked.
struct PartHosts<'a> {
    folder: &'a Path,
    cache: Option<&'a Path>,
    /// The name of the assembly's design, for the names of the files.
    input: &'a str,
    seconds: &'a std::cell::Cell<f64>,
}

/// The part route's host, the stored solid written to its file before it is measured.
struct WithSolid<'a> {
    host: crate::CliHost<'a>,
}

impl inventor_core::selfcheck::Host for WithSolid<'_> {
    fn open(&mut self, document: &Value, bytes: &[u8]) -> Result<(), String> {
        self.host.open(document, bytes)
    }
    fn look(&mut self, after: Option<u64>) -> Result<Value, String> {
        self.host.look(after)
    }
    fn solid(&mut self, step: &str, stored: bool) -> Result<Value, String> {
        if stored {
            std::fs::write(self.host.folder.join(self.host.step_file), step)
                .map_err(|e| format!("{}: {e}", self.host.step_file))?;
        }
        self.host.solid(step, stored)
    }
}

impl assembly_history::Hosts for PartHosts<'_> {
    fn with(
        &mut self,
        _name: &str,
        check: &mut dyn FnMut(&mut dyn inventor_core::selfcheck::Host),
    ) {
        let (input, step_file) = (
            format!("{}.part.document.json", self.input),
            format!("{}.part.step", self.input),
        );
        let started = Instant::now();
        check(&mut WithSolid {
            host: crate::CliHost {
                folder: self.folder,
                cache: self.cache,
                input: &input,
                step_file: &step_file,
                content: Vec::new(),
            },
        });
        self.seconds
            .set(self.seconds.get() + started.elapsed().as_secs_f64());
        let _ = std::fs::remove_file(self.folder.join(&input));
        let _ = std::fs::remove_file(self.folder.join(&step_file));
    }
}

/// The bodies of the design `input` in `folder` with its timeline rolled to just after the
/// feature `last`, or why there is no answer; and whether the program ran to its end.
fn history_once(folder: &Path, input: &str, last: u64) -> (Value, bool) {
    let (script, out) = (
        format!("{input}.histories.json"),
        format!("{input}.histories.out.json"),
    );
    let commands = json!([{ "command": "timeline.roll_to", "params": { "feature": last } }, { "command": "inspect.measure", "params": {} }]);
    if let Err(e) = std::fs::write(folder.join(&script), commands.to_string()) {
        return (json!({ "error": format!("{script}: {e}") }), false);
    }
    let _ = std::fs::remove_file(folder.join(&out));
    let run = Command::new(crate::CLI)
        .current_dir(folder)
        .args([
            "run",
            &script,
            "--in",
            input,
            "--results",
            "--json-out",
            &out,
            "--quiet",
            "--allow-errors",
        ])
        .output();
    let replies = std::fs::read(folder.join(&out))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let _ = std::fs::remove_file(folder.join(&script));
    let _ = std::fs::remove_file(folder.join(&out));
    let run = match run {
        Ok(run) => run,
        Err(e) => return (json!({ "error": format!("{}: {e}", crate::CLI) }), false),
    };
    let ran = run.status.code().is_some();
    match replies
        .as_ref()
        .map(|r| &r[1])
        .filter(|m| m.get("bodies").is_some())
    {
        Some(m) => (json!({ "measure": m }), ran),
        None => (
            json!({ "error": crate::failure(&run.stderr, &run.stdout) }),
            ran,
        ),
    }
}

/// `--refused FILE`: each part of `plan` whose STEP text has a SHA-256 the file names is left
/// out as one SolidCraft refuses in the design (`part-solid-refused`), with its words alone.
fn known_refused(plan: &mut Plan, file: &Path) -> Result<Vec<assembly_check::Refused>, String> {
    let text = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let v: Value = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let Some(known) = v["parts"].as_object() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (k, p) in plan.parts.iter_mut().enumerate() {
        let Some(why) = p
            .body
            .as_ref()
            .ok()
            .filter(|_| p.left_out.is_none())
            .and_then(|b| known.get(&crate::sha256_hex(b.step.as_bytes())))
        else {
            continue;
        };
        let reason = format!("measured alone: {}", why.as_str().unwrap_or("refused"));
        p.left_out = Some(assembly_check::refused_leave(&p.name, &p.file, &reason));
        out.push(assembly_check::Refused {
            part: k,
            name: p.name.clone(),
            reason,
        });
    }
    Ok(out)
}

/// Why SolidCraft was not asked, as the plugin's report says it under `--no-run`.
const NOT_ASKED: &str = "SolidCraft was not asked (--no-run)";

/// The design of the assembly `args.part`, its report and STEP files in `args.outdir`.
pub fn design(args: &Args) -> Result<u8, String> {
    let name = args
        .part
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let input = format!("{name}.document.json");
    std::fs::create_dir_all(&args.outdir).map_err(|e| format!("{}: {e}", args.outdir.display()))?;
    let started = Instant::now();
    let asking = std::cell::Cell::new(0.0);
    let also = args.check_also.as_deref().map(Also::read).transpose()?;
    let mut host = CliHost {
        folder: &args.outdir,
        input: &input,
        cache: args.cache.as_deref(),
        seconds: &asking,
        also: also.as_ref(),
    };
    let host: Option<&mut dyn assembly_check::Host> =
        if args.no_run { None } else { Some(&mut host) };
    let unreadable = |why: String| format!("{name}: cannot be read ({why})");
    let mut every = |_: usize, _: usize| true;
    // as the plugin: its reach, its limits, its check and its report
    let mut plugin = None;
    let mut solids = Vec::new();
    // the solids the assembly files store for the occurrences their features changed, as STEP
    let mut changed: Vec<Option<String>> = Vec::new();
    // the plugin's option `content`: its default unless a flag says otherwise
    let (content, solids_why) = match (args.exact_only, args.keep_history, args.no_run) {
        (true, _, _) => (
            Content::Solids,
            format!(
                "the import option \"{}\" is \"Leave out (faster)\" (--exact-only)",
                assembly_import::CONTENT_OPTION_TITLE
            ),
        ),
        (_, _, true) => (Content::Solids, NOT_ASKED.to_string()),
        (_, true, _) => (Content::History, String::new()),
        _ => (Content::Checked, String::new()),
    };
    let mut part_hosts = PartHosts {
        folder: &args.outdir,
        cache: args.cache.as_deref(),
        input: &input,
        seconds: &asking,
    };
    let (checked, parts, read_s) = if args.as_plugin {
        let imported = if args.plan {
            let (mut plan, files, ms) = from_plan(&args.part)?;
            plan.solids_why = solids_why;
            let mut asking = assembly_history::Asking {
                content,
                hosts: &mut part_hosts,
                ms: ms.unwrap_or(assembly_check::Budget::PLUGIN.ms),
                memory: None,
                progress: &mut every,
            };
            let mut read = |i: usize| match &files[i] {
                Some(file) => {
                    std::fs::read(file).map_err(|e| (assembly_history::UNREAD, e.to_string()))
                }
                None => Err((
                    assembly_history::UNREAD,
                    "a part given as STEP text has no history".to_string(),
                )),
            };
            assembly_history::read(&mut plan, &mut read, &mut asking, None);
            assembly_import::hand_over(
                plan,
                0,
                Vec::new(),
                host,
                NOT_ASKED,
                &assembly_check::Budget::PLUGIN,
            )
        } else {
            use inventor_core::finder::{DiskSource, PluginReach};
            let file = std::fs::canonicalize(&args.part)
                .map_err(|e| format!("{}: {e}", args.part.display()))?;
            let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
            let at = vec![file
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()];
            let reach = PluginReach {
                source: DiskSource { dir },
                top: Vec::new(),
            };
            let mut reading = Reading {
                properties: crate::properties(args)?,
                limits: Some(inventor_core::budget::Limits::PLUGIN),
                progress: &mut every,
                memory: None,
                constraints: assembly_check::Constraints::ByHand,
                content,
                solids_why,
                hosts: Some(&mut part_hosts),
                ms: assembly_check::Budget::PLUGIN.ms,
            };
            assembly_import::import(
                &at,
                &reach,
                None,
                &mut reading,
                host,
                NOT_ASKED,
                &assembly_check::Budget::PLUGIN,
                &mut Vec::new,
            )
            .map_err(unreadable)?
        };
        let read_s = started.elapsed().as_secs_f64() - asking.get();
        plugin = Some(
            json!({ "gives": imported.gives, "year": imported.year, "report": imported.report }),
        );
        solids = imported.solids;
        (imported.checked, imported.parts, read_s)
    } else {
        let mut plan = if args.plan {
            from_plan(&args.part)?.0
        } else {
            let (_root, at, disk) = crate::located(args)?;
            // (every part its stored solid: the histories are the plugin's route)
            let mut reading = Reading {
                properties: crate::properties(args)?,
                constraints: assembly_check::Constraints::Made,
                ..Reading::plain(&mut every)
            };
            let (report, plan) = assembly_design::read(&at, &disk, None, &mut reading);
            if let Err(why) = &report.assemblies[0].document {
                return Err(unreadable(why.clone()));
            }
            plan
        };
        let read_s = started.elapsed().as_secs_f64();
        // the parts SolidCraft refused when measured alone: left out before the first opening
        let known = match &args.refused {
            Some(file) => known_refused(&mut plan, file)?,
            None => Vec::new(),
        };
        let mut checked = assembly_check::check(
            &mut plan,
            host,
            "--no-run",
            &assembly_check::Budget::NONE,
            assembly_check::Constraints::Made,
        );
        checked.refused.splice(0..0, known);
        let parts = assembly_import::part_facts(&plan);
        changed = std::mem::take(&mut plan.changed)
            .into_iter()
            .map(|c| c.body.ok().map(|b| b.step))
            .collect();
        (checked, parts, read_s)
    };
    let check_s = asking.get();
    let written = &checked.written;
    let mut parts = parts;
    for (p, file) in parts.iter_mut().zip(&written.step_files) {
        if let Some(f) = file {
            p["step"] = json!(f);
        }
    }
    // the STEP texts beside the design, as the part route writes NAME.step (a body that a
    // part's history brings in stays in the design only: its file name is the part's own)
    for f in written.json["features"]
        .as_array()
        .into_iter()
        .flatten()
        .skip(written.history_features)
    {
        let (Some(file), Some(step)) = (f["file"].as_str(), f["step"].as_str()) else {
            continue;
        };
        std::fs::write(args.outdir.join(file), step).map_err(|e| format!("{file}: {e}"))?;
    }
    // and the stored solids of the parts that come in with their history
    for (file, step) in &solids {
        std::fs::write(args.outdir.join(file), step).map_err(|e| format!("{file}: {e}"))?;
    }
    drop(solids);
    let bytes = serde_json::to_vec(&written.json).map_err(|e| e.to_string())?;
    std::fs::write(args.outdir.join(&input), &bytes).map_err(|e| format!("{input}: {e}"))?;
    let num = |v: f64| if v == 0.0 { 0.0 } else { v };
    let instances: Vec<Value> = written
        .instances
        .iter()
        .map(|i| {
            let p = &i.placement;
            let mut v = json!({ "path": i.path.join("/"), "part": i.part,
                    "rotation": p.rotation.map(|r| r.map(num)), "translation_mm": p.translation.map(num) });
            if let Some(c) = i.changed {
                v["changed"] = json!(c);
            }
            if let Some(c) = i.placed_as {
                v["placed_as"] = json!(c);
            }
            v
        })
        .collect();
    // each as STEP beside the design: the check compares it with the part's own solid
    let mut changed_facts = written.changed.clone();
    for (k, v) in changed_facts.iter_mut().enumerate() {
        if v.get("blocked").is_some() {
            continue;
        }
        // placed: its import feature's file, written beside the design with the parts'
        if let Some(file) = v.get("file").cloned() {
            v["step"] = file;
            continue;
        }
        match changed.get(k).and_then(Option::as_ref) {
            Some(text) => {
                let step = format!("{name}.changed-{}.step", k + 1);
                std::fs::write(args.outdir.join(&step), text)
                    .map_err(|e| format!("{step}: {e}"))?;
                v["step"] = json!(step);
            }
            None => v["blocked"] = json!([assembly_design::NOT_READ]),
        }
    }
    drop(changed);
    let (outcome, why) = match &checked.outcome {
        Outcome::Opened => ("opened", None),
        Outcome::LeftOutUnopened(why) => ("parts left out, not opened again", Some(why)),
        Outcome::NothingPlaced => ("nothing placed", None),
        Outcome::Unchecked(why) => ("not opened", Some(why)),
    };
    let mut report = json!({
        "kind": "assembly",
        "assembly": args.part.file_name().map(|s| s.to_string_lossy().into_owned()),
        "route": if args.as_plugin { "plugin" } else { "command line" },
        "totals": written.totals,
        "document": { "file": input, "bytes": bytes.len() },
        "read_s": read_s,
        "check": {
            "outcome": outcome,
            "why": why,
            "designs_opened": checked.opened,
            "history_rounds": checked.history_rounds,
            "history_proofs": checked.history_proofs,
            "seconds": check_s,
            "bodies": checked.bodies,
            "refused": checked.refused.iter().map(|r| json!({ "part": r.part, "name": r.name, "reason": r.reason })).collect::<Vec<_>>(),
            "as_surfaces": checked.as_surfaces.iter().map(|(name, said)| json!({ "name": name, "said": said })).collect::<Vec<_>>(),
        },
        "parts": parts,
        "instances": instances,
    });
    if let Some(ms) = checked.constraints_open_ms {
        report["check"]["constraints_open_s"] = json!((ms / 10.0).round() / 100.0);
    }
    if !changed_facts.is_empty() {
        report["changed"] = Value::Array(changed_facts);
    }
    // the weldments' beads: their facts (`file`, also as `step`: the STEP file of the import
    // feature beside the design) and every placement of them
    if !written.beads.is_empty() {
        let mut beads = written.beads.clone();
        for v in &mut beads {
            if let Some(file) = v.get("file").cloned() {
                v["step"] = file;
            }
        }
        report["beads"] = Value::Array(beads);
        report["bead_instances"] = written
            .bead_instances
            .iter()
            .map(|i| json!({ "path": i.path.join("/"), "bead": i.bead, "rotation": i.placement.rotation.map(|r| r.map(num)), "translation_mm": i.placement.translation.map(num) }))
            .collect();
    }
    drop(bytes);
    let mut summary = format!(
        "{name}: assembly, {} of {} occurrences placed, {} parts, {} bodies",
        written.totals["placed"],
        written.totals["occurrences"],
        written.totals["parts"],
        written.totals["bodies_placed"]
    );
    if !checked.refused.is_empty() {
        summary += &format!(
            ", {} parts left out that SolidCraft does not import",
            checked.refused.len()
        );
    }
    let mut status = 0;
    match &checked.outcome {
        Outcome::Opened => summary += &format!(", opened in {check_s:.1} s"),
        Outcome::NothingPlaced => {}
        Outcome::Unchecked(why) | Outcome::LeftOutUnopened(why) if !args.no_run => {
            status = 2;
            summary += &format!(
                ", SolidCraft did not open it: {}",
                why.lines().next().unwrap_or("")
            );
        }
        _ => {}
    }
    if !(args.no_run || args.check_only || args.as_plugin) && checked.outcome == Outcome::Opened {
        let started = Instant::now();
        let design = format!("{name}.sc");
        let (answer, _) = crate::rebuild_once(&args.outdir, &input, &design, crate::Emit::Document);
        let seconds = started.elapsed().as_secs_f64();
        let mut rebuild =
            json!({ "ok": answer["ok"], "message": answer["message"], "seconds": seconds });
        if let Some(reply) = answer["reply"].as_str() {
            let file = format!("{name}.measure.json");
            std::fs::write(args.outdir.join(&file), reply).map_err(|e| format!("{file}: {e}"))?;
            rebuild["measure"] = json!(file);
            let bodies = serde_json::from_str::<Value>(reply)
                .ok()
                .and_then(|v| v["body_count"].as_u64());
            rebuild["bodies"] = json!(bodies);
        }
        if answer["ok"] != true {
            status = 2;
            summary += &format!(
                ", SolidCraft did not save it: {}",
                answer["message"].as_str().unwrap_or("")
            );
        }
        report["rebuild"] = rebuild;
    }
    let over = assembly_design::over_open_limit(
        &name,
        report["document"]["bytes"].as_u64().unwrap_or(0) as usize,
    );
    let losses: Vec<Value> = match &plugin {
        // the plugin's items, as the user gets them
        Some(p) => p["report"]["items"].as_array().cloned().unwrap_or_default(),
        None => inventor_core::loss_items(
            &written
                .losses
                .iter()
                .cloned()
                .chain(over)
                .collect::<Vec<_>>(),
        ),
    };
    summary += &format!(", {} losses", losses.len());
    report["loss"] = Value::Array(losses);
    if let Some(plugin) = plugin {
        summary += &format!(
            "; the plugin would give: {}",
            plugin["gives"].as_str().unwrap_or("")
        );
        std::fs::write(
            args.outdir.join(format!("{name}.plugin.json")),
            pretty(&plugin),
        )
        .map_err(|e| format!("{name}.plugin.json: {e}"))?;
    }
    std::fs::write(
        args.outdir.join(format!("{name}.report.json")),
        pretty(&report),
    )
    .map_err(|e| format!("{name}.report.json: {e}"))?;
    println!("{summary}");
    Ok(status)
}

/// A plan written by hand: `{"parts": {KEY: "part.ipt"}, "assemblies": [{"name",
/// "occurrences": [{"name", "part": KEY | "assembly": INDEX, "rotation": rows,
/// "translation_mm", "suppressed", "grounded", "pattern"}]}]}`; the part files are read as
/// the assembly route reads them, paths relative to the plan's folder; `assemblies[0]` is the
/// top. A part file that is not there stands for a part whose stored solid cannot be read; a
/// `.step` file stands for a part with that text as its stored solid (a text SolidCraft
/// refuses tests the check). `"history_ms"`: the time SolidCraft has for the import with
/// `--as-plugin` in place of the plugin's (a small one tests parts whose history the time
/// does not pay for). Also given: each part's file for its history (none for a `.step`).
/// For the features made in an assembly: an assembly's `"features": [{"kind": the browser's
/// word ("Hole", "Fillet Weld"), "number", "name" (when renamed), "group": "preparations" |
/// "welds" | "machining", "participants": [[occurrence ids from this assembly down]]}]`
/// (an occurrence's id is its place in the list, from 1), and an occurrence's `"changed"`:
/// a part or `.step` file holding the solid the assembly stores for it; for an occurrence
/// inside a sub-assembly, the assembly's `"changed": [{"path": [occurrence names from this
/// assembly down], "file"}]`. A weldment's occurrence `{"name", "weld_beads": FILE.step}`
/// stands for its weld beads: the occurrence without a document, the STEP text the solid the
/// weldment stores for them (in the weldment's coordinates; the occurrence's placement is
/// given as any other's); `"weld_beads": true` is that occurrence in a weldment without beads,
/// and an assembly's `"weldment": true` makes it a weldment without any feature.
fn from_plan(file: &Path) -> Result<(Plan, Vec<Option<std::path::PathBuf>>, Option<f64>), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let dir = file.parent().unwrap_or(Path::new("."));
    let mut plan = Plan::default();
    let mut keys = Vec::new();
    let mut files = Vec::new();
    for (key, path) in v["parts"].as_object().ok_or("the plan has no parts")? {
        let path = path.as_str().ok_or("a part is a file name")?;
        let name = Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let is_step = path.to_lowercase().ends_with(".step");
        let (body, properties, said, appearance) = match std::fs::read(dir.join(path)) {
            Ok(data) if is_step => (
                Ok(Body {
                    step: String::from_utf8_lossy(&data).into_owned(),
                    solids: 1,
                    faces: 0,
                    pieces: 1,
                    tolerance: Default::default(),
                }),
                Default::default(),
                Vec::new(),
                None,
            ),
            Ok(data) => {
                assembly_design::read_part_look(data, &name, &Default::default(), usize::MAX)
            }
            Err(e) => (
                Err(vec![e.to_string()]),
                Default::default(),
                Vec::new(),
                None,
            ),
        };
        plan.losses.extend(said);
        // (for the parts' histories: the file again, its size and its text's)
        let on_disk = dir.join(path);
        files.push(Some(on_disk.clone()).filter(|_| !is_step));
        let (bytes, step) = (
            std::fs::metadata(&on_disk).ok().map(|m| m.len()),
            body.as_ref().map_or(0, |b| b.step.len()),
        );
        plan.parts.push(PartDef {
            body,
            properties,
            appearance,
            bytes,
            step,
            ..PartDef::unread(name, path.to_string())
        });
        keys.push(key.clone());
    }
    let v3 = |x: &Value| -> Result<[f64; 3], String> {
        let a = x
            .as_array()
            .filter(|a| a.len() == 3)
            .ok_or("a vector of three numbers")?;
        Ok([
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(0.0),
            a[2].as_f64().unwrap_or(0.0),
        ])
    };
    for (ai, a) in v["assemblies"]
        .as_array()
        .ok_or("the plan has no assemblies")?
        .iter()
        .enumerate()
    {
        let mut list = Vec::new();
        let mut features = a
            .get("features")
            .map(|list| plan_features(list))
            .transpose()?;
        if a["weldment"] == true {
            features.get_or_insert_with(Default::default).weldment = true;
        }
        // a changed solid: named after its occurrence, as the assembly route names it
        let changed_body = |path: &str, name: &str| match std::fs::read(dir.join(path)) {
            Ok(data) if path.to_lowercase().ends_with(".step") => Ok(Body {
                step: String::from_utf8_lossy(&data).into_owned(),
                solids: 1,
                faces: 0,
                pieces: 1,
                tolerance: Default::default(),
            }),
            Ok(data) => assembly_design::read_part(data, name, &Default::default(), usize::MAX).0,
            Err(e) => Err(vec![e.to_string()]),
        };
        for (k, o) in a["occurrences"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(path) = o["changed"].as_str() {
                let body = changed_body(path, o["name"].as_str().unwrap_or("changed"));
                let path = vec![k as u32 + 1];
                features.get_or_insert_with(Default::default).changed.push(
                    inventor_core::assembly_features::Changed {
                        path: path.clone(),
                        index: 0,
                    },
                );
                plan.changed.push(assembly_design::ChangedSolid {
                    assembly: ai,
                    path,
                    body,
                    index: 0,
                });
            }
            let target = match (
                o["part"].as_str(),
                o["assembly"].as_u64(),
                o["weld_beads"].as_str(),
            ) {
                (Some(k), _, _) => Target::Part(
                    keys.iter()
                        .position(|x| x == k)
                        .ok_or(format!("no part {k}"))?,
                ),
                (None, Some(i), _) => Target::Assembly(i as usize),
                // the weldment's occurrence without a document, standing for its beads
                (None, None, Some(file)) => {
                    let body = match std::fs::read(dir.join(file)) {
                        Ok(data) => Ok(Body {
                            step: String::from_utf8_lossy(&data).into_owned(),
                            solids: 1,
                            faces: 0,
                            pieces: 1,
                            tolerance: Default::default(),
                        }),
                        Err(e) => Err(vec![e.to_string()]),
                    };
                    let name = assembly_design::BEAD_NAME.to_string();
                    plan.beads.push(assembly_design::BeadSolid {
                        assembly: ai,
                        occurrence: Ok(k as u32 + 1),
                        name,
                        body,
                        index: inventor_core::layouts::WELD_BEAD_BODY_INDEX,
                    });
                    assembly_design::no_document(o["name"].as_str().unwrap_or(""))
                }
                // the same occurrence in a weldment without beads
                (None, None, None) if o["weld_beads"] == true => {
                    assembly_design::no_document(o["name"].as_str().unwrap_or(""))
                }
                _ => return Err("an occurrence names a part, an assembly or weld beads".into()),
            };
            let rotation = match o.get("rotation") {
                Some(r) => {
                    let rows = r
                        .as_array()
                        .filter(|r| r.len() == 3)
                        .ok_or("rotation: three rows")?;
                    [v3(&rows[0])?, v3(&rows[1])?, v3(&rows[2])?]
                }
                None => Placement::IDENTITY.rotation,
            };
            let translation = match o.get("translation_mm") {
                Some(t) => v3(t)?,
                None => [0.0; 3],
            };
            list.push(PlanOcc {
                id: k as u32 + 1,
                name: o["name"].as_str().unwrap_or("").to_string(),
                target,
                placement: Ok(Placement {
                    rotation,
                    translation,
                }),
                suppressed: o["suppressed"] == true,
                grounded: Some(o["grounded"] == true),
                pattern: o["pattern"] == true,
                weld_beads: !o["weld_beads"].is_null(),
            });
        }
        let name = a["name"].as_str().unwrap_or("").to_string();
        plan.assemblies.push(AsmDef {
            file: format!("{name}.iam"),
            name,
            occurrences: Ok(list),
        });
        plan.features.push(features.map(Ok));
    }
    // the changed solids of occurrences inside sub-assemblies, by their paths of names
    for (ai, a) in v["assemblies"].as_array().into_iter().flatten().enumerate() {
        for c in a["changed"].as_array().into_iter().flatten() {
            let (mut at, mut ids, mut last) = (ai, Vec::new(), String::new());
            for name in c["path"]
                .as_array()
                .ok_or("a changed solid names its occurrence path")?
            {
                let name = name.as_str().unwrap_or("");
                let list = plan
                    .assemblies
                    .get(at)
                    .and_then(|a| a.occurrences.as_ref().ok())
                    .ok_or("a changed solid's path leaves the plan")?;
                let o = list
                    .iter()
                    .find(|o| o.name == name)
                    .ok_or(format!("no occurrence {name}"))?;
                ids.push(o.id);
                if let Target::Assembly(s) = o.target {
                    at = s;
                }
                last = name.to_string();
            }
            let file = c["file"].as_str().ok_or("a changed solid names its file")?;
            let body = match std::fs::read(dir.join(file)) {
                Ok(data) if file.to_lowercase().ends_with(".step") => Ok(Body {
                    step: String::from_utf8_lossy(&data).into_owned(),
                    solids: 1,
                    faces: 0,
                    pieces: 1,
                    tolerance: Default::default(),
                }),
                Ok(data) => {
                    assembly_design::read_part(data, &last, &Default::default(), usize::MAX).0
                }
                Err(e) => Err(vec![e.to_string()]),
            };
            if let Some(Some(Ok(f))) = plan.features.get_mut(ai) {
                f.changed.push(inventor_core::assembly_features::Changed {
                    path: ids.clone(),
                    index: 0,
                });
            } else if let Some(slot) = plan.features.get_mut(ai) {
                *slot = Some(Ok(inventor_core::assembly_features::Features {
                    changed: vec![inventor_core::assembly_features::Changed {
                        path: ids.clone(),
                        index: 0,
                    }],
                    ..Default::default()
                }));
            }
            plan.changed.push(assembly_design::ChangedSolid {
                assembly: ai,
                path: ids,
                body,
                index: 0,
            });
        }
    }
    if plan.assemblies.is_empty() {
        return Err("the plan has no assemblies".into());
    }
    if let Some(list) = v.get("constraints") {
        plan.constraints = Some(plan_constraints(&plan, list, 0)?);
    }
    // a sub-assembly's own constraints: `constraints` of its entry in `assemblies`, the sides'
    // occurrence names from that assembly down
    for (ai, a) in v["assemblies"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .skip(1)
    {
        if let Some(list) = a.get("constraints") {
            let pc = plan_constraints(&plan, list, ai)?;
            plan.nested.push((ai, pc));
        }
    }
    if !plan.nested.is_empty() && plan.constraints.is_none() {
        plan.constraints = Some(plan_constraints(&plan, &json!([]), 0)?);
    }
    Ok((plan, files, v["history_ms"].as_f64()))
}

/// The features of a plan's assembly ([`from_plan`]).
fn plan_features(list: &Value) -> Result<inventor_core::assembly_features::Features, String> {
    use inventor_core::assembly_features::{Feature, Features, Group, Kind};
    let mut out = Features::default();
    for f in list.as_array().ok_or("features: a list")? {
        let word = f["kind"].as_str().unwrap_or("");
        let kind = Kind::ALL
            .into_iter()
            .find(|k| k.word().eq_ignore_ascii_case(word))
            .ok_or(format!("feature kind {word:?}"))?;
        let group = match f["group"].as_str() {
            None => Group::Assembly,
            Some("preparations") => Group::Preparations,
            Some("welds") => Group::Welds,
            Some("machining") => Group::Machining,
            Some(other) => return Err(format!("feature group {other:?}")),
        };
        out.weldment |= group != Group::Assembly;
        let participants = f["participants"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                p.as_array()
                    .into_iter()
                    .flatten()
                    .map(|id| id.as_u64().unwrap_or(0) as u32)
                    .collect()
            })
            .collect();
        out.features.push(Feature {
            kind,
            group,
            number: f["number"].as_u64().unwrap_or(1) as u32,
            renamed: f["name"].as_str().map(String::from),
            flags: 0,
            participants,
            sketches: 0,
        });
    }
    Ok(out)
}

/// The constraints of a plan: `[{"kind": "mate" | "flush" | "insert" | "angle" | "tangent",
/// "name", "value_mm" | "value_deg", "suppressed", "opposed" (insert: opposed; angle:
/// undirected), "turned": [side 1, side 2], "sides": [{"occurrence": [names from the top
/// down], "plane": {"origin", "normal"} | "line": {"point", "direction"} | "circle": {"centre",
/// "normal", "radius"} | "cylinder": {"point", "axis", "radius"} | "direction": [x, y, z] with
/// "of": "face" | "edge", "pick_mm": a point SolidCraft finds the side at (for a line, a circle,
/// a cylinder or a direction: what the stored solid gives on the assembly route), "pick":
/// "face" | "circle" | "edge" (how it is found; default: a face for a plane, an edge with z
/// along it for the direction of an edge, else a circle)}]}]`, all in the part's own
/// coordinates and mm; a side of a plane or a cylinder is a face, of a line the axis of a
/// round face, of a circle an edge.
///
/// A joint is `{"kind": "rigid" | "rotational" | "slider" | "cylindrical" | "planar" | "ball",
/// "name", "flipped", "gap_mm", "angle_deg", "slide_mm" (the values stored with it),
/// "angle_limits_deg": [start, end], "slide_limits_mm": [start, end], each with
/// "..._in_use": [start, end] (default both), "sides": [{"occurrence": [...], "frame":
/// {"origin", "z", "x"}}, the same for side 2]}`, the frames in their parts' coordinates.
fn plan_constraints(
    plan: &Plan,
    list: &Value,
    from: usize,
) -> Result<inventor_core::assembly_constraints::PlanConstraints, String> {
    use inventor_core::constraints::{
        Constraint, Entity, FaceName, Geometry, Kind, Of, Parameter, Pick, Side, Unit, OPPOSED,
        SUPPRESSED, TURNED,
    };
    let v3 = |x: &Value| -> Result<[f64; 3], String> {
        let a = x
            .as_array()
            .filter(|a| a.len() == 3)
            .ok_or("a vector of three numbers")?;
        Ok([
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(0.0),
            a[2].as_f64().unwrap_or(0.0),
        ])
    };
    let mut out = Vec::new();
    let mut picks = std::collections::HashMap::new();
    for (ci, c) in list
        .as_array()
        .ok_or("constraints: a list")?
        .iter()
        .enumerate()
    {
        let kind = match c["kind"].as_str() {
            Some("mate") => Kind::Mate,
            Some("flush") => Kind::Flush,
            Some("insert") => Kind::Insert,
            Some("angle") => Kind::Angle,
            Some("tangent") => Kind::Tangent,
            Some("rigid") => Kind::JointRigid,
            Some("rotational") => Kind::JointRotational,
            Some("slider") => Kind::JointSlider,
            Some("cylindrical") => Kind::JointCylindrical,
            Some("planar") => Kind::JointPlanar,
            Some("ball") => Kind::JointBall,
            Some("projected reference") => Kind::ProjectedReference,
            Some("add-in association") => Kind::AddInAssociation,
            other => return Err(format!("constraint kind {other:?}")),
        };
        let mut sides = Vec::new();
        for (k, s) in c["sides"]
            .as_array()
            .ok_or("a constraint has sides")?
            .iter()
            .enumerate()
        {
            // the occurrence names down to the part, as the plan's ids
            let mut path = Vec::new();
            let mut at = from;
            for name in s["occurrence"]
                .as_array()
                .ok_or("a side names its occurrence path")?
            {
                let name = name.as_str().unwrap_or("");
                let list = plan
                    .assemblies
                    .get(at)
                    .and_then(|a| a.occurrences.as_ref().ok())
                    .ok_or("a side's path leaves the plan")?;
                let o = list
                    .iter()
                    .find(|o| o.name == name)
                    .ok_or(format!("no occurrence {name}"))?;
                path.push(o.id);
                if let Target::Assembly(s) = o.target {
                    at = s;
                }
            }
            let plain = FaceName::Other("plan".into());
            let (geometry, entity) = if let Some(f) = s.get("frame") {
                // a joint's side: its frame in the part, y square to z and x
                let (x, z) = (v3(&f["x"])?, v3(&f["z"])?);
                let y = [
                    z[1] * x[2] - z[2] * x[1],
                    z[2] * x[0] - z[0] * x[2],
                    z[0] * x[1] - z[1] * x[0],
                ];
                let frame = inventor_core::occurrences::Placement {
                    rotation: [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]],
                    translation: v3(&f["origin"])?,
                };
                (
                    Geometry::Frame(frame),
                    Entity::Edge {
                        of: Of::Edge,
                        name: inventor_core::constraints::EdgeName {
                            faces: Vec::new(),
                            swept: None,
                        },
                    },
                )
            } else if let Some(p) = s.get("plane") {
                (
                    Geometry::Plane {
                        origin: v3(&p["origin"])?,
                        normal: v3(&p["normal"])?,
                    },
                    Entity::Face {
                        of: Of::Face,
                        name: plain,
                    },
                )
            } else if let Some(l) = s.get("line") {
                (
                    Geometry::Line {
                        point: v3(&l["point"])?,
                        direction: v3(&l["direction"])?,
                    },
                    Entity::Face {
                        of: Of::AxisOfFace,
                        name: plain,
                    },
                )
            } else if let Some(c) = s.get("circle") {
                let geometry = Geometry::Circle {
                    centre: v3(&c["centre"])?,
                    normal: v3(&c["normal"])?,
                    radius: c["radius"].as_f64().unwrap_or(0.0),
                };
                (
                    geometry,
                    Entity::Edge {
                        of: Of::Edge,
                        name: inventor_core::constraints::EdgeName {
                            faces: Vec::new(),
                            swept: None,
                        },
                    },
                )
            } else if let Some(c) = s.get("cylinder") {
                let geometry = Geometry::Cylinder {
                    point: v3(&c["point"])?,
                    axis: v3(&c["axis"])?,
                    radius: c["radius"].as_f64().unwrap_or(0.0),
                };
                (
                    geometry,
                    Entity::Face {
                        of: Of::Face,
                        name: plain,
                    },
                )
            } else if let Some(d) = s.get("direction") {
                let entity = match s["of"].as_str() {
                    Some("edge") => Entity::Edge {
                        of: Of::DirectionOfEdge,
                        name: inventor_core::constraints::EdgeName {
                            faces: Vec::new(),
                            swept: None,
                        },
                    },
                    _ => Entity::Face {
                        of: Of::DirectionOfFace,
                        name: plain,
                    },
                };
                (Geometry::Direction(v3(d)?), entity)
            } else {
                return Err(
                    "a side is a plane, a line, a circle, a cylinder, a direction or a frame"
                        .into(),
                );
            };
            if let Some(p) = s.get("pick_mm") {
                let at = v3(p)?;
                let pick = match (s["pick"].as_str(), &geometry, &entity) {
                    (Some("face"), ..) | (None, Geometry::Plane { .. }, _) => Pick::Face(at),
                    (Some("edge"), Geometry::Direction(d), _)
                    | (None, Geometry::Direction(d), Entity::Edge { .. }) => Pick::Edge(at, *d),
                    _ => Pick::Circle(at),
                };
                picks.insert((ci, k), Ok(pick));
            }
            sides.push(Side {
                side_type: inventor_core::constraints::SIDE.into(),
                path,
                geometry,
                entity,
            });
        }
        let value = c["value_mm"].as_f64().unwrap_or(0.0);
        let parameter = match c["value_deg"].as_f64() {
            Some(deg) => Parameter {
                role: 4,
                name: format!("d{ci}"),
                unit: Unit::Angle,
                value: deg,
                stored: deg.to_radians(),
            },
            None => Parameter {
                role: 3,
                name: format!("d{ci}"),
                unit: Unit::Length,
                value,
                stored: value / 10.0,
            },
        };
        let mut parameters = vec![parameter];
        let mut state = 0u32;
        if kind.is_joint() {
            // a joint: its gap, its angle and slide as stored, its limits (start, end) with
            // which of the two is in use (default both)
            use inventor_core::constraints as k;
            let length = |role: u16, mm: f64| Parameter {
                role,
                name: format!("d{ci}_{role:x}"),
                unit: Unit::Length,
                value: mm,
                stored: mm / 10.0,
            };
            let angle = |role: u16, deg: f64| Parameter {
                role,
                name: format!("d{ci}_{role:x}"),
                unit: Unit::Angle,
                value: deg,
                stored: deg.to_radians(),
            };
            parameters = vec![length(k::ROLE_GAP, c["gap_mm"].as_f64().unwrap_or(0.0))];
            if let Some(deg) = c["angle_deg"].as_f64() {
                parameters.push(angle(k::ROLE_ANGLE, deg));
            }
            if let Some(mm) = c["slide_mm"].as_f64() {
                parameters.push(length(k::ROLE_SLIDE, mm));
            }
            for (key, roles, bits, angular) in [
                (
                    "angle_limits_deg",
                    k::ROLE_ANGLE_LIMITS,
                    k::JOINT_ANGLE_LIMITS,
                    true,
                ),
                (
                    "slide_limits_mm",
                    k::ROLE_SLIDE_LIMITS,
                    k::JOINT_SLIDE_LIMITS,
                    false,
                ),
            ] {
                let Some(l) = c[key].as_array().filter(|l| l.len() == 2) else {
                    continue;
                };
                for n in 0..2 {
                    let v = l[n].as_f64().unwrap_or(0.0);
                    parameters.push(if angular {
                        angle(roles[n], v)
                    } else {
                        length(roles[n], v)
                    });
                    if c[format!("{key}_in_use")][n] != false {
                        state |= bits[n];
                    }
                }
            }
            if c["flipped"] == true {
                state |= k::JOINT_FLIPPED;
            }
        }
        let mut flags = 0;
        for (k, bit) in TURNED.iter().enumerate() {
            if c["turned"][k] == true {
                flags |= bit;
            }
        }
        if c["suppressed"] == true {
            flags |= SUPPRESSED;
        }
        if c["opposed"] == true {
            flags |= OPPOSED;
        }
        out.push(Constraint {
            node: ci as u32,
            node_type: String::new(),
            index: ci as u32,
            kind,
            name: c["name"].as_str().map(str::to_string),
            renamed: false,
            number: ci as u32 + 1,
            flags,
            state: (0, state),
            parameters,
            sides,
            owner: c["owner"].as_str().map(str::to_string),
        });
    }
    Ok(inventor_core::assembly_constraints::PlanConstraints {
        read: Ok(out),
        unread: 0,
        picks,
    })
}

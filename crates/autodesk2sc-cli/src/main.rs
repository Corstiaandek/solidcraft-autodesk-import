//! `autodesk2sc`: reads an Inventor part, writes the SolidCraft script or document, the loss report
//! and (unless `--no-run`) the rebuilt design, using the headless `solidcraft-cli`.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use inventor_core::geom::V3;
use inventor_core::model::{FilletWay, Part, Step};
use inventor_core::oracle::{self, Measure};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

mod assembly;
mod constraints;
mod depart;
mod features;
mod fusion_design;

const CLI: &str = "solidcraft-cli";
const USAGE: &str =
    "usage: autodesk2sc part.ipt [-o OUTDIR] [--no-run] [--emit script|document|step] [--year N] [--cache DIR]
       autodesk2sc part.ipt --depart|--depart-all [-o OUTDIR] [--year N] [--cache DIR]
       autodesk2sc part.ipt --as-plugin [--exact-only] [-o OUTDIR] [--year N] [--cache DIR]
       (each of these also takes --option file_properties=VALUE and --mapping FILE | --no-mapping)
       autodesk2sc --json part.ipt [--emit script|document|step] [--year N]
       autodesk2sc --cache-key WHAT FILE...
       autodesk2sc assembly.iam --references [--reach project|plugin] [--root DIR]
       autodesk2sc part.ipt --appearance
       autodesk2sc assembly.iam --occurrences [--check] [--reach project|plugin] [--root DIR]
       autodesk2sc assembly.iam --constraints [--check] [--root DIR]
       autodesk2sc assembly.iam --features [--check] [-o OUTDIR]
       autodesk2sc assembly.iam [-o OUTDIR] [--no-run | --check-only [--check-also FILE] [--refused FILE]] [--root DIR] [--cache DIR]
       autodesk2sc assembly.iam --as-plugin [--exact-only | --keep-history] [-o OUTDIR] [--cache DIR]
       autodesk2sc plan.json --plan [-o OUTDIR] [--no-run | --check-only | --as-plugin [--exact-only | --keep-history]]
       autodesk2sc design.f3d|.f3z [-o OUTDIR] [--no-run | --check-only] [--cache DIR]
       autodesk2sc design.f3d|.f3z --as-plugin [-o OUTDIR] [--cache DIR]
       autodesk2sc design.f3d|.f3z --emit step | --check [-o OUTDIR] [--cache DIR]
       autodesk2sc designs.f3z --designs [-o OUTDIR]
       autodesk2sc design.f3d|.f3z --structure [-o OUTDIR]

  design.f3d, design.f3z  a Fusion file is written as a design of its exact solids: each
              component with its bodies, each occurrence where the file places it (a .f3z:
              its root design with the member designs its occurrences place), as
              NAME.document.json, one STEP file for each body, NAME.report.json (what was
              written, what was left out and why, where each body stands) and NAME.sc.
              SolidCraft measures each body's STEP alone first, and a body it does not read
              as written is left out and named; --check-only stops before NAME.sc, --no-run
              asks SolidCraft nothing (docs/fusion/MAPPING.md \"Writing a design\").
              --as-plugin imports the file as the plugin does it: within the plugin's
              limits, the bodies confirmed by SolidCraft staged together; the plugin's loss
              report is NAME.plugin.json (\"The plugin's loop\"). --emit step writes, for each
              design in it, the closed bodies of each solid blob that holds the design's
              bodies as NAME.step (N.NAME.step for design N of a file of several) and says
              what was left out. --check has SolidCraft measure each of them too and writes
              fusion.report.json: each design's verdict (SOLIDS: every solid body carried
              over and read by SolidCraft as written; INCOMPLETE: solid bodies left out;
              NO REFERENCE: SolidCraft does not read a blob's solids as written, or a blob
              cannot be read; NO SOLID: the design holds no solid body), its reasons and
              its blobs (docs/fusion/MAPPING.md \"Checking a design\"). --designs writes
              each design of the file as a file of its own, N.f3d, and their names in the
              file as designs.json (tools/check_fusion.py unpacks a .f3z once that way).
              --structure prints each design's components with the blobs that list their
              bodies, its occurrences (what each places, the component it is placed in,
              its transform by rows in mm) and what was not read, a line each; with -o
              also as structure.json (docs/fusion/MAPPING.md \"A design's structure\")

  --references for an assembly: print as JSON the files it refers to (sub-assemblies followed
              down) and where they were found. --reach project
              (default) looks at the stored relative path, then by name in the project root
              (--root; else the nearest folder with an .ipj at or above the assembly; else the
              assembly's folder); --reach plugin only as the plugin can: below
              the assembly's folder, at the stored path or beside the assembly (what it cannot
              reach but the project has is \"not reachable\")
  --occurrences for an assembly: print as JSON its occurrences (name, document and where it
              was found, placement, flags) and those of its sub-assemblies, each file once;
              no design is written. A point p of the placed document (mm, its own
              coordinates) stands in the assembly at rotation · p + translation_mm, rotation
              given by rows. --check compares the box the assembly stores for each
              occurrence with the solid stored in the part, and for a sub-assembly with its
              own occurrences placed
  --constraints for an assembly: print as JSON its constraints and joints (kind, value,
              flags, and per side the occurrence path, the geometry in the coordinates of
              the document that owns it, mm, and the entity it names); no design is
              written. --check looks each side up by its name in the stored solid of its
              part and measures the constraint on the placed sides (mm, radians)
  --appearance for a part: print as JSON its Inventor appearance as the file defines it
              (name, colour, opacity, the image it names, how it was found; or why its
              colour is not known); no design is written
  --features for an assembly: print as JSON the features made in it (kind, name, the
              occurrences each changes, as paths of occurrence ids), its own work geometry
              and sketches, and the bodies it stores for the occurrences its features
              changed; no design is written. --check writes each stored body as STEP into
              OUTDIR (NAME.stored-INDEX.step, in the coordinates of the occurrence's part)
  assembly.iam without --references or --occurrences: write the design of the assembly as
              NAME.document.json (each part file once, as its stored solid; each occurrence
              placed where the file has it), the parts' STEP files and NAME.report.json
              (totals, parts, every body placement, losses, check). Unless --no-run, the
              design is opened with solidcraft-cli first and a part whose solid SolidCraft does
              not import is left out and named (part-solid-refused), then NAME.sc is saved and
              the measure written as NAME.measure.json; --check-only opens it only (nothing
              saved or measured); --check-also FILE (JSON: commands, build): the commands of
              tools/check_assembly.py, ending with joint.list, run in place of joint.list
              when the design as handed over is opened to prove its joints, and their
              replies written as NAME.check.json with the document's hash, the commands and
              the build (none when the run fails: the proof is then asked as without);
              --refused FILE (JSON: parts, by STEP SHA-256, with SolidCraft's words): parts
              whose STEP text SolidCraft refused when it was measured alone, left out
              (part-solid-refused) before the design is opened. The
              files are looked for in the project as --references does (--root). With --as-plugin the assembly is imported as the plugin does it:
              only the files below the assembly's folder, within the plugin's limits, checked
              by the plugin's own code with solidcraft-cli in the place of SolidCraft; the
              plugin's loss report is NAME.plugin.json, the rest as --check-only writes it.
              Its parts follow the plugin's option content: its default (each part with its
              feature history when that gives the part's stored solid, else as that solid),
              with --exact-only every part as its stored solid, with --keep-history the
              history also when it does not give the solid. Without --as-plugin every part
              is its stored solid
  --plan      the same design from a plan written by hand (JSON: parts by file, a .step file
              standing for a part's stored solid; assemblies with their occurrences; for tests)
  -o OUTDIR   where the script or document, the report and the design go (default: out)
  --no-run    write the script or document and the report only, do not rebuild
  --emit      what SolidCraft is given: a command script (default) or a design document;
              step writes the solid stored in the part as NAME.step instead (nothing is
              rebuilt; exit status 3 and no file when the solid cannot be carried over)
  --year N    read the file with the layout of release N instead of the one it names
  --cache DIR keep what solidcraft-cli answers in DIR and ask it only for a script, document
              or STEP it has not seen there (the design NAME.sc is then not written again);
              DIR is for one solidcraft-cli version. Exit status 4 when the input is one that
              tools/check.py marked there as never finishing
  --depart    after the rebuild of the command script, compare the rebuilt bodies after each
              feature (the timeline rolled to it) with the bodies the file kept after that
              feature's own step, in the file's order up to the first feature after which
              they differ, and write NAME.depart.json (tools/depart.py prints it);
              --depart-all compares every feature
  --as-plugin what the plugin would hand the user, written as NAME.plugin.json (gives: history,
              import only, history unchecked, exact body or sketches only; the reason;
              over_budget: what the plugin leaves out of a part too large for its limits,
              decided by the plugin's own estimate; the document as
              SolidCraft measures it): the design document as the plugin writes it, checked
              by the plugin's own code with solidcraft-cli in the place of SolidCraft (a
              feature that fails is left out and named, a refused fillet is asked another
              way, within the plugin's budget: left_out, fillet_ways, stopped), compared
              with the stored solid and decided by the plugin's own rule. NAME.report.json
              is not written; NAME.document.json is the design the plugin would hold
  --exact-only with --as-plugin: as the plugin with its option content set to exact (\"Exact
              solid only, no features\"): nothing is opened or measured, the plugin gives the exact
              body, or with no stored solid to give the history unchecked; for an assembly:
              every part as its stored solid, no history read
  --keep-history with --as-plugin for an assembly: as the plugin with its option content set
              to history (\"Always keep\")
  --cache-key for each FILE asked as WHAT (run script, run document, eval): the key --cache
              keeps the answer under (what cannot change the answer, the file properties,
              left out), the key of the whole input (as keys were made up to run 36), the file
  --option KEY=VALUE  the plugin's option KEY set to VALUE (file_properties: default, inventor,
              none); content is --as-plugin / --exact-only
  --mapping FILE  the iProperties mapping file to use instead of inventor-import.json beside the
              part (docs/inventor/MAPPING.md \"The user's mapping\"); --no-mapping: none
  --json      print the import result (release, layout, health, features, commands or
              document, loss, reference, bbox_only; imports: the STEP text of each file a
              script's file.insert_step reads) to stdout and write nothing

Unless --no-run, the rebuild is checked against the solid stored in the part (written as
NAME.step and measured): body count, volume, area, bounding box and centre of mass. When it
cannot be carried over, only the bounding box of its vertices is compared (\"bbox only\", weak).
A script's rebuild that differs although no feature is lost is compared with the history kept
with the stored solid, and the feature after which it departs is named in a loss item
(feature-departs) and in the report (reference.departs).";

#[derive(PartialEq, Clone, Copy)]
enum Emit {
    Script,
    Document,
    Step,
}

struct Args {
    part: PathBuf,
    outdir: PathBuf,
    no_run: bool,
    json: bool,
    emit: Emit,
    year: Option<u32>,
    cache: Option<PathBuf>,
    as_plugin: bool,
    /// With `as_plugin`: the plugin's option `content` set to `exact` (`budget::exact_only`).
    exact_only: bool,
    /// With `as_plugin` for an assembly: the plugin's option `content` set to `history`.
    keep_history: bool,
    depart: Option<depart::Mode>,
    references: bool,
    occurrences: bool,
    constraints: bool,
    features: bool,
    /// Print the part's Inventor appearance (`--appearance`).
    appearance: bool,
    check: bool,
    /// For a Fusion file: its designs are written out as files of their own (`--designs`).
    designs: bool,
    /// For a Fusion file: its designs' components and occurrences are printed (`--structure`).
    structure: bool,
    /// Whether `-o` was given.
    outdir_given: bool,
    plugin_reach: bool,
    root: Option<PathBuf>,
    /// The plugin's file-properties options given with `--option KEY=VALUE`.
    properties: inventor_core::iprops::Options,
    /// The mapping file: `Some(None)` none (`--no-mapping`), `Some(Some(FILE))` the one
    /// given (`--mapping FILE`), `None` the one beside the part if it is there.
    mapping: Option<Option<PathBuf>>,
    /// The input is a plan of an assembly written by hand (`assembly::design`).
    plan: bool,
    /// An assembly's design is opened to find the parts SolidCraft refuses, but neither saved
    /// nor measured.
    check_only: bool,
    /// With `--check-only`: the commands tools/check_assembly.py would run on the design handed
    /// over (`--check-also FILE`), run in the importer's own opening of it (assembly::Also).
    check_also: Option<PathBuf>,
    /// With `--check-only`: the parts SolidCraft refused alone, by their STEP text's SHA-256
    /// (`--refused FILE`), left out before the first opening.
    refused: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        part: PathBuf::new(),
        outdir: "out".into(),
        no_run: false,
        json: false,
        emit: Emit::Script,
        year: None,
        cache: None,
        as_plugin: false,
        exact_only: false,
        keep_history: false,
        depart: None,
        references: false,
        occurrences: false,
        constraints: false,
        features: false,
        appearance: false,
        check: false,
        designs: false,
        structure: false,
        outdir_given: false,
        plugin_reach: false,
        root: None,
        properties: Default::default(),
        mapping: None,
        plan: false,
        check_only: false,
        check_also: None,
        refused: None,
    };
    let mut part = None;
    let mut options = serde_json::Map::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |what: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{a} needs {what}"))
        };
        match a.as_str() {
            "-o" => {
                out.outdir = value("a folder")?.into();
                out.outdir_given = true;
            }
            "--no-run" => out.no_run = true,
            "--cache" => out.cache = Some(value("a folder")?.into()),
            "--json" => out.json = true,
            "--as-plugin" => out.as_plugin = true,
            "--exact-only" => out.exact_only = true,
            "--keep-history" => out.keep_history = true,
            "--depart" => out.depart = Some(depart::Mode::First),
            "--depart-all" => out.depart = Some(depart::Mode::All),
            "--references" => out.references = true,
            "--occurrences" => out.occurrences = true,
            "--constraints" => out.constraints = true,
            "--features" => out.features = true,
            "--appearance" => out.appearance = true,
            "--check" => out.check = true,
            "--plan" => out.plan = true,
            "--check-only" => out.check_only = true,
            "--check-also" => out.check_also = Some(value("a file")?.into()),
            "--refused" => out.refused = Some(value("a file")?.into()),
            "--root" => out.root = Some(value("a folder")?.into()),
            "--option" => {
                let given = value("KEY=VALUE")?;
                let Some((key, v)) = given.split_once('=') else {
                    return Err(format!("--option takes KEY=VALUE, not {given}"));
                };
                if key != "file_properties" {
                    return Err(format!("--option takes file_properties, not {key}"));
                }
                options.insert(key.to_string(), Value::String(v.to_string()));
            }
            "--mapping" | "--no-mapping" => {
                if out.mapping.is_some() {
                    return Err("--mapping or --no-mapping, once".into());
                }
                out.mapping = Some(if a == "--mapping" {
                    Some(value("a mapping file")?.into())
                } else {
                    None
                });
            }
            "--reach" => {
                out.plugin_reach = match value("project or plugin")?.as_str() {
                    "project" => false,
                    "plugin" => true,
                    other => return Err(format!("--reach takes project or plugin, not {other}")),
                }
            }
            "--emit" => {
                out.emit = match value("script, document or step")?.as_str() {
                    "script" => Emit::Script,
                    "document" => Emit::Document,
                    "step" => Emit::Step,
                    other => {
                        return Err(format!(
                            "--emit takes script, document or step, not {other}"
                        ))
                    }
                }
            }
            "--designs" => out.designs = true,
            "--structure" => out.structure = true,
            "--year" => {
                out.year = Some(
                    value("a year")?
                        .parse()
                        .map_err(|_| "--year needs a number".to_string())?,
                )
            }
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with('-') && s.len() > 1 => return Err(format!("unknown option {s}")),
            _ if part.is_none() => part = Some(PathBuf::from(a)),
            _ => return Err(format!("unexpected argument {a}")),
        }
    }
    out.part = part.ok_or("no part file given")?;
    out.properties = inventor_core::iprops::Options::of(&Value::Object(options))
        .map_err(|(field, why)| format!("--option {}: {why}", &field["options.".len()..]))?;
    if !out.references
        && !out.occurrences
        && !out.constraints
        && (out.plugin_reach || (out.root.is_some() && !is_assembly(&out.part)))
    {
        return Err("--reach and --root go with --references or --occurrences".into());
    }
    if out.references && out.occurrences {
        return Err("--references or --occurrences, not both".into());
    }
    let fusion = autodesk_core::System::of_file_name(&out.part.to_string_lossy())
        == Some(fusion_core::SYSTEM);
    if (out.designs || out.structure) && !fusion {
        return Err("--designs and --structure go with a Fusion file".into());
    }
    if out.check && !out.occurrences && !out.constraints && !out.features && !fusion {
        return Err(
            "--check goes with --occurrences, --constraints or --features, or with a Fusion file"
                .into(),
        );
    }
    if out.features
        && (out.references
            || out.occurrences
            || out.constraints
            || out.as_plugin
            || out.plan
            || !is_assembly(&out.part))
    {
        return Err("--features goes with an assembly alone".into());
    }
    if out.constraints
        && (out.references
            || out.occurrences
            || out.as_plugin
            || out.plan
            || !is_assembly(&out.part))
    {
        return Err("--constraints goes with an assembly alone".into());
    }
    let assembly = is_assembly(&out.part) || out.plan;
    if out.check_only && (!(assembly || fusion) || out.no_run || out.references || out.occurrences)
    {
        return Err(
            "--check-only goes with an assembly's or a Fusion file's design, without --no-run"
                .into(),
        );
    }
    if out.check_also.is_some() && (!out.check_only || out.as_plugin) {
        return Err("--check-also goes with --check-only, without --as-plugin".into());
    }
    if out.refused.is_some() && (!out.check_only || out.as_plugin) {
        return Err("--refused goes with --check-only, without --as-plugin".into());
    }
    if out.as_plugin && assembly && (out.references || out.occurrences) {
        return Err(
            "--as-plugin for an assembly goes with neither --references nor --occurrences".into(),
        );
    }
    if out.keep_history && !(out.as_plugin && assembly && !out.exact_only) {
        return Err(
            "--keep-history goes with --as-plugin for an assembly, without --exact-only".into(),
        );
    }
    if out.as_plugin {
        // an assembly's --no-run: the plugin when SolidCraft cannot be asked (assembly-unchecked)
        if out.emit == Emit::Step || (out.no_run && !assembly) || out.json {
            return Err("--as-plugin goes with neither --emit step, --no-run nor --json".into());
        }
        out.emit = Emit::Document;
    }
    if out.exact_only && !out.as_plugin {
        return Err("--exact-only goes with --as-plugin".into());
    }
    if out.depart.is_some() && (out.emit != Emit::Script || out.no_run || out.json) {
        return Err("--depart goes with the command script and its rebuild only".into());
    }
    Ok(out)
}

fn pretty(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(
        &mut out,
        serde_json::ser::PrettyFormatter::with_indent(b" "),
    );
    serde::Serialize::serialize(v, &mut ser).expect("JSON values always serialize");
    out
}

fn last_line(texts: &[&[u8]]) -> String {
    for t in texts {
        let text = String::from_utf8_lossy(t);
        if let Some(line) = text.lines().map(str::trim).rfind(|l| !l.is_empty()) {
            return line.to_string();
        }
    }
    "failed without a message".into()
}

/// Why a run failed: the error that names the step, with the lines that follow it (a kernel
/// check lists what it found on further lines); for a document the lines that name the
/// features it failed on ("NAME: reason; NAME: reason"); or else the last line.
fn failure(stderr: &[u8], stdout: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    match lines.iter().rposition(|l| l.starts_with("error: step ")) {
        Some(at) => lines[at..].join(" "),
        // a document: "error: N timeline feature(s) failed ..." and a line "NAME: reason" each
        None => match lines.iter().position(|l| l.starts_with("error: ")) {
            Some(at) if at + 1 < lines.len() => lines[at + 1..].join("; "),
            _ => last_line(&[stderr, stdout]),
        },
    }
}

struct Rebuilt {
    ok: bool,
    message: String,
    measure: Option<Measure>,
    /// SolidCraft's error for the first body it built but cannot measure.
    unmeasured: Option<String>,
}

/// Exit status when `solidcraft-cli` did not finish on the same input in an earlier run.
const STUCK: u8 = 4;

/// The commands of a script whose `params` the key of a kept answer leaves out: they cannot
/// change what SolidCraft measures or reports (bodies, timeline, errors, timings). The command
/// itself stays in the key, so a step number in an error ("error: step 53 ...") is the same
/// for every input with that key.
const KEY_IGNORES_PARAMS_OF: &[&str] = &["document.metadata.set", "component.metadata.set"];
/// The top-level keys of a design document the key of a kept answer leaves out, for the same
/// reason (an opened document's metadata is not checked and is no timeline entry; the
/// appearances colour its components and change no body).
const KEY_IGNORES_DOCUMENT_KEYS: &[&str] = &["metadata", "appearances"];
/// The keys of each of a design document's components the key leaves out: the part's
/// properties (its fields and its free properties), as with the design's.
const KEY_IGNORES_COMPONENT_KEYS: &[&str] = &["metadata", "properties"];
/// What stands in the key for the params left out.
const LEFT_OUT: &str = "(left out of the cache key)";

/// `input` as its answer is kept: a script or design document (the JSON value it starts
/// with; what follows, the bodies a script imports, stays as it is) without what
/// [`KEY_IGNORES_PARAMS_OF`], [`KEY_IGNORES_DOCUMENT_KEYS`] and [`KEY_IGNORES_COMPONENT_KEYS`]
/// name. `None` when nothing is left out (a STEP file, an input without metadata): the input
/// is its own key then.
fn for_key(input: &[u8]) -> Option<Vec<u8>> {
    let mut values = serde_json::Deserializer::from_slice(input).into_iter::<Value>();
    let mut value = values.next()?.ok()?;
    let end = values.byte_offset();
    let mut changed = false;
    match &mut value {
        Value::Array(commands) => {
            for c in commands.iter_mut() {
                let ignored = c["command"]
                    .as_str()
                    .is_some_and(|name| KEY_IGNORES_PARAMS_OF.contains(&name));
                if let (true, Some(c)) = (ignored, c.as_object_mut()) {
                    c.insert("params".into(), json!(LEFT_OUT));
                    changed = true;
                }
            }
        }
        Value::Object(document) if document.contains_key("format") => {
            for key in KEY_IGNORES_DOCUMENT_KEYS {
                changed |= document.shift_remove(*key).is_some();
            }
            let components = document.get_mut("components").and_then(Value::as_array_mut);
            for component in components
                .into_iter()
                .flatten()
                .filter_map(Value::as_object_mut)
            {
                for key in KEY_IGNORES_COMPONENT_KEYS {
                    changed |= component.shift_remove(*key).is_some();
                }
            }
        }
        _ => {}
    }
    if !changed {
        return None;
    }
    // written as the inputs are: a document without metadata is then its own key
    let mut out = pretty(&value);
    out.extend_from_slice(&input[end..]);
    Some(out)
}

/// The key under which `--cache` keeps the answer for `input` asked as `what`, and the key
/// it had before the metadata was left out of it (run 36), when that is another.
/// The SHA-256 of `bytes` in hexadecimal.
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn cache_keys(what: &str, input: &[u8]) -> (String, Option<String>) {
    let hash = |input: &[u8]| -> String {
        let mut hash = Sha256::new();
        hash.update(what.as_bytes());
        hash.update([0]);
        hash.update(input);
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    };
    match for_key(input) {
        Some(keyed) => (hash(&keyed), Some(hash(input))),
        None => (hash(input), None),
    }
}

/// What `solidcraft-cli` answers for `input`, asked once: with `--cache` the answer is kept
/// in that folder under the hash of `what` and `input` ([`cache_keys`]: without what cannot
/// change the answer), and taken from there the next time. SolidCraft is always given the
/// whole input.
/// The answer `--cache` keeps for `input` asked as `what` ([`asked`]), without asking.
fn kept(cache: Option<&Path>, what: &str, input: &[u8]) -> Option<Value> {
    let dir = cache?;
    let (key, before) = cache_keys(what, input);
    let read = |key: &str| {
        std::fs::read(dir.join(format!("{key}.json")))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    };
    if let Some(answer) = read(&key) {
        return Some(answer);
    }
    // an answer kept under the whole input's key before the metadata was left out of it is
    // for exactly this input: moved to the new key (the cache does not grow, and every other
    // input with that old key has this new key too)
    let old = before.as_deref()?;
    let answer = read(old)?;
    let _ = std::fs::rename(
        dir.join(format!("{old}.json")),
        dir.join(format!("{key}.json")),
    );
    Some(answer)
}

/// Whether `--cache` holds the mark of an input that did not finish for `input` asked as
/// `what` ([`asked`] ends the program for it).
fn marked(cache: Option<&Path>, what: &str, input: &[u8]) -> bool {
    let Some(dir) = cache else { return false };
    let (key, before) = cache_keys(what, input);
    std::iter::once(&key)
        .chain(before.as_ref())
        .any(|key| dir.join(format!("{key}.timeout")).exists())
}

/// `ask` gives the answer and whether it may be kept (not when the program could not be
/// started or was killed). While it runs, `folder/running` holds the hash; tools/check.py
/// reads it when it kills a part and writes HASH.timeout, and that input is not tried again.
fn asked(
    cache: Option<&Path>,
    folder: &Path,
    what: &str,
    input: &[u8],
    ask: impl FnOnce() -> (Value, bool),
) -> Value {
    let Some(dir) = cache else {
        return ask().0;
    };
    let (key, before) = cache_keys(what, input);
    // written beside and renamed: parts checked side by side may ask the same thing
    let keep = |answer: &Value| {
        let part = dir.join(format!("{key}.{}.part", std::process::id()));
        if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&part, answer.to_string()).is_ok()
        {
            let _ = std::fs::rename(&part, dir.join(format!("{key}.json")));
        }
    };
    if let Some(answer) = kept(cache, what, input) {
        return answer;
    }
    for key in std::iter::once(&key).chain(before.as_ref()) {
        if let Ok(seconds) = std::fs::read_to_string(dir.join(format!("{key}.timeout"))) {
            eprintln!(
                "no result after {} s in an earlier run on the same input (not tried again)",
                seconds.trim()
            );
            std::process::exit(STUCK.into());
        }
    }
    let mark = folder.join("running");
    let _ = std::fs::write(&mark, &key);
    let (answer, kept) = ask();
    let _ = std::fs::remove_file(&mark);
    // an answer about a part the key leaves out (a refused metadata value) is not kept: it
    // would be given for inputs it does not hold for
    let about_left_out = before.is_some()
        && KEY_IGNORES_PARAMS_OF
            .iter()
            .any(|name| answer.to_string().contains(&format!("({name})")));
    if kept && !about_left_out {
        keep(&answer);
    }
    answer
}

/// `solidcraft-cli eval FILE` in `folder`: its reply as it was printed (kept as text, so a
/// kept answer is read exactly as a new one), or why there is none, and whether the program
/// ran to its end (the answer then holds for every run on this file).
fn eval_once(folder: &Path, file: &str) -> (Result<String, String>, bool) {
    match Command::new(CLI)
        .current_dir(folder)
        .args(["eval", file])
        .output()
    {
        Err(e) => (Err(format!("{CLI}: {e}")), false),
        Ok(out) => (
            match serde_json::from_slice::<Value>(&out.stdout) {
                Ok(_) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
                Err(_) => Err(last_line(&[&out.stderr, &out.stdout])),
            },
            out.status.code().is_some(),
        ),
    }
}

/// The bodies measured in a reply of `solidcraft-cli eval` kept as text, `None` when there
/// are none.
fn measured(reply: &Value) -> Option<Measure> {
    Measure::from_reply(&serde_json::from_str(reply.as_str()?).ok()?)
}

/// `solidcraft-cli eval FILE` in `folder` for a file with the bytes `content`: its reply,
/// kept as text.
fn evaluated(
    folder: &Path,
    file: &str,
    content: &[u8],
    cache: Option<&Path>,
) -> Result<Value, String> {
    let mut answer = asked(cache, folder, "eval", content, || {
        let (reply, ran) = eval_once(folder, file);
        match reply {
            Ok(reply) => (json!({ "reply": reply }), ran),
            Err(e) => (json!({ "error": e }), ran),
        }
    });
    match answer["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(answer["reply"].take()),
    }
}

/// `solidcraft-cli eval FILE` in `folder` for a file with the bytes `content`: the bodies
/// measured, `None` when there are none.
fn eval(
    folder: &Path,
    file: &str,
    content: &[u8],
    cache: Option<&Path>,
) -> Result<Option<Measure>, String> {
    evaluated(folder, file, content, cache).map(|reply| measured(&reply))
}

/// `solidcraft-cli eval ROLL --in FILE` in `folder`: the reply for the design `file` with its
/// timeline rolled to just after the feature with the id `after`, as [`eval_once`].
fn eval_rolled_once(folder: &Path, file: &str, after: u64) -> (Result<String, String>, bool) {
    let roll = format!("{file}.roll.json");
    let script = json!([{ "command": "timeline.roll_to", "params": { "feature": after } }]);
    if let Err(e) = std::fs::write(folder.join(&roll), script.to_string()) {
        return (Err(format!("{roll}: {e}")), false);
    }
    let run = Command::new(CLI)
        .current_dir(folder)
        .args(["eval", &roll, "--in", file])
        .output();
    let _ = std::fs::remove_file(folder.join(&roll));
    match run {
        Err(e) => (Err(format!("{CLI}: {e}")), false),
        Ok(out) => (
            match serde_json::from_slice::<Value>(&out.stdout) {
                Ok(_) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
                Err(_) => Err(last_line(&[&out.stderr, &out.stdout])),
            },
            out.status.code().is_some(),
        ),
    }
}

/// `solidcraft-cli` as the plugin's host (`selfcheck::Host`): the plugin stages a document
/// through `evaluate` and asks `inspect.measure` and `document.inspect`; here `solidcraft-cli
/// eval` opens the same document and gives the same bodies and timeline in one reply (a
/// feature that fails is named in `timeline[].error`, what was built is measured), through
/// the answer cache. A body given as STEP is measured from its file (the plugin stages it
/// inside a document; the body is the same).
struct CliHost<'a> {
    folder: &'a Path,
    cache: Option<&'a Path>,
    /// The file the document is written to, and the stored solid's.
    input: &'a str,
    step_file: &'a str,
    /// The document that is open, as written.
    content: Vec<u8>,
}

impl CliHost<'_> {
    /// A reply kept as text, read; a reply that is an error is one.
    fn read(reply: Result<Value, String>) -> Result<Value, String> {
        let reply: Value =
            serde_json::from_str(reply?.as_str().unwrap_or("")).map_err(|e| e.to_string())?;
        match reply.get("error") {
            Some(e) => Err(e.as_str().map_or_else(|| e.to_string(), str::to_string)),
            None => Ok(reply),
        }
    }
}

impl inventor_core::selfcheck::Host for CliHost<'_> {
    fn open(&mut self, document: &Value, _: &[u8]) -> Result<(), String> {
        self.content = pretty(document);
        std::fs::write(self.folder.join(self.input), &self.content)
            .map_err(|e| format!("{}: {e}", self.input))
    }

    fn look(&mut self, after: Option<u64>) -> Result<Value, String> {
        let (folder, input) = (self.folder, self.input);
        Self::read(match after {
            None => evaluated(folder, input, &self.content, self.cache),
            Some(id) => {
                let mut answer = asked(
                    self.cache,
                    folder,
                    &format!("eval after {id}"),
                    &self.content,
                    || {
                        let (reply, ran) = eval_rolled_once(folder, input, id);
                        match reply {
                            Ok(reply) => (json!({ "reply": reply }), ran),
                            Err(e) => (json!({ "error": e }), ran),
                        }
                    },
                );
                match answer["error"].as_str() {
                    Some(e) => Err(e.to_string()),
                    None => Ok(answer["reply"].take()),
                }
            }
        })
    }

    fn solid(&mut self, step: &str, stored: bool) -> Result<Value, String> {
        if stored {
            return Self::read(evaluated(
                self.folder,
                self.step_file,
                step.as_bytes(),
                self.cache,
            ));
        }
        let file = format!(
            "{}.probe.step",
            self.input.trim_end_matches(".document.json")
        );
        std::fs::write(self.folder.join(&file), step).map_err(|e| format!("{file}: {e}"))?;
        let reply = evaluated(self.folder, &file, step.as_bytes(), self.cache);
        let _ = std::fs::remove_file(self.folder.join(&file));
        Self::read(reply)
    }
}

/// `--as-plugin`: what the plugin would hand the user for this part, for `NAME.plugin.json`.
/// The check is the plugin's own (`inventor_core::selfcheck::check`, with the plugin's budget):
/// the document is opened and measured, features SolidCraft cannot build are left out, a
/// fillet it refuses is asked another way, the result is compared with the stored solid;
/// only the host differs ([`CliHost`]). The choice is the plugin's rule (`oracle::given`).
/// Its option `content` is `checked`, or `exact` with `--exact-only`. `lost_features` names every lost feature,
/// `lost_that_count` those that stand in the way of the history. The document file is left
/// as the design the plugin would have at the end.
fn as_plugin(
    args: &Args,
    plan: &inventor_core::budget::Plan,
    part: Part,
    source: &inventor_core::Source,
    name: &str,
    input: &str,
    reference: &Result<inventor_core::Reference, Vec<String>>,
    step_file: &str,
) -> Value {
    use inventor_core::selfcheck::{self, Compared};
    let mut host = CliHost {
        folder: &args.outdir,
        cache: args.cache.as_deref(),
        input,
        step_file,
        content: Vec::new(),
    };
    let mut after = |feature: u32| source.body_after(feature, name);
    let mut document = inventor_core::document::write(&part, name);
    if plan.level == inventor_core::budget::Level::SketchesOnly {
        document.json = inventor_core::document::sketches_only(&document.json);
    }
    let planned = if args.exact_only {
        inventor_core::budget::exact_only(plan)
    } else {
        plan.clone()
    };
    let checked = selfcheck::planned(
        &planned, part, document, name, reference, &mut host, &mut after,
    );
    let _ = std::fs::write(args.outdir.join(input), pretty(&checked.document));
    let short = |text: &str| {
        text.lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(340)
            .collect::<String>()
    };
    let mut out =
        json!({ "lost_features": checked.lost(), "lost_that_count": checked.lost_that_count() });
    // the part's Inventor appearance, as the design's component has it
    if let Some(found) = &checked.part.appearance {
        out["appearance"] = found.facts();
    }
    if args.exact_only {
        out["exact_only"] = json!(true);
    }
    if let (Some(facts), Some(out)) = (selfcheck::facts(&checked).as_object(), out.as_object_mut())
    {
        out.extend(facts.clone());
    }
    if let Some(got) = &checked.history {
        out["document"] = got.to_json();
    }
    if let Some(want) = &checked.stored {
        out["stored"] = want.to_json();
    }
    match &checked.compared {
        Compared::NoReference(reasons) => out["blocked"] = json!(reasons),
        Compared::NoSolid(got) => {
            out["document"] = json!(got.as_ref().map(Measure::to_json));
            if let Some(got) = got.as_ref().filter(|g| oracle::builds_solid(Some(g))) {
                out["differences"] = json!([oracle::solid_where_none(got)]);
            }
        }
        Compared::Solid {
            verdict,
            differences,
            note,
            ..
        } => {
            out["verdict"] = json!(verdict.as_str());
            out["differences"] = json!(differences);
            out["notes"] = json!(note.iter().collect::<Vec<_>>());
            out["tolerance_mm"] = json!(checked.tolerance_mm);
        }
        Compared::Failed(why) => out["not_measured"] = json!(short(why)),
        Compared::Skipped => {}
    }
    // what the plugin leaves out of a part that is too large for its limits, and why
    if plan.over_budget() {
        out["over_budget"] = plan.facts();
    }
    let given = checked.given();
    out["gives"] = json!(given.as_str());
    out["reason"] = json!(given.reason());
    out
}

/// Replays `input` (a script or a document, already in `folder`) headless, saves it as
/// `design` there and measures it: `ok`, `message` and the measuring `reply`, and whether
/// the program ran to its end.
fn rebuild_once(folder: &Path, input: &str, design: &str, emit: Emit) -> (Value, bool) {
    let failed = |message: String, ran: bool| (json!({ "ok": false, "message": message }), ran);
    let target = folder.join(design);
    if target.exists() && std::fs::remove_file(&target).is_err() {
        return failed(
            format!("{design} is in the way and cannot be removed"),
            false,
        );
    }
    let mut run = Command::new(CLI);
    run.current_dir(folder).arg("run");
    match emit {
        Emit::Script | Emit::Step => run.arg(input),
        Emit::Document => run.args(["--in", input]),
    };
    let run = match run.args(["--save", design, "--quiet"]).output() {
        Ok(out) => out,
        Err(e) => return failed(format!("{CLI}: {e}"), false),
    };
    let ran = run.status.code().is_some();
    if !run.status.success() || !target.exists() {
        return failed(failure(&run.stderr, &run.stdout), ran);
    }
    let (reply, evaluated) = eval_once(folder, design);
    let answer = match reply.map(Value::String) {
        Ok(reply) if measured(&reply).is_some() => {
            json!({ "ok": true, "message": "", "reply": reply })
        }
        Ok(_) => json!({ "ok": true, "message": "rebuilt, but it has no body" }),
        Err(e) => {
            json!({ "ok": true, "message": format!("rebuilt, but it could not be measured: {e}") })
        }
    };
    (answer, ran && evaluated)
}

/// The rebuild of `input` (a script or a document, already in `folder`), measured. `beside`
/// is what the script reads from files of its own (the bodies it imports): an answer is kept
/// for the script together with them.
fn rebuild(
    folder: &Path,
    input: &str,
    design: &str,
    emit: Emit,
    cache: Option<&Path>,
    beside: &[u8],
) -> Rebuilt {
    let mut content = std::fs::read(folder.join(input)).unwrap_or_default();
    content.extend_from_slice(beside);
    let what = if emit == Emit::Document {
        "run document"
    } else {
        "run script"
    };
    let answer = asked(cache, folder, what, &content, || {
        rebuild_once(folder, input, design, emit)
    });
    Rebuilt {
        ok: answer["ok"] == true,
        message: answer["message"].as_str().unwrap_or_default().to_string(),
        measure: measured(&answer["reply"]),
        unmeasured: unmeasured_body(&answer["reply"]),
    }
}

/// The error of the first body in a reply of `solidcraft-cli eval` kept as text that
/// SolidCraft could not measure (`bodies[].error`; such a body has no volume).
fn unmeasured_body(reply: &Value) -> Option<String> {
    let reply: Value = serde_json::from_str(reply.as_str()?).ok()?;
    reply["bodies"]
        .as_array()?
        .iter()
        .find_map(|b| b["error"].as_str().map(str::to_string))
}

/// The check of a rebuild against the stored solid, or against the bounding box of its
/// vertices when there is no reference (weak: `bbox only`). JSON for the report and a few
/// words for the summary line.
fn check(
    folder: &Path,
    reference: &Result<inventor_core::Reference, Vec<String>>,
    step_file: &str,
    file_bbox: Option<&[V3; 2]>,
    rebuilt: &Rebuilt,
    imported: bool,
    cache: Option<&Path>,
) -> (Value, String) {
    // the stored solid as SolidCraft reads it, or why it is no reference
    let stored: Result<Measure, Vec<String>> = match reference {
        Err(reasons) => Err(reasons.clone()),
        Ok(r) => match eval(folder, step_file, r.step.as_ref(), cache) {
            Err(e) => Err(vec![format!(
                "SolidCraft cannot measure the stored solid: {e}"
            )]),
            Ok(None) => Err(vec!["SolidCraft finds no body in the stored solid".into()]),
            Ok(Some(m)) => {
                let why = oracle::unusable(&m, r.solids, r.faces);
                if why.is_empty() {
                    Ok(m.with_pieces(r.pieces))
                } else {
                    Err(why)
                }
            }
        },
    };
    let blocked = stored.as_ref().err().cloned().unwrap_or_default();
    let built = rebuilt.measure.as_ref();
    // kept beside the real check for tests that held parts to it before the reference existed
    let bbox = rebuilt
        .ok
        .then(|| oracle::bbox_only(file_bbox, built.map(Measure::bbox).as_ref()));
    let tolerance = reference
        .as_ref()
        .map_or_else(|_| oracle::Tolerance::default(), |r| r.tolerance);
    // a file with no solid body: whether the history builds one, when that is known (a body
    // SolidCraft cannot measure might be one)
    let known = rebuilt.ok
        && rebuilt.unmeasured.is_none()
        && (built.is_some() || rebuilt.message == "rebuilt, but it has no body");
    if known && oracle::no_solid(&blocked) {
        let (verdict, differences, words) = match built.filter(|b| oracle::builds_solid(Some(b))) {
            Some(b) => {
                let d = oracle::solid_where_none(b);
                ("differs", vec![d.clone()], format!("differs: {d}"))
            }
            None => (
                "no solid",
                Vec::new(),
                "no solid (the file holds no solid body and the history builds none; nothing is compared)".to_string(),
            ),
        };
        let json = json!({ "kind": "no solid", "verdict": verdict, "differences": differences, "blocked": blocked,
                           "note": "the file holds no solid body: nothing is compared, and the part is never counted as exact",
                           "rebuilt": built.map(Measure::to_json), "bbox_only": bbox });
        return (json, words);
    }
    match stored {
        Ok(want) => {
            let (verdict, differences, note) = if !rebuilt.ok {
                ("rebuild failed", Vec::new(), None)
            } else {
                let (v, d) = oracle::verdict(&want, built, &tolerance);
                let notes: Vec<String> = oracle::note(&want, built, v)
                    .into_iter()
                    .chain(oracle::gap_note(&want, built, &tolerance))
                    .collect();
                (
                    v.as_str(),
                    d,
                    Some(notes.join("; ")).filter(|n| !n.is_empty()),
                )
            };
            // the tolerance the verdict used: with the gap SolidCraft reports on the stored body
            let edge_gap = oracle::edge_gap(&want, &tolerance);
            let tolerance = oracle::Tolerance {
                mm: oracle::tolerance_mm(&want, &tolerance),
                ..tolerance
            };
            let words = match verdict {
                "exact" | "within tolerance" if imported => format!(
                    "import only (the body is brought in whole and is {verdict}; no feature was rebuilt)"
                ),
                "exact" => "exact (equals the stored solid)".to_string(),
                "within tolerance" => format!(
                    "within tolerance (equals the stored solid within its tolerance of {} mm: {})",
                    tolerance.mm,
                    differences.join(", ")
                ),
                "differs" => format!("differs from the stored solid: {}", differences.join(", ")),
                _ => "the stored solid is the reference".to_string(),
            };
            let words = match &note {
                Some(n) => format!("{words}; {n}"),
                None => words,
            };
            let json = json!({ "kind": "stored solid", "file": step_file, "verdict": verdict, "import_only": imported, "differences": differences,
                               "notes": note.into_iter().collect::<Vec<_>>(),
                               "tolerance_mm": tolerance.mm, "approximated_mm3": tolerance.approximated_mm3, "gap_mm": tolerance.gap_mm, "edge_gap_mm": edge_gap, "edge_off_mm": tolerance.edge_off_mm,
                               "stored": want.to_json(), "rebuilt": built.map(Measure::to_json), "bbox_only": bbox });
            (json, words)
        }
        Err(_) => {
            let verdict = bbox.clone();
            let words = format!(
                "no reference ({}){}",
                blocked.join(", "),
                verdict
                    .as_ref()
                    .map(|v| format!(", {v} (weak)"))
                    .unwrap_or_default()
            );
            let json = json!({ "kind": oracle::BBOX_ONLY, "weak": true, "blocked": blocked, "verdict": verdict,
                               "note": "the stored solid cannot be carried over; only the bounding box of its vertices is compared, which does not show that the part is correct",
                               "stored_vertices_bbox": file_bbox, "rebuilt": built.map(Measure::to_json), "bbox_only": bbox });
            (json, words)
        }
    }
}

/// Whether what SolidCraft was given holds bodies brought in whole and no feature that makes
/// or shapes a body: such a design equals the stored solid without any history being rebuilt.
fn import_only(output: &Value, emit: Emit) -> bool {
    let kinds: Vec<&str> = match emit {
        Emit::Document => output["features"]
            .as_array()
            .map(|f| f.iter().filter_map(|f| f["type"].as_str()).collect())
            .unwrap_or_default(),
        _ => output
            .as_array()
            .map(|c| c.iter().filter_map(|c| c["command"].as_str()).collect())
            .unwrap_or_default(),
    };
    let import = |k: &&str| matches!(*k, "import" | "file.insert_step");
    kinds.iter().any(import)
        && !kinds.iter().any(|k| {
            !import(k) && (emit == Emit::Document && *k != "sketch" || k.starts_with("solid."))
        })
}

/// The most commands left out of one script because SolidCraft refused them.
const MAX_REFUSED: usize = 50;

/// When the run stopped at a command SolidCraft refuses: the commands to leave out (a sketch
/// constraint or a feature alone; for anything else inside a sketch the whole sketch, because
/// the ids of what follows count on it) and the loss item that says so.
fn refused(script: &Value, r: &Rebuilt) -> Option<(std::ops::Range<usize>, Value)> {
    if r.ok {
        return None;
    }
    let commands = script.as_array()?;
    let rest = r.message.split_once("step ")?.1;
    let (number, rest) = rest.split_once(" (")?;
    let (command, reason) = rest.split_once("): ")?;
    let at = number.parse::<usize>().ok()?.checked_sub(1)?;
    if commands.get(at)?["command"] != command {
        return None;
    }
    let reason: String = reason.chars().take(300).collect();
    let is = |c: &Value, name: &str| c["command"] == name;
    let sketch = || {
        let start = commands[..=at]
            .iter()
            .rposition(|c| is(c, "sketch.create"))?;
        let end = start
            + commands[start..]
                .iter()
                .position(|c| is(c, "sketch.finish"))?;
        Some((
            start..end + 1,
            commands[start]["params"]["name"]
                .as_str()
                .unwrap_or("")
                .to_string(),
        ))
    };
    let (range, subject, message, code) = if command.starts_with("sketch.constraint.")
        || command == "sketch.dimension"
    {
        let name = sketch()?.1;
        let what = match command.strip_prefix("sketch.constraint.") {
            Some(kind) => format!("a {} constraint", kind.replace('_', " or ")),
            None => format!(
                "dimension {}",
                commands[at]["params"]["value"].as_str().unwrap_or("")
            ),
        };
        let message =
            format!("{what} in sketch {name} is left out: SolidCraft refused it ({reason})");
        (at..at + 1, name, message, "constraint-refused")
    } else if command.starts_with("sketch.") {
        let (range, name) = sketch()?;
        let message =
            format!("sketch {name} is left out: SolidCraft refused a part of it ({reason})");
        (range, name, message, "sketch-refused")
    } else if command == "file.insert_step" {
        // with the commands that move the import out of its component (and give it its
        // name, when it was brought in under another)
        let group = || {
            commands[at + 1..].iter().take_while(|c| {
                c["command"]
                    .as_str()
                    .is_some_and(|c| c.starts_with("component.") || c == "timeline.rename")
            })
        };
        let renamed = group().find(|c| c["command"] == "timeline.rename");
        let name = renamed
            .map_or(&commands[at]["params"]["name"], |c| &c["params"]["name"])
            .as_str()
            .unwrap_or("")
            .to_string();
        let more = group().count();
        let message = format!(
                "feature {name} is left out: SolidCraft could not read the body it brings in ({reason})"
            );
        (at..at + 1 + more, name, message, "feature-refused")
    } else if command.starts_with("solid.") {
        let name = commands[at]["params"]["name"]
            .as_str()
            .unwrap_or("")
            .to_string();
        // a split goes with the command that removes the piece it cuts off
        let more = match command {
            "solid.split_body" => commands[at + 1..]
                .iter()
                .take_while(|c| {
                    c["command"] == "solid.remove"
                        && c["params"]["bodies"][0] == commands[at]["params"]["body_name"]
                })
                .count(),
            _ => 0,
        };
        let message =
            format!("feature {name} is left out: SolidCraft could not build it ({reason})");
        (at..at + 1 + more, name, message, "feature-refused")
    } else {
        return None;
    };
    let loss = inventor_core::model::Loss {
        severity: "dropped",
        subject,
        message,
        code,
    };
    Some((range, inventor_core::loss_items(&[loss]).remove(0)))
}

/// The rebuild of `commands` as a script of its own beside the part's (`NAME.probe.json`),
/// measured; the files are removed again.
fn probe(
    folder: &Path,
    name: &str,
    commands: &[Value],
    cache: Option<&Path>,
    beside: &[u8],
) -> Option<Rebuilt> {
    let input = format!("{name}.probe.json");
    let design = format!("{name}.probe.sc");
    std::fs::write(
        folder.join(&input),
        pretty(&Value::Array(commands.to_vec())),
    )
    .ok()?;
    let r = rebuild(folder, &input, &design, Emit::Script, cache, beside);
    let _ = std::fs::remove_file(folder.join(&input));
    let _ = std::fs::remove_file(folder.join(&design));
    Some(r)
}

/// When the script ran to its end but left a body SolidCraft cannot measure (`solid.fillet`
/// does that on some parts and reports no error): the feature whose step leaves the first
/// such body, to leave out like a refused one, and the loss item that says so. Found by
/// running the script up to one feature and up to another, halving the range each time
/// (docs/inventor/MAPPING.md "What SolidCraft refuses").
fn unmeasured(
    folder: &Path,
    name: &str,
    script: &Value,
    r: &Rebuilt,
    cache: Option<&Path>,
    beside: &[u8],
) -> Option<(std::ops::Range<usize>, Value)> {
    let reason: String = r
        .unmeasured
        .as_ref()
        .filter(|_| r.ok)?
        .chars()
        .take(300)
        .collect();
    let commands = script.as_array()?;
    let features: Vec<usize> = (0..commands.len())
        .filter(|&i| {
            commands[i]["command"]
                .as_str()
                .is_some_and(|c| c.starts_with("solid."))
        })
        .collect();
    // whether the script up to command `end` (not included) leaves such a body
    let bad = |end: usize| {
        probe(folder, name, &commands[..end], cache, beside)
            .is_some_and(|r| r.ok && r.unmeasured.is_some())
    };
    // after features[good] the bodies are measured (-1: before the first), after features[at] not
    let (mut good, mut at) = (-1_isize, features.len() as isize - 1);
    while at - good > 1 {
        let middle = (good + at) / 2;
        if bad(features[middle as usize] + 1) {
            at = middle;
        } else {
            good = middle;
        }
    }
    let found = features.get(usize::try_from(at).ok()?).copied();
    // a body brought in whole can be the one: then no feature is to blame
    let found = found.filter(|&i| good >= 0 || !bad(i));
    let at = found?;
    let subject = commands[at]["params"]["name"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let loss = inventor_core::model::Loss {
        severity: "dropped",
        message: format!(
            "feature {subject} is left out: SolidCraft built it without an error, but cannot measure the body it leaves ({reason})"
        ),
        subject,
        code: "feature-refused",
    };
    Some((at..at + 1, inventor_core::loss_items(&[loss]).remove(0)))
}

/// The most fillets asked of SolidCraft another way in one part.
const MAX_WAYS: usize = 8;

/// What [`another_way`] works on.
struct Asking<'a> {
    args: &'a Args,
    /// The part's name and its bytes.
    name: &'a str,
    source: &'a inventor_core::Source,
    /// The edge projections SolidCraft refused and the fillets already asked another way.
    avoid: &'a [(String, V3)],
    ways: &'a [(String, FilletWay)],
    /// What SolidCraft refused so far in the script.
    left_out: &'a [LeftOut],
    /// The sketches put on their own planes because SolidCraft refused their face.
    freed: &'a [Freed],
    beside: &'a [u8],
}

/// For the fillet command `fillet` that SolidCraft refuses as the file has it: another way
/// to ask for it whose body SolidCraft builds **and** measures equal to the body the file
/// had just after the fillet's own step (the stored solid's history), with the part converted
/// that way. `None` when there is none, or when it cannot be proven: no body of that moment
/// in the file, more than one, or SolidCraft does not read it whole (docs/inventor/MAPPING.md "A fillet
/// SolidCraft refuses, asked for another way").
fn another_way(a: &Asking<'_>, part: &Part, fillet: &str) -> Option<(FilletWay, Part)> {
    let (folder, cache) = (a.args.outdir.as_path(), a.args.cache.as_deref());
    let at = part
        .steps
        .iter()
        .position(|s| matches!(s, Step::Fillet(f) if f.name == fillet))?;
    let Step::Fillet(asked) = &part.steps[at] else {
        return None;
    };
    let feature = asked.feature?;
    // a mirror or a pattern that repeats the fillet names it: it would repeat one edge only
    let repeated = inventor_core::script::write(part, a.name).iter().any(|c| {
        c["params"]["features"]
            .as_array()
            .is_some_and(|names| names.iter().any(|n| n == fillet))
    });
    let mut ways = vec![FilletWay::PickedOnly];
    if asked.edges.len() > 1 && !repeated {
        ways.push(FilletWay::EdgeByEdge);
    }
    // the body the file had after the fillet, as SolidCraft measures it
    let after = a.source.body_after(feature, a.name).ok()?;
    let step = format!("{}.probe.step", a.name);
    std::fs::write(folder.join(&step), &after.step).ok()?;
    let want = eval(folder, &step, after.step.as_ref(), cache)
        .ok()
        .flatten();
    let _ = std::fs::remove_file(folder.join(&step));
    let want = want
        .filter(|m| oracle::unusable(m, after.solids, after.faces).is_empty())?
        .with_pieces(after.pieces);
    let (input, design) = match a.args.emit {
        Emit::Document => (
            format!("{}.probe.document.json", a.name),
            format!("{}.probe.sc", a.name),
        ),
        _ => (
            format!("{}.probe.json", a.name),
            format!("{}.probe.sc", a.name),
        ),
    };
    let mut found = None;
    for way in ways {
        let mut asking = a.ways.to_vec();
        asking.push((fillet.to_string(), way));
        let Ok(converted) = a.source.import_with(a.avoid, &asking) else {
            continue;
        };
        // the part up to the last step of the fillet's feature
        let Some(end) = converted
            .steps
            .iter()
            .rposition(|s| matches!(s, Step::Fillet(f) if f.feature == Some(feature)))
        else {
            continue;
        };
        let mut probe = converted.clone();
        probe.steps.truncate(end + 1);
        let text = match a.args.emit {
            Emit::Document => inventor_core::document::write(&probe, a.name).json,
            _ => {
                let mut commands = inventor_core::script::write(&probe, a.name);
                free_again(&mut commands, &probe, a.freed, &mut Vec::new());
                leave_out_again(&mut commands, a.left_out.to_vec(), &mut Vec::new());
                Value::Array(commands)
            }
        };
        if std::fs::write(folder.join(&input), pretty(&text)).is_err() {
            break;
        }
        let r = rebuild(folder, &input, &design, a.args.emit, cache, a.beside);
        // equal, or as equal as a body with approximated faces can be shown to be
        let equal = oracle::verdict(&want, r.measure.as_ref(), &after.tolerance).0
            != oracle::Verdict::Differs;
        if r.ok && r.unmeasured.is_none() && equal {
            found = Some((way, converted));
            break;
        }
    }
    let _ = std::fs::remove_file(folder.join(&input));
    let _ = std::fs::remove_file(folder.join(&design));
    found
}

/// The most edge projections converted another way because SolidCraft refused them.
const MAX_AVOIDED: usize = 12;

/// When the run stopped at the projection of a body edge: the sketch it is in and the point
/// given for the edge.
fn refused_projection(script: &Value, r: &Rebuilt) -> Option<(String, [f64; 3])> {
    if r.ok {
        return None;
    }
    let commands = script.as_array()?;
    let (number, rest) = r.message.split_once("step ")?.1.split_once(" (")?;
    let at = number.parse::<usize>().ok()?.checked_sub(1)?;
    if !rest.starts_with("sketch.project)") || commands.get(at)?["command"] != "sketch.project" {
        return None;
    }
    let point = commands[at]["params"]["refs"][0]["edge"].as_array()?;
    let point = [
        point.first()?.as_f64()?,
        point.get(1)?.as_f64()?,
        point.get(2)?.as_f64()?,
    ];
    let sketch = commands[..at]
        .iter()
        .rfind(|c| c["command"] == "sketch.create")?;
    Some((sketch["params"]["name"].as_str()?.to_string(), point))
}

/// When the run stopped at the `sketch.create` of a sketch placed on a face (SolidCraft finds
/// no flat face at the point, or more than one): the command's place, the sketch's name and
/// what SolidCraft says.
fn refused_face(script: &Value, r: &Rebuilt) -> Option<(usize, String, String)> {
    if r.ok {
        return None;
    }
    let commands = script.as_array()?;
    let (number, rest) = r.message.split_once("step ")?.1.split_once(" (")?;
    let at = number.parse::<usize>().ok()?.checked_sub(1)?;
    let create = commands.get(at)?;
    if !rest.starts_with("sketch.create)") || create["command"] != "sketch.create" {
        return None;
    }
    create["params"]["plane"].get("face")?;
    let reason = rest.split_once("): ").map_or("", |(_, reason)| reason);
    Some((
        at,
        create["params"]["name"].as_str()?.to_string(),
        reason.chars().take(300).collect(),
    ))
}

/// A sketch SolidCraft does not open on the face picked for it, and the loss item that says so.
#[derive(Clone)]
struct Freed {
    sketch: String,
    loss: Value,
}

/// Puts a `sketch.create` on a face pick on the sketch's own plane instead, which is the plane
/// a design document keeps beside the pick and SolidCraft opens the sketch on when the pick
/// finds no face (docs/inventor/MAPPING.md "What SolidCraft refuses"). False when the part has no such
/// sketch on a face.
fn free(create: &mut Value, part: &Part) -> bool {
    let plane = part.steps.iter().find_map(|s| match s {
        Step::Sketch(s) if create["params"]["name"] == s.name.as_str() => {
            Some(inventor_core::script::free_plane(s))
        }
        _ => None,
    });
    let (Some(plane), Some(params)) = (plane, create["params"].as_object_mut()) else {
        return false;
    };
    if params.get("plane").and_then(|p| p.get("face")).is_none() {
        return false;
    }
    params.insert("plane".into(), plane);
    params.remove("project_edges");
    true
}

/// Does in a newly converted script what was done for the sketches in `freed` before.
fn free_again(commands: &mut [Value], part: &Part, freed: &[Freed], loss: &mut Vec<Value>) {
    for f in freed {
        let create = commands
            .iter_mut()
            .find(|c| c["command"] == "sketch.create" && c["params"]["name"] == f.sketch.as_str());
        if create.is_some_and(|c| free(c, part)) {
            loss.push(f.loss.clone());
        }
    }
}

/// The commands from `sketch.create` to `sketch.finish` of the sketch with that name.
fn sketch_range(commands: &[Value], name: &str) -> Option<std::ops::Range<usize>> {
    let start = commands
        .iter()
        .position(|c| c["command"] == "sketch.create" && c["params"]["name"] == name)?;
    let end = start
        + commands[start..]
            .iter()
            .position(|c| c["command"] == "sketch.finish")?;
    Some(start..end + 1)
}

/// The sketch a command inside a sketch belongs to.
fn sketch_at(commands: &[Value], at: usize) -> Option<String> {
    let open = commands[..=at]
        .iter()
        .rposition(|c| c["command"] == "sketch.create")?;
    if commands[open..at]
        .iter()
        .any(|c| c["command"] == "sketch.finish")
    {
        return None;
    }
    Some(commands[open]["params"]["name"].as_str()?.to_string())
}

/// Commands left out of a script and their loss item; `sketch`: the sketch they were in.
#[derive(Clone)]
struct LeftOut {
    sketch: Option<String>,
    commands: Vec<Value>,
    loss: Value,
}

/// Leaves out of a newly converted script what SolidCraft refused in the one before, as far
/// as it is still there (in the same sketch, command for command).
fn leave_out_again(
    commands: &mut Vec<Value>,
    before: Vec<LeftOut>,
    loss: &mut Vec<Value>,
) -> Vec<LeftOut> {
    let mut kept = Vec::new();
    for item in before {
        let within = match &item.sketch {
            Some(name) => sketch_range(commands, name),
            None => Some(0..commands.len()),
        };
        let n = item.commands.len();
        let found = within.and_then(|w| {
            (w.start..(w.end + 1).saturating_sub(n).max(w.start))
                .find(|&i| commands.get(i..i + n) == Some(&item.commands[..]))
        });
        if let Some(i) = found {
            commands.drain(i..i + n);
            loss.push(item.loss.clone());
            kept.push(item);
        }
    }
    kept
}

/// Exit status when the stored solid cannot be carried over.
const NO_REFERENCE: u8 = 3;

/// `--emit step`: the solid stored in the part as `NAME.step`, or the reasons why not.
fn stored_solid(args: &Args, name: &str, data: &[u8]) -> Result<u8, String> {
    let solid = match inventor_core::stored_solid(data, args.year) {
        Ok(solid) => solid,
        Err(blocked) => {
            if args.json {
                println!("{}", json!({ "no_reference": blocked.reasons }));
            } else {
                println!("{name}: no reference ({blocked})");
            }
            return Ok(NO_REFERENCE);
        }
    };
    let text = inventor_core::step::write(&solid, name);
    let counts = json!({
        "version": solid.version,
        "version_known": solid.version_known,
        "solids": solid.solids.len(),
        "faces": solid.faces.len(),
        "edges": solid.edges.len(),
        "vertices": solid.points.len(),
        "other_bodies_left_out": solid.other_bodies,
        "tolerance_mm": oracle::Tolerance::of(&solid).mm,
    });
    if args.json {
        let mut out = counts;
        out["step"] = Value::String(text);
        println!("{out}");
        return Ok(0);
    }
    std::fs::create_dir_all(&args.outdir).map_err(|e| format!("{}: {e}", args.outdir.display()))?;
    let file = format!("{name}.step");
    std::fs::write(args.outdir.join(&file), text).map_err(|e| format!("{file}: {e}"))?;
    let mut summary = format!(
        "{name}: stored solid written to {file}: {} solids, {} faces, {} edges, {} vertices",
        solid.solids.len(),
        solid.faces.len(),
        solid.edges.len(),
        solid.points.len()
    );
    if solid.other_bodies > 0 {
        summary += &format!(
            ", {} bodies that are not solids of the part left out",
            solid.other_bodies
        );
    }
    if !solid.version_known {
        summary += &format!(
            ", stream version {} is outside the tested range",
            solid.version
        );
    }
    println!("{summary}");
    Ok(0)
}

fn is_assembly(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("iam"))
}

/// The tree of an assembly as the finder sees it: the project root, the assembly's path
/// below it, the folder and the report.
fn found(
    args: &Args,
) -> Result<
    (
        PathBuf,
        Vec<String>,
        inventor_core::finder::Disk,
        inventor_core::finder::Report,
    ),
    String,
> {
    use inventor_core::finder::{self, DiskSource, PluginReach};
    let (root, at, disk) = located(args)?;
    let report = if args.plugin_reach {
        let top_dir = at[..at.len() - 1].to_vec();
        let reach = PluginReach {
            source: DiskSource {
                dir: disk.on_disk(&top_dir),
            },
            top: top_dir,
        };
        finder::find(&at, &reach, Some(&disk))
    } else {
        finder::find(&at, &disk, None)
    };
    Ok((root, at, disk, report))
}

/// Where an assembly is: the project root, the assembly's path below it and the folder.
fn located(args: &Args) -> Result<(PathBuf, Vec<String>, inventor_core::finder::Disk), String> {
    use inventor_core::finder::{self, Disk};
    let file =
        std::fs::canonicalize(&args.part).map_err(|e| format!("{}: {e}", args.part.display()))?;
    let top = match &args.root {
        Some(r) => Some(std::fs::canonicalize(r).map_err(|e| format!("{}: {e}", r.display()))?),
        None => None,
    };
    if let Some(t) = &top {
        if !file.starts_with(t) {
            return Err(format!(
                "{} is not below --root {}",
                args.part.display(),
                t.display()
            ));
        }
    }
    let root = finder::project_root(&file, top.as_deref());
    let names =
        |p: &Path| -> Vec<String> { p.iter().map(|c| c.to_string_lossy().into_owned()).collect() };
    let at = names(file.strip_prefix(&root).unwrap_or(&file));
    let disk = Disk::new(&root);
    Ok((root, at, disk))
}

/// How far a stored box may be from the measured one (mm).
const BOX_TOLERANCE: f64 = 0.01;
/// How many points a `--check` may move before it gives up on the larger sub-assemblies.
const CHECK_BUDGET: u64 = 400_000_000;

/// The points that bound a part from inside (on its solid) and the further ones that bound
/// it from outside ([`inventor_core::brep::Solid::reach`]).
struct PartPoints {
    on: Vec<[f64; 3]>,
    around: Vec<[f64; 3]>,
    /// The vertices only, found without reading the solid: no bound from outside.
    vertices_only: bool,
    /// The part holds bodies that are not solids of it (surfaces, construction bodies).
    other_bodies: bool,
}

#[derive(Clone, Copy)]
struct Extent {
    inner: [[f64; 3]; 2],
    outer: [[f64; 3]; 2],
}

impl Extent {
    const EMPTY: Extent = Extent {
        inner: [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]],
        outer: [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]],
    };
    fn grow(b: &mut [[f64; 3]; 2], p: [f64; 3]) {
        for i in 0..3 {
            b[0][i] = b[0][i].min(p[i]);
            b[1][i] = b[1][i].max(p[i]);
        }
    }
    fn empty(&self) -> bool {
        self.inner[0][0] > self.inner[1][0]
    }
}

struct Checker<'a> {
    disk: &'a inventor_core::finder::Disk,
    report: &'a inventor_core::finder::Report,
    read: &'a [Option<Vec<inventor_core::occurrences::Occurrence>>],
    parts: std::collections::HashMap<String, Result<std::rc::Rc<PartPoints>, String>>,
    budget: u64,
    /// Of the check under way: how many levels of sub-assemblies it went through, and
    /// whether a placement on the way turned its document.
    levels: usize,
    turned: bool,
}

impl Checker<'_> {
    fn part(&mut self, path: &[String]) -> Result<std::rc::Rc<PartPoints>, String> {
        use inventor_core::finder::Folder;
        let key = path.join("/");
        if let Some(known) = self.parts.get(&key) {
            return known.clone();
        }
        let load = || -> Result<PartPoints, String> {
            let data = self.disk.read(path).ok_or("the part cannot be read")?;
            let source = inventor_core::Source::open(&data, None)
                .map_err(|_| "the part cannot be read".to_string())?;
            match source.stored_solid() {
                Ok(solid) if !solid.points.is_empty() => {
                    let mut on = solid.points.clone();
                    on.extend(solid.inner.iter().flatten().copied());
                    let mut around = solid.reach().split_off(on.len());
                    // faces that can bulge beyond their edges: a box around the whole surface
                    let mut cube = |c: [f64; 3], r: f64| {
                        for k in 0..8 {
                            around.push(std::array::from_fn(|i| {
                                c[i] + if k >> i & 1 == 1 { r } else { -r }
                            }));
                        }
                    };
                    for f in &solid.faces {
                        match solid.surfaces.get(f.surface) {
                            Some(inventor_core::brep::Surface::Sphere {
                                centre, radius, ..
                            }) => cube(*centre, radius.abs()),
                            Some(inventor_core::brep::Surface::Torus {
                                centre,
                                major,
                                minor,
                                ..
                            }) => cube(*centre, major.abs() + minor.abs()),
                            Some(inventor_core::brep::Surface::Spline(net)) => {
                                for p in &net.points {
                                    cube(*p, net.tolerance);
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(PartPoints {
                        on,
                        around,
                        vertices_only: false,
                        other_bodies: solid.other_bodies > 0,
                    })
                }
                Ok(_) => Err("the part has no solid body".into()),
                Err(blocked)
                    if blocked
                        .reasons
                        .iter()
                        .any(|r| r == inventor_core::brep::NO_SOLID) =>
                {
                    Err("the part has no solid body".into())
                }
                Err(_) => {
                    let file = inventor_core::container::PartFile::open(&data, None)
                        .map_err(|_| "the part cannot be read".to_string())?;
                    let brep = file
                        .inflated(inventor_core::SOLID_SEGMENT)
                        .ok()
                        .flatten()
                        .ok_or("the part's stored solid cannot be read")?;
                    let on = inventor_core::oracle::vertices(&brep);
                    if on.is_empty() {
                        return Err("the part's stored solid cannot be read".into());
                    }
                    Ok(PartPoints {
                        on,
                        around: Vec::new(),
                        vertices_only: true,
                        other_bodies: false,
                    })
                }
            }
        };
        let got = load().map(std::rc::Rc::new);
        self.parts.insert(key, got.clone());
        got
    }

    /// Grows `extent` by everything the document of reference `r` of assembly `a` holds,
    /// placed by `at`; an error names what keeps the extent from being whole.
    fn add(
        &mut self,
        a: usize,
        r: usize,
        at: &inventor_core::occurrences::Placement,
        extent: &mut Extent,
        depth: usize,
    ) -> Result<(), String> {
        use inventor_core::assembly::Kind;
        use inventor_core::occurrences::Placement;
        let listed = &self.report.assemblies[a];
        let reference = &listed
            .document
            .as_ref()
            .map_err(|_| "a sub-assembly cannot be read".to_string())?
            .references[r];
        let Some(path) = listed.outcomes[r].file().cloned() else {
            return Err("a file of it is not found".into());
        };
        match reference.kind {
            Kind::Other => Err("it places a file that is neither a part nor an assembly".into()),
            Kind::Part => {
                let points = self.part(&path)?;
                if points.vertices_only {
                    return Err("the stored solid of a part of it cannot be read".into());
                }
                let n = (points.on.len() + points.around.len()) as u64;
                if n > self.budget {
                    return Err("too large to check".into());
                }
                self.budget -= n;
                for p in &points.on {
                    let q = at.apply(*p);
                    Extent::grow(&mut extent.inner, q);
                    Extent::grow(&mut extent.outer, q);
                }
                for p in &points.around {
                    Extent::grow(&mut extent.outer, at.apply(*p));
                }
                Ok(())
            }
            Kind::Assembly => {
                let Some(sub) = listed.follows[r] else {
                    return Err(if listed.cycle[r] {
                        "it contains itself"
                    } else {
                        "a sub-assembly cannot be read"
                    }
                    .into());
                };
                if depth > 64 {
                    return Err("it contains itself".into());
                }
                let Some(occurrences) = self.read[sub].as_ref() else {
                    return Err("the occurrences of a sub-assembly cannot be read".into());
                };
                for o in occurrences {
                    if o.suppressed() == Some(true) {
                        continue;
                    }
                    let inventor_core::occurrences::Placed::Reference(inner) = &o.placed else {
                        continue;
                    };
                    let place = o
                        .placement
                        .as_ref()
                        .map_err(|_| "an occurrence in it has no placement".to_string())?;
                    self.levels = self.levels.max(depth + 1);
                    self.turned |= place.rotation != Placement::IDENTITY.rotation;
                    self.add(sub, *inner, &at.then(place), extent, depth + 1)?;
                }
                Ok(())
            }
        }
    }

    /// Compares the stored box of an occurrence with what its document holds.
    fn check(&mut self, a: usize, o: &inventor_core::occurrences::Occurrence) -> Value {
        use inventor_core::occurrences::{Placed, Placement};
        let Placed::Reference(r) = &o.placed else {
            return json!({ "result": "not checked", "why": "no document" });
        };
        let Some(stored) = o.stored_box else {
            return json!({ "result": "not checked", "why": "the assembly stores no box for it" });
        };
        let mut other_bodies = false;
        let vertices_only = match self.report.assemblies[a].outcomes[*r].file() {
            Some(path)
                if self.report.assemblies[a].document.as_ref().is_ok_and(|d| {
                    d.references[*r].kind == inventor_core::assembly::Kind::Part
                }) =>
            {
                let path = path.clone();
                match self.part(&path) {
                    Ok(p) if p.vertices_only => Some(p),
                    Ok(p) => {
                        other_bodies = p.other_bodies;
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let mut extent = Extent::EMPTY;
        self.levels = 0;
        self.turned = false;
        if let Some(p) = &vertices_only {
            for q in &p.on {
                Extent::grow(&mut extent.inner, *q);
            }
            extent.outer = extent.inner;
        } else if let Err(why) = self.add(a, *r, &Placement::IDENTITY, &mut extent, 0) {
            return json!({ "result": "not checked", "why": why });
        }
        if extent.empty() {
            return json!({ "result": "not checked", "why": "nothing in it to measure" });
        }
        // per corner coordinate: how far the stored box is from the solid's points, and how
        // far it lies outside the span between them and the outer bound
        let mut from_inner: f64 = 0.0;
        let mut outside: f64 = 0.0;
        for side in 0..2 {
            for i in 0..3 {
                let (s, inner, outer) = (
                    stored[side][i],
                    extent.inner[side][i],
                    extent.outer[side][i],
                );
                from_inner = from_inner.max((s - inner).abs());
                let (lo, hi) = if side == 0 {
                    (outer, inner)
                } else {
                    (inner, outer)
                };
                outside = outside.max(lo - s).max(s - hi);
            }
        }
        let round = |v: f64| (v * 1e4).round() / 1e4;
        let mut out = if from_inner <= BOX_TOLERANCE {
            json!({ "result": "equal", "off_mm": round(from_inner) })
        } else if vertices_only.is_some() {
            json!({ "result": "not checked", "why": "the part's stored solid cannot be read and its vertices do not span the box" })
        } else if outside <= BOX_TOLERANCE {
            json!({ "result": "within bounds", "off_mm": round(from_inner) })
        } else {
            // inside the outer bound everywhere: smaller; around the solid's points
            // everywhere: larger; else it crosses the solid
            let smaller = (0..3).all(|i| {
                stored[0][i] >= extent.outer[0][i] - BOX_TOLERANCE
                    && stored[1][i] <= extent.outer[1][i] + BOX_TOLERANCE
            });
            let around = (0..3).all(|i| {
                stored[0][i] <= extent.inner[0][i] + BOX_TOLERANCE
                    && stored[1][i] >= extent.inner[1][i] - BOX_TOLERANCE
            });
            json!({ "result": "differs", "off_mm": round(outside), "how": match (smaller, around, other_bodies) {
                (true, _, _) => "the stored box is smaller than the solid",
                (false, true, true) => "the stored box holds the solid and reaches further; the part holds other bodies than its solids",
                (false, true, false) => "the stored box holds the solid and reaches further",
                (false, false, _) => "the stored box and the solid cross",
            } })
        };
        out["measured_mm"] = json!([extent.inner[0].map(round), extent.inner[1].map(round)]);
        if self.levels > 0 {
            out["levels"] = json!(self.levels);
            out["turned"] = json!(self.turned);
        }
        out
    }
}

/// `--occurrences`: the occurrences of the assembly and of its sub-assemblies, as JSON.
fn occurrences(args: &Args) -> Result<u8, String> {
    use inventor_core::finder::{self, Folder, Outcome};
    use inventor_core::occurrences::{self, Placed};
    let (root, at, disk, report) = found(args)?;
    let shown = |p: &Vec<String>| p.join("/");
    // the occurrences of each listed assembly, or why not
    let read: Vec<Result<Vec<occurrences::Occurrence>, String>> = report
        .assemblies
        .iter()
        .map(|a| {
            a.document.as_ref().map_err(|e| e.clone())?;
            let data = disk.read(&a.path).ok_or("the file cannot be read")?;
            occurrences::read(&data)
                .map_err(|e| e.to_string())?
                .occurrences
        })
        .collect();
    let lists: Vec<Option<Vec<occurrences::Occurrence>>> =
        read.iter().map(|r| r.as_ref().ok().cloned()).collect();
    let mut checker = args.check.then(|| Checker {
        disk: &disk,
        report: &report,
        read: &lists,
        parts: std::collections::HashMap::new(),
        budget: CHECK_BUDGET,
        levels: 0,
        turned: false,
    });
    let num = |v: f64| if v == 0.0 { 0.0 } else { v };
    let mut assemblies = Vec::new();
    let mut total = serde_json::Map::new();
    let mut count = |key: &str| {
        let n = total.get(key).and_then(Value::as_u64).unwrap_or(0);
        total.insert(key.to_string(), json!(n + 1));
    };
    for (a, listed) in report.assemblies.iter().enumerate() {
        let mut entry = json!({ "file": shown(&listed.path) });
        count("assemblies");
        let doc = match &listed.document {
            Err(why) => {
                entry["unread"] = json!(why);
                count("assemblies_unread");
                assemblies.push(entry);
                continue;
            }
            Ok(doc) => doc,
        };
        entry["release"] = json!(doc.year);
        entry["references"] = json!(doc.references.len());
        entry["other_files"] = json!(doc.other_files);
        match &read[a] {
            Err(why) => {
                entry["occurrences_unread"] = json!(why);
                count("assemblies_without_occurrences_read");
            }
            Ok(list) => {
                let mut out = Vec::new();
                for o in list {
                    count("occurrences");
                    let mut v = json!({
                        "id": o.id,
                        "name": o.name,
                        "name_from": o.name_from.text(),
                        "instance": o.instance,
                    });
                    let mut names = serde_json::Map::new();
                    for (k, n) in [
                        ("browser", &o.names.browser),
                        ("label", &o.names.label),
                        ("block", &o.names.block),
                        ("default", &o.names.default),
                    ] {
                        if let Some(n) = n {
                            names.insert(k.to_string(), json!(n));
                        }
                    }
                    v["names"] = Value::Object(names);
                    match &o.placed {
                        Placed::NoDocument => {
                            v["document"] = Value::Null;
                            count("without_document");
                            if o.weld_beads {
                                v["weld_beads"] = json!(true);
                                count("weld_bead_occurrences");
                            }
                        }
                        Placed::Unknown(why) => {
                            v["document_unknown"] = json!(why);
                            count("document_unknown");
                        }
                        Placed::Reference(r) => {
                            let reference = &doc.references[*r];
                            count("with_document");
                            v["reference"] = json!(r);
                            v["document"] = json!(reference.file_name);
                            v["kind"] = json!(reference.kind.name());
                            let outcome = &listed.outcomes[*r];
                            v["result"] = json!(outcome.name());
                            match outcome {
                                Outcome::Found { path, how } => {
                                    v["path"] = json!(shown(path));
                                    v["how"] = json!(how.text());
                                    count("document_found");
                                }
                                Outcome::Ambiguous { chosen, .. } => {
                                    v["path"] = json!(shown(chosen));
                                    count("document_ambiguous");
                                }
                                Outcome::NotReachable { path, below } => {
                                    v["path"] = json!(shown(path));
                                    v["below"] = json!(below);
                                    count("document_not_reachable");
                                }
                                Outcome::Outside { .. } | Outcome::Missing { .. } => {
                                    count("document_missing")
                                }
                            }
                            if let Some((_, text)) = finder::loss(reference, outcome) {
                                v["reason"] = json!(text);
                            }
                            if let Some(next) = listed.follows[*r] {
                                v["listed_as"] = json!(next);
                            }
                            if listed.cycle[*r] {
                                v["cycle"] = json!(true);
                            }
                        }
                    }
                    match &o.placement {
                        Ok(p) => {
                            count("with_placement");
                            if p.mirrored() {
                                count("mirrored");
                            }
                            v["transform"] = json!({
                                "rotation": p.rotation.map(|row| row.map(num)),
                                "translation_mm": p.translation.map(num),
                                "mirrored": p.mirrored(),
                            });
                            if matches!(o.placed, Placed::Reference(_)) {
                                count("with_document_and_placement");
                            }
                        }
                        Err(why) => {
                            v["no_placement"] = json!(why);
                            count("without_placement");
                        }
                    }
                    match o.flags {
                        Some(f) => {
                            v["flags"] = json!({
                                "suppressed": o.suppressed(),
                                "grounded_presumed": o.grounded(),
                                "pattern_element": o.pattern_element(),
                                "raw": format!("{f:#010x}"),
                            });
                            if o.suppressed() == Some(true) {
                                count("suppressed");
                            }
                            if o.grounded() == Some(true) {
                                count("grounded_presumed");
                            }
                            if o.pattern_element() == Some(true) {
                                count("pattern_elements");
                            }
                        }
                        None => {
                            v["flags"] = Value::Null;
                            count("without_flags");
                        }
                    }
                    if let Some((pattern, element)) = o.pattern {
                        v["pattern"] = json!({ "node": pattern, "element": element });
                    }
                    if let Some(b) = o.stored_box {
                        v["stored_box_mm"] = json!([b[0].map(num), b[1].map(num)]);
                    }
                    if let Some(c) = checker.as_mut() {
                        v["check"] = c.check(a, o);
                    }
                    out.push(v);
                }
                entry["occurrences"] = json!(out);
            }
        }
        assemblies.push(entry);
    }
    let out = json!({
        "assembly": shown(&at),
        "root": root.display().to_string(),
        "reach": if args.plugin_reach { "plugin" } else { "project" },
        "transform": "a point p of the placed document (mm, its own coordinates, a column vector) stands in the assembly at rotation · p + translation_mm; rotation is given by rows",
        "assemblies": assemblies,
        "totals": Value::Object(total),
    });
    println!("{}", String::from_utf8_lossy(&pretty(&out)));
    Ok(0)
}

/// `--references`: the files the assembly refers to and where they were found, as JSON.
fn references(args: &Args) -> Result<u8, String> {
    use inventor_core::finder::{self, Outcome};
    let (root, at, _disk, report) = found(args)?;
    let shown = |p: &Vec<String>| p.join("/");
    let mut assemblies = Vec::new();
    for a in &report.assemblies {
        let mut entry = json!({ "file": shown(&a.path) });
        match &a.document {
            Err(why) => entry["unread"] = json!(why),
            Ok(doc) => {
                entry["release"] = json!(doc.year);
                entry["internal_name"] = json!(doc.internal_name);
                let refs: Vec<Value> = doc
                    .references
                    .iter()
                    .zip(&a.outcomes)
                    .enumerate()
                    .map(|(i, (r, o))| {
                        let mut v = json!({
                            "index": r.index,
                            "file_name": r.file_name,
                            "kind": r.kind.name(),
                            "stored_path": r.stored_path,
                            "relative": r.relative.as_ref().map(|p| p.join("/")),
                            "internal_name": r.internal_name,
                            "revision": r.revision,
                            "id": r.id,
                            "uses": r.uses,
                            "location": r.location,
                            "location_kind": r.location_kind,
                            "result": o.name(),
                        });
                        if !r.display_name.is_empty() {
                            v["display_name"] = json!(r.display_name);
                        }
                        if let Some(m) = &r.member {
                            v["member"] = json!(m);
                        }
                        if r.factory {
                            v["factory"] = json!(true);
                        }
                        if r.no_occurrence() {
                            v["no_occurrence"] = json!(true);
                        }
                        if let Some(k) = &r.embedded {
                            v["embedded"] = json!(k);
                        }
                        match o {
                            Outcome::Found { path, how } => {
                                v["path"] = json!(shown(path));
                                v["how"] = json!(how.text());
                            }
                            Outcome::Ambiguous { chosen, candidates } => {
                                v["path"] = json!(shown(chosen));
                                v["candidates"] =
                                    json!(candidates.iter().map(shown).collect::<Vec<_>>());
                            }
                            Outcome::NotReachable { path, below } => {
                                v["path"] = json!(shown(path));
                                v["below"] = json!(below);
                            }
                            Outcome::Outside { stored } => v["stored"] = json!(stored),
                            Outcome::Missing { tried } => {
                                v["tried"] = json!(tried.iter().map(shown).collect::<Vec<_>>())
                            }
                        }
                        if let Some(next) = a.follows[i] {
                            v["listed_as"] = json!(next);
                        }
                        if a.cycle[i] {
                            v["cycle"] = json!(true);
                        }
                        if let Some((code, text)) = finder::loss(r, o) {
                            v["loss"] = json!({ "code": code, "text": text });
                        }
                        v
                    })
                    .collect();
                entry["references"] = json!(refs);
            }
        }
        assemblies.push(entry);
    }
    let t = finder::totals(&report);
    let out = json!({
        "assembly": shown(&at),
        "root": root.display().to_string(),
        "reach": if args.plugin_reach { "plugin" } else { "project" },
        "assemblies": assemblies,
        "totals": {
            "assemblies": t.assemblies,
            "unread": t.unread,
            "references": t.references,
            "found": t.found,
            "by_stored_path": t.by_stored_path,
            "copies": t.copies,
            "ambiguous": t.ambiguous,
            "not_reachable": t.not_reachable,
            "not_reachable_below": t.not_reachable_below,
            "missing": t.missing,
            "cycles": t.cycles,
            "complete": t.complete(),
        },
    });
    println!("{}", String::from_utf8_lossy(&pretty(&out)));
    Ok(0)
}

/// The file-properties options with the mapping file, read as the plugin reads it beside the
/// part (MAPPING.md "The user's mapping"); a file given with `--mapping` must be there.
fn properties(args: &Args) -> Result<inventor_core::iprops::Options, String> {
    use inventor_core::iprops::{MAPPING_FILE, MAX_MAPPING_BYTES};
    let options = args.properties.clone();
    if !options.reads_mapping() {
        return Ok(options);
    }
    let (path, name) = match &args.mapping {
        Some(None) => return Ok(options),
        Some(Some(path)) => {
            if !path.is_file() {
                return Err(format!("--mapping {}: no such file", path.display()));
            }
            (path.clone(), path.display().to_string())
        }
        None => {
            let path = args.part.with_file_name(MAPPING_FILE);
            if !path.exists() {
                return Ok(options);
            }
            (path, MAPPING_FILE.to_string())
        }
    };
    let read = match std::fs::metadata(&path) {
        Ok(m) if m.len() > MAX_MAPPING_BYTES => Err(format!(
            "{} bytes, larger than the {MAX_MAPPING_BYTES} bytes a mapping file may have",
            m.len()
        )),
        _ => std::fs::read(&path).map_err(|e| e.to_string()),
    };
    Ok(options.with_file(&name, read))
}

/// A Fusion file (`.f3d`, `.f3z`): the solids of each of its designs, from the blobs that hold
/// the design's bodies (`fusion_core::design_blobs`), one STEP file for each blob. With
/// `--emit step` they are written and counted; with `--check` SolidCraft measures each STEP
/// too, each design gets its verdict (`fusion_core::check::verdict`) and `fusion.report.json`
/// holds them all. With none of these the file is written as a design
/// ([`fusion_design::design`]).
fn fusion(args: &Args) -> Result<u8, String> {
    use fusion_core::check::{self, BlobCheck, Carried};
    let shown = args.part.display();
    if args.as_plugin {
        return fusion_design::as_plugin(args);
    }
    if args.emit != Emit::Step && !args.check && !args.designs && !args.structure {
        return fusion_design::design(args);
    }
    let data = std::fs::read(&args.part).map_err(|e| format!("{shown}: cannot be read ({e})"))?;
    if args.structure {
        return fusion_structure(args, &data);
    }
    let designs = fusion_core::designs(&data).map_err(|e| format!("{shown}: {e}"))?;
    std::fs::create_dir_all(&args.outdir).map_err(|e| format!("{}: {e}", args.outdir.display()))?;
    if args.designs {
        // the names in the file are kept beside the files, which are named by their number
        let mut names = Vec::new();
        for (number, (design, data)) in designs.iter().enumerate() {
            let file = args.outdir.join(format!("{}.f3d", number + 1));
            std::fs::write(&file, data).map_err(|e| format!("{}: {e}", file.display()))?;
            names.push(design.as_str());
        }
        let file = args.outdir.join("designs.json");
        std::fs::write(&file, pretty(&json!(names)))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        println!(
            "{} designs written to {}",
            names.len(),
            args.outdir.display()
        );
        return Ok(0);
    }
    let mut status = 0;
    let mut report = Vec::new();
    for (number, (design, data)) in designs.iter().enumerate() {
        // a file of several designs: each is named, and its files carry its number
        let (label, prefix) = match designs.len() {
            1 => (String::new(), String::new()),
            _ => (format!("{design}: "), format!("{}.", number + 1)),
        };
        let blobs = fusion_core::solid_blobs(data).map_err(|e| format!("{shown}: {label}{e}"))?;
        // which bodies are the design's: by its structure, or with a loss by the kind of blob
        let structure = fusion_core::structure::of_design(data).map_err(|e| e.to_string());
        let (chosen, losses) =
            fusion_core::design_blobs(&blobs, structure.as_ref().map_err(String::as_str));
        if !args.check {
            println!(
                "{label}{} solid blobs, {} hold the design's bodies",
                blobs.len(),
                chosen.len()
            );
            for loss in &losses {
                println!("{label}loss {}: {} ({})", loss.code, loss.count, loss.message);
            }
        }
        let mut checked = Vec::new();
        // a blob that lists bodies and is not in the file cannot be read
        for loss in losses.iter().filter(|l| l.code == "blob-missing") {
            checked.extend((0..loss.count).map(|_| BlobCheck {
                name: String::new(),
                read: Err(loss.message.clone()),
            }));
        }
        for one in &chosen {
            let blob = one.blob;
            let name = blob.name.as_str();
            let read = match fusion_core::solid_of(blob, one.bodies.as_deref()) {
                Err(blocked) => {
                    if !args.check {
                        println!("{label}{name}: no reference ({blocked})");
                        status = NO_REFERENCE;
                    }
                    Err(blocked.to_string())
                }
                Ok(fusion_core::Solids {
                    solid,
                    others,
                    missing,
                }) => {
                    let file = format!("{prefix}{name}.step");
                    let text = inventor_core::step::write(&solid, name);
                    std::fs::write(args.outdir.join(&file), &text)
                        .map_err(|e| format!("{file}: {e}"))?;
                    let (solids, faces) = (
                        solid.solids.len(),
                        solid.solids.iter().map(Vec::len).sum::<usize>(),
                    );
                    let tolerance_mm = oracle::Tolerance::of(&solid).mm;
                    // SolidCraft's reading of the STEP, and whether it is what was written
                    let (stored, unusable) = match args.check {
                        false => (None, Vec::new()),
                        true => {
                            match eval(&args.outdir, &file, text.as_ref(), args.cache.as_deref()) {
                                Err(e) => (
                                    None,
                                    vec![format!(
                                        "SolidCraft cannot measure the stored solid: {e}"
                                    )],
                                ),
                                Ok(None) => (None, Vec::new()),
                                Ok(Some(m)) => {
                                    let why = oracle::unusable(&m, solids, faces);
                                    (Some(m), why)
                                }
                            }
                        }
                    };
                    if !args.check {
                        for (id, why) in &others {
                            println!("{label}{name}: body {id} is no solid ({why})");
                        }
                        for key in &missing {
                            println!(
                                "{label}{name}: body {key}: {}",
                                fusion_core::NOT_IN_BLOB
                            );
                        }
                        println!(
                            "{label}{name}: written to {file}: {solids} solids, {} faces, {} edges, {} other bodies of the blob left out, tolerance {tolerance_mm} mm",
                            solid.faces.len(),
                            solid.edges.len(),
                            solid.other_bodies,
                        );
                    }
                    Ok(Carried {
                        solids,
                        faces,
                        tolerance_mm,
                        left_out: others
                            .iter()
                            .map(|(_, why)| why.to_string())
                            .chain(missing.iter().map(|_| fusion_core::NOT_IN_BLOB.to_string()))
                            .collect(),
                        stored,
                        unusable,
                    })
                }
            };
            checked.push(BlobCheck {
                name: name.to_string(),
                read,
            });
        }
        if args.check {
            let (verdict, counted) = check::verdict(&checked);
            let why = match counted.reasons.is_empty() {
                true => String::new(),
                false => format!("  ({})", counted.reasons.join("; ")),
            };
            println!("{}  {}{why}", verdict.as_str(), design);
            let blobs_json: Vec<Value> = checked
                .iter()
                .map(|b| match &b.read {
                    Err(why) => json!({ "name": b.name, "blocked": why }),
                    Ok(c) => json!({
                        "name": b.name, "solids": c.solids, "faces": c.faces,
                        "tolerance_mm": c.tolerance_mm, "left_out": c.left_out,
                        "stored": c.stored.as_ref().map(Measure::to_json),
                        "unusable": c.unusable,
                    }),
                })
                .collect();
            report.push(json!({
                "design": design, "result": verdict.as_str(), "reasons": counted.reasons,
                "solids": counted.solids, "others": counted.others,
                "blobs_in_file": blobs.len(), "blobs": blobs_json,
                "losses": losses.iter().map(|l| json!({
                    "code": l.code, "count": l.count, "message": l.message,
                })).collect::<Vec<_>>(),
            }));
        }
    }
    if args.check {
        let file = args.outdir.join("fusion.report.json");
        std::fs::write(&file, pretty(&json!({ "designs": report })))
            .map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(status)
}

/// `--structure`: the components, occurrences and losses of each design of a Fusion file, a
/// line each, and as `structure.json` when a folder was given.
fn fusion_structure(args: &Args, data: &[u8]) -> Result<u8, String> {
    use fusion_core::structure::{self, Placed};
    let shown = args.part.display();
    let file = structure::of_file(data).map_err(|e| format!("{shown}: {e}"))?;
    // the designs' bytes, in the same order: for the blobs of each
    let designs = fusion_core::designs(data).map_err(|e| format!("{shown}: {e}"))?;
    let several = file.designs.len() > 1;
    let mut report = Vec::new();
    for (number, (name, read)) in file.designs.iter().enumerate() {
        let label = match several {
            true => format!("{name}: "),
            false => String::new(),
        };
        let root = file.root.as_deref() == Some(name.as_str());
        let s = match read {
            Ok(s) => s,
            Err(why) => {
                println!("{label}loss structure-unread: 1 ({why})");
                report.push(json!({ "design": name, "root": root, "error": why.to_string() }));
                continue;
            }
        };
        // what the choice of the design's bodies says beside the structure
        let blobs = match designs.get(number) {
            Some((_, design)) => fusion_core::solid_blobs(design).map_err(|e| e.to_string())?,
            None => Vec::new(),
        };
        let (chosen, more) = fusion_core::design_blobs(&blobs, Ok(s));
        println!(
            "{label}{}{}, stream version {}: {} components, {} occurrences",
            s.folder,
            if root { " (the file's root design)" } else { "" },
            s.stream_version,
            s.components.len(),
            s.occurrences.len()
        );
        let quoted = |name: &Option<String>| match name {
            Some(name) => format!(" {name:?}"),
            None => String::new(),
        };
        let mut components = Vec::new();
        for c in &s.components {
            let mut lists = Vec::new();
            let mut blobs_json = Vec::new();
            for list in &c.blobs {
                let picked = chosen.iter().find(|p| p.blob.name == list.name);
                let design = picked.is_some() && c.body_blobs().any(|b| b.name == list.name);
                let keys: Vec<String> = list.bodies.iter().map(|b| b.0.to_string()).collect();
                let in_blob = picked.and_then(|p| fusion_core::body_identifiers(p.blob).ok());
                lists.push(match keys.is_empty() {
                    true => format!("{} no body listed", list.name),
                    false => format!(
                        "{} bodies {}{}",
                        list.name,
                        keys.join(", "),
                        if design { " (the design's)" } else { "" }
                    ),
                });
                blobs_json.push(json!({
                    "name": list.name, "history": list.history, "design": design,
                    "bodies": list.bodies.iter().map(|&(key, object)| json!({
                        "key": key, "object": object,
                        // what the body keeps for its display, not where it is
                        "box": s.boxes.get(&object).map(|b| json!({ "min": b.min, "max": b.max, "motion": b.motion })),
                    })).collect::<Vec<_>>(),
                    "identifiers_in_blob": in_blob,
                }));
            }
            let is_root = s.root() == Some(c.id);
            println!(
                "{label}component {}{}{}{}{}",
                c.id,
                quoted(&c.name),
                if is_root { " (root)" } else { "" },
                if lists.is_empty() { "" } else { ": " },
                lists.join("; ")
            );
            components.push(json!({ "id": c.id, "name": c.name, "root": is_root, "blobs": blobs_json }));
        }
        let member = |key: u64| {
            let other = s.others.iter().find(|o| o.key == key);
            other.and_then(|o| o.member.clone())
        };
        let mut occurrences = Vec::new();
        for o in &s.occurrences {
            let identity = (0..4).all(|i| (0..4).all(|j| o.transform[i][j] == f64::from(i == j)));
            let rows: Vec<String> = o.transform[..3]
                .iter()
                .map(|r| r.map(|v| format!("{v:?}")).join(" "))
                .collect();
            let (what, placed) = match &o.placed {
                Placed::Component(id) => (format!("component {id}"), json!({ "component": id })),
                Placed::Other { key, object, guid } => (
                    format!(
                        "object {object} of design {key:016x} ({guid}, {})",
                        member(*key).unwrap_or_else(|| "not in the file".into())
                    ),
                    json!({ "design": { "key": format!("{key:016x}"), "object": object, "guid": guid, "member": member(*key) } }),
                ),
            };
            println!(
                "{label}occurrence {}{} of {what}, {}{}: {}",
                o.id,
                quoted(&o.name),
                match o.parent {
                    Some(parent) => format!("in component {parent}"),
                    None => "root".into(),
                },
                if o.listed { "" } else if o.removed { " (removed by the timeline)" } else { " (not in its list)" },
                if identity { "identity".into() } else { rows.join(" / ") }
            );
            let mut entry = json!({ "id": o.id, "name": o.name });
            entry.as_object_mut().expect("an object").extend(placed.as_object().expect("an object").clone());
            entry["parent"] = json!(o.parent);
            entry["listed"] = json!(o.listed);
            entry["removed"] = json!(o.removed);
            entry["transform"] = json!(o.transform);
            occurrences.push(entry);
        }
        for other in &s.others {
            println!(
                "{label}other design {:016x} {} {}: {}",
                other.key,
                other.guid,
                other.urn,
                other.member.as_deref().unwrap_or("not in the file")
            );
        }
        let losses: Vec<&structure::Loss> = s.losses.iter().chain(&more).collect();
        for loss in &losses {
            println!("{label}loss {}: {} ({})", loss.code, loss.count, loss.message);
        }
        report.push(json!({
            "design": name, "root": root, "folder": s.folder, "stream_version": s.stream_version,
            "components": components, "occurrences": occurrences,
            "others": s.others.iter().map(|o| json!({
                "key": format!("{:016x}", o.key), "guid": o.guid, "urn": o.urn, "member": o.member,
            })).collect::<Vec<_>>(),
            "losses": losses.iter().map(|l| json!({
                "code": l.code, "count": l.count, "message": l.message,
            })).collect::<Vec<_>>(),
        }));
    }
    if args.outdir_given {
        std::fs::create_dir_all(&args.outdir)
            .map_err(|e| format!("{}: {e}", args.outdir.display()))?;
        let out = args.outdir.join("structure.json");
        std::fs::write(&out, pretty(&json!({ "designs": report })))
            .map_err(|e| format!("{}: {e}", out.display()))?;
    }
    Ok(0)
}

fn run(args: &Args) -> Result<u8, String> {
    // the system by the file's name; a name of no system is read as Inventor's
    if autodesk_core::System::of_file_name(&args.part.to_string_lossy())
        == Some(fusion_core::SYSTEM)
    {
        return fusion(args);
    }
    if args.references {
        return references(args);
    }
    if args.occurrences {
        return occurrences(args);
    }
    if args.constraints {
        return constraints::constraints(args);
    }
    if args.features {
        return features::features(args);
    }
    if is_assembly(&args.part) || args.plan {
        return assembly::design(args);
    }
    let name = args
        .part
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let unreadable = |e: String| format!("{name}: cannot be read ({e})");
    let data = std::fs::read(&args.part).map_err(|e| unreadable(e.to_string()))?;
    if args.emit == Emit::Step {
        return stored_solid(args, &name, &data);
    }
    // opened once: the conversion, the reference and the bodies of the history all ask it
    // as the plugin: what it leaves out of a part that is too large for its limits
    let limits = inventor_core::budget::Limits::PLUGIN;
    let file = inventor_core::container::PartFile::open(&data, args.year)
        .map_err(|e| unreadable(e.to_string()))?;
    let solid_limit = if args.as_plugin {
        inventor_core::budget::solid_limit(data.len(), &limits)
    } else {
        usize::MAX
    };
    if args.appearance {
        // the styles and the property sets alone are asked
        let found = inventor_core::Source::of(file, 0).appearance();
        println!("{}", String::from_utf8_lossy(&pretty(&found.facts())));
        return Ok(0);
    }
    let mut source = inventor_core::Source::of(file, solid_limit);
    source.set_properties(properties(args)?);
    let plan =
        inventor_core::budget::plan(&source.sizes(data.len()), source.solid_left_out(), &limits);
    if args.as_plugin {
        if plan.level >= inventor_core::budget::Level::NoProofs {
            source.without_proofs(inventor_core::budget::NO_PROOFS);
        } else if args.exact_only {
            source.without_proofs(inventor_core::budget::NO_PROOFS_CHOSEN);
        }
        if plan.level == inventor_core::budget::Level::SketchesOnly && !source.solid_left_out() {
            source.leave_out_solid();
        }
        inventor_core::budget::allow(Some(plan.work));
    }
    let source = source;
    let size = data.len();
    drop(data);
    let mut part = source.import().map_err(|e| unreadable(e.to_string()))?;
    let mut loss = inventor_core::loss_items(&part.losses);
    let mut output = match args.emit {
        Emit::Script | Emit::Step => {
            // the document writer reports a component it names otherwise; the script's is the same
            loss.extend(inventor_core::loss_items(
                &inventor_core::document::component_name(&name)
                    .1
                    .into_iter()
                    .collect::<Vec<_>>(),
            ));
            Value::Array(inventor_core::script::write(&part, &name))
        }
        Emit::Document => {
            let document = inventor_core::document::write(&part, &name);
            loss.extend(inventor_core::loss_items(&document.losses));
            document.json
        }
    };
    let key = if args.emit == Emit::Script {
        "commands"
    } else {
        "document"
    };
    let mut report = inventor_core::summary(&part);
    let reference = source.reference(&name);
    let step_bytes = reference.as_ref().map_or(0, |r| r.step.len());
    let unread = reference.as_ref().is_err_and(|why| {
        why.iter()
            .any(|r| r == inventor_core::budget::TOO_MUCH_WORK)
    });
    let plan = match args.as_plugin {
        true => inventor_core::budget::after_solid(
            plan,
            &source.sizes(size),
            step_bytes,
            unread,
            inventor_core::budget::over(),
            &limits,
        ),
        false => plan,
    };
    report["reference"] = match &reference {
        Ok(r) => {
            json!({ "kind": "stored solid", "tolerance_mm": r.tolerance.mm, "note": "written as STEP; whether SolidCraft reads it right is checked only when the part is rebuilt" })
        }
        Err(reasons) => json!({ "kind": oracle::BBOX_ONLY, "weak": true, "blocked": reasons }),
    };
    if args.json {
        report[key] = output;
        if args.emit == Emit::Script && part.imports().next().is_some() {
            // the files the script's file.insert_step commands read
            report["imports"] = part
                .imports()
                .map(|i| json!({ "name": i.name, "file": i.file, "step": i.step }))
                .collect();
        }
        report["loss"] = Value::Array(loss);
        println!("{report}");
        return Ok(0);
    }
    std::fs::create_dir_all(&args.outdir).map_err(|e| format!("{}: {e}", args.outdir.display()))?;
    let write = |file: String, v: &Value| {
        std::fs::write(args.outdir.join(&file), pretty(v)).map_err(|e| format!("{file}: {e}"))
    };
    let input = if args.emit == Emit::Script {
        format!("{name}.json")
    } else {
        format!("{name}.document.json")
    };
    write(input.clone(), &output)?;
    let step_file = format!("{name}.step");
    if let Ok(r) = &reference {
        std::fs::write(args.outdir.join(&step_file), &r.step)
            .map_err(|e| format!("{step_file}: {e}"))?;
    }
    // the bodies a script brings in whole: it reads them from files beside it
    let mut beside = Vec::new();
    if args.emit == Emit::Script {
        for body in part.imports() {
            let file = args.outdir.join(&body.file);
            let written = file
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&file, &body.step));
            written.map_err(|e| format!("{}: {e}", body.file))?;
            beside.extend_from_slice(body.step.as_bytes());
        }
    }
    if args.as_plugin {
        let gives = as_plugin(
            args, &plan, part, &source, &name, &input, &reference, &step_file,
        );
        write(format!("{name}.plugin.json"), &gives)?;
        let more = ["differences", "lost_that_count", "blocked"]
            .iter()
            .find_map(|k| gives[k].as_array().filter(|a| !a.is_empty()))
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .or_else(|| gives["not_measured"].as_str().map(str::to_string));
        let (lost, counted) = (&gives["lost_features"], &gives["lost_that_count"]);
        let left_out = lost.as_array().map_or(0, Vec::len) - counted.as_array().map_or(0, Vec::len);
        let names = |key: &str| -> Vec<&str> {
            gives[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f["name"].as_str())
                .collect()
        };
        let (refused, ways) = (names("left_out"), names("fillet_ways"));
        println!(
            "{name}: the plugin would give: {} ({}{}){}{}{}{}",
            gives["gives"].as_str().unwrap_or(""),
            gives["reason"].as_str().unwrap_or(""),
            more.map(|m| format!(": {m}")).unwrap_or_default(),
            if left_out > 0 {
                format!("; {left_out} lost feature(s) did not change the solid")
            } else {
                String::new()
            },
            if refused.is_empty() {
                String::new()
            } else {
                format!(
                    "; left out because SolidCraft could not build them: {}",
                    refused.join(", ")
                )
            },
            if ways.is_empty() {
                String::new()
            } else {
                format!("; fillets asked another way: {}", ways.join(", "))
            },
            gives["stopped"]
                .as_str()
                .map(|why| format!("; {why}"))
                .unwrap_or_default(),
        );
        return Ok(0);
    }
    let mut rebuilt = None;
    if !args.no_run {
        let mut r = rebuild(
            &args.outdir,
            &input,
            &format!("{name}.sc"),
            args.emit,
            args.cache.as_deref(),
            &beside,
        );
        // A script stops at the first command SolidCraft refuses (a constraint the others
        // already determine, a feature it cannot build): leave that out, say so, run again
        // An edge projection it refuses is converted another way: the part is converted again
        // A fillet it refuses is asked for another way when that is proven to give the file's body
        let mut avoid: Vec<(String, [f64; 3])> = Vec::new();
        let mut left_out: Vec<LeftOut> = Vec::new();
        let mut freed: Vec<Freed> = Vec::new();
        let mut ways: Vec<(String, FilletWay)> = Vec::new();
        let mut asked: Vec<String> = Vec::new();
        let mut probed = false;
        let mut untried = false;
        for _ in 0..MAX_REFUSED + MAX_AVOIDED + MAX_WAYS {
            let mut left = refused(&output, &r);
            // The first feature it refuses may only be the first to meet a body that an
            // earlier feature left unmeasurable: then that one is to blame
            let first = match (&left, output.as_array()) {
                (Some((range, _)), Some(commands)) if !probed && args.emit == Emit::Script => {
                    commands[range.start]["command"]
                        .as_str()
                        .is_some_and(|c| c.starts_with("solid."))
                        .then(|| commands[..range.start].to_vec())
                }
                _ => None,
            };
            if let Some(before) = first {
                probed = true;
                let (folder, cache) = (args.outdir.as_path(), args.cache.as_deref());
                let earlier = probe(folder, &name, &before, cache, &beside).and_then(|r| {
                    unmeasured(folder, &name, &Value::Array(before), &r, cache, &beside)
                });
                if earlier.is_some() {
                    left = earlier;
                }
            }
            let left = left.or_else(|| match args.emit {
                Emit::Script => unmeasured(
                    &args.outdir,
                    &name,
                    &output,
                    &r,
                    args.cache.as_deref(),
                    &beside,
                ),
                _ => None,
            });
            let Some((range, item)) = left else {
                break;
            };
            // a fillet, with no feature left out before it: the body it works on can be the file's
            let fillet = output[range.start]["params"]["name"]
                .as_str()
                .filter(|&n| {
                    args.emit == Emit::Script
                        && output[range.start]["command"] == "solid.fillet"
                        && ways.len() < MAX_WAYS
                        && !asked.iter().any(|a| a == n)
                        && left_out
                            .iter()
                            .all(|l| l.loss["code"] == "constraint-refused")
                })
                .map(str::to_string);
            let other = fillet.and_then(|fillet| {
                asked.push(fillet.clone());
                let asking = Asking {
                    args,
                    name: &name,
                    source: &source,
                    avoid: &avoid,
                    ways: &ways,
                    left_out: &left_out,
                    freed: &freed,
                    beside: &beside,
                };
                another_way(&asking, &part, &fillet)
                    .map(|(way, converted)| (fillet, way, converted))
            });
            let other = match other {
                Some((fillet, way, converted)) => {
                    ways.push((fillet, way));
                    part = converted;
                    loss = inventor_core::loss_items(&part.losses);
                    let mut commands = inventor_core::script::write(&part, &name);
                    free_again(&mut commands, &part, &freed, &mut loss);
                    left_out = leave_out_again(&mut commands, left_out, &mut loss);
                    output = Value::Array(commands);
                    let reference = report["reference"].take();
                    report = inventor_core::summary(&part);
                    report["reference"] = reference;
                    true
                }
                None => false,
            };
            // A sketch whose face SolidCraft does not find at the point given (a later hole
            // or cut took the place, two faces meet there, the face is round) goes on its own
            // plane, where a design document's sketch on a face lies in that case
            let on_plane = !other
                && refused_face(&output, &r).is_some_and(|(at, sketch, reason)| {
                    if !free(&mut output[at], &part) {
                        return false;
                    }
                    let lost = inventor_core::model::Loss {
                        severity: "degraded",
                        message: format!(
                            "sketch {sketch} was placed on a face; it is now a free plane at the same position: SolidCraft does not take the point given for the face ({reason})"
                        ),
                        subject: sketch.clone(),
                        code: "sketch-face",
                    };
                    let item = inventor_core::loss_items(&[lost]).remove(0);
                    loss.push(item.clone());
                    freed.push(Freed { sketch, loss: item });
                    true
                });
            match refused_projection(&output, &r) {
                _ if other || on_plane => {}
                Some(projection) if args.emit == Emit::Script && avoid.len() < MAX_AVOIDED => {
                    avoid.push(projection);
                    part = source
                        .import_with(&avoid, &ways)
                        .map_err(|e| unreadable(e.to_string()))?;
                    loss = inventor_core::loss_items(&part.losses);
                    let mut commands = inventor_core::script::write(&part, &name);
                    // what was refused before this sketch is refused again: leave it out now
                    let sketch = avoid.last().map(|(sketch, _)| sketch.clone());
                    left_out.retain(|l| l.sketch != sketch);
                    free_again(&mut commands, &part, &freed, &mut loss);
                    left_out = leave_out_again(&mut commands, left_out, &mut loss);
                    output = Value::Array(commands);
                    let reference = report["reference"].take();
                    report = inventor_core::summary(&part);
                    report["reference"] = reference;
                }
                // A sketch can hold more constraints SolidCraft refuses than the script can be
                // run again for (`T_20240.ipt`: 121 of 270 symmetries, each one already
                // determined by the others): once, the rest of that kind in that sketch is left
                // out untried, so the rebuild goes on with the geometry as drawn
                _ if left_out.len() >= MAX_REFUSED => {
                    let at = range.start;
                    let command = output[at]["command"].as_str().unwrap_or("").to_string();
                    let sketch = output.as_array().and_then(|c| sketch_at(c, at));
                    let within = sketch
                        .as_deref()
                        .and_then(|name| output.as_array().and_then(|c| sketch_range(c, name)));
                    let (Some(sketch), Some(within), false) = (sketch, within, untried) else {
                        break;
                    };
                    if item["code"] != "constraint-refused" {
                        break;
                    }
                    untried = true;
                    loss.push(item.clone());
                    let Some(commands) = output.as_array_mut() else {
                        break;
                    };
                    let mut gone = vec![LeftOut {
                        sketch: Some(sketch.clone()),
                        commands: commands[range.clone()].to_vec(),
                        loss: item.clone(),
                    }];
                    let kind = command
                        .strip_prefix("sketch.constraint.")
                        .unwrap_or(&command)
                        .replace('_', " or ");
                    for i in (range.end..within.end).rev() {
                        if commands[i]["command"] != command.as_str() {
                            continue;
                        }
                        let lost = inventor_core::model::Loss {
                            severity: "dropped",
                            message: format!(
                                "a {kind} constraint in sketch {sketch} is left out untried: SolidCraft had refused {MAX_REFUSED} constraints of the part, the last one of this kind in this sketch"
                            ),
                            subject: sketch.clone(),
                            code: "constraint-refused",
                        };
                        let lost = inventor_core::loss_items(&[lost]).remove(0);
                        loss.push(lost.clone());
                        gone.push(LeftOut {
                            sketch: Some(sketch.clone()),
                            commands: vec![commands.remove(i)],
                            loss: lost,
                        });
                    }
                    commands.drain(range);
                    left_out.extend(gone);
                }
                _ => {
                    if let Some(commands) = output.as_array_mut() {
                        left_out.push(LeftOut {
                            sketch: sketch_at(commands, range.start),
                            commands: commands[range.clone()].to_vec(),
                            loss: item.clone(),
                        });
                        commands.drain(range);
                    }
                    loss.push(item);
                }
            }
            write(input.clone(), &output)?;
            r = rebuild(
                &args.outdir,
                &input,
                &format!("{name}.sc"),
                args.emit,
                args.cache.as_deref(),
                &beside,
            );
        }
        // A document is not run step by step: SolidCraft names a feature it fails on
        // ("NAME: reason"). A fillet among them is asked for another way in the same manner.
        while args.emit == Emit::Document && !r.ok && ways.len() < MAX_WAYS {
            // the first of them in the history: the body before it can be the file's
            let fillet = part.steps.iter().find_map(|s| match s {
                Step::Fillet(f)
                    if (r.message.starts_with(&format!("{}: ", f.name))
                        || r.message.contains(&format!("; {}: ", f.name)))
                        && !asked.contains(&f.name) =>
                {
                    Some(f.name.clone())
                }
                _ => None,
            });
            let Some(fillet) = fillet else {
                break;
            };
            asked.push(fillet.clone());
            let asking = Asking {
                args,
                name: &name,
                source: &source,
                avoid: &avoid,
                ways: &ways,
                left_out: &[],
                freed: &[],
                beside: &beside,
            };
            let Some((way, converted)) = another_way(&asking, &part, &fillet) else {
                break;
            };
            ways.push((fillet, way));
            part = converted;
            let document = inventor_core::document::write(&part, &name);
            loss = inventor_core::loss_items(&part.losses);
            loss.extend(inventor_core::loss_items(&document.losses));
            output = document.json;
            let reference = report["reference"].take();
            report = inventor_core::summary(&part);
            report["reference"] = reference;
            write(input.clone(), &output)?;
            r = rebuild(
                &args.outdir,
                &input,
                &format!("{name}.sc"),
                args.emit,
                args.cache.as_deref(),
                &beside,
            );
        }
        rebuilt = Some(r);
    }
    let count = match args.emit {
        Emit::Script | Emit::Step => format!("{} commands", output.as_array().map_or(0, Vec::len)),
        Emit::Document => format!(
            "{} features",
            output
                .get("features")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        ),
    };
    // as the part was converted last (a refused projection or fillet converts it again)
    report["not_carried_over"] = json!(inventor_core::not_carried_over(&part));
    let mut status = 0;
    let mut outcome = String::new();
    if let Some(r) = rebuilt {
        let (mut checked, words) = check(
            &args.outdir,
            &reference,
            &step_file,
            part.file_bbox.as_ref(),
            &r,
            import_only(&output, args.emit),
            args.cache.as_deref(),
        );
        // A script's rebuild that differs although no feature is lost: the feature after
        // which it departs from the history kept with the stored solid is named
        // (docs/inventor/MAPPING.md "Where a rebuild departs"). --depart compares feature by feature.
        let unexplained = checked["kind"] == "stored solid"
            && checked["verdict"] == "differs"
            && !loss.iter().any(depart::explains);
        if r.ok && args.emit == Emit::Script && (unexplained || args.depart.is_some()) {
            let ctx = depart::Ctx {
                folder: &args.outdir,
                cache: args.cache.as_deref(),
                name: &name,
                source: &source,
                beside: &beside,
            };
            let commands = output.as_array().map_or(&[][..], Vec::as_slice);
            let mut walk = depart::Walk::new(&ctx, &part, commands);
            if unexplained {
                match &mut walk {
                    Ok(walk) => {
                        let parting = walk.find(&ctx, depart::Mode::Halving);
                        checked["departs"] = walk.departs(&parting);
                        loss.push(inventor_core::loss_items(&[walk.loss(&parting)]).remove(0));
                    }
                    Err(why) => checked["departs"] = json!({ "not_known": why }),
                }
            }
            if let Some(mode) = args.depart {
                let mut found = match &mut walk {
                    Ok(walk) => {
                        let parting = walk.find(&ctx, mode);
                        walk.to_json(&parting)
                    }
                    Err(why) => json!({ "error": why }),
                };
                found["part"] = json!(name);
                found["verdict"] = checked["verdict"].clone();
                found["differences"] = checked["differences"].clone();
                write(format!("{name}.depart.json"), &found)?;
            }
        }
        report["rebuild"] = json!({ "ok": r.ok, "message": r.message });
        report["reference"] = checked;
        if r.ok {
            outcome = format!(", rebuild ok, {words}");
            if !r.message.is_empty() {
                outcome += &format!(" ({})", r.message);
            }
        } else {
            outcome = format!(", rebuild failed: {}; {words}", r.message);
            status = 2;
        }
    }
    let summary = format!(
        "{name}: Inventor {} ({}), {count}, {} losses{outcome}",
        part.release.year,
        part.layout,
        loss.len()
    );
    report["loss"] = Value::Array(loss);
    write(format!("{name}.report.json"), &report)?;
    println!("{summary}");
    Ok(status)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `--cache-key WHAT FILE...`: the keys an answer for each file is kept under
    if let [flag, what, files @ ..] = args.as_slice() {
        if flag == "--cache-key" {
            for file in files {
                let Ok(input) = std::fs::read(file) else {
                    eprintln!("autodesk2sc: cannot read {file}");
                    return ExitCode::FAILURE;
                };
                let (key, before) = cache_keys(what, &input);
                println!("{key} {} {file}", before.as_deref().unwrap_or(&key));
            }
            return ExitCode::SUCCESS;
        }
    }
    let args = match parse(&args) {
        Ok(a) => a,
        Err(e) if e.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("autodesk2sc: {e}\n{USAGE}");
            return ExitCode::from(64);
        }
    };
    match run(&args) {
        Ok(status) => ExitCode::from(status),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script and the document of a fixture with file properties, as the writers make them.
    fn written() -> (Vec<Value>, Value) {
        let path = format!(
            "{}/../../tests/fixtures/verbinder.ipt",
            env!("CARGO_MANIFEST_DIR")
        );
        let part = inventor_core::import(&std::fs::read(path).unwrap(), None).unwrap();
        let script = inventor_core::script::write(&part, "verbinder");
        let document = inventor_core::document::write(&part, "verbinder").json;
        assert_eq!(script[0]["command"], "document.metadata.set");
        assert!(document["metadata"].is_object());
        (script, document)
    }

    /// The key of a kept answer leaves out the file properties, and nothing else: other
    /// properties give the same key, any other change another one; a step number stays the
    /// same, so an input without properties has a key of its own.
    #[test]
    fn the_cache_key_leaves_out_the_file_properties_only() {
        let (script, document) = written();
        let beside = b"ISO-10303-21;\nHEADER;";
        let key = |what: &str, v: &Value| {
            let mut input = pretty(v);
            input.extend_from_slice(beside);
            cache_keys(what, &input)
        };
        let (run, doc) = ("run script", "run document");
        let (base, before) = key(run, &Value::Array(script.clone()));
        assert_ne!(
            Some(&base),
            before.as_ref(),
            "the key differs from the whole input's"
        );
        let changed = |f: &dyn Fn(&mut Vec<Value>)| {
            let mut s = script.clone();
            f(&mut s);
            key(run, &Value::Array(s)).0
        };
        let at = |name: &str| script.iter().position(|c| c["command"] == name).unwrap();
        // other properties, more of them, none: the same key; the component's too
        let properties = at("component.metadata.set");
        assert_eq!(
            changed(&|s| s[properties]["params"]["properties"]["Designer"] = json!("somebody else")),
            base
        );
        assert_eq!(
            changed(&|s| s[properties]["params"] = json!({ "component": "verbinder" })),
            base
        );
        assert_eq!(
            changed(&|s| s[0]["params"]["values"]["author"] = json!("somebody else")),
            base
        );
        assert_eq!(changed(&|s| s[0]["params"]["values"] = json!({})), base);
        assert_eq!(
            changed(&|s| s[0]["params"] = json!({ "values": { "description": "x" } })),
            base
        );
        // everything else counts
        let (parameter, sketch, feature) =
            (at("parameters.add"), at("sketch.line"), at("solid.extrude"));
        for other in [
            changed(&|s| s[parameter]["params"]["expression"] = json!("41 mm")),
            changed(&|s| s[sketch]["params"]["points"][0][0] = json!(-21.0)),
            changed(&|s| s[feature]["params"]["distance"] = json!("d2 + 1 mm")),
            changed(&|s| s[feature]["params"]["name"] = json!("Body2")),
            changed(&|s| s[0]["command"] = json!("document.metadata.unset")),
            changed(&|s| {
                s.remove(0);
            }),
            changed(&|s| s.swap(0, 1)),
            changed(&|s| s[properties - 1]["params"]["name"] = json!("other")),
            changed(&|s| {
                s.remove(properties);
            }),
            cache_keys(run, &pretty(&Value::Array(script.clone()))).0,
            key("run script rolled", &Value::Array(script.clone())).0,
        ] {
            assert_ne!(other, base);
        }
        // the document: its metadata left out, the rest counts
        let (base, before) = key(doc, &document);
        assert!(before.is_some());
        let changed = |f: &dyn Fn(&mut Value)| {
            let mut d = document.clone();
            f(&mut d);
            key(doc, &d).0
        };
        assert_eq!(
            changed(&|d| d["metadata"]["author"] = json!("somebody else")),
            base
        );
        assert_eq!(
            changed(&|d| {
                d.as_object_mut().unwrap().shift_remove("metadata");
            }),
            base
        );
        assert_eq!(
            changed(&|d| d["components"][0]["properties"]["Designer"] = json!("somebody else")),
            base
        );
        assert_eq!(
            changed(&|d| d["components"][0]["metadata"]["material"] = json!("Steel")),
            base
        );
        assert_eq!(
            changed(&|d| {
                let c = d["components"][0].as_object_mut().unwrap();
                c.shift_remove("metadata");
                c.shift_remove("properties");
            }),
            base
        );
        assert_eq!(
            key("eval", &document).0,
            cache_keys(
                "eval",
                &[&pretty(&changed_doc(&document))[..], beside].concat()
            )
            .0
        );
        for other in [
            changed(&|d| d["params"][0]["expression"] = json!("41 mm")),
            changed(&|d| d["features"][0]["name"] = json!("Sketch9")),
            changed(&|d| d["features"][1]["name"] = json!("Body2")),
            changed(&|d| d["name"] = json!("other")),
            changed(&|d| d["features"][0]["metadata"] = json!({ "a": 1 })),
            changed(&|d| d["components"][0]["name"] = json!("other")),
            changed(&|d| d["occurrences"][0]["grounded"] = json!(false)),
            changed(&|d| d["features"][0]["component"] = json!(99)),
            key("eval", &document).0,
        ] {
            assert_ne!(other, base);
        }
        // a STEP file and an input without metadata are their own key, as before
        let plain = |what: &str, input: &[u8]| {
            let mut hash = Sha256::new();
            hash.update(what.as_bytes());
            hash.update([0]);
            hash.update(input);
            hash.finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(cache_keys("eval", beside), (plain("eval", beside), None));
        let unkept = |c: &&Value| !KEY_IGNORES_PARAMS_OF.iter().any(|n| c["command"] == *n);
        let without = pretty(&Value::Array(
            script.iter().filter(unkept).cloned().collect(),
        ));
        assert_eq!(cache_keys(run, &without), (plain(run, &without), None));
    }

    fn changed_doc(document: &Value) -> Value {
        let mut d = document.clone();
        d["metadata"] = json!({ "part_number": "another" });
        d
    }

    /// A number of a kept answer is read back as it was written (`serde_json` with
    /// `float_roundtrip`): else a design written from kept answers differs in a last digit from
    /// the one written when SolidCraft was asked, and its openings are asked again (the three
    /// numbers are from joints of `tegu-enclosure`, read back one digit off before).
    #[test]
    fn a_kept_number_is_read_back_as_written() {
        for text in [
            "5.2295945351943366e-12",
            "-9.094947015042249e-12",
            "-3.1086244689504387e-15",
        ] {
            let read: Value = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&read).unwrap(), text);
        }
    }

    /// With `--cache`: an answer kept under the whole input's key (before the metadata was
    /// left out of it) is found and kept under the new key; one that names the command whose
    /// params are left out is not kept.
    #[test]
    fn answers_kept_before_are_found_and_refused_metadata_is_not_kept() {
        let dir =
            std::env::temp_dir().join(format!("autodesk2sc-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (script, _) = written();
        let input = pretty(&Value::Array(script.clone()));
        let (key, before) = cache_keys("run script", &input);
        let before = before.unwrap();
        std::fs::write(
            dir.join(format!("{before}.json")),
            r#"{"ok":true,"message":"old"}"#,
        )
        .unwrap();
        let answer = asked(Some(&dir), &dir, "run script", &input, || {
            panic!("not asked")
        });
        assert_eq!(answer["message"], "old");
        assert!(
            dir.join(format!("{key}.json")).exists()
                && !dir.join(format!("{before}.json")).exists()
        );
        assert_eq!(
            asked(Some(&dir), &dir, "run script", &input, || panic!(
                "not asked"
            )),
            answer
        );
        // a refused metadata value: given, not kept
        let mut other = script.clone();
        other[1]["params"]["expression"] = json!("1 mm");
        let input = pretty(&Value::Array(other));
        let refused = json!({ "ok": false, "message": "error: step 1 (document.metadata.set): `author` has a control character" });
        let got = asked(Some(&dir), &dir, "run script", &input, || {
            (refused.clone(), true)
        });
        assert_eq!(got, refused);
        assert!(!dir
            .join(format!("{}.json", cache_keys("run script", &input).0))
            .exists());
        let fine = json!({ "ok": false, "message": "error: step 40 (solid.extrude): no profile" });
        asked(Some(&dir), &dir, "run script", &input, || {
            (fine.clone(), true)
        });
        assert!(dir
            .join(format!("{}.json", cache_keys("run script", &input).0))
            .exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn stopped(at: usize, command: &str, reason: &str) -> Rebuilt {
        Rebuilt {
            ok: false,
            message: format!("error: step {} ({command}): {reason}", at + 1),
            measure: None,
            unmeasured: None,
        }
    }

    /// `--exact-only` is the plugin's option `content` set to `exact`, so it goes with `--as-plugin` only.
    #[test]
    fn exact_only_goes_with_as_plugin() {
        let args = |a: &[&str]| parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let both = args(&["p.ipt", "--as-plugin", "--exact-only"]).unwrap();
        assert!(both.as_plugin && both.exact_only);
        assert!(!args(&["p.ipt", "--as-plugin"]).unwrap().exact_only);
        assert_eq!(
            args(&["p.ipt", "--exact-only"]).err().as_deref(),
            Some("--exact-only goes with --as-plugin")
        );
        // an assembly's parts follow the plugin's option: its default, the solids, or every history
        let asm = args(&["a.iam", "--as-plugin"]).unwrap();
        assert!(!asm.exact_only && !asm.keep_history);
        assert!(
            args(&["a.iam", "--as-plugin", "--exact-only"])
                .unwrap()
                .exact_only
        );
        assert!(
            args(&["a.iam", "--as-plugin", "--keep-history"])
                .unwrap()
                .keep_history
        );
        for wrong in [
            &["a.iam", "--keep-history"][..],
            &["p.ipt", "--as-plugin", "--keep-history"],
            &["a.iam", "--as-plugin", "--exact-only", "--keep-history"],
        ] {
            assert_eq!(
                args(wrong).err().as_deref(),
                Some("--keep-history goes with --as-plugin for an assembly, without --exact-only")
            );
        }
    }

    /// `--option file_properties=VALUE` is the plugin's option, read by the plugin's code; the
    /// mapping comes from `inventor-import.json` beside the part, `--mapping FILE` or none;
    /// both writers give the design what the file says.
    #[test]
    fn the_file_properties_options_and_the_mapping_file() {
        use inventor_core::iprops::{MappingFile, Mode, Take, MAPPING_FILE};
        let args = |a: &[&str]| parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            args(&["p.ipt"]).unwrap().properties,
            inventor_core::iprops::Options::default()
        );
        assert_eq!(
            args(&["p.ipt", "--option", "file_properties=inventor"])
                .unwrap()
                .properties
                .mode,
            Mode::InventorOnly
        );
        assert_eq!(
            args(&["p.ipt", "--option", "file_properties=x"])
                .err()
                .unwrap(),
            "--option file_properties: must be one of default, inventor, none"
        );
        assert_eq!(
            args(&["p.ipt", "--option", "map1_part_number=title"])
                .err()
                .unwrap(),
            "--option takes file_properties, not map1_part_number"
        );
        assert!(args(&["p.ipt", "--option", "file_properties"]).is_err());
        assert!(args(&["p.ipt", "--mapping", "m.json", "--no-mapping"]).is_err());
        // a folder of the test's own with a copy of the part
        let dir = std::env::temp_dir().join(format!("autodesk2sc-mapping-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = format!(
            "{}/../../tests/fixtures/verbinder.ipt",
            env!("CARGO_MANIFEST_DIR")
        );
        let part = dir.join("verbinder.ipt");
        std::fs::copy(fixture, &part).unwrap();
        let part = part.to_str().unwrap();
        let of = |a: &[&str]| properties(&args(a).unwrap());
        // no file: the default
        assert_eq!(
            of(&[part]).unwrap(),
            inventor_core::iprops::Options::default()
        );
        assert_eq!(
            of(&[part, "--mapping", dir.join("none.json").to_str().unwrap()])
                .err()
                .unwrap(),
            format!(
                "--mapping {}: no such file",
                dir.join("none.json").display()
            )
        );
        // the file beside the part
        let file = json!({ "format": "inventor-import-mapping/1", "iproperties": { "part_number": "Designer", "material": null, "author": { "set": "Inventor User Defined Properties", "name": "nobody" } } });
        std::fs::write(dir.join(MAPPING_FILE), file.to_string()).unwrap();
        let chosen = of(&[part]).unwrap();
        assert_eq!(chosen.file, MappingFile::Used(MAPPING_FILE.into()));
        assert_eq!(
            (&chosen.mapping.0[7], &chosen.mapping.0[4]),
            (
                &Take::Nothing,
                &Take::InSet {
                    set: "Inventor User Defined Properties".into(),
                    name: "nobody".into()
                }
            )
        );
        assert_eq!(
            of(&[part, "--no-mapping"]).unwrap(),
            inventor_core::iprops::Options::default()
        );
        assert_eq!(
            of(&[part, "--option", "file_properties=none"])
                .unwrap()
                .file,
            MappingFile::None
        );
        // an invalid one: the default mapping, named
        let other = dir.join("other.json");
        std::fs::write(
            &other,
            "{\"format\": \"inventor-import-mapping/1\", \"iproperties\": {\"weight\": null}}",
        )
        .unwrap();
        let invalid = of(&[part, "--mapping", other.to_str().unwrap()]).unwrap();
        assert_eq!(invalid.mapping, inventor_core::iprops::Mapping::default());
        assert!(
            matches!(&invalid.file, MappingFile::Invalid(name, why) if name == other.to_str().unwrap() && why.starts_with("iproperties: unknown target \"weight\""))
        );
        std::fs::remove_dir_all(&dir).unwrap();
        let mut source = inventor_core::Source::open(
            &std::fs::read(format!(
                "{}/../../tests/fixtures/verbinder.ipt",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap(),
            None,
        )
        .unwrap();
        source.set_properties(chosen.clone());
        let part = source.import().unwrap();
        let said: Vec<&str> = part
            .losses
            .iter()
            .filter(|l| l.code.contains("mapping") || l.code == "property-not-found")
            .map(|l| l.code)
            .collect();
        assert_eq!(said, ["mapping-file-used", "property-not-found"]);
        let script = inventor_core::script::write(&part, "verbinder");
        let document = inventor_core::document::write(&part, "verbinder").json;
        let values = &script[0]["params"]["values"];
        assert_eq!(values, &document["metadata"]);
        assert_eq!(&values["part_number"], &json!("PDM"));
        assert!(values.get("author").is_none());
        let set = script
            .iter()
            .find(|c| c["command"] == "component.metadata.set")
            .unwrap();
        assert_eq!(set["params"]["part_number"], "PDM");
        assert!(set["params"].get("material").is_none());
        // Designer fills the part number, so Part Number and Material are free properties
        let free = &set["params"]["properties"];
        assert_eq!(
            (
                &free["Part Number"],
                &free["Material"],
                free.get("Designer")
            ),
            (&json!("verbinder"), &json!("Holz (Birke)"), None)
        );
        let component = &document["components"][0];
        assert_eq!(
            (
                &component["metadata"]["part_number"],
                &component["properties"]
            ),
            (&json!("PDM"), free)
        );
    }

    /// A body SolidCraft cannot read is left out with every command that moves it, removes
    /// its component and gives it its own name back, and is named by that name.
    #[test]
    fn a_refused_import_goes_with_its_commands() {
        let script = json!([
            { "command": "component.create", "params": { "name": "3" } },
            { "command": "file.insert_step", "params": { "path": "imported/1.step", "name": "1 (import)" } },
            { "command": "component.move_features", "params": { "features": ["1 (import)"], "component": 1 } },
            { "command": "component.delete", "params": { "component": "1 (import)" } },
            { "command": "timeline.rename", "params": { "feature": "1 (import)", "name": "1" } },
            { "command": "file.insert_step", "params": { "path": "imported/2.step", "name": "Base2" } },
        ]);
        let (range, item) =
            refused(&script, &stopped(1, "file.insert_step", "unreadable")).unwrap();
        assert_eq!(
            (range, item["subject"].as_str(), item["code"].as_str()),
            (1..5, Some("1"), Some("feature-refused"))
        );
    }

    /// A sketch on a face pick SolidCraft refuses is put on the frame the document keeps
    /// beside the pick; nothing else is.
    #[test]
    fn a_sketch_whose_face_is_refused_goes_on_its_own_plane() {
        let path = format!(
            "{}/../../tests/fixtures/bar.ipt",
            env!("CARGO_MANIFEST_DIR")
        );
        let part = inventor_core::import(&std::fs::read(path).unwrap(), None).unwrap();
        let mut commands = inventor_core::script::write(&part, "bar");
        let on_face = |c: &Value| {
            c["command"] == "sketch.create" && c["params"]["plane"].get("face").is_some()
        };
        let at = commands
            .iter()
            .position(on_face)
            .expect("bar has a sketch on a face");
        let name = commands[at]["params"]["name"].as_str().unwrap().to_string();
        let script = Value::Array(commands.clone());
        let reason =
            "invalid parameters for `sketch.create`: the selected planar face no longer exists";
        assert_eq!(
            refused_face(&script, &stopped(at, "sketch.create", reason)),
            Some((at, name.clone(), reason.to_string()))
        );
        // another command of the sketch, and a sketch on a plane
        assert_eq!(
            refused_face(&script, &stopped(at + 1, "sketch.line", "no")),
            None
        );
        let plain = commands
            .iter()
            .position(|c| c["command"] == "sketch.create" && !on_face(c))
            .unwrap();
        assert_eq!(
            refused_face(&script, &stopped(plain, "sketch.create", "no")),
            None
        );

        let document = inventor_core::document::write(&part, "bar").json;
        let kept = document["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name.as_str())
            .map(|f| f["plane"]["plane"].clone())
            .unwrap();
        assert!(free(&mut commands[at], &part));
        assert_eq!(
            commands[at]["params"],
            json!({ "name": name, "plane": kept })
        );
        // once only, and never a sketch that was on a plane
        assert!(!free(&mut commands[at], &part));
        assert!(!free(&mut commands[plain], &part));

        // in a script written anew, with its loss
        let mut again = inventor_core::script::write(&part, "bar");
        let mut loss = Vec::new();
        let freed = [Freed {
            sketch: name,
            loss: json!({ "code": "sketch-face" }),
        }];
        free_again(&mut again, &part, &freed, &mut loss);
        assert_eq!(again, commands);
        assert_eq!(loss, [json!({ "code": "sketch-face" })]);
    }
}

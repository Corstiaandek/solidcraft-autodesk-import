//! The design of an assembly (docs/inventor/MAPPING.md "Assemblies: the design"): one component per
//! assembly file (the opened one at the top, each sub-assembly once), one component per part
//! file holding the part's stored solid as an import feature, and one occurrence per
//! occurrence of the file, placed where the file has it, all held by one rigid group, as
//! SolidCraft's own STEP import makes an assembly.
//!
//! [`read`] finds the files and reads what they hold (each file once) into a [`Plan`];
//! [`write`] makes the document of it, and can make it again when a part has to go
//! (`assembly_check`). The plan can also be made by hand (tests, `autodesk2sc --plan`).

use crate::assembly_features::{self, Features};
use crate::budget;
use crate::document;
use crate::finder::{self, Folder, How, Outcome, Report};
use crate::iprops;
use crate::model::Loss;
use crate::occurrences::{self, Occurrence, Placed, Placement};
use autodesk_core::design;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// A part file, once: its component's name and properties, and its stored solid as STEP or
/// why it cannot be carried over.
#[derive(Debug, Clone)]
pub struct PartDef {
    /// The component's name (`document::component_name` of the file name without extension).
    pub name: String,
    /// The file as it was found (for the report).
    pub file: String,
    pub body: Result<Body, Vec<String>>,
    /// The component's properties as the part importer sets them (`model::Part::component`).
    pub properties: Map<String, Value>,
    /// The part's Inventor appearance (`appearance`); none when its file is not read.
    pub appearance: Option<crate::appearance::Found>,
    /// Why the part is not placed although its file was found (SolidCraft refuses its
    /// solid, the import's limits do not pay for it): its occurrences are left out for this.
    pub left_out: Option<Leave>,
    /// The file's size in bytes, when the folder tells it.
    pub bytes: Option<u64>,
    /// The work counted while its solid was read (`budget::spend`): what SolidCraft's own
    /// time for the solid goes with, where the size does not tell it.
    pub work: u64,
    /// Bytes its solid segment unpacked to (0: not unpacked) and bytes counted for the
    /// search grids of its spline surfaces (`budget::held`), while it was read.
    pub solid: usize,
    pub grids: u64,
    /// Bytes of its STEP text when it was read (0: none).
    pub step: usize,
    /// Its feature history, when the part comes in with it ([`read_histories`]); the stored
    /// solid stays in `body`, for the case that the history has to go again.
    pub history: Option<History>,
    /// What became of its history, for the report.
    pub kept: Kept,
}

impl PartDef {
    /// A part whose file is not read (yet).
    pub fn unread(name: String, file: String) -> PartDef {
        PartDef {
            name,
            file,
            body: Err(vec!["the file is not read".to_string()]),
            properties: Map::new(),
            appearance: None,
            left_out: None,
            bytes: None,
            work: 0,
            solid: 0,
            grids: 0,
            step: 0,
            history: None,
            kept: Kept::NotAsked,
        }
    }

    /// The part comes in as its stored solid after all (`code`, `why`): its history goes.
    pub fn back_to_solid(&mut self, code: &'static str, why: String) {
        self.history = None;
        self.kept = Kept::Solid { code, why };
    }
}

/// What an assembly's parts come in as (the plugin's option `content`; MAPPING.md
/// "Assemblies: parts with their history").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Content {
    /// A part's feature history when it gives the part's stored solid (the rule of a part
    /// opened alone, `selfcheck`) and the limits pay for it; else its stored solid.
    Checked,
    /// As `Checked`, and the history also when it does not give the stored solid.
    History,
    /// Every part as its stored solid; no history is read.
    #[default]
    Solids,
}

/// One solid body of a part's history as SolidCraft measured it in the part's own design.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Built {
    pub volume: f64,
    pub area: f64,
    pub com: [f64; 3],
}

/// A part's feature history as it goes into the assembly's design.
#[derive(Debug, Clone)]
pub struct History {
    /// The features of the part's own document (`document::write`), their ids moved by
    /// `base` (`document::rebase`); empty while a design written from the plan holds them.
    pub features: Vec<Value>,
    pub base: u64,
    /// The part's parameters, named with its prefix (`document::parameter_prefix`).
    pub params: Vec<Value>,
    /// Its text parameters, named the same way (the document's `text_params`).
    pub text_params: Vec<Value>,
    pub prefix: String,
    /// The bodies the history builds, as measured in the part's own design (none: it was not
    /// measured, the history is kept on request).
    pub built: Option<Vec<Built>>,
    /// The time SolidCraft is taken to need to build and measure it again, ms.
    pub ms: f64,
    /// The features as JSON, bytes.
    pub bytes: usize,
    /// Whether a mirror or pattern repeats features in it: such a part's features go first
    /// in the design (they change bodies other parts' histories built before them).
    pub repeats: bool,
    /// The codes of the items its conversion and its check said of it (a part opened alone
    /// has them in its report).
    pub losses: Vec<&'static str>,
    /// What SolidCraft says the stored solid's edges lie off their faces, mm
    /// (`oracle::reported_gap`; 0: nothing): the check of the part widened the area by it.
    pub edge_gap: f64,
}

/// What became of a part's feature history.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept {
    /// It was not asked for ([`Content::Solids`]), or the part is not placed.
    NotAsked,
    /// The part comes in with it: it gives the stored solid (`reason`: exact, within
    /// tolerance), or it does not and is kept on request (`although`: why it does not).
    History {
        reason: String,
        although: Option<String>,
    },
    /// The part comes in as its stored solid: a code for the report (`part-history-…`) and why.
    Solid { code: &'static str, why: String },
}

/// The codes of [`Kept::Solid`], with the words of the report's item for each.
pub const HISTORY_CODES: [(&str, &str, &str); 9] = [
    ("part-history-differs", "dropped", "the rebuilt history does not give the solid stored in the part"),
    ("part-history-lost-features", "dropped", "a feature that changed the solid, or may have, could not be carried over"),
    ("part-history-combined", "dropped", "the history gives the part's solid alone, but not inside the assembled design, where SolidCraft lets a feature of one part reach the bodies of another"),
    ("part-history-over-budget", "dropped", "the limits SolidCraft sets the plugin (time, work, memory) did not pay for reading and checking the history"),
    ("part-history-unchecked", "dropped", "the history could not be checked against the stored solid"),
    ("part-history-bodies", "dropped", "its features name the bodies they work on, and body names are the design's, not the part's (not carried over inside an assembly yet)"),
    ("part-history-unread", "dropped", "the history could not be read"),
    ("part-history-none", "info", "the part's own history is a body brought in whole, which is its stored solid"),
    ("part-history-cancelled", "info", "the import was asked to end"),
];

/// A stored solid as STEP text.
#[derive(Debug, Clone)]
pub struct Body {
    pub step: String,
    pub solids: usize,
    /// Its faces and its separate pieces (`Reference::faces`, `pieces`), for the check of a
    /// history against it.
    pub faces: usize,
    pub pieces: usize,
    /// How far the stored solid may be from the true part (its approximated faces and gaps).
    pub tolerance: crate::oracle::Tolerance,
}

/// What an occurrence places.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// The entry of [`Plan::parts`].
    Part(usize),
    /// The entry of [`Plan::assemblies`].
    Assembly(usize),
    /// Nothing that can be placed: the occurrence is left out for this reason.
    Left(Leave),
}

/// Why an occurrence is left out: a loss item without its count.
#[derive(Debug, Clone, PartialEq)]
pub struct Leave {
    pub severity: &'static str,
    pub code: &'static str,
    /// What is missing (the file's name).
    pub subject: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct PlanOcc {
    /// The occurrence's id in its assembly file (constraints name their sides by these).
    pub id: u32,
    pub name: String,
    pub target: Target,
    pub placement: Result<Placement, String>,
    pub suppressed: bool,
    /// The presumed grounded flag (`occurrences::GROUNDED`); `None`: the file has no flags.
    pub grounded: Option<bool>,
    pub pattern: bool,
    /// The file marks it as the weldment's occurrence that stands for its weld beads
    /// (`occurrences::Occurrence::weld_beads`).
    pub weld_beads: bool,
}

/// An assembly file, once.
#[derive(Debug, Clone)]
pub struct AsmDef {
    pub name: String,
    pub file: String,
    pub occurrences: Result<Vec<PlanOcc>, String>,
}

/// What the files hold. `assemblies[0]` is the opened assembly.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub assemblies: Vec<AsmDef>,
    pub parts: Vec<PartDef>,
    /// Said while reading, once each (an ambiguous file that is placed all the same, a part's
    /// name or properties).
    pub losses: Vec<Loss>,
    /// Within limits: the estimates the parts were read by (`budget::Assembly::facts`).
    pub costs: Option<Value>,
    /// The opened assembly's constraints, when they are read (`Reading::constraints`).
    pub constraints: Option<crate::assembly_constraints::PlanConstraints>,
    /// The constraints and joints the files of sub-assemblies hold between their own
    /// occurrences: (the assembly of `assemblies`, what its file holds), for the files that
    /// hold any (docs/inventor/MAPPING.md "Constraints and joints in the files of sub-assemblies").
    pub nested: Vec<(usize, crate::assembly_constraints::PlanConstraints)>,
    /// What the parts were to come in as, and with [`Content::Solids`] why (for the report).
    pub content: Content,
    pub solids_why: String,
    /// The time SolidCraft is estimated to have taken for the checks of the parts' histories, ms.
    pub checks_ms: f64,
    /// Per assembly of `assemblies` the features made in it (`assembly_features`): none
    /// where they were not looked for (a plan written by hand), an error where they do not
    /// read.
    pub features: Vec<Option<Result<Features, String>>>,
    /// The solids the assembly files store for the occurrences their features changed
    /// (the solids themselves on the command line only: the check compares with them).
    pub changed: Vec<ChangedSolid>,
    /// The weld beads the weldment files store (one solid per weldment with fillet or groove
    /// welds; MAPPING.md "Assemblies: the weld beads placed").
    pub beads: Vec<BeadSolid>,
}

/// The weld beads of a weldment file: one solid for all its fillet and groove welds, in the
/// weldment's own coordinates (FORMAT.md "Features of the assembly").
#[derive(Debug, Clone)]
pub struct BeadSolid {
    /// The entry of [`Plan::assemblies`]: the weldment that stores it.
    pub assembly: usize,
    /// The weldment's occurrence without a document that stands for the beads (its id), or why
    /// the beads cannot be placed by it.
    pub occurrence: Result<u32, String>,
    /// The name of its component, import feature and bodies (`Welds`, unique among the names of
    /// the weldment's components).
    pub name: String,
    /// The solid as STEP, or why it cannot be carried over.
    pub body: Result<Body, Vec<String>>,
    /// The index of its body node ([`crate::layouts::WELD_BEAD_BODY_INDEX`]).
    pub index: u32,
}

/// The code of a weldment's bead occurrence whose solid is not placed.
pub const BEADS_NOT_PLACED: &str = "weld-beads-not-placed";
/// The name a weldment's beads get, made unique among its components.
pub const BEAD_NAME: &str = "Welds";
/// The code of an occurrence that places no document (a weldment's beads among them).
const NO_DOCUMENT: &str = "occurrence-no-document";

/// Why a changed solid is not read: its occurrence is not placed (the plugin reads only the
/// solids it places).
pub const NOT_READ: &str = "not read: its occurrence is not placed";

/// The solid an assembly file stores for an occurrence that its features changed.
#[derive(Debug, Clone)]
pub struct ChangedSolid {
    /// The entry of [`Plan::assemblies`] that stores it.
    pub assembly: usize,
    /// The occurrence: ids from that assembly down.
    pub path: Vec<u32>,
    /// The solid as STEP, in the coordinates of the occurrence's part, or why it cannot be
    /// carried over. When it is there, the design places it in place of the part
    /// ([`write`]: a component of its own).
    pub body: Result<Body, Vec<String>>,
    /// The index of its body node in the assembly file (`assembly_features::Changed`).
    pub index: u32,
}

/// One body placement in the design: the path of occurrence names from the top (as
/// SolidCraft names a placed body, `top:1/sub:2/pin:1`), the part and where its own
/// coordinates stand in the design.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub path: Vec<String>,
    pub part: usize,
    pub placement: Placement,
    /// The entry of [`Plan::changed`] when features of an assembly changed this occurrence
    /// (the outermost assembly that stores a solid for it).
    pub changed: Option<usize>,
    /// The entry of [`Plan::changed`] whose solid the design places here in place of the
    /// part (the outermost one that is read); none: the part as its file holds it.
    pub placed_as: Option<usize>,
}

/// The placement of a weldment's beads in the design: the path of occurrence names from the
/// top (`top:1/frame:1/Welds:1`), the entry of [`Plan::beads`] and where the weldment's own
/// coordinates stand in the design.
#[derive(Debug, Clone, PartialEq)]
pub struct BeadInstance {
    pub path: Vec<String>,
    pub bead: usize,
    pub placement: Placement,
}

pub struct Written {
    pub json: Value,
    pub losses: Vec<Loss>,
    pub totals: Value,
    pub instances: Vec<Instance>,
    /// Per part: the file the STEP text is written to beside the design, when it is placed.
    pub step_files: Vec<Option<String>>,
    /// Per feature of the document, in its order: the part.
    pub feature_parts: Vec<usize>,
    /// The features of the parts' histories come first: how many they are, per part in the
    /// document's order (part, features), and the time SolidCraft is taken to need for
    /// building and measuring them (ms). The import features follow.
    pub history_features: usize,
    pub history_parts: Vec<(usize, usize)>,
    pub history_ms: f64,
    /// The top occurrence's id, and per assembly of the plan per occurrence of its list the
    /// id of its occurrence in the document (none: not placed).
    pub top_occurrence: Option<u64>,
    pub occurrence_ids: Vec<Vec<Option<u64>>>,
    /// Per entry of [`Plan::changed`] what the report says of it: the assembly file, the
    /// occurrence path and the solid's facts (`file`: the STEP file of its import feature when
    /// the design places it), or `blocked`.
    pub changed: Vec<Value>,
    /// The import features of the changed solids placed, after those of the parts: per
    /// feature the entry of [`Plan::changed`].
    pub changed_features: Vec<usize>,
    /// Per entry of [`Plan::beads`] what the report says of it (as `changed`), the import
    /// features of the beads placed (after those of the changed solids: per feature the entry),
    /// and every placement of them.
    pub beads: Vec<Value>,
    pub bead_features: Vec<usize>,
    pub bead_instances: Vec<BeadInstance>,
    /// Per component of an assembly file in the design (the shared one of each file, and the
    /// copies a placement with a changed occurrence inside gets): the assembly and the ids of
    /// its occurrences in the document (none: not placed); `variant_at`: the component each
    /// document occurrence that places an assembly file places, as an index of this list.
    /// The top's is the first.
    pub variant_ids: Vec<(usize, Vec<Option<u64>>)>,
    pub variant_at: HashMap<u64, usize>,
}

impl Written {
    /// No design (a place holder while one is written again).
    pub fn empty() -> Written {
        Written {
            json: Value::Null,
            losses: Vec::new(),
            totals: Value::Null,
            instances: Vec::new(),
            step_files: Vec::new(),
            feature_parts: Vec::new(),
            history_features: 0,
            history_parts: Vec::new(),
            history_ms: 0.0,
            top_occurrence: None,
            occurrence_ids: Vec::new(),
            changed: Vec::new(),
            changed_features: Vec::new(),
            beads: Vec::new(),
            bead_features: Vec::new(),
            bead_instances: Vec::new(),
            variant_ids: Vec::new(),
            variant_at: HashMap::new(),
        }
    }

    /// Moves the STEP texts out of the document back into `plan`, which made it: the plan
    /// can then be written again (without a part SolidCraft refuses, `assembly_check`).
    pub fn give_back(mut self, plan: &mut Plan) {
        let mut features = self.json["features"]
            .as_array_mut()
            .map(std::mem::take)
            .unwrap_or_default()
            .into_iter();
        for &(i, n) in &self.history_parts {
            let own: Vec<Value> = features.by_ref().take(n).collect();
            if let Some(h) = plan.parts.get_mut(i).and_then(|p| p.history.as_mut()) {
                h.features = own;
            }
        }
        let back = |feature: Option<Value>, body: Option<&mut Result<Body, Vec<String>>>| {
            if let (Some(Value::Object(mut f)), Some(Ok(body))) = (feature, body) {
                if let Some(Value::String(step)) = f.remove("step") {
                    body.step = step;
                }
            }
        };
        for &i in self.feature_parts.iter().skip(self.history_features) {
            back(features.next(), plan.parts.get_mut(i).map(|p| &mut p.body));
        }
        for &c in &self.changed_features {
            back(
                features.next(),
                plan.changed.get_mut(c).map(|c| &mut c.body),
            );
        }
        for &b in &self.bead_features {
            back(features.next(), plan.beads.get_mut(b).map(|b| &mut b.body));
        }
    }

    /// The bytes of the STEP texts in the document (a body a part's history brings in whole
    /// counts as well).
    pub fn step_bytes(&self) -> usize {
        self.json["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["step"].as_str())
            .map(str::len)
            .sum()
    }
}

/// How deep sub-assemblies may nest before the rest is left out (a guard: the finder marks
/// cycles already).
const MAX_DEPTH: usize = 64;

/// SolidCraft's `transform` of a placement ([`design::transform`]).
pub fn transform(p: &Placement) -> [[f64; 4]; 4] {
    design::transform(&p.rotation, &p.translation)
}

/// The rotation made exactly orthonormal ([`design::orthonormal`]): the reader takes rows
/// within 1e-6 of it. A mirror image is left as it is (it is not placed).
pub fn rigid(p: &Placement) -> Placement {
    if p.mirrored() {
        return *p;
    }
    Placement {
        rotation: design::orthonormal(&p.rotation),
        translation: p.translation,
    }
}

fn leave(severity: &'static str, code: &'static str, subject: &str, message: String) -> Target {
    Target::Left(Leave {
        severity,
        code,
        subject: subject.to_string(),
        message,
    })
}

/// The file name without its extension.
fn stem(path: &[String]) -> String {
    let name = path.last().map(String::as_str).unwrap_or("");
    match name.rfind('.') {
        Some(at) if at > 0 => name[..at].to_string(),
        _ => name.to_string(),
    }
}

/// Reads one part file: its stored solid as STEP and its component's properties
/// (`properties`: what the user chose for them). A solid segment that unpacks to more than
/// `solid_limit` bytes is not read ([`crate::SOLID_TOO_LARGE`]). The file's bytes are let
/// go of as soon as the file is opened.
pub fn read_part(
    data: Vec<u8>,
    name: &str,
    properties: &iprops::Options,
    solid_limit: usize,
) -> (Result<Body, Vec<String>>, Map<String, Value>, Vec<Loss>) {
    let (body, properties, said, _) = read_part_look(data, name, properties, solid_limit);
    (body, properties, said)
}

/// What one part file gives: [`read_part`], and the part's Inventor appearance (none when
/// the file cannot be opened).
pub type PartRead = (
    Result<Body, Vec<String>>,
    Map<String, Value>,
    Vec<Loss>,
    Option<crate::appearance::Found>,
);

/// As [`read_part`], with the part's Inventor appearance.
pub fn read_part_look(
    data: Vec<u8>,
    name: &str,
    properties: &iprops::Options,
    solid_limit: usize,
) -> PartRead {
    // the stored solid, the properties and the styles are all that is taken of the file
    let wanted = [crate::SOLID_SEGMENT, crate::appearance::SEGMENT];
    let file = match crate::container::PartFile::open_segments(&data, None, &wanted) {
        Ok(f) => f,
        Err(e) => {
            return (
                Err(vec![format!("the file cannot be read ({e})")]),
                Map::new(),
                Vec::new(),
                None,
            )
        }
    };
    drop(data);
    let mut source = crate::Source::of(file, solid_limit);
    source.set_properties(properties.clone());
    let (properties, said) = source.component_properties();
    let look = source.appearance();
    let body = source.reference(name).map(|mut r| {
        // held until the design is handed over: without the room the text grew into
        r.step.shrink_to_fit();
        Body {
            step: r.step,
            solids: r.solids,
            faces: r.faces,
            pieces: r.pieces,
            tolerance: r.tolerance,
        }
    });
    (body, properties, said, Some(look))
}

/// How the parts of an assembly are read.
pub struct Reading<'a> {
    /// What each part's component gets of its file properties (the plugin's option
    /// `file_properties` and the mapping file beside the opened assembly).
    pub properties: iprops::Options,
    /// The limits the import has to stay within (the plugin's); none on the command line.
    pub limits: Option<budget::Limits>,
    /// Told before each part file is read: how many are read, of how many. `false` ends the
    /// reading (the user gave up): the parts not read yet stay unread.
    pub progress: &'a mut dyn FnMut(usize, usize) -> bool,
    /// The plugin's memory now in bytes, where it can read it (`memory_size`); else the
    /// budget estimates it.
    pub memory: Option<fn() -> f64>,
    /// Whether the opened assembly's constraints are read (not with `Off`), and the points of
    /// their sides looked for in the parts' stored solids (`Made` only: each such part file
    /// read once more; the plugin writes joints only, which need none).
    pub constraints: crate::assembly_check::Constraints,
    /// What the parts come in as, and with `Content::Solids` why (for the report).
    pub content: Content,
    pub solids_why: String,
    /// What checks a part's history alone (`assembly_history`); none: every part its solid.
    pub hosts: Option<&'a mut dyn crate::assembly_history::Hosts>,
    /// The time SolidCraft has for everything the import asks of it, ms
    /// (`assembly_check::Budget::ms`).
    pub ms: f64,
}

impl Reading<'_> {
    /// The command line's: default properties, no limits.
    pub fn plain(progress: &mut dyn FnMut(usize, usize) -> bool) -> Reading<'_> {
        Reading {
            properties: iprops::Options::default(),
            limits: None,
            progress,
            memory: None,
            constraints: crate::assembly_check::Constraints::Off,
            content: Content::Solids,
            solids_why: String::new(),
            hosts: None,
            ms: f64::INFINITY,
        }
    }
}

/// The reason in a part's `left_out` when the import's limits do not pay for it.
pub const OVER_BUDGET: &str = "part-over-budget";
/// The reason when SolidCraft does not import the part's solid (`assembly_check`).
pub const SOLID_REFUSED: &str = "part-solid-refused";

/// What the assembly at `assembly` and the files it refers to hold (found as
/// [`finder::find`] finds them, each file read once): the finder's report and the plan of
/// the design. Within `reading.limits` the parts are read the smallest file first, and one
/// the limits do not pay for is left out and named ([`OVER_BUDGET`]; `budget::Assembly`).
pub fn read(
    assembly: &[String],
    folder: &dyn Folder,
    wider: Option<&dyn Folder>,
    reading: &mut Reading,
) -> (Report, Plan) {
    let mut occurrences: Vec<Option<Result<Vec<Occurrence>, String>>> = Vec::new();
    let mut constraints = None;
    let mut nested = Vec::new();
    let mut features: Vec<Option<Result<Features, String>>> = Vec::new();
    let mut changed: Vec<ChangedSolid> = Vec::new();
    let mut beads: Vec<BeadSolid> = Vec::new();
    // the occurrences an assembly's features changed; the solids it stores for them are read
    // once the parts are ([`read_changed`])
    let report = finder::find_with(assembly, folder, wider, &mut |data| {
        let read = data.map(assembly_features::read);
        if let Some(Ok(f)) = &read {
            let a = features.len();
            changed.extend(f.changed.iter().map(|c| ChangedSolid {
                assembly: a,
                path: c.path.clone(),
                body: Err(vec![NOT_READ.to_string()]),
                index: c.index,
            }));
            // a weldment with fillet or groove welds stores their beads as one solid
            if f.weldment && f.features.iter().any(|x| x.kind.effect() == "adds") {
                beads.push(BeadSolid {
                    assembly: a,
                    occurrence: Err(String::new()),
                    name: BEAD_NAME.to_string(),
                    body: Err(vec![NOT_READ.to_string()]),
                    index: crate::layouts::WELD_BEAD_BODY_INDEX,
                });
            }
        }
        features.push(read);
        if reading.constraints != crate::assembly_check::Constraints::Off {
            if occurrences.is_empty() {
                constraints = data.map(crate::assembly_constraints::read);
            } else if let Some(pc) = data.map(crate::assembly_constraints::read) {
                // a sub-assembly's own constraints, between its own occurrences
                if pc.read.as_ref().is_ok_and(|list| !list.is_empty()) {
                    nested.push((occurrences.len(), pc));
                }
            }
        }
        occurrences.push(data.map(|d| {
            occurrences::read(d)
                .map_err(|e| e.to_string())
                .and_then(|a| a.occurrences)
        }));
    });
    let (mut plan, paths) = targets(&report, occurrences);
    plan.constraints = constraints;
    plan.nested = nested;
    plan.features = features;
    plan.changed = changed;
    for b in &mut beads {
        b.occurrence = bead_occurrence(&plan.assemblies[b.assembly]);
        b.name = bead_name(&plan, b.assembly);
    }
    plan.beads = beads;
    let assembly_bytes = report
        .assemblies
        .iter()
        .filter_map(|a| folder.size(&a.path))
        .sum();
    let mut costs = read_parts(&mut plan, &paths, folder, reading, assembly_bytes);
    if !plan.changed.is_empty() || !plan.beads.is_empty() {
        let files: Vec<finder::Path> = report.assemblies.iter().map(|a| a.path.clone()).collect();
        if !plan.changed.is_empty() {
            read_changed(&mut plan, &files, folder, reading, costs.as_mut());
        }
        if !plan.beads.is_empty() {
            read_beads(&mut plan, &files, folder, reading, costs.as_mut());
        }
    }
    plan.solids_why = reading.solids_why.clone();
    if let (Some(hosts), true) = (
        reading.hosts.as_deref_mut(),
        reading.content != Content::Solids,
    ) {
        let mut asking = crate::assembly_history::Asking {
            content: reading.content,
            hosts,
            ms: reading.ms,
            memory: reading.memory,
            progress: &mut *reading.progress,
        };
        let mut files = |i: usize| {
            match (folder.left(), folder.size(&paths[i])) {
            (Some(left), size) if size.is_none_or(|s| s > left) => Err((
                crate::assembly_history::OVER_BUDGET,
                format!("reading its file again would pass the {} MB SolidCraft lets a plugin read in one import", finder::HOST_READ_LIMIT >> 20),
            )),
            _ => folder.read(&paths[i]).ok_or((crate::assembly_history::UNREAD, "the file cannot be read again".to_string())),
        }
        };
        crate::assembly_history::read(&mut plan, &mut files, &mut asking, costs.as_mut());
    }
    plan.costs = costs.map(|c| c.facts());
    if reading.constraints == crate::assembly_check::Constraints::Made {
        crate::assembly_constraints::find_picks(&mut plan, &paths, folder);
    }
    (report, plan)
}

/// The name of the occurrence `o`, the `k`-th of its assembly file, in the design: its own,
/// trimmed, or `COMPONENT:N` when it has none.
fn occurrence_name(o: &PlanOcc, k: usize, parts: &[PartDef], assemblies: &[AsmDef]) -> String {
    match o.name.trim() {
        "" => {
            let c = match o.target {
                Target::Part(i) => parts[i].name.clone(),
                Target::Assembly(s) => assemblies[s].name.clone(),
                Target::Left(_) => String::new(),
            };
            format!("{c}:{}", k + 1)
        }
        n => n.to_string(),
    }
}

/// The part the occurrence path `path` of ids from the assembly `a` down leads to, and the
/// occurrence's name in the design; none when it leads to no part.
fn leaf(plan: &Plan, mut a: usize, path: &[u32]) -> Option<(usize, String)> {
    for (level, id) in path.iter().enumerate() {
        let list = plan.assemblies.get(a)?.occurrences.as_ref().ok()?;
        let k = list.iter().position(|o| o.id == *id)?;
        let o = &list[k];
        match o.target {
            Target::Part(i) if level + 1 == path.len() => {
                return Some((i, occurrence_name(o, k, &plan.parts, &plan.assemblies)))
            }
            Target::Assembly(s) if level + 1 < path.len() => a = s,
            _ => return None,
        }
    }
    None
}

/// Why a changed solid is left out for the plugin's limits: what the report's items say
/// before the limit's own words.
pub const CHANGED_OVER_BUDGET: &str =
    "the limits SolidCraft sets the plugin did not pay for reading it";

/// Reads the solids the assembly files store for the occurrences their features changed
/// (`plan.changed`, docs/inventor/MAPPING.md "Assemblies: the changed solid placed"), each as STEP
/// with its occurrence's name as the product's, so that SolidCraft names the body after
/// the occurrence. Within `costs` (the plugin's limits) after the parts' solids, only those
/// whose part is placed, each assembly file once, the smallest first: a solid the limits
/// do not pay for stays `Err` with why (its occurrence is then placed as its part's file
/// holds it). Without limits (the command line) every one is read, also of an occurrence not
/// placed: the report gives them all.
fn read_changed(
    plan: &mut Plan,
    files: &[finder::Path],
    folder: &dyn Folder,
    reading: &mut Reading,
    costs: Option<&mut budget::Assembly>,
) {
    let within = costs.is_some();
    // per assembly file: the entries to read with their names
    let mut by_file: Vec<(usize, Vec<(usize, String)>)> = Vec::new();
    for c in 0..plan.changed.len() {
        let (a, path) = (plan.changed[c].assembly, plan.changed[c].path.clone());
        let name = match leaf(plan, a, &path) {
            Some((i, name))
                if !within || (plan.parts[i].body.is_ok() && plan.parts[i].left_out.is_none()) =>
            {
                name
            }
            None if !within => "changed".to_string(),
            _ => continue,
        };
        match by_file.iter_mut().find(|f| f.0 == a) {
            Some(f) => f.1.push((c, name)),
            None => by_file.push((a, vec![(c, name)])),
        }
    }
    let by_file = by_file
        .into_iter()
        .map(|(a, e)| {
            (
                a,
                e.into_iter().map(|(c, n)| (Slot::Changed(c), n)).collect(),
            )
        })
        .collect();
    read_stored(plan, files, folder, reading, costs, by_file);
}

/// What a solid read from an assembly file's `AmBREPSegment` is for.
#[derive(Debug, Clone, Copy)]
enum Slot {
    /// The entry of [`Plan::changed`].
    Changed(usize),
    /// The entry of [`Plan::beads`].
    Bead(usize),
}

impl Slot {
    fn index(self, plan: &Plan) -> u32 {
        match self {
            Slot::Changed(c) => plan.changed[c].index,
            Slot::Bead(b) => plan.beads[b].index,
        }
    }
    fn set(self, plan: &mut Plan, body: Result<Body, Vec<String>>) {
        match self {
            Slot::Changed(c) => plan.changed[c].body = body,
            Slot::Bead(b) => plan.beads[b].body = body,
        }
    }
    fn none_stored(self) -> &'static str {
        match self {
            Slot::Changed(_) => "the assembly stores no solid for it",
            Slot::Bead(_) => "the weldment stores no solid for its weld beads",
        }
    }
}

/// Reads per assembly file of `by_file` the solids its `AmBREPSegment` stores for the slots
/// given, each as STEP named as given; within `costs` the smallest file first, each counted
/// as a part's file is ([`read_changed`]).
fn read_stored(
    plan: &mut Plan,
    files: &[finder::Path],
    folder: &dyn Folder,
    reading: &mut Reading,
    mut costs: Option<&mut budget::Assembly>,
    mut by_file: Vec<(usize, Vec<(Slot, String)>)>,
) {
    let within = costs.is_some();
    let size = |a: usize| files.get(a).and_then(|p| folder.size(p)).unwrap_or(0);
    if within {
        by_file.sort_by_key(|(a, _)| (size(*a), *a));
    }
    for (a, entries) in by_file {
        let Some(path) = files.get(a) else { continue };
        let bytes = size(a);
        let mut limit = usize::MAX;
        let over = |why: String| vec![format!("{CHANGED_OVER_BUDGET}: {why}")];
        if let Some(costs) = costs.as_deref_mut() {
            let refused = match folder.left() {
                Some(left) if bytes > left => Some(format!("reading the assembly file {} again would pass the {} MB SolidCraft lets a plugin read in one import", plan.assemblies[a].file, finder::HOST_READ_LIMIT >> 20)),
                _ => match costs.admit(bytes, 0, 0, reading.memory.map(|m| m())) {
                    Ok(allowance) => {
                        limit = allowance.solid_limit;
                        budget::allow_at_most(allowance.units, allowance.memory);
                        None
                    }
                    Err(why) => Some(format!("reading the assembly file {} again for them: {why}", plan.assemblies[a].file)),
                },
            };
            if let Some(why) = refused {
                for (c, _) in &entries {
                    c.set(plan, Err(over(why.clone())));
                }
                continue;
            }
        } else {
            budget::allow(None);
        }
        let indices: Vec<u32> = entries.iter().map(|(c, _)| c.index(plan)).collect();
        let stored = match folder.read(path) {
            Some(data) => assembly_features::stored_within(&data, limit, &indices),
            None => Err("the assembly file cannot be read again".to_string()),
        };
        let (mut texts, mut kept) = (0usize, 0usize);
        for (c, name) in &entries {
            let index = c.index(plan);
            let body = match &stored {
                Err(why) if within && why == crate::SOLID_TOO_LARGE => Err(over(format!("the solids stored in the assembly file {} are too large for what the plugin has left", plan.assemblies[a].file))),
                Err(why) => Err(vec![why.clone()]),
                Ok(bodies) => match bodies.iter().find(|b| b.index == index && b.kind == crate::layouts::BODY_KIND_SOLID) {
                    None => Err(vec![c.none_stored().to_string()]),
                    Some(b) => b.solid.as_ref().map_err(Clone::clone).map(|solid| {
                        let mut r = crate::Reference::of(solid, name);
                        r.step.shrink_to_fit();
                        Body { step: r.step, solids: r.solids, faces: r.faces, pieces: r.pieces, tolerance: r.tolerance }
                    }),
                },
            };
            let body = match (body, costs.as_deref()) {
                // whatever was read after the work was ended is worth nothing
                (_, Some(_)) if budget::stopped() => Err(over(
                    "reading it takes more work or memory than the plugin had left".to_string(),
                )),
                (Ok(b), Some(costs)) if !costs.holds(kept + b.step.len()) => {
                    texts += b.step.len();
                    Err(over(format!("its solid is {:.1} MB as STEP text, and the design would not fit the memory SolidCraft gives the plugin beside what is read before it", b.step.len() as f64 / 1e6)))
                }
                (Ok(b), _) => {
                    texts += b.step.len();
                    kept += b.step.len();
                    Ok(b)
                }
                (Err(why), _) => Err(why),
            };
            c.set(plan, body);
        }
        if let Some(costs) = costs.as_deref_mut() {
            costs.read(
                bytes,
                budget::solid_held(),
                budget::held(),
                texts,
                budget::spent(),
                kept,
            );
        }
    }
    budget::allow(None);
}

/// Reads the weld beads the weldment files store (`plan.beads`, MAPPING.md "Assemblies: the
/// weld beads placed"), each as STEP with its name as the product's. Within `costs` after the
/// changed solids, only those of weldments that are placed and whose beads' occurrence is
/// known, the smallest file first; without limits every one whose occurrence is known.
fn read_beads(
    plan: &mut Plan,
    files: &[finder::Path],
    folder: &dyn Folder,
    reading: &mut Reading,
    costs: Option<&mut budget::Assembly>,
) {
    let placed = if costs.is_some() {
        placed_files(plan)
    } else {
        vec![true; plan.assemblies.len()]
    };
    let mut by_file: Vec<(usize, Vec<(Slot, String)>)> = Vec::new();
    for (b, x) in plan.beads.iter().enumerate() {
        if x.occurrence.is_ok() && placed.get(x.assembly).copied().unwrap_or(false) {
            by_file.push((x.assembly, vec![(Slot::Bead(b), x.name.clone())]));
        }
    }
    if !by_file.is_empty() {
        read_stored(plan, files, folder, reading, costs, by_file);
    }
}

/// Per assembly file of `plan`, whether an occurrence places it (walked from the top).
fn placed_files(plan: &Plan) -> Vec<bool> {
    let mut placed = vec![false; plan.assemblies.len()];
    let mut todo = vec![0usize];
    if let Some(p) = placed.first_mut() {
        *p = true;
    }
    while let Some(a) = todo.pop() {
        let Ok(list) = &plan.assemblies[a].occurrences else {
            continue;
        };
        for o in list {
            if let (Target::Assembly(s), None) =
                (&o.target, left_why(&plan.assemblies[a], o, &plan.parts))
            {
                if !placed[*s] {
                    placed[*s] = true;
                    todo.push(*s);
                }
            }
        }
    }
    placed
}

/// The occurrence of the weldment `asm` that stands for its weld beads: its one occurrence
/// without a document, placed at the weldment's origin (FORMAT.md: so every one of the corpus;
/// the beads' coordinates are proved for that placement only).
fn bead_occurrence(asm: &AsmDef) -> Result<u32, String> {
    // (the file marks it so, FORMAT.md "The bead occurrence's record")
    let list = asm
        .occurrences
        .as_ref()
        .map_err(|_| "the weldment's occurrences cannot be read".to_string())?;
    let none: Vec<&PlanOcc> = list
        .iter()
        .filter(|o| matches!(&o.target, Target::Left(l) if l.code == NO_DOCUMENT))
        .collect();
    let o = match none.as_slice() {
        [o] => o,
        [] => return Err("the weldment has no occurrence without a document to stand for its weld beads".into()),
        _ => return Err(format!("the weldment has {} occurrences without a document; which of them stands for its weld beads is not known", none.len())),
    };
    if !o.weld_beads {
        return Err("the weldment's occurrence without a document is not marked as the one that stands for its weld beads".into());
    }
    match &o.placement {
        Err(why) => Err(format!("the weld beads' occurrence has no placement ({why})")),
        Ok(p) if (0..3).any(|i| (0..3).any(|j| (p.rotation[i][j] - f64::from(u8::from(i == j))).abs() > 1e-9)) || p.translation.iter().any(|t| t.abs() > 1e-9) => {
            Err("the weld beads' occurrence is not placed at the weldment's origin: where the beads stand then is not proved".into())
        }
        Ok(_) => Ok(o.id),
    }
}

/// The name of the weldment `a`'s beads: [`BEAD_NAME`], with ` (2)`, ` (3)`, ... when one of
/// its components (a part, a sub-assembly, a changed occurrence) has that name already.
fn bead_name(plan: &Plan, a: usize) -> String {
    let mut taken: Vec<String> = Vec::new();
    if let Ok(list) = &plan.assemblies[a].occurrences {
        for (k, o) in list.iter().enumerate() {
            taken.push(occurrence_name(o, k, &plan.parts, &plan.assemblies).to_lowercase());
            match o.target {
                Target::Part(i) => taken.push(plan.parts[i].name.to_lowercase()),
                Target::Assembly(s) => taken.push(plan.assemblies[s].name.to_lowercase()),
                Target::Left(_) => {}
            }
        }
    }
    let mut name = BEAD_NAME.to_string();
    let mut n = 1;
    while taken.contains(&name.to_lowercase()) {
        n += 1;
        name = format!("{BEAD_NAME} ({n})");
    }
    name
}

/// The names of the origin's items, which a construction feature must not take (SolidCraft
/// shows and hides those by them).
const ORIGIN_NAMES: [&str; 7] = ["O", "X", "Y", "Z", "XY", "XZ", "YZ"];

/// How far the second point of a work axis stands from its first along it, mm.
const AXIS_SECOND_POINT_MM: f64 = 100.0;

/// The name of a work plane, axis or point as a construction feature: its own, or, when a
/// feature of the design has it, the first free `NAME (2)`, `NAME (3)`, ... (SolidCraft's
/// rule for a copy: no space after a closing parenthesis).
fn work_name(name: &str, taken: &[String]) -> String {
    let name = name.trim();
    let free = |n: &str| {
        !taken.iter().any(|t| t == n) && !ORIGIN_NAMES.iter().any(|o| o.eq_ignore_ascii_case(n))
    };
    if free(name) {
        return name.to_string();
    }
    let gap = if name.ends_with(')') { "" } else { " " };
    (2u64..)
        .map(|i| format!("{name}{gap}({i})"))
        .find(|n| free(n))
        .unwrap_or_default()
}

/// A work plane, axis or point of an assembly file as a construction feature of the component
/// `component`, fixed where the file has it.
fn work_feature(id: u64, name: &str, component: u64, work: &assembly_features::Work) -> Value {
    use assembly_features::WorkGeometry as G;
    let point = |p: [f64; 3]| json!({ "type": "point", "p": p });
    let mut f = match work.geometry {
        G::Plane {
            origin,
            x_dir,
            y_dir,
        } => {
            json!({ "type": "construction_plane", "plane": { "type": "custom", "plane": { "origin": origin, "x_dir": x_dir, "y_dir": y_dir } } })
        }
        G::Axis {
            point: p,
            direction: d,
        } => {
            let q = [
                p[0] + AXIS_SECOND_POINT_MM * d[0],
                p[1] + AXIS_SECOND_POINT_MM * d[1],
                p[2] + AXIS_SECOND_POINT_MM * d[2],
            ];
            json!({ "type": "construction_axis", "def": { "type": "two_points", "a": point(p), "b": point(q) } })
        }
        G::Point(p) => {
            json!({ "type": "construction_point", "def": { "type": "at", "point": point(p) } })
        }
    };
    f["id"] = json!(id);
    f["name"] = json!(name);
    f["component"] = json!(component);
    f
}

/// The names of the occurrences on the path `path` of ids from the assembly `a` down,
/// joined by `/`; an id that is not there shows as `#id`.
fn path_names(assemblies: &[AsmDef], mut a: usize, path: &[u32]) -> String {
    let mut names = Vec::new();
    let mut known = true;
    for id in path {
        let found = match (known, assemblies.get(a).map(|x| &x.occurrences)) {
            (true, Some(Ok(list))) => list.iter().find(|o| o.id == *id),
            _ => None,
        };
        match found {
            Some(o) => {
                names.push(if o.name.trim().is_empty() {
                    format!("#{id}")
                } else {
                    o.name.trim().to_string()
                });
                match o.target {
                    Target::Assembly(s) => a = s,
                    _ => known = false,
                }
            }
            None => {
                names.push(format!("#{id}"));
                known = false;
            }
        }
    }
    names.join("/")
}

/// The loss items of the features made in the assembly files that are placed (`order`),
/// and what they come to (`totals.assembly_features`; null when no file was looked at).
/// `shown`: per (assembly file, occurrence path from it) how many of its placements show
/// the solid that file stores for it (or one an outer assembly made after it), and how
/// many do not ([`write`]).
fn feature_losses(
    plan: &Plan,
    order: &[usize],
    shown: &HashMap<(usize, Vec<u32>), (usize, usize)>,
    bead_placed: &[Option<String>],
    work_written: &[Vec<(usize, String)>],
    losses: &mut Vec<Loss>,
) -> Value {
    let (features, assemblies) = (&plan.features, &plan.assemblies);
    let (mut all, mut removing, mut adding, mut no_body, mut reference, mut unread, mut looked) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, false);
    let (mut as_solid, mut welds_as_solid) = (0usize, 0usize);
    for &a in order {
        let (asm, read) = (&assemblies[a], features.get(a).and_then(Option::as_ref));
        let f = match read {
            None => continue,
            Some(Err(why)) => {
                looked = true;
                unread += 1;
                losses.push(loss("dropped", "assembly-features", &asm.name, format!("the features made in the assembly {} cannot be read ({why}): if it has cuts, holes or welds of its own, they are not imported and its parts are placed as their files hold them", asm.file)));
                continue;
            }
            Some(Ok(f)) => f,
        };
        looked = true;
        let whose = if f.weldment { "weldment" } else { "assembly" };
        for x in &f.features {
            all += 1;
            let group = match x.group {
                assembly_features::Group::Assembly => String::new(),
                g => format!(", {}", g.word()),
            };
            let what = format!(
                "{} of the {whose} {}{group}",
                x.kind.word().to_lowercase(),
                asm.file
            );
            let (severity, message) = match x.kind.effect() {
                "adds" => {
                    adding += 1;
                    // the weldment's beads: one solid for all its fillet and groove welds
                    match plan.beads.iter().enumerate().find(|(_, b)| b.assembly == a) {
                        None => ("dropped", format!("{what}: not imported. Its weld bead is a body the assembly file stores itself; it is not placed")),
                        Some((b, bead)) if bead_placed.get(b).is_some_and(Option::is_some) => {
                            welds_as_solid += 1;
                            let bodies = match bead.body.as_ref().map(|x| x.solids).unwrap_or(0) {
                                0 | 1 => String::new(),
                                n => format!(", {n} bodies"),
                            };
                            (
                                "degraded",
                                format!("{what}: its bead is placed as part of {} (the one solid the weldment file stores for all its fillet and groove welds, where the file has it{bodies}); the weld itself is not imported and cannot be edited. That solid is the beads as the weldment was saved last", bead.name),
                            )
                        }
                        Some((_, bead)) => {
                            let why = match (&bead.occurrence, &bead.body) {
                                (Err(why), _) => why.clone(),
                                (_, Err(reasons)) if reasons.iter().any(|r| r == NOT_READ) => "the weldment is not placed".to_string(),
                                (_, Err(reasons)) => format!("the solid is not carried over: {}", reasons.join(", ")),
                                (_, Ok(_)) => "the weldment is not placed".to_string(),
                            };
                            ("dropped", format!("{what}: not imported. Its weld bead is part of the one solid the weldment file stores for all its fillet and groove welds; that solid is not placed: {why}"))
                        }
                    }
                }
                "none" => {
                    no_body += 1;
                    (
                        "info",
                        format!("{what}: not imported. It marks edges as welded and has no body"),
                    )
                }
                _ => {
                    removing += 1;
                    let whom = |list: &[&Vec<u32>]| {
                        let names: Vec<String> = list
                            .iter()
                            .take(5)
                            .map(|p| path_names(assemblies, a, p))
                            .collect();
                        let n = list.len();
                        match n {
                            0 => "it names no occurrence".to_string(),
                            1 => format!("occurrence {}", names[0]),
                            _ => format!(
                                "{n} occurrences: {}{}",
                                names.join(", "),
                                if n > 5 {
                                    format!(", and {} more", n - 5)
                                } else {
                                    String::new()
                                }
                            ),
                        }
                    };
                    // whose result the design shows: the occurrences placed with the solid the
                    // assembly stores for them, in every placement
                    let (mut placed, mut not): (Vec<&Vec<u32>>, Vec<&Vec<u32>>) =
                        (Vec::new(), Vec::new());
                    for p in &x.participants {
                        match shown.get(&(a, p.clone())) {
                            Some(&(yes, 0)) if yes > 0 => placed.push(p),
                            _ => not.push(p),
                        }
                    }
                    // why the others are not: the reason the solid stored for the first of them is not read
                    let why = not.first().map(|p| match plan.changed.iter().find(|c| c.assembly == a && &&c.path == p) {
                        Some(ChangedSolid { body: Err(reasons), .. }) if reasons.iter().any(|r| r == NOT_READ) || !shown.contains_key(&(a, (*p).clone())) => "the occurrence is not placed".to_string(),
                        Some(ChangedSolid { body: Err(reasons), .. }) => format!("the solid the assembly stores for it is not carried over: {}", reasons.join(", ")),
                        Some(_) => "an outer assembly stores the occurrence changed again, and that solid is not carried over".to_string(),
                        None if !shown.contains_key(&(a, (*p).clone())) => "the occurrence is not placed".to_string(),
                        None => "the assembly stores no solid for it".to_string(),
                    });
                    let why = why.map(|w| format!(": {w}")).unwrap_or_default();
                    let lag = "That solid is the occurrence as the assembly was saved last: when the part's file was changed after that, it shows the part as it was then";
                    let history = if plan.content == Content::Solids {
                        ""
                    } else {
                        "; whatever the option \"Feature history\" says, the occurrence is that solid, without its part's history (which describes the part without the assembly's feature)"
                    };
                    if !placed.is_empty() && not.is_empty() {
                        as_solid += 1;
                        ("degraded", format!("{what}: its result is placed as the exact solid the assembly stores ({}); the feature itself is not imported and cannot be edited{history}. {lag}", whom(&placed)))
                    } else if placed.is_empty() {
                        ("dropped", format!("{what}: not imported. The occurrences it changes are placed as their part files hold them, without it ({}){why}", whom(&not)))
                    } else {
                        ("dropped", format!("{what}: not imported. Its result is placed as the exact solid the assembly stores for {}; the others are placed as their part files hold them, without it ({}){why}. {lag}", whom(&placed), whom(&not)))
                    }
                }
            };
            let code = match (severity, x.kind.effect()) {
                ("degraded", "adds") => "assembly-weld-as-solid",
                ("degraded", e) if e != "none" => "assembly-feature-as-solid",
                _ => "assembly-feature-not-imported",
            };
            losses.push(loss(severity, code, &x.name(), message));
        }
        reference += f.reference.len();
        // what is construction geometry of the file's component, and what is not imported
        let written: &[(usize, String)] = work_written.get(a).map_or(&[], Vec::as_slice);
        let by_kind = |refs: &[(&assembly_features::Reference, Option<String>)]| -> Vec<String> {
            let mut kinds: Vec<(&str, usize, Vec<String>)> = Vec::new();
            for (r, why) in refs {
                let at = match kinds.iter().position(|k| k.0 == r.what) {
                    Some(at) => at,
                    None => {
                        kinds.push((r.what, 0, Vec::new()));
                        kinds.len() - 1
                    }
                };
                kinds[at].1 += 1;
                if (!r.name.is_empty() || why.is_some()) && kinds[at].2.len() < 5 {
                    kinds[at].2.push(match why {
                        Some(why) => format!("{}: {why}", r.name),
                        None => r.name.clone(),
                    });
                }
            }
            kinds
                .iter()
                .map(|(what, n, names)| {
                    let word = match (*what, *n) {
                        (w, 1) => w.to_string(),
                        ("work axis", _) => "work axes".to_string(),
                        ("finish", _) => "finishes".to_string(),
                        ("sketch", _) => "sketches".to_string(),
                        (w, _) => format!("{w}s"),
                    };
                    let named = if names.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " ({}{})",
                            names.join(", "),
                            if *n > names.len() { ", ..." } else { "" }
                        )
                    };
                    format!("{n} {word}{named}")
                })
                .collect()
        };
        let is_written = |k: usize| written.iter().any(|w| w.0 == k);
        if !written.is_empty() {
            let refs: Vec<(&assembly_features::Reference, Option<String>)> = written
                .iter()
                .map(|(k, _)| (&f.reference[*k], None))
                .collect();
            let hidden = written
                .iter()
                .filter(|(k, _)| matches!(&f.reference[*k].work, Some(Ok(w)) if !w.shown))
                .count();
            let hidden = match hidden {
                0 => String::new(),
                n if n == written.len() => format!(
                    "; {} hidden as the file hides {}",
                    if n == 1 { "it is" } else { "they are" },
                    if n == 1 { "it" } else { "them" }
                ),
                n => format!("; {n} of them hidden as the file hides them"),
            };
            let renamed: Vec<String> = written
                .iter()
                .filter(|(k, name)| f.reference[*k].name.trim() != name)
                .map(|(k, name)| format!("{} as {name}", f.reference[*k].name.trim()))
                .collect();
            let renamed = match renamed.len() {
                0 => String::new(),
                n => format!(
                    "; named apart from other features of the design: {}{}",
                    renamed[..n.min(5)].join(", "),
                    if n > 5 {
                        format!(", and {} more", n - 5)
                    } else {
                        String::new()
                    }
                ),
            };
            losses.push(loss(
                "info",
                "assembly-work-geometry",
                &asm.name,
                {
                    let (is, them, they_do, they_were) = if written.len() == 1 { ("is", "it", "it does", "it was") } else { ("are", "them", "they do", "they were") };
                    format!(
                        "{} made in the assembly {} {is} construction geometry of its component, fixed where the file has {them}: {they_do} not follow the faces, edges, planes or parameters {they_were} defined on in Inventor{hidden}{renamed}",
                        by_kind(&refs).join(", "),
                        asm.file,
                    )
                },
            ));
        }
        let rest: Vec<(&assembly_features::Reference, Option<String>)> = f
            .reference
            .iter()
            .enumerate()
            .filter(|(k, _)| !is_written(*k))
            .map(|(_, r)| {
                (
                    r,
                    match &r.work {
                        Some(Err(why)) => Some(format!("not read, {why}")),
                        _ => None,
                    },
                )
            })
            .collect();
        if !rest.is_empty() {
            let ucs = if rest.iter().any(|(r, _)| r.what == "UCS") {
                "; a UCS is a coordinate system of its own (three planes, three axes and a point), which SolidCraft does not have"
            } else {
                ""
            };
            losses.push(loss(
                "info",
                "assembly-reference-geometry",
                &asm.name,
                format!(
                    "work geometry and sketches made in the assembly {} are not imported: {}{ucs}",
                    asm.file,
                    by_kind(&rest).join(", ")
                ),
            ));
        }
        if !f.unread.is_empty() {
            unread += f.unread.len();
            losses.push(loss("dropped", "assembly-features", &asm.name, format!("{} entries of the features made in the assembly {} do not read ({}): what they are is not known, they are not imported", f.unread.len(), asm.file, f.unread[0].2)));
        }
    }
    if !looked {
        return Value::Null;
    }
    let mut out = json!({ "features": all, "removing": removing, "adding": adding, "no_body": no_body, "reference": reference, "unread": unread });
    if as_solid > 0 {
        out["as_solid"] = json!(as_solid);
    }
    if welds_as_solid > 0 {
        out["welds_as_solid"] = json!(welds_as_solid);
    }
    out
}

/// The parts of `plan` at `paths` read through `folder`, each once.
fn read_parts(
    plan: &mut Plan,
    paths: &[finder::Path],
    folder: &dyn Folder,
    reading: &mut Reading,
    assembly_bytes: u64,
) -> Option<budget::Assembly> {
    let sizes: Vec<Option<u64>> = paths.iter().map(|p| folder.size(p)).collect();
    for (part, size) in plan.parts.iter_mut().zip(&sizes) {
        part.bytes = *size;
    }
    // within limits: the smallest file first, so that what the limits do not pay for is
    // the largest (the most parts stay)
    let mut order: Vec<usize> = (0..paths.len()).collect();
    let occurrences = plan
        .assemblies
        .iter()
        .map(|a| a.occurrences.as_ref().map_or(0, Vec::len))
        .sum();
    let mut costs = reading.limits.map(|limits| {
        order.sort_by_key(|&i| (sizes[i].unwrap_or(0), i));
        (
            limits,
            budget::Assembly::new(&limits, assembly_bytes, paths.len(), occurrences),
        )
    });
    // the bytes of the part files still to read after each one
    let mut ahead = vec![0u64; order.len()];
    for k in (0..order.len().saturating_sub(1)).rev() {
        ahead[k] = ahead[k + 1] + sizes[order[k + 1]].unwrap_or(0);
    }
    // (code, severity, subject, message) of what the parts' properties said, with the parts
    let mut said: Vec<(Loss, Vec<String>)> = Vec::new();
    for (done, &i) in order.iter().enumerate() {
        if !(reading.progress)(done, order.len()) {
            break;
        }
        let (part_name, part_file) = (plan.parts[i].name.clone(), plan.parts[i].file.clone());
        let over = |why: String| Leave {
            severity: "dropped",
            code: OVER_BUDGET,
            subject: part_name.clone(),
            message: format!("part {part_file}: left out, {why}"),
        };
        let size = sizes[i].unwrap_or(0);
        let (mut solid_limit, mut allowed, mut by_fuel) = (usize::MAX, 0, false);
        if let Some((_, costs)) = &mut costs {
            match costs.admit(
                size,
                order.len() - done - 1,
                ahead[done],
                reading.memory.map(|m| m()),
            ) {
                Ok(allowance) => {
                    allowed = allowance.units;
                    (solid_limit, by_fuel) = (allowance.solid_limit, allowance.solid_by_fuel);
                    budget::allow_at_most(allowance.units, allowance.memory)
                }
                Err(why) => {
                    plan.parts[i].left_out = Some(over(why));
                    continue;
                }
            }
        } else {
            // no limits: the work is counted for the part all the same
            budget::allow(None);
        }
        let name = plan.parts[i].name.clone();
        let (body, properties, told, look) = match folder.read(&paths[i]) {
            Some(data) => read_part_look(data, &name, &reading.properties, solid_limit),
            None => (
                Err(vec!["the file cannot be read".to_string()]),
                Map::new(),
                Vec::new(),
                None,
            ),
        };
        plan.parts[i].appearance = look;
        plan.parts[i].work = budget::spent();
        (plan.parts[i].solid, plan.parts[i].grids) = (budget::solid_held(), budget::held());
        plan.parts[i].step = body.as_ref().map_or(0, |b| b.step.len());
        if let Some((limits, costs)) = &mut costs {
            let (work, stopped) = (budget::spent(), budget::stopped());
            // more work than the fuel pays for, too large for the memory left: left out
            let why = match &body {
                // whatever was read after the work was ended is worth nothing
                _ if stopped && budget::stopped_for_memory() => Some(format!(
                    "reading its solid takes more memory than the plugin has left for one part (its solid and the search grids of its spline faces; SolidCraft gives the plugin {:.0} MB, of which the parts read before it, the smaller files, hold {:.0} MB)",
                    limits.memory / 1e6,
                    costs.held as f64 / 1e6
                )),
                _ if stopped => Some(format!(
                    "reading its solid takes more work than the plugin had left for one part ({:.1} of the {:.0} billion units SolidCraft gives it for the whole assembly; spline faces need far more than the file's size, {:.1} MB, tells)",
                    allowed as f64 * budget::ASSEMBLY_FUEL_PER_UNIT / 1e9,
                    limits.fuel / 1e9,
                    size as f64 / 1e6
                )),
                Err(reasons) if reasons.iter().any(|r| r == crate::SOLID_TOO_LARGE) && by_fuel => Some(format!(
                    "the solid stored in it is too large for the units of work the plugin has left for one part ({:.1} of the {:.0} billion SolidCraft gives it for the whole assembly)",
                    allowed as f64 * budget::ASSEMBLY_FUEL_PER_UNIT / 1e9,
                    limits.fuel / 1e9
                )),
                Err(reasons) if reasons.iter().any(|r| r == crate::SOLID_TOO_LARGE) => Some(format!(
                    "the solid stored in it is too large for the memory SolidCraft gives the plugin ({:.0} MB), of which the parts read before it (the smaller files) hold {:.0} MB",
                    limits.memory / 1e6,
                    costs.held as f64 / 1e6
                )),
                Ok(b) if !costs.holds(b.step.len()) => Some(format!(
                    "its solid is {:.1} MB as STEP text, and with the {:.0} MB of the parts read before it (the smaller files) the design would not fit the memory SolidCraft gives the plugin ({:.0} MB)",
                    b.step.len() as f64 / 1e6,
                    costs.held as f64 / 1e6,
                    limits.memory / 1e6
                )),
                _ => None,
            };
            let kept = if why.is_some() {
                0
            } else {
                body.as_ref().map_or(0, |b| b.step.len())
            };
            costs.read(
                size,
                budget::solid_held(),
                budget::held(),
                budget::text_held(),
                work,
                kept,
            );
            if let Some(why) = why {
                plan.parts[i].left_out = Some(over(why));
                continue;
            }
        }
        for l in told {
            match said
                .iter_mut()
                .find(|(k, _)| k.code == l.code && k.subject == l.subject && k.message == l.message)
            {
                Some((_, names)) => names.push(name.clone()),
                None => said.push((l, vec![name.clone()])),
            }
        }
        plan.parts[i].body = body;
        plan.parts[i].properties = properties;
    }
    if costs.is_some() {
        budget::allow(None);
    }
    // what the parts' properties said, once for all parts that say the same
    for (mut l, names) in said {
        match names.as_slice() {
            [one] => l.subject = format!("{one}: {}", l.subject),
            many => {
                let more = if many.len() > 5 {
                    format!(", and {} more", many.len() - 5)
                } else {
                    String::new()
                };
                l.message = format!(
                    "{} ({} parts: {}{more})",
                    l.message,
                    many.len(),
                    many[..many.len().min(5)].join(", ")
                );
            }
        }
        plan.losses.push(l);
    }
    costs.map(|c| c.1)
}

/// The plan of `report` without the parts' files read: which occurrence places what
/// (`occurrences`: per listed assembly, what its file holds), and the path of each part.
fn targets(
    report: &Report,
    occurrences: Vec<Option<Result<Vec<Occurrence>, String>>>,
) -> (Plan, Vec<finder::Path>) {
    let mut out = Plan::default();
    let mut paths: Vec<finder::Path> = Vec::new();
    let mut parts: HashMap<String, usize> = HashMap::new();
    let shown = |p: &[String]| p.join("/");
    for (listed, read) in report.assemblies.iter().zip(occurrences) {
        let name = document::component_name(&stem(&listed.path));
        out.losses.extend(name.1);
        let occurrences = listed.document.clone().and_then(|doc| {
            let read = read.ok_or("the file cannot be read")??;
            Ok((doc, read))
        });
        let occurrences = occurrences.map(|(doc, read)| {
            let mut list = Vec::new();
            let mut said_ambiguous = vec![false; doc.references.len()];
            for o in read {
                let target = match &o.placed {
                    Placed::NoDocument => no_document(&o.name),
                    Placed::Unknown(why) => leave(
                        "dropped",
                        "occurrence-unknown",
                        &o.name,
                        format!("which document it places is not known ({why})"),
                    ),
                    Placed::Reference(r) => {
                        let reference = &doc.references[*r];
                        let outcome = &listed.outcomes[*r];
                        let lost = finder::loss(reference, outcome);
                        match outcome {
                            _ if listed.cycle[*r] => leave(
                                "dropped",
                                "assembly-cycle",
                                &reference.file_name,
                                format!(
                                    "sub-assembly {}: it contains the assembly that places it",
                                    reference.file_name
                                ),
                            ),
                            Outcome::Found {
                                how: How::Inside, ..
                            } => leave(
                                "dropped",
                                "document-inside",
                                &reference.file_name,
                                format!(
                                    "{}: a document kept inside the assembly is not imported yet",
                                    reference.file_name
                                ),
                            ),
                            Outcome::Found { path, .. }
                            | Outcome::Ambiguous { chosen: path, .. } => {
                                if let (Some((code, text)), false) = (&lost, said_ambiguous[*r]) {
                                    said_ambiguous[*r] = true;
                                    out.losses.push(Loss {
                                        severity: "degraded",
                                        subject: reference.file_name.clone(),
                                        message: text.clone(),
                                        code,
                                    });
                                }
                                match reference.kind {
                                    crate::assembly::Kind::Part => {
                                        let key = shown(path).to_lowercase();
                                        let at = *parts.entry(key).or_insert_with(|| {
                                            let (name, renamed) =
                                                document::component_name(&stem(path));
                                            out.losses.extend(renamed);
                                            out.parts.push(PartDef::unread(name, shown(path)));
                                            paths.push(path.clone());
                                            out.parts.len() - 1
                                        });
                                        Target::Part(at)
                                    }
                                    crate::assembly::Kind::Assembly => match listed.follows[*r] {
                                        Some(next) => Target::Assembly(next),
                                        None => leave(
                                            "dropped",
                                            "assembly-unread",
                                            &reference.file_name,
                                            format!(
                                                "sub-assembly {}: it is not followed",
                                                reference.file_name
                                            ),
                                        ),
                                    },
                                    crate::assembly::Kind::Other => leave(
                                        "dropped",
                                        "occurrence-other-document",
                                        &reference.file_name,
                                        format!(
                                            "{}: a document that is neither a part nor an assembly",
                                            reference.file_name
                                        ),
                                    ),
                                }
                            }
                            Outcome::NotReachable { .. }
                            | Outcome::Outside { .. }
                            | Outcome::Missing { .. } => {
                                let (code, text) = lost.unwrap_or((
                                    "part-not-found",
                                    format!("{}: not found", reference.file_name),
                                ));
                                leave("dropped", code, &reference.file_name, text)
                            }
                        }
                    }
                };
                list.push(PlanOcc {
                    id: o.id,
                    name: o.name.clone(),
                    target,
                    placement: o.placement.clone(),
                    suppressed: o.suppressed() == Some(true),
                    grounded: o.grounded(),
                    pattern: o.pattern_element() == Some(true),
                    weld_beads: o.weld_beads,
                });
            }
            list
        });
        out.assemblies.push(AsmDef {
            name: name.0,
            file: shown(&listed.path),
            occurrences,
        });
    }
    (out, paths)
}

/// What an occurrence `name` that places no document stands for: left out, unless it is a
/// weldment's beads that are read ([`write`]).
pub fn no_document(name: &str) -> Target {
    leave("dropped", NO_DOCUMENT, name, "the file places no document here (a weld bead, a wire or cable of a harness, a virtual component): not imported".into())
}

/// The item of a design of `bytes` that SolidCraft does not open with its default limit for
/// design files (the STEP text of its parts is written into it, once per part), or none.
pub fn over_open_limit(subject: &str, bytes: usize) -> Option<Loss> {
    autodesk_core::design::over_open_limit(bytes)
        .map(|message| loss("degraded", autodesk_core::design::OVER_OPEN_LIMIT, subject, message))
}

fn loss(severity: &'static str, code: &'static str, subject: &str, message: String) -> Loss {
    Loss {
        severity,
        code,
        subject: subject.to_string(),
        message,
    }
}

/// Left-out occurrences of one kind, gathered into one loss item.
/// Why an occurrence of `asm` is not placed, whatever else is placed; `None`: it is placed.
fn left_why(asm: &AsmDef, o: &PlanOcc, parts: &[PartDef]) -> Option<Leave> {
    let left = |severity, code, message: String| Leave {
        severity,
        code,
        subject: asm.name.clone(),
        message,
    };
    match (&o.target, &o.placement) {
        (Target::Left(l), _) => Some(l.clone()),
        _ if o.suppressed => Some(left_suppressed(asm)),
        (_, Err(why)) => Some(left("dropped", "occurrence-no-placement", format!("occurrences without a placement in the file are not placed ({why})"))),
        (_, Ok(p)) if p.mirrored() => Some(left("dropped", "occurrence-mirrored", "occurrences placed as a mirror image are not placed: SolidCraft refuses a transform that mirrors".into())),
        (Target::Part(i), _) if parts[*i].left_out.is_some() => parts[*i].left_out.clone(),
        (Target::Part(i), _) => match &parts[*i].body {
            Err(reasons) => Some(Leave {
                severity: "dropped",
                code: "part-no-solid",
                subject: parts[*i].name.clone(),
                message: format!("part {}: its stored solid cannot be carried over ({})", parts[*i].file, reasons.join(", ")),
            }),
            Ok(_) => None,
        },
        _ => None,
    }
}

/// Why a suppressed occurrence of `asm` is not placed.
fn left_suppressed(asm: &AsmDef) -> Leave {
    Leave {
        severity: "info",
        code: "occurrence-suppressed",
        subject: asm.name.clone(),
        message: "suppressed occurrences are not placed, as Inventor leaves them out".into(),
    }
}

pub use autodesk_core::design::{MOST_PLACEMENTS, OVER_PLACEMENTS};

/// Per occurrence of the top assembly file, whether it is left out for [`MOST_PLACEMENTS`],
/// and how many placements the design would have with every occurrence placed. In the file's
/// order each occurrence is kept while the placements it brings (itself and everything below
/// it) still fit, every later one that fits too; a sub-assembly that alone does not fit is left
/// out whole. Nothing is cut below the top: a sub-assembly file is one component, the same at
/// each of its placements.
fn over_placements(assemblies: &[AsmDef], parts: &[PartDef]) -> (Vec<bool>, usize) {
    fn size(
        a: usize,
        assemblies: &[AsmDef],
        parts: &[PartDef],
        memo: &mut Vec<Option<usize>>,
        depth: usize,
    ) -> usize {
        if let Some(n) = memo[a] {
            return n;
        }
        let Ok(list) = &assemblies[a].occurrences else {
            return 0;
        };
        let mut n = 0usize;
        for o in list {
            if left_why(&assemblies[a], o, parts).is_some() {
                continue;
            }
            n = n.saturating_add(1);
            if let Target::Assembly(s) = o.target {
                if depth < MAX_DEPTH {
                    n = n.saturating_add(size(s, assemblies, parts, memo, depth + 1));
                }
            }
        }
        memo[a] = Some(n);
        n
    }
    let Some(top) = assemblies.first() else {
        return (Vec::new(), 0);
    };
    let mut memo = vec![None; assemblies.len()];
    let wanted = size(0, assemblies, parts, &mut memo, 0).saturating_add(2);
    let Ok(list) = &top.occurrences else {
        return (Vec::new(), wanted);
    };
    let mut cut = vec![false; list.len()];
    if wanted <= MOST_PLACEMENTS {
        return (cut, wanted);
    }
    let mut used = 2usize;
    for (k, o) in list.iter().enumerate() {
        if left_why(top, o, parts).is_some() {
            continue;
        }
        let brings = match o.target {
            Target::Assembly(s) => 1 + size(s, assemblies, parts, &mut memo, 1),
            _ => 1,
        };
        if used.saturating_add(brings) <= MOST_PLACEMENTS {
            used += brings;
        } else {
            cut[k] = true;
        }
    }
    (cut, wanted)
}

struct Gathered {
    leave: Leave,
    names: Vec<String>,
}

/// A component of an assembly file in the design: the file's shared one (`over` empty), or
/// a copy for placements inside which an outer assembly stores changed solids (`over`: the
/// occurrence paths from this file down, each with its entry of [`Plan::changed`]).
#[derive(Debug, Clone)]
struct Variant {
    asm: usize,
    over: Vec<(Vec<u32>, usize)>,
    depth: usize,
}

/// What a placed occurrence of an assembly file's component places.
#[derive(Debug, Clone, Copy)]
enum Lead {
    Part(usize),
    /// The solid of the entry of [`Plan::changed`].
    Changed(usize),
    /// The component of an assembly file, the entry of the variants.
    Variant(usize),
    /// The weld beads of the entry of [`Plan::beads`].
    Bead(usize),
}

/// The design of `plan` (MAPPING.md "Assemblies: the design"). The STEP texts move out of the
/// plan into the document, so that each is held once ([`Written::give_back`] moves them
/// back).
pub fn write(plan: &mut Plan) -> Written {
    let (assemblies, parts, said) = (&plan.assemblies, &mut plan.parts, plan.losses.clone());
    let mut losses = Vec::new();
    // which files are placed, walked from the top: each assembly file once, depth first
    // per assembly: per occurrence, whether it is placed
    let mut placed: Vec<Vec<bool>> = assemblies.iter().map(|_| Vec::new()).collect();
    let mut gathered: Vec<Gathered> = Vec::new();
    let gather = |leave: Leave, name: &str, gathered: &mut Vec<Gathered>| match gathered
        .iter_mut()
        .find(|g| g.leave == leave)
    {
        Some(g) => g.names.push(name.to_string()),
        None => gathered.push(Gathered {
            leave,
            names: vec![name.to_string()],
        }),
    };
    // per assembly file the occurrence that stands for its weld beads, with the entry of
    // `plan.beads` when the beads are read, or why they are not
    let bead_at: Vec<Option<(u32, Result<usize, String>)>> = (0..assemblies.len())
        .map(|a| {
            let (b, bead) = plan
                .beads
                .iter()
                .enumerate()
                .find(|(_, x)| x.assembly == a)?;
            let id = *bead.occurrence.as_ref().ok()?;
            Some((
                id,
                match &bead.body {
                    Ok(_) => Ok(b),
                    Err(reasons) => Err(reasons.join(", ")),
                },
            ))
        })
        .collect();
    // per assembly file the occurrence that stands for the weld beads of a weldment without
    // fillet or groove welds: it stands for nothing, and is neither placed nor a loss
    // (MAPPING.md "A weldment without beads")
    let standin_at: Vec<Option<u32>> = (0..assemblies.len())
        .map(|a| {
            let Some(Some(Ok(f))) = plan.features.get(a) else {
                return None;
            };
            if !f.weldment
                || f.features.iter().any(|x| x.kind.effect() == "adds")
                || plan.beads.iter().any(|b| b.assembly == a)
            {
                return None;
            }
            bead_occurrence(&assemblies[a]).ok()
        })
        .collect();
    let mut standins = 0usize;
    let bead_of = |a: usize, id: u32| match bead_at.get(a) {
        Some(Some((at, Ok(b)))) if *at == id => Some(*b),
        _ => None,
    };
    let mut order = vec![0usize];
    let mut seen = vec![false; assemblies.len()];
    let (mut total, mut pattern, mut grounded) = (0usize, 0usize, 0usize);
    let mut unread = Vec::new();
    if !assemblies.is_empty() {
        seen[0] = true;
    }
    // SolidCraft's limit on placements: the top's occurrences that do not fit are left out
    let (cut, wanted) = over_placements(assemblies, parts);
    let mut at = 0;
    while at < order.len() {
        let a = order[at];
        at += 1;
        let asm = &assemblies[a];
        let list = match &asm.occurrences {
            Ok(list) => list,
            Err(why) => {
                unread.push(loss(
                    "dropped",
                    "assembly-unread",
                    &asm.name,
                    format!(
                        "the occurrences of {} cannot be read ({why}): it is placed empty",
                        asm.file
                    ),
                ));
                continue;
            }
        };
        for (k, o) in list.iter().enumerate() {
            total += 1;
            if standin_at[a] == Some(o.id) {
                standins += 1;
                placed[a].push(false);
                continue;
            }
            // the occurrence that stands for the weldment's beads: placed when they are read
            let own = match bead_at[a].as_ref().filter(|b| b.0 == o.id) {
                Some(_) if o.suppressed => Some(left_suppressed(asm)),
                Some((_, Ok(_))) => None,
                Some((_, Err(why))) => Some(Leave {
                    severity: "dropped",
                    code: BEADS_NOT_PLACED,
                    subject: asm.name.clone(),
                    message: format!("the weld beads of the weldment {}, one solid the file stores for all its fillet and groove welds, are not placed: {why}", asm.file),
                }),
                None => left_why(asm, o, parts),
            };
            let why = match own {
                None if a == 0 && cut.get(k).copied().unwrap_or(false) => Some(Leave {
                    severity: "dropped",
                    code: OVER_PLACEMENTS,
                    subject: asm.name.clone(),
                    message: format!(
                        "SolidCraft shows at most {MOST_PLACEMENTS} placements of a design (every occurrence where it stands, sub-assemblies counted) and leaves the rest out without a word; this assembly has {wanted}, so the occurrences of {} that no longer fit, in the file's order, are left out whole",
                        asm.file
                    ),
                }),
                why => why,
            };
            let ok = why.is_none();
            if let Some(l) = why {
                gather(l, &o.name, &mut gathered);
            } else {
                pattern += usize::from(o.pattern);
                grounded += usize::from(o.grounded == Some(true));
                if let Target::Assembly(s) = o.target {
                    if !seen[s] {
                        seen[s] = true;
                        order.push(s);
                    }
                }
            }
            placed[a].push(ok);
        }
    }
    // The components of the assembly files, walked from the top: each file's shared one, and
    // where an outer assembly stores a changed solid for an occurrence inside a sub-assembly,
    // a copy of that sub-assembly's component for the placements it changes, down the path
    // only as far as needed (MAPPING.md "Assemblies: the changed solid placed"). Each
    // occurrence leads to its part's component, to the component of a changed solid, or to
    // the component of an assembly file. An outer assembly's solid goes before an inner's
    // (it is made after it); a solid that is not read changes nothing.
    let changed = &plan.changed;
    let own: Vec<Vec<(Vec<u32>, usize)>> = (0..assemblies.len())
        .map(|a| {
            changed
                .iter()
                .enumerate()
                .filter(|(_, c)| c.assembly == a && c.body.is_ok())
                .map(|(k, c)| (c.path.clone(), k))
                .collect()
        })
        .collect();
    let mut variants: Vec<Variant> = Vec::new();
    if !assemblies.is_empty() {
        variants.push(Variant {
            asm: 0,
            over: Vec::new(),
            depth: 0,
        });
    }
    let mut leads: Vec<Vec<Option<Lead>>> = Vec::new();
    let mut used_part: Vec<Option<usize>> = vec![None; parts.len()];
    // per changed solid placed: the variant that places it first, its part and its name
    let mut used_changed: Vec<Option<(usize, usize, String)>> = vec![None; changed.len()];
    // per weldment's beads placed: the variant that places them first
    let mut used_bead: Vec<Option<usize>> = vec![None; plan.beads.len()];
    let mut v = 0;
    while v < variants.len() {
        let (a, depth) = (variants[v].asm, variants[v].depth);
        let mut over = variants[v].over.clone();
        for (p, c) in &own[a] {
            if !over.iter().any(|o| &o.0 == p) {
                over.push((p.clone(), *c));
            }
        }
        let mut mine = Vec::new();
        if let Ok(list) = &assemblies[a].occurrences {
            for (k, o) in list.iter().enumerate() {
                if !placed[a].get(k).copied().unwrap_or(false) {
                    mine.push(None);
                    continue;
                }
                mine.push(match o.target {
                    Target::Part(i) => match over.iter().find(|x| x.0.len() == 1 && x.0[0] == o.id)
                    {
                        Some(&(_, c)) => {
                            used_changed[c].get_or_insert_with(|| {
                                (v, i, occurrence_name(o, k, parts, assemblies))
                            });
                            Some(Lead::Changed(c))
                        }
                        None => {
                            used_part[i].get_or_insert(v);
                            Some(Lead::Part(i))
                        }
                    },
                    Target::Assembly(s) => {
                        let mut below: Vec<(Vec<u32>, usize)> = match depth < MAX_DEPTH {
                            true => over
                                .iter()
                                .filter(|x| x.0.len() > 1 && x.0[0] == o.id)
                                .map(|x| (x.0[1..].to_vec(), x.1))
                                .collect(),
                            false => Vec::new(),
                        };
                        below.sort();
                        let w = match variants.iter().position(|x| x.asm == s && x.over == below) {
                            Some(w) => w,
                            None => {
                                variants.push(Variant {
                                    asm: s,
                                    over: below,
                                    depth: depth + 1,
                                });
                                variants.len() - 1
                            }
                        };
                        Some(Lead::Variant(w))
                    }
                    // (placed: the weldment's beads)
                    Target::Left(_) => bead_of(a, o.id).map(|b| {
                        used_bead[b].get_or_insert(v);
                        Lead::Bead(b)
                    }),
                });
            }
        }
        leads.push(mine);
        v += 1;
    }
    // the parent component's assembly of each assembly file's shared component (the walk's)
    let mut used_asm: Vec<Option<usize>> = vec![None; assemblies.len()];
    let mut parent_variant: Vec<Option<usize>> = vec![None; variants.len()];
    if !variants.is_empty() {
        used_asm[0] = Some(usize::MAX);
    }
    for (v, mine) in leads.iter().enumerate() {
        for lead in mine.iter().flatten() {
            if let Lead::Variant(w) = *lead {
                if parent_variant[w].is_none() && w != 0 {
                    parent_variant[w] = Some(v);
                    if variants[w].over.is_empty() {
                        used_asm[variants[w].asm] = Some(variants[v].asm);
                    }
                }
            }
        }
    }
    // ids: the features first, then the components, the occurrences and the rigid group.
    // The features of the parts' histories come before the import features: a history then
    // finds no body brought in whole, and one with a mirror or a pattern, which reaches the
    // bodies other histories built before it, comes before the other histories. The import
    // features of the changed solids follow those of the parts.
    let mut next = 1u64;
    let mut with_history: Vec<usize> = (0..parts.len())
        .filter(|&i| used_part[i].is_some() && parts[i].history.is_some())
        .collect();
    with_history.sort_by_key(|&i| {
        (
            !parts[i].history.as_ref().is_some_and(|h| h.repeats),
            parts[i].bytes.unwrap_or(0),
            i,
        )
    });
    let mut history_base: Vec<u64> = vec![0; parts.len()];
    for &i in &with_history {
        history_base[i] = next - 1;
        next += parts[i].history.as_ref().map_or(0, |h| h.features.len()) as u64;
    }
    let mut take = || {
        next += 1;
        next - 1
    };
    let mut features = Vec::new();
    let mut part_feature: Vec<Option<u64>> = vec![None; parts.len()];
    for i in 0..parts.len() {
        if used_part[i].is_some() && parts[i].history.is_none() {
            part_feature[i] = Some(take());
        }
    }
    let changed_feature: Vec<Option<u64>> = used_changed
        .iter()
        .map(|u| u.as_ref().map(|_| take()))
        .collect();
    let bead_feature: Vec<Option<u64>> = used_bead.iter().map(|u| u.map(|_| take())).collect();
    // the shared component of each assembly file placed, in the files' order, then the parts'
    let mut variant_id: Vec<Option<u64>> = vec![None; variants.len()];
    for a in 0..assemblies.len() {
        if let Some(v) = (0..variants.len()).find(|&v| {
            variants[v].asm == a
                && variants[v].over.is_empty()
                && (v == 0 || parent_variant[v].is_some())
        }) {
            variant_id[v] = Some(take());
        }
    }
    let part_id: Vec<Option<u64>> = (0..parts.len())
        .map(|i| used_part[i].map(|_| take()))
        .collect();
    let changed_id: Vec<Option<u64>> = used_changed
        .iter()
        .map(|u| u.as_ref().map(|_| take()))
        .collect();
    let bead_id: Vec<Option<u64>> = used_bead.iter().map(|u| u.map(|_| take())).collect();
    for v in 0..variants.len() {
        if variant_id[v].is_none() && parent_variant[v].is_some() {
            variant_id[v] = Some(take());
        }
    }
    let mut components = Vec::new();
    for v in 0..variants.len() {
        let Some(id) = variant_id[v] else { continue };
        let parent = parent_variant[v].and_then(|p| variant_id[p]).unwrap_or(0);
        components
            .push(json!({ "id": id, "name": assemblies[variants[v].asm].name, "parent": parent }));
    }
    let mut step_files: Vec<Option<String>> = vec![None; parts.len()];
    let mut files_taken: Vec<String> = Vec::new();
    let mut feature_parts = Vec::new();
    for (i, p) in parts.iter_mut().enumerate() {
        let (Some(id), Some(by)) = (part_id[i], used_part[i]) else {
            continue;
        };
        components.push(document::component_object(
            id,
            &p.name,
            variant_id[by].unwrap_or(0),
            &p.properties,
        ));
        let file = design::step_file(&p.name, &mut files_taken);
        step_files[i] = Some(file.clone());
        if p.history.is_some() {
            // its features are written below; the text of its solid stays with the plan
            continue;
        }
        let step = match &mut p.body {
            Ok(b) => std::mem::take(&mut b.step),
            Err(_) => String::new(),
        };
        // (the text is moved, not copied)
        features.push(design::import_feature(
            part_feature[i],
            &p.name,
            &file,
            step,
            id,
        ));
        feature_parts.push(i);
    }
    // the changed solids: each a component of its own named after its occurrence, with the
    // properties of its part, holding the solid as an import feature
    let mut changed_files: Vec<Option<String>> = vec![None; plan.changed.len()];
    let mut changed_features = Vec::new();
    for (c, used) in used_changed.iter().enumerate() {
        let (Some((by, i, name)), Some(id)) = (used, changed_id[c]) else {
            continue;
        };
        components.push(document::component_object(
            id,
            name,
            variant_id[*by].unwrap_or(0),
            &parts[*i].properties,
        ));
        let file = design::step_file(&design::file_stem(name), &mut files_taken);
        changed_files[c] = Some(file.clone());
        let step = match &mut plan.changed[c].body {
            Ok(b) => std::mem::take(&mut b.step),
            Err(_) => String::new(),
        };
        features.push(design::import_feature(
            changed_feature[c],
            name,
            &file,
            step,
            id,
        ));
        changed_features.push(c);
    }
    // the weld beads: each weldment's one solid a component of its own inside the weldment's,
    // without properties (the file gives the beads none), holding it as an import feature
    let mut bead_files: Vec<Option<String>> = vec![None; plan.beads.len()];
    let mut bead_features = Vec::new();
    for (b, used) in used_bead.iter().enumerate() {
        let (Some(by), Some(id)) = (used, bead_id[b]) else {
            continue;
        };
        let name = plan.beads[b].name.clone();
        components.push(document::component_object(
            id,
            &name,
            variant_id[*by].unwrap_or(0),
            &Map::new(),
        ));
        let file = design::step_file(&name, &mut files_taken);
        bead_files[b] = Some(file.clone());
        let step = match &mut plan.beads[b].body {
            Ok(x) => std::mem::take(&mut x.step),
            Err(_) => String::new(),
        };
        features.push(design::import_feature(
            bead_feature[b],
            &name,
            &file,
            step,
            id,
        ));
        bead_features.push(b);
    }
    // the histories: each part's features in its component, in the ids kept for them, and its
    // parameters in the design's one list
    let mut params = Vec::new();
    let mut text_params = Vec::new();
    let mut history_parts = Vec::new();
    let mut history_ms = 0.0;
    let mut histories = Vec::new();
    for &i in &with_history {
        let (Some(id), Some(h)) = (part_id[i], parts[i].history.as_mut()) else {
            continue;
        };
        document::rebase(&mut h.features, history_base[i] as i64 - h.base as i64, id);
        h.base = history_base[i];
        history_parts.push((i, h.features.len()));
        history_ms += h.ms;
        params.extend(h.params.iter().cloned());
        text_params.extend(h.text_params.iter().cloned());
        histories.append(&mut h.features);
    }
    let history_features = histories.len();
    let mut all_parts: Vec<usize> = history_parts
        .iter()
        .flat_map(|&(i, n)| std::iter::repeat_n(i, n))
        .collect();
    all_parts.append(&mut feature_parts);
    let feature_parts = all_parts;
    histories.append(&mut features);
    let features = histories;
    // the occurrences: the top one, grounded, then those of each assembly file's component, in
    // the file's order
    let mut occs = Vec::new();
    let mut members = Vec::new();
    let mut occ_names: Vec<Vec<Option<String>>> = assemblies.iter().map(|_| Vec::new()).collect();
    let mut named = vec![false; assemblies.len()];
    let mut variant_ids: Vec<(usize, Vec<Option<u64>>)> = Vec::new();
    let mut variant_at: HashMap<u64, usize> = HashMap::new();
    let mut top_occurrence = None;
    let top_name = assemblies
        .first()
        .map(|a| format!("{}:1", a.name))
        .unwrap_or_default();
    if let Some(Some(top)) = variant_id.first() {
        let id = take();
        top_occurrence = Some(id);
        variant_at.insert(id, 0);
        occs.push(design::occurrence(
            id,
            *top,
            0,
            &top_name,
            transform(&Placement::IDENTITY),
            true,
        ));
    }
    let parts = &plan.parts;
    for v in 0..variants.len() {
        let a = variants[v].asm;
        let mut ids = Vec::new();
        let first = !named[a];
        named[a] = true;
        if variant_id[v].is_none() {
            variant_ids.push((a, ids));
            continue;
        }
        let Ok(list) = &assemblies[a].occurrences else {
            variant_ids.push((a, ids));
            continue;
        };
        for (k, o) in list.iter().enumerate() {
            let Some(lead) = leads[v].get(k).copied().flatten() else {
                if first {
                    occ_names[a].push(None);
                }
                ids.push(None);
                continue;
            };
            let component = match lead {
                Lead::Part(i) => part_id[i],
                Lead::Changed(c) => changed_id[c],
                Lead::Variant(w) => variant_id[w],
                Lead::Bead(b) => bead_id[b],
            };
            let name = match lead {
                Lead::Bead(b) => format!("{}:1", plan.beads[b].name),
                _ => occurrence_name(o, k, parts, assemblies),
            };
            let id = take();
            let p = rigid(
                o.placement
                    .as_ref()
                    .expect("placed occurrences have a placement"),
            );
            occs.push(design::occurrence(
                id,
                component,
                variant_id[v],
                &name,
                transform(&p),
                o.grounded == Some(true),
            ));
            members.push(id);
            if let Lead::Variant(w) = lead {
                variant_at.insert(id, w);
            }
            ids.push(Some(id));
            if first {
                occ_names[a].push(Some(name));
            }
        }
        variant_ids.push((a, ids));
    }
    // per assembly file the ids in its first component (its shared one, or its first copy)
    let occurrence_ids: Vec<Vec<Option<u64>>> = (0..assemblies.len())
        .map(|a| {
            variant_ids
                .iter()
                .find(|x| x.0 == a)
                .map(|x| x.1.clone())
                .unwrap_or_default()
        })
        .collect();
    let top = assemblies
        .first()
        .map(|a| a.name.clone())
        .unwrap_or_default();
    // (the lists are moved in, the STEP texts of all parts with them)
    let mut json = design::document(&top, params, features, components, occs);
    if !text_params.is_empty() {
        json["text_params"] = Value::Array(text_params);
    }
    if !members.is_empty() {
        json["assembly"] = design::rigid_group(
            take(),
            &top,
            variant_id.first().copied().flatten(),
            members,
        );
    }
    // the work planes, axes and points of each assembly file, in its component (and in each
    // copy of it), after every other feature: fixed where the file has them (MAPPING.md
    // "Assemblies: the assembly's own work planes, axes and points")
    let (work_written, work_count) = {
        let mut taken: Vec<String> = json["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["name"].as_str().map(String::from))
            .collect();
        let (mut construction, mut hidden) = (Vec::new(), Vec::new());
        // per assembly file, for its first component: (entry of its references, name given)
        let mut written: Vec<Option<Vec<(usize, String)>>> = vec![None; assemblies.len()];
        for v in 0..variants.len() {
            let (Some(component), a) = (variant_id[v], variants[v].asm) else {
                continue;
            };
            let Some(Some(Ok(f))) = plan.features.get(a) else {
                continue;
            };
            let first = written[a].is_none();
            let mut mine = Vec::new();
            for (k, r) in f.reference.iter().enumerate() {
                let Some(Ok(work)) = &r.work else { continue };
                let name = work_name(&r.name, &taken);
                taken.push(name.clone());
                construction.push(work_feature(take(), &name, component, work));
                if !work.shown {
                    hidden.push(Value::String(name.clone()));
                }
                mine.push((k, name));
            }
            if first {
                written[a] = Some(mine);
            }
        }
        let n = construction.len();
        if let Some(list) = json["features"].as_array_mut() {
            list.extend(construction);
        }
        if !hidden.is_empty() {
            json["visibility"] = json!({ "hidden_origin": hidden });
        }
        (
            written
                .into_iter()
                .map(Option::unwrap_or_default)
                .collect::<Vec<_>>(),
            n,
        )
    };
    // every body placement, the sub-assemblies followed down; and per (assembly file,
    // occurrence path from it) that a feature may name, how many of its placements show the
    // solid that file stores (or an outer one made after it), and how many do not
    let mut instances = Vec::new();
    let mut bead_instances = Vec::new();
    let mut shown: HashMap<(usize, Vec<u32>), (usize, usize)> = HashMap::new();
    if !assemblies.is_empty() {
        // (assembly, placement, names, depth, the occurrence ids from the top with their assemblies)
        type Walk = (usize, Placement, Vec<String>, usize, Vec<(usize, u32)>);
        let mut stack: Vec<Walk> = vec![(
            0,
            Placement::IDENTITY,
            vec![top_name.clone()],
            0,
            Vec::new(),
        )];
        while let Some((a, at, path, depth, ids)) = stack.pop() {
            let Ok(list) = &assemblies[a].occurrences else {
                continue;
            };
            let mut deeper = Vec::new();
            for (k, o) in list.iter().enumerate() {
                let Some(name) = occ_names[a].get(k).cloned().flatten() else {
                    continue;
                };
                let p = at.then(&rigid(o.placement.as_ref().expect("placed")));
                let mut path = path.clone();
                path.push(name);
                let mut ids = ids.clone();
                ids.push((a, o.id));
                match o.target {
                    Target::Part(i) => {
                        // the outermost assembly that stores a solid for this occurrence, and the
                        // outermost one whose solid is read: the design places that one
                        let entry = |d: usize| {
                            let below: Vec<u32> = ids[d..].iter().map(|x| x.1).collect();
                            plan.changed
                                .iter()
                                .position(|c| c.assembly == ids[d].0 && c.path == below)
                        };
                        let changed = (0..ids.len()).find_map(entry);
                        let at_depth = (0..ids.len())
                            .find(|&d| entry(d).is_some_and(|c| used_changed[c].is_some()));
                        let placed_as = at_depth.and_then(entry);
                        for d in 0..ids.len() {
                            let key = (ids[d].0, ids[d..].iter().map(|x| x.1).collect());
                            let n = shown.entry(key).or_insert((0, 0));
                            match at_depth {
                                Some(top) if top <= d => n.0 += 1,
                                _ => n.1 += 1,
                            }
                        }
                        instances.push(Instance {
                            path,
                            part: i,
                            placement: p,
                            changed,
                            placed_as,
                        })
                    }
                    Target::Assembly(s) if depth < MAX_DEPTH => {
                        deeper.push((s, p, path, depth + 1, ids))
                    }
                    Target::Left(_) => {
                        if let Some(b) = bead_of(a, o.id) {
                            bead_instances.push(BeadInstance {
                                path,
                                bead: b,
                                placement: p,
                            });
                        }
                    }
                    _ => {}
                }
            }
            stack.extend(deeper.into_iter().rev());
        }
        // the parts placed in the order of the walk above: depth first, in the file's order
        instances.sort_by(|a, b| a.path.cmp(&b.path));
        bead_instances.sort_by(|a, b| a.path.cmp(&b.path));
    }
    // the loss items: what was said while reading, then the left-out occurrences gathered
    losses.extend(said);
    losses.extend(unread);
    let mut left_out: Map<String, Value> = Map::new();
    let (mut missing, mut refused, mut over_budget) = (0usize, 0usize, 0usize);
    for g in &gathered {
        let n = g.names.len();
        let shown: Vec<&str> = g.names.iter().take(5).map(String::as_str).collect();
        let more = if n > 5 {
            format!(", and {} more", n - 5)
        } else {
            String::new()
        };
        let what = if n == 1 {
            "occurrence".to_string()
        } else {
            format!("{n} occurrences")
        };
        let not = if g.leave.code == "occurrence-suppressed" {
            "not placed"
        } else {
            "left out"
        };
        losses.push(loss(
            g.leave.severity,
            g.leave.code,
            &g.leave.subject,
            format!(
                "{}; {what} {not}: {}{more}",
                g.leave.message,
                shown.join(", ")
            ),
        ));
        let c = left_out
            .get(g.leave.code)
            .and_then(Value::as_u64)
            .unwrap_or(0);
        left_out.insert(g.leave.code.to_string(), json!(c + n as u64));
        if matches!(g.leave.code, "part-not-found" | "part-not-reachable") {
            missing += 1;
        }
        if g.leave.code == SOLID_REFUSED {
            refused += 1;
        }
        if g.leave.code == OVER_BUDGET {
            over_budget += 1;
        }
    }
    // (each file's occurrences once: a copy of a sub-assembly's component repeats its file's)
    let placed_n: usize = order
        .iter()
        .map(|&a| placed[a].iter().filter(|p| **p).count())
        .sum();
    if pattern > 0 {
        losses.push(loss("info", "occurrence-pattern", &top, format!("{pattern} occurrences that are elements of a pattern are placed as plain occurrences where the file has them; the pattern itself is not carried over")));
    }
    if grounded > 0 {
        losses.push(loss("info", "occurrence-grounded-presumed", &top, format!("{grounded} occurrences are grounded because their flag says so; that flag is presumed, not confirmed on a file of known state")));
    }
    let defined = used_part.iter().filter(|u| u.is_some()).count();
    let used: Vec<&PartDef> = parts
        .iter()
        .zip(&used_part)
        .filter(|(_, u)| u.is_some())
        .map(|(p, _)| p)
        .collect();
    let listed = |names: &[String]| {
        let more = if names.len() > 5 {
            format!(", and {} more", names.len() - 5)
        } else {
            String::new()
        };
        format!("{}{more}", names[..names.len().min(5)].join(", "))
    };
    let count = |n: usize| {
        if n == 1 {
            "1 part".to_string()
        } else {
            format!("{n} parts")
        }
    };
    if defined > 0 && plan.content == Content::Solids {
        let why = if plan.solids_why.is_empty() {
            String::new()
        } else {
            format!(": {}", plan.solids_why)
        };
        losses.push(loss("info", "assembly-parts-as-solids", &top, format!("each of the {defined} parts is its stored solid (an import feature in its component); the parts' feature history, parameters and sketches are not carried over{why}")));
    } else if defined > 0 {
        let kept: Vec<&&PartDef> = used.iter().filter(|p| p.history.is_some()).collect();
        let example = kept.first().and_then(|p| p.history.as_ref()).map_or(String::new(), |h| {
            let renamed = if h.params.is_empty() { String::new() } else { format!(": {}d0 for its d0", h.prefix) };
            format!("; each part's parameters are named with the part's name in front{renamed}, because a SolidCraft design has one list of parameters for all its parts")
        });
        losses.push(loss(
            "info",
            "assembly-part-histories",
            &top,
            format!(
                "{} of the {defined} parts come in with their feature history, sketches and parameters, {} as their stored solid (an import feature; the items below say why){}",
                kept.len(),
                defined - kept.len(),
                if kept.is_empty() { String::new() } else { example }
            ),
        ));
        // histories kept on request although they do not give the stored solid
        let although: Vec<String> = used
            .iter()
            .filter(|p| p.history.is_some())
            .filter_map(|p| match &p.kept {
                Kept::History {
                    although: Some(why),
                    ..
                } => Some(format!("{} ({why})", p.name)),
                _ => None,
            })
            .collect();
        if !although.is_empty() {
            losses.push(loss("degraded", "part-history-kept", &top, format!("{} keep{} the rebuilt feature history on request, although it is not the part as Inventor stored it: {}", count(although.len()), if although.len() == 1 { "s" } else { "" }, listed(&although))));
        }
        // the items of the parts' own conversions, by their codes
        let mut codes: Vec<(&str, usize)> = Vec::new();
        let mut with_items = Vec::new();
        for p in &kept {
            let Some(h) = &p.history else { continue };
            for code in h
                .losses
                .iter()
                .filter(|c| !matches!(**c, "history-exact" | "history-within-tolerance"))
            {
                match codes.iter_mut().find(|c| c.0 == *code) {
                    Some(c) => c.1 += 1,
                    None => codes.push((code, 1)),
                }
            }
            if !h.losses.is_empty() {
                with_items.push(format!("{} ({})", p.name, h.losses.len()));
            }
        }
        if !codes.is_empty() {
            codes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let by_code: Vec<String> = codes
                .iter()
                .map(|(code, n)| format!("{n} {code}"))
                .collect();
            losses.push(loss("info", "part-history-items", &top, format!("the histories of {} have items of their own that are not listed here ({}): {}. Open a part alone to read its items", count(with_items.len()), by_code.join(", "), listed(&with_items))));
        }
        // why the others are their stored solids, by reason
        for (code, severity, words) in HISTORY_CODES {
            let named: Vec<String> = used
                .iter()
                .filter_map(|p| match &p.kept {
                    Kept::Solid { code: c, why } if *c == code => Some(if why.is_empty() {
                        p.name.clone()
                    } else {
                        format!("{} ({why})", p.name)
                    }),
                    _ => None,
                })
                .collect();
            if !named.is_empty() {
                losses.push(loss(severity, code, &top, format!("{} come{} in as the stored solid, without the feature history: {words}: {}", count(named.len()), if named.len() == 1 { "s" } else { "" }, listed(&named))));
            }
        }
    }
    losses.push(loss("degraded", "assembly-constraints", &top, "the assembly's constraints and joints are not imported yet: the occurrences stand where the file has them, held in place by one rigid group".into()));
    let mut features_total = feature_losses(
        plan,
        &order,
        &shown,
        &bead_files,
        &work_written,
        &mut losses,
    );
    if let Some(t) = features_total.as_object_mut() {
        if work_count > 0 {
            t.insert("work_geometry".into(), json!(work_count));
        }
        t.insert(
            "changed_occurrences".into(),
            json!(instances.iter().filter(|i| i.changed.is_some()).count()),
        );
        t.insert(
            "changed_placed".into(),
            json!(instances.iter().filter(|i| i.placed_as.is_some()).count()),
        );
        if !bead_instances.is_empty() {
            t.insert("bead_placements".into(), json!(bead_instances.len()));
        }
    }
    // each part's Inventor appearance as its component's, and that of a changed solid's
    // part as that component's (MAPPING.md "Appearance")
    {
        let of_parts = (0..parts.len()).filter_map(|i| Some((part_id[i]?, i)));
        let of_changed = used_changed
            .iter()
            .zip(&changed_id)
            .filter_map(|(used, id)| Some(((*id)?, used.as_ref()?.1)));
        let shown: Vec<(u64, usize)> = of_parts.chain(of_changed).collect();
        let looks: Vec<(u64, &crate::appearance::Look)> = shown
            .iter()
            .filter_map(|&(id, i)| Some((id, parts[i].appearance.as_ref()?.look()?)))
            .collect();
        crate::appearance::apply(&mut json, &looks);
        let told: Vec<(&str, &crate::appearance::Found)> = (0..parts.len())
            .filter(|i| shown.iter().any(|(_, of)| of == i))
            .filter_map(|i| Some((parts[i].name.as_str(), parts[i].appearance.as_ref()?)))
            .collect();
        losses.extend(crate::appearance::items(&told, &top));
    }
    losses.push(loss(
        "info",
        "assembly-properties",
        &top,
        "the assembly's own file properties are not imported yet".into(),
    ));
    let ambiguous = losses.iter().filter(|l| l.code == "part-ambiguous").count();
    let mut totals = json!({
        "occurrences": total,
        "placed": placed_n,
        "left_out": left_out,
        "parts": defined,
        "parts_read": parts.len(),
        "sub_assemblies": order.len().saturating_sub(1),
        "files_missing": missing,
        "files_ambiguous": ambiguous,
        "parts_refused": refused,
        "parts_over_budget": over_budget,
        "bodies_placed": instances.len(),
        "parts_with_history": history_parts.len(),
        "assembly_features": features_total,
    });
    if standins > 0 {
        // the bead occurrences of weldments without beads, each file once: not placed, no loss
        totals["bead_standins"] = json!(standins);
    }
    let changed = plan
        .changed
        .iter()
        .map(|c| {
            let mut v = json!({ "assembly": assemblies.get(c.assembly).map(|a| a.file.as_str()), "path": c.path });
            match &c.body {
                Ok(b) => {
                    v["solids"] = json!(b.solids);
                    v["tolerance_mm"] = json!(b.tolerance.mm);
                    v["approximated_mm3"] = json!(b.tolerance.approximated_mm3);
                    v["gap_mm"] = json!(b.tolerance.gap_mm);
                }
                Err(why) => v["blocked"] = json!(why),
            }
            v
        })
        .collect::<Vec<Value>>();
    let mut changed = changed;
    for (v, file) in changed.iter_mut().zip(&changed_files) {
        if let Some(file) = file {
            v["file"] = json!(file);
        }
    }
    let beads = plan
        .beads
        .iter()
        .zip(&bead_files)
        .map(|(b, file)| {
            let mut v = json!({ "assembly": assemblies.get(b.assembly).map(|a| a.file.as_str()), "name": b.name });
            match (&b.occurrence, &b.body) {
                (Err(why), _) => v["blocked"] = json!([why]),
                (_, Err(why)) => v["blocked"] = json!(why),
                (_, Ok(x)) => {
                    v["solids"] = json!(x.solids);
                    v["tolerance_mm"] = json!(x.tolerance.mm);
                    v["approximated_mm3"] = json!(x.tolerance.approximated_mm3);
                    v["gap_mm"] = json!(x.tolerance.gap_mm);
                }
            }
            if let Some(f) = file {
                v["file"] = json!(f);
            }
            v
        })
        .collect();
    Written {
        json,
        losses,
        totals,
        instances,
        step_files,
        feature_parts,
        history_features,
        history_parts,
        history_ms,
        top_occurrence,
        occurrence_ids,
        changed,
        changed_features,
        beads,
        bead_features,
        bead_instances,
        variant_ids,
        variant_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TURN_Z: Placement = Placement {
        rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [10.0, 20.0, 30.0],
    };

    fn occ(name: &str, target: Target, placement: Placement) -> PlanOcc {
        PlanOcc {
            id: 0,
            name: name.into(),
            target,
            placement: Ok(placement),
            suppressed: false,
            grounded: Some(false),
            pattern: false,
            weld_beads: false,
        }
    }

    fn part(name: &str) -> PartDef {
        PartDef {
            name: name.into(),
            file: format!("{name}.ipt"),
            body: Ok(Body {
                step: format!("STEP of {name}"),
                solids: 1,
                faces: 0,
                pieces: 1,
                tolerance: Default::default(),
            }),
            properties: Map::new(),
            appearance: None,
            left_out: None,
            bytes: None,
            work: 0,
            solid: 0,
            grids: 0,
            step: 0,
            history: None,
            kept: Kept::NotAsked,
        }
    }

    #[test]
    fn a_design_past_the_default_open_limit_is_named() {
        assert!(over_open_limit("a", 256 << 20).is_none());
        let l = over_open_limit("a", 289_603_812).expect("named");
        assert_eq!((l.code, l.severity), ("design-over-open-limit", "degraded"));
        assert!(
            l.message.starts_with("the design is 276 MB,") && l.message.contains("up to 256 MB"),
            "{}",
            l.message
        );
    }

    /// The transform is the transpose: its first three rows are the images of x, y and z.
    #[test]
    fn the_transform_is_the_transpose_in_mm() {
        let t = transform(&TURN_Z);
        // x goes to +y, y to -x
        assert_eq!(t[0], [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(t[1], [-1.0, 0.0, 0.0, 0.0]);
        assert_eq!(t[2], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(t[3], [10.0, 20.0, 30.0, 1.0]);
        // a row vector p times the transform is rotation · p + translation
        let p = [3.0, 5.0, 7.0];
        let moved: Vec<f64> = (0..3)
            .map(|j| p[0] * t[0][j] + p[1] * t[1][j] + p[2] * t[2][j] + t[3][j])
            .collect();
        assert_eq!(moved, TURN_Z.apply(p).to_vec());
    }

    #[test]
    fn a_rotation_slightly_off_is_made_rigid() {
        let mut p = TURN_Z;
        p.rotation[0][1] = -1.0 + 4e-7;
        p.rotation[0][0] = 3e-7;
        assert!(p.off_rigid() > 1e-7);
        let r = rigid(&p);
        assert!(r.off_rigid() < 1e-12);
        assert!((r.determinant() - 1.0).abs() < 1e-12);
        assert!(r
            .rotation
            .iter()
            .flatten()
            .zip(p.rotation.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 1e-6));
    }

    /// One definition per file, one occurrence per occurrence, sub-assemblies nested, one
    /// rigid group, the top grounded.
    #[test]
    fn definitions_occurrences_and_nesting() {
        let mut plan = Plan {
            assemblies: vec![
                AsmDef {
                    name: "top".into(),
                    file: "top.iam".into(),
                    occurrences: Ok(vec![
                        occ("bar:1", Target::Part(0), Placement::IDENTITY),
                        occ("sub:1", Target::Assembly(1), Placement::IDENTITY),
                        occ("sub:2", Target::Assembly(1), TURN_Z),
                    ]),
                },
                AsmDef {
                    name: "sub".into(),
                    file: "sub.iam".into(),
                    occurrences: Ok(vec![
                        occ("pin:1", Target::Part(1), Placement::IDENTITY),
                        occ(
                            "pin:2",
                            Target::Part(1),
                            Placement {
                                translation: [5.0, 0.0, 0.0],
                                ..Placement::IDENTITY
                            },
                        ),
                    ]),
                },
            ],
            parts: vec![part("bar"), part("pin")],
            losses: Vec::new(),
            costs: None,
            constraints: None,
            nested: Vec::new(),
            content: Content::Solids,
            solids_why: String::new(),
            checks_ms: 0.0,
            features: Vec::new(),
            changed: Vec::new(),
            beads: Vec::new(),
        };
        let w = write(&mut plan);
        let d = &w.json;
        let features = d["features"].as_array().unwrap();
        assert_eq!(features.len(), 2);
        assert_eq!(features[1]["step"], "STEP of pin");
        let comps = d["components"].as_array().unwrap();
        let id = |name: &str| comps.iter().find(|c| c["name"] == name).unwrap()["id"].clone();
        assert_eq!(comps.len(), 4);
        assert_eq!(
            comps.iter().find(|c| c["name"] == "top").unwrap()["parent"],
            0
        );
        assert_eq!(
            comps.iter().find(|c| c["name"] == "sub").unwrap()["parent"],
            id("top")
        );
        assert_eq!(
            comps.iter().find(|c| c["name"] == "pin").unwrap()["parent"],
            id("sub")
        );
        assert_eq!(features[1]["component"], id("pin"));
        let occs = d["occurrences"].as_array().unwrap();
        assert_eq!(occs.len(), 6);
        assert_eq!(
            (&occs[0]["name"], &occs[0]["parent"], &occs[0]["grounded"]),
            (&json!("top:1"), &json!(0), &json!(true))
        );
        let pins: Vec<&Value> = occs
            .iter()
            .filter(|o| o["component"] == id("pin"))
            .collect();
        assert_eq!(pins.len(), 2);
        assert!(pins.iter().all(|o| o["parent"] == id("sub")));
        let group = &d["assembly"]["rigid_groups"][0];
        assert_eq!(group["component"], id("top"));
        assert_eq!(group["members"].as_array().unwrap().len(), 5);
        // the bodies: bar once, the pin twice per placement of sub
        let paths: Vec<String> = w.instances.iter().map(|i| i.path.join("/")).collect();
        assert_eq!(
            paths,
            [
                "top:1/bar:1",
                "top:1/sub:1/pin:1",
                "top:1/sub:1/pin:2",
                "top:1/sub:2/pin:1",
                "top:1/sub:2/pin:2"
            ]
        );
        // pin:2 in sub:2: first shifted along x, then turned to +y and shifted
        assert_eq!(w.instances[4].placement.apply([0.0; 3]), [10.0, 25.0, 30.0]);
        assert_eq!(w.totals["placed"], 5);
        assert_eq!(w.totals["parts"], 2);
        assert_eq!(w.totals["bodies_placed"], 5);
        let ids: Vec<u64> = features
            .iter()
            .chain(comps)
            .chain(occs)
            .filter_map(|v| v["id"].as_u64())
            .collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "one id space");
    }

    /// SolidCraft walks at most 100000 placements: a sub-assembly of 40000 pins placed three
    /// times (120004 with the root, the top and the three) fits twice; a part after it fits too.
    #[test]
    fn placements_past_solidcrafts_limit_are_left_out_whole_and_named() {
        let pins: Vec<PlanOcc> = (1..=40_000)
            .map(|k| occ(&format!("pin:{k}"), Target::Part(1), Placement::IDENTITY))
            .collect();
        let mut plan = Plan {
            assemblies: vec![
                AsmDef {
                    name: "top".into(),
                    file: "top.iam".into(),
                    occurrences: Ok(vec![
                        occ("sub:1", Target::Assembly(1), Placement::IDENTITY),
                        occ("sub:2", Target::Assembly(1), TURN_Z),
                        occ("sub:3", Target::Assembly(1), TURN_Z),
                        occ("bar:1", Target::Part(0), Placement::IDENTITY),
                    ]),
                },
                AsmDef {
                    name: "sub".into(),
                    file: "sub.iam".into(),
                    occurrences: Ok(pins),
                },
            ],
            parts: vec![part("bar"), part("pin")],
            ..Plan::default()
        };
        let w = write(&mut plan);
        assert_eq!(w.totals["left_out"][OVER_PLACEMENTS], 1);
        let item = w.losses.iter().find(|l| l.code == OVER_PLACEMENTS).unwrap();
        assert!(
            item.message.contains("this assembly has 120006")
                && item.message.ends_with("occurrence left out: sub:3"),
            "{}",
            item.message
        );
        // 2 + 2 x 40001 + 1 placements: all of them in the design and in the expectation
        assert_eq!(w.instances.len(), 80_001);
        assert_eq!(
            w.json["occurrences"].as_array().unwrap().len(),
            1 + 2 + 40_000 + 1
        );
        // below the limit nothing is cut
        plan.assemblies[0].occurrences.as_mut().unwrap().truncate(2);
        assert_eq!(
            write(&mut plan).totals["left_out"].get(OVER_PLACEMENTS),
            None
        );
    }

    #[test]
    fn what_is_left_out_is_named_and_counted() {
        let mut gone = part("gone");
        gone.body = Err(vec!["no PmBRepSegment".into()]);
        let mut sup = occ("a:2", Target::Part(0), Placement::IDENTITY);
        sup.suppressed = true;
        let mut mirror = occ("a:3", Target::Part(0), Placement::IDENTITY);
        mirror.placement = Ok(Placement {
            rotation: [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            translation: [0.0; 3],
        });
        let mut loose = occ("a:4", Target::Part(0), Placement::IDENTITY);
        loose.placement = Err("the file holds no placement for it".into());
        let mut patterned = occ("a:5", Target::Part(0), Placement::IDENTITY);
        patterned.pattern = true;
        patterned.grounded = Some(true);
        let missing = |n: &str| {
            occ(
                n,
                leave(
                    "dropped",
                    "part-not-found",
                    "m.ipt",
                    "part m.ipt: not found".into(),
                ),
                Placement::IDENTITY,
            )
        };
        let mut plan = Plan {
            assemblies: vec![AsmDef {
                name: "top".into(),
                file: "top.iam".into(),
                occurrences: Ok(vec![
                    occ("a:1", Target::Part(0), Placement::IDENTITY),
                    sup,
                    mirror,
                    loose,
                    patterned,
                    missing("m:1"),
                    missing("m:2"),
                    occ("g:1", Target::Part(1), Placement::IDENTITY),
                ]),
            }],
            parts: vec![part("a"), gone],
            losses: Vec::new(),
            costs: None,
            constraints: None,
            nested: Vec::new(),
            content: Content::Solids,
            solids_why: String::new(),
            checks_ms: 0.0,
            features: Vec::new(),
            changed: Vec::new(),
            beads: Vec::new(),
        };
        let w = write(&mut plan);
        assert_eq!(w.totals["occurrences"], 8);
        assert_eq!(w.totals["placed"], 2);
        assert_eq!(
            w.totals["left_out"],
            json!({ "occurrence-suppressed": 1, "occurrence-mirrored": 1, "occurrence-no-placement": 1, "part-not-found": 2, "part-no-solid": 1 })
        );
        assert_eq!(w.totals["parts"], 1);
        assert_eq!(w.totals["files_missing"], 1);
        let codes: Vec<&str> = w.losses.iter().map(|l| l.code).collect();
        for c in [
            "occurrence-suppressed",
            "occurrence-mirrored",
            "occurrence-no-placement",
            "part-not-found",
            "part-no-solid",
            "occurrence-pattern",
            "occurrence-grounded-presumed",
            "assembly-parts-as-solids",
            "assembly-constraints",
        ] {
            assert_eq!(codes.iter().filter(|&&x| x == c).count(), 1, "{c}");
        }
        // (a plan whose assembly files were not looked at says nothing of their features)
        assert!(
            codes.iter().all(|c| !c.starts_with("assembly-feature"))
                && w.totals["assembly_features"].is_null()
        );
        let nf = w
            .losses
            .iter()
            .find(|l| l.code == "part-not-found")
            .unwrap();
        assert!(
            nf.message.ends_with("2 occurrences left out: m:1, m:2"),
            "{}",
            nf.message
        );
        // the part without a solid is no component, the grounded one is grounded
        assert!(w.json["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "gone"));
        let occs = w.json["occurrences"].as_array().unwrap();
        assert_eq!(
            occs.iter().find(|o| o["name"] == "a:5").unwrap()["grounded"],
            true
        );
    }

    /// Two files of one name stay two definitions; their STEP files are not written over.
    #[test]
    fn two_files_of_one_name_stay_two() {
        let mut second = part("pin");
        second.file = "other/pin.ipt".into();
        second.body.as_mut().unwrap().step = "other STEP".into();
        let mut plan = Plan {
            assemblies: vec![AsmDef {
                name: "top".into(),
                file: "top.iam".into(),
                occurrences: Ok(vec![
                    occ("pin:1", Target::Part(0), Placement::IDENTITY),
                    occ("pin:2", Target::Part(1), Placement::IDENTITY),
                ]),
            }],
            parts: vec![part("pin"), second],
            losses: Vec::new(),
            costs: None,
            constraints: None,
            nested: Vec::new(),
            content: Content::Solids,
            solids_why: String::new(),
            checks_ms: 0.0,
            features: Vec::new(),
            changed: Vec::new(),
            beads: Vec::new(),
        };
        let w = write(&mut plan);
        let comps: Vec<&Value> = w.json["components"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["name"] == "pin")
            .collect();
        assert_eq!(comps.len(), 2);
        assert_ne!(comps[0]["id"], comps[1]["id"]);
        assert_eq!(
            w.step_files,
            [
                Some("pin.step".to_string()),
                Some("pin (2).step".to_string())
            ]
        );
        let occs = w.json["occurrences"].as_array().unwrap();
        assert_ne!(occs[1]["component"], occs[2]["component"]);
    }

    /// Every feature made in an assembly is named: one that removes material with the
    /// occurrences it changes, a weld bead as a body not placed, a cosmetic weld and the
    /// work geometry as information; the changed occurrence is marked, also inside a
    /// sub-assembly placed twice, and the outer assembly's solid goes before the inner's.
    #[test]
    fn features_of_the_assembly_are_named_and_changed_occurrences_marked() {
        use crate::assembly_features::{
            Changed, Feature, Group, Kind, Reference, Work, WorkGeometry,
        };
        let o = |id: u32, name: &str, target: Target| PlanOcc {
            id,
            ..occ(name, target, Placement::IDENTITY)
        };
        let feature =
            |kind, group, number, renamed: Option<&str>, participants: Vec<Vec<u32>>| Feature {
                kind,
                group,
                number,
                renamed: renamed.map(String::from),
                flags: 0,
                participants,
                sketches: 0,
            };
        let top = Features {
            features: vec![
                feature(
                    Kind::Hole,
                    Group::Machining,
                    3,
                    None,
                    vec![vec![2], vec![5, 1]],
                ),
                feature(Kind::FilletWeld, Group::Welds, 1, None, vec![]),
                feature(Kind::CosmeticWeld, Group::Welds, 2, Some("Seam"), vec![]),
            ],
            reference: vec![
                Reference {
                    what: "work plane",
                    name: "Work Plane1".into(),
                    work: Some(Ok(Work {
                        geometry: WorkGeometry::Point([0.0; 3]),
                        shown: true,
                    })),
                },
                Reference {
                    what: "work plane",
                    name: "Work Plane2".into(),
                    work: Some(Err("its numbers do not read".into())),
                },
                Reference::named("sketch", String::new()),
            ],
            changed: vec![
                Changed {
                    path: vec![2],
                    index: 199,
                },
                Changed {
                    path: vec![5, 1],
                    index: 205,
                },
            ],
            weldment: true,
            unread: Vec::new(),
        };
        let sub = Features {
            features: vec![feature(
                Kind::Extrusion,
                Group::Assembly,
                1,
                None,
                vec![vec![1]],
            )],
            changed: vec![Changed {
                path: vec![1],
                index: 7,
            }],
            ..Features::default()
        };
        let solid = |assembly, path: &[u32]| ChangedSolid {
            assembly,
            path: path.to_vec(),
            body: Err(vec!["not read".into()]),
            index: 0,
        };
        let mut plan = Plan {
            assemblies: vec![
                AsmDef {
                    name: "top".into(),
                    file: "top.iam".into(),
                    occurrences: Ok(vec![
                        o(2, "bar:1", Target::Part(0)),
                        o(5, "sub:1", Target::Assembly(1)),
                        o(6, "sub:2", Target::Assembly(1)),
                        o(7, "bar:2", Target::Part(0)),
                    ]),
                },
                AsmDef {
                    name: "sub".into(),
                    file: "sub.iam".into(),
                    occurrences: Ok(vec![o(1, "pin:1", Target::Part(1))]),
                },
            ],
            parts: vec![part("bar"), part("pin")],
            features: vec![Some(Ok(top)), Some(Ok(sub))],
            // the sub-assembly's own solid for its pin, and the top's for the pin of sub:1
            changed: vec![solid(1, &[1]), solid(0, &[2]), solid(0, &[5, 1])],
            ..Plan::default()
        };
        let w = write(&mut plan);
        let said: Vec<(&str, &str, &str, &str)> = w
            .losses
            .iter()
            .filter(|l| l.code.starts_with("assembly-feature") || l.code.ends_with("-geometry"))
            .map(|l| (l.severity, l.code, l.subject.as_str(), l.message.as_str()))
            .collect();
        assert_eq!(said.len(), 6, "{said:?}");
        assert_eq!(
            (said[0].0, said[0].1, said[0].2),
            ("dropped", "assembly-feature-not-imported", "Hole 3")
        );
        assert_eq!(said[0].3, "hole of the weldment top.iam, machining: not imported. The occurrences it changes are placed as their part files hold them, without it (2 occurrences: bar:1, sub:1/pin:1): the solid the assembly stores for it is not carried over: not read");
        assert_eq!((said[1].0, said[1].2), ("dropped", "Fillet Weld 1"));
        assert!(
            said[1]
                .3
                .contains("weld bead is a body the assembly file stores itself; it is not placed"),
            "{}",
            said[1].3
        );
        assert_eq!((said[2].0, said[2].2), ("info", "Seam"));
        assert_eq!((said[3].0, said[3].1), ("info", "assembly-work-geometry"));
        assert_eq!(said[3].3, "1 work plane (Work Plane1) made in the assembly top.iam is construction geometry of its component, fixed where the file has it: it does not follow the faces, edges, planes or parameters it was defined on in Inventor");
        assert_eq!(
            (said[4].0, said[4].1),
            ("info", "assembly-reference-geometry")
        );
        assert_eq!(said[4].3, "work geometry and sketches made in the assembly top.iam are not imported: 1 work plane (Work Plane2: not read, its numbers do not read), 1 sketch");
        assert_eq!(said[5].3, "extrusion of the assembly sub.iam: not imported. The occurrences it changes are placed as their part files hold them, without it (occurrence pin:1): the solid the assembly stores for it is not carried over: not read");
        assert_eq!(
            w.totals["assembly_features"],
            json!({ "features": 4, "removing": 2, "adding": 1, "no_body": 1, "reference": 3, "unread": 0, "work_geometry": 1, "changed_occurrences": 3, "changed_placed": 0 })
        );
        let marked: Vec<(String, Option<usize>)> = w
            .instances
            .iter()
            .map(|i| (i.path.join("/"), i.changed))
            .collect();
        assert_eq!(
            marked,
            vec![
                ("top:1/bar:1".to_string(), Some(1)),
                ("top:1/bar:2".to_string(), None),
                ("top:1/sub:1/pin:1".to_string(), Some(2)),
                ("top:1/sub:2/pin:1".to_string(), Some(0)),
            ]
        );
        assert_eq!(w.changed.len(), 3);
        assert_eq!(
            w.changed[2],
            json!({ "assembly": "top.iam", "path": [5, 1], "blocked": ["not read"] })
        );
        // an assembly whose features do not read says so, once
        plan.features = vec![
            Some(Err(
                "the feature nodes are not decoded for release 2010".into()
            )),
            None,
        ];
        plan.changed.clear();
        let w = write(&mut plan);
        let said: Vec<&Loss> = w
            .losses
            .iter()
            .filter(|l| l.code.starts_with("assembly-feature"))
            .collect();
        assert_eq!(said.len(), 1);
        assert_eq!(
            (said[0].severity, said[0].code),
            ("dropped", "assembly-features")
        );
        assert!(said[0].message.starts_with("the features made in the assembly top.iam cannot be read (the feature nodes are not decoded for release 2010)"), "{}", said[0].message);
        assert_eq!(w.totals["assembly_features"]["unread"], 1);
    }

    /// The work planes, axes and points of each assembly file are construction features of its
    /// component, after every other feature and the rigid group, fixed where the file has
    /// them; a name another feature or an origin item has is made unique as SolidCraft names
    /// a copy, and one the file hides is hidden.
    #[test]
    fn work_geometry_is_construction_geometry_of_its_files_component() {
        use crate::assembly_features::{Reference, Work, WorkGeometry};
        let work =
            |what: &'static str, name: &str, geometry: WorkGeometry, shown: bool| Reference {
                what,
                name: name.into(),
                work: Some(Ok(Work { geometry, shown })),
            };
        let plane = WorkGeometry::Plane {
            origin: [0.0, 0.0, 5.0],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
        };
        let top = Features {
            reference: vec![
                work("work plane", "Work Plane1", plane, true),
                work(
                    "work point",
                    "xy",
                    WorkGeometry::Point([1.0, 2.0, 3.0]),
                    true,
                ),
            ],
            ..Features::default()
        };
        let sub = Features {
            reference: vec![
                work(
                    "work axis",
                    "Work Axis1",
                    WorkGeometry::Axis {
                        point: [1.0, 0.0, 0.0],
                        direction: [0.0, 0.0, 1.0],
                    },
                    false,
                ),
                work("work plane", "Work Plane1", plane, true),
                Reference::named("UCS", "UCS1".into()),
            ],
            ..Features::default()
        };
        let mut plan = Plan {
            assemblies: vec![
                AsmDef {
                    name: "top".into(),
                    file: "top.iam".into(),
                    occurrences: Ok(vec![
                        occ("Work Plane1:1", Target::Part(0), Placement::IDENTITY),
                        occ("sub:1", Target::Assembly(1), TURN_Z),
                    ]),
                },
                AsmDef {
                    name: "sub".into(),
                    file: "sub.iam".into(),
                    occurrences: Ok(vec![occ("pin:1", Target::Part(1), Placement::IDENTITY)]),
                },
            ],
            parts: vec![part("Work Plane1"), part("pin")],
            features: vec![Some(Ok(top)), Some(Ok(sub))],
            ..Plan::default()
        };
        let w = write(&mut plan);
        let d = &w.json;
        let id_of = |name: &str| {
            d["components"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == name)
                .unwrap()["id"]
                .clone()
        };
        let features = d["features"].as_array().unwrap();
        let shown: Vec<(&str, &str, Value)> = features
            .iter()
            .map(|f| {
                (
                    f["type"].as_str().unwrap(),
                    f["name"].as_str().unwrap(),
                    f["component"].clone(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            vec![
                ("import", "Work Plane1", id_of("Work Plane1")),
                ("import", "pin", id_of("pin")),
                ("construction_plane", "Work Plane1 (2)", id_of("top")),
                ("construction_point", "xy (2)", id_of("top")),
                ("construction_axis", "Work Axis1", id_of("sub")),
                ("construction_plane", "Work Plane1 (3)", id_of("sub")),
            ]
        );
        assert_eq!(
            features[2]["plane"],
            json!({ "type": "custom", "plane": { "origin": [0.0, 0.0, 5.0], "x_dir": [1.0, 0.0, 0.0], "y_dir": [0.0, 1.0, 0.0] } })
        );
        assert_eq!(
            features[3]["def"],
            json!({ "type": "at", "point": { "type": "point", "p": [1.0, 2.0, 3.0] } })
        );
        assert_eq!(
            features[4]["def"],
            json!({ "type": "two_points", "a": { "type": "point", "p": [1.0, 0.0, 0.0] }, "b": { "type": "point", "p": [1.0, 0.0, 100.0] } })
        );
        // after the rigid group, which keeps the id it had without them
        let group = d["assembly"]["rigid_groups"][0]["id"].as_u64().unwrap();
        assert!(features[2..]
            .iter()
            .all(|f| f["id"].as_u64().unwrap() > group));
        assert_eq!(d["visibility"], json!({ "hidden_origin": ["Work Axis1"] }));
        let said: Vec<(&str, &str, &str)> = w
            .losses
            .iter()
            .filter(|l| l.code.ends_with("-geometry"))
            .map(|l| (l.code, l.subject.as_str(), l.message.as_str()))
            .collect();
        assert_eq!(
            said,
            vec![
                ("assembly-work-geometry", "top", "1 work plane (Work Plane1), 1 work point (xy) made in the assembly top.iam are construction geometry of its component, fixed where the file has them: they do not follow the faces, edges, planes or parameters they were defined on in Inventor; named apart from other features of the design: Work Plane1 as Work Plane1 (2), xy as xy (2)"),
                ("assembly-work-geometry", "sub", "1 work axis (Work Axis1), 1 work plane (Work Plane1) made in the assembly sub.iam are construction geometry of its component, fixed where the file has them: they do not follow the faces, edges, planes or parameters they were defined on in Inventor; 1 of them hidden as the file hides them; named apart from other features of the design: Work Plane1 as Work Plane1 (3)"),
                ("assembly-reference-geometry", "sub", "work geometry and sketches made in the assembly sub.iam are not imported: 1 UCS (UCS1); a UCS is a coordinate system of its own (three planes, three axes and a point), which SolidCraft does not have"),
            ]
        );
        assert_eq!(w.totals["assembly_features"]["work_geometry"], 4);
        // without work geometry the document has neither the features nor the visibility
        plan.features = vec![Some(Ok(Features::default())), None];
        let w = write(&mut plan);
        assert!(
            w.json.get("visibility").is_none() && w.json["features"].as_array().unwrap().len() == 2
        );
        assert_eq!(work_name("Cube (2)", &["Cube (2)".into()]), "Cube (2)(2)");
    }

    /// A changed occurrence is placed with the solid its assembly stores: a component of its
    /// own, named after the occurrence; the other placement of its part keeps the part's
    /// component. Inside a sub-assembly placed twice, the placement the top changes gets a
    /// copy of the sub-assembly's component, the other keeps the shared one; a sub-assembly's
    /// own change shows in both of its placements, from one component.
    #[test]
    fn changed_occurrences_are_placed_with_the_stored_solid() {
        use crate::assembly_features::{Changed, Feature, Group, Kind};
        let o = |id: u32, name: &str, target: Target| PlanOcc {
            id,
            ..occ(name, target, Placement::IDENTITY)
        };
        let stored = |assembly, path: &[u32], step: &str| ChangedSolid {
            assembly,
            path: path.to_vec(),
            body: Ok(Body {
                step: step.into(),
                solids: 1,
                faces: 0,
                pieces: 1,
                tolerance: Default::default(),
            }),
            index: 0,
        };
        let hole = |participants: Vec<Vec<u32>>| Feature {
            kind: Kind::Hole,
            group: Group::Assembly,
            number: 1,
            renamed: None,
            flags: 0,
            participants,
            sketches: 0,
        };
        let mut plan = Plan {
            assemblies: vec![
                AsmDef {
                    name: "top".into(),
                    file: "top.iam".into(),
                    occurrences: Ok(vec![
                        o(2, "bar:1", Target::Part(0)),
                        o(7, "bar:2", Target::Part(0)),
                        o(5, "sub:1", Target::Assembly(1)),
                        o(6, "sub:2", Target::Assembly(1)),
                        o(8, "rim:1", Target::Assembly(2)),
                        o(9, "rim:2", Target::Assembly(2)),
                    ]),
                },
                AsmDef {
                    name: "sub".into(),
                    file: "sub.iam".into(),
                    occurrences: Ok(vec![o(1, "pin:1", Target::Part(1))]),
                },
                AsmDef {
                    name: "rim".into(),
                    file: "rim.iam".into(),
                    occurrences: Ok(vec![o(1, "pin:1", Target::Part(1))]),
                },
            ],
            parts: vec![part("bar"), part("pin")],
            features: vec![
                Some(Ok(Features {
                    features: vec![hole(vec![vec![2], vec![5, 1]])],
                    changed: vec![
                        Changed {
                            path: vec![2],
                            index: 3,
                        },
                        Changed {
                            path: vec![5, 1],
                            index: 4,
                        },
                    ],
                    ..Features::default()
                })),
                Some(Ok(Features::default())),
                Some(Ok(Features {
                    features: vec![hole(vec![vec![1]])],
                    changed: vec![Changed {
                        path: vec![1],
                        index: 1,
                    }],
                    ..Features::default()
                })),
            ],
            changed: vec![
                stored(0, &[2], "bar drilled"),
                stored(0, &[5, 1], "pin drilled by top"),
                stored(2, &[1], "pin drilled by rim"),
            ],
            ..Plan::default()
        };
        let w = write(&mut plan);
        let comps = w.json["components"].as_array().unwrap();
        let comp = |id: &Value| {
            comps.iter().find(|c| &c["id"] == id).unwrap()["name"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let names: Vec<String> = comps
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect();
        // top, sub's copy for sub:1, sub, rim (in the order they are placed), the parts, the
        // three changed solids
        assert_eq!(
            names,
            ["top", "sub", "sub", "rim", "bar", "pin", "bar:1", "pin:1", "pin:1"]
        );
        let occs = w.json["occurrences"].as_array().unwrap();
        let by_name = |parent: &Value, name: &str| {
            occs.iter()
                .find(|x| &x["parent"] == parent && x["name"] == name)
                .unwrap()
                .clone()
        };
        let top = comps[0]["id"].clone();
        assert_eq!(comp(&by_name(&top, "bar:1")["component"]), "bar:1");
        assert_eq!(comp(&by_name(&top, "bar:2")["component"]), "bar");
        let (sub1, sub2) = (
            by_name(&top, "sub:1")["component"].clone(),
            by_name(&top, "sub:2")["component"].clone(),
        );
        assert_ne!(sub1, sub2);
        assert_eq!((&sub1, &sub2), (&comps[1]["id"], &comps[2]["id"]));
        assert_eq!(comp(&by_name(&sub1, "pin:1")["component"]), "pin:1");
        assert_eq!(by_name(&sub2, "pin:1")["component"], comps[5]["id"]);
        // the rim's own change: one component placed by both rims
        assert_eq!(
            by_name(&top, "rim:1")["component"],
            by_name(&top, "rim:2")["component"]
        );
        assert_eq!(
            by_name(&comps[3]["id"], "pin:1")["component"],
            comps[8]["id"]
        );
        // the import features: the parts', then the changed solids' named after their occurrence
        let features = w.json["features"].as_array().unwrap();
        let f: Vec<(&str, &str, &str)> = features
            .iter()
            .map(|f| {
                (
                    f["name"].as_str().unwrap(),
                    f["file"].as_str().unwrap(),
                    f["step"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            f,
            [
                ("bar", "bar.step", "STEP of bar"),
                ("pin", "pin.step", "STEP of pin"),
                ("bar:1", "bar_1.step", "bar drilled"),
                ("pin:1", "pin_1.step", "pin drilled by top"),
                ("pin:1", "pin_1 (2).step", "pin drilled by rim")
            ]
        );
        assert_eq!(w.changed_features, [0, 1, 2]);
        assert_eq!(w.changed[0]["file"], "bar_1.step");
        let placed: Vec<(String, Option<usize>, Option<usize>)> = w
            .instances
            .iter()
            .map(|i| (i.path.join("/"), i.changed, i.placed_as))
            .collect();
        assert_eq!(
            placed,
            [
                ("top:1/bar:1".to_string(), Some(0), Some(0)),
                ("top:1/bar:2".to_string(), None, None),
                ("top:1/rim:1/pin:1".to_string(), Some(2), Some(2)),
                ("top:1/rim:2/pin:1".to_string(), Some(2), Some(2)),
                ("top:1/sub:1/pin:1".to_string(), Some(1), Some(1)),
                ("top:1/sub:2/pin:1".to_string(), None, None),
            ]
        );
        // the design's ids down the path of the copy, as the constraints follow them
        let sub1_occ = by_name(&top, "sub:1")["id"].as_u64().unwrap();
        let copy = w.variant_at[&sub1_occ];
        assert_eq!(
            w.variant_ids[copy].1,
            [by_name(&sub1, "pin:1")["id"].as_u64()]
        );
        assert_eq!(w.totals["placed"], 8);
        assert_eq!(w.totals["assembly_features"]["changed_placed"], 4);
        let said: Vec<(&str, &str, &str)> = w
            .losses
            .iter()
            .filter(|l| l.code.starts_with("assembly-feature"))
            .map(|l| (l.severity, l.code, l.message.as_str()))
            .collect();
        assert_eq!(
            (said[0].0, said[0].1),
            ("degraded", "assembly-feature-as-solid")
        );
        assert!(said[0].2.starts_with("hole of the assembly top.iam: its result is placed as the exact solid the assembly stores (2 occurrences: bar:1, sub:1/pin:1); the feature itself is not imported and cannot be edited. That solid is"), "{}", said[0].2);
        assert_eq!(
            (said[1].0, said[1].1),
            ("degraded", "assembly-feature-as-solid")
        );
        // the texts go back into the plan, and a solid not read places the part again
        w.give_back(&mut plan);
        assert_eq!(
            plan.changed[1].body.as_ref().unwrap().step,
            "pin drilled by top"
        );
        plan.changed[1].body = Err(vec!["SolidCraft does not import it (bad face)".into()]);
        let w = write(&mut plan);
        let comps = w.json["components"].as_array().unwrap();
        assert_eq!(
            comps.len(),
            7,
            "no copy of sub, no component for that solid"
        );
        let said: Vec<(&str, &str, &str)> = w
            .losses
            .iter()
            .filter(|l| l.code.starts_with("assembly-feature"))
            .map(|l| (l.severity, l.code, l.message.as_str()))
            .collect();
        assert_eq!(
            (said[0].0, said[0].1),
            ("dropped", "assembly-feature-not-imported")
        );
        assert!(said[0].2.contains("Its result is placed as the exact solid the assembly stores for occurrence bar:1; the others are placed as their part files hold them, without it (occurrence sub:1/pin:1): the solid the assembly stores for it is not carried over: SolidCraft does not import it (bad face)"), "{}", said[0].2);
        // without changed solids the design is the one it was before
        plan.changed.clear();
        let w = write(&mut plan);
        let names: Vec<&str> = w.json["components"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["top", "sub", "rim", "bar", "pin"]);
    }

    /// A weldment's beads: one component `Welds` inside the weldment's, placed by its
    /// occurrence without a document in every placement of the weldment, held by the rigid
    /// group; its welds named as placed as that solid; not read: the occurrence is left out
    /// with why and the welds are not imported.
    #[test]
    fn weld_beads_are_placed_as_one_solid_in_the_weldment() {
        use crate::assembly_features::{Feature, Group, Kind};
        let o = |id: u32, name: &str, target: Target, placement: Placement| PlanOcc {
            id,
            ..occ(name, target, placement)
        };
        let moved = Placement {
            rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            translation: [100.0, 0.0, 0.0],
        };
        let weld = |kind, number| Feature {
            kind,
            group: Group::Welds,
            number,
            renamed: None,
            flags: 0,
            participants: vec![],
            sketches: 0,
        };
        let beads = |name: &str| BeadSolid {
            assembly: 1,
            occurrence: Ok(1),
            name: name.into(),
            body: Ok(Body {
                step: "STEP of the beads".into(),
                solids: 3,
                faces: 0,
                pieces: 3,
                tolerance: Default::default(),
            }),
            index: 1,
        };
        let mut plan = Plan {
            assemblies: vec![
                AsmDef {
                    name: "top".into(),
                    file: "top.iam".into(),
                    occurrences: Ok(vec![
                        o(1, "frame:1", Target::Assembly(1), Placement::IDENTITY),
                        o(2, "frame:2", Target::Assembly(1), moved),
                    ]),
                },
                AsmDef {
                    name: "frame".into(),
                    file: "frame.iam".into(),
                    occurrences: Ok(vec![
                        PlanOcc {
                            weld_beads: true,
                            ..o(1, "", no_document(""), Placement::IDENTITY)
                        },
                        o(2, "Welds:1", Target::Part(0), Placement::IDENTITY),
                        o(3, "bar:1", Target::Part(1), Placement::IDENTITY),
                    ]),
                },
            ],
            parts: vec![part("Welds"), part("bar")],
            features: vec![
                Some(Ok(Features::default())),
                Some(Ok(Features {
                    features: vec![
                        weld(Kind::FilletWeld, 1),
                        weld(Kind::GrooveWeld, 1),
                        weld(Kind::CosmeticWeld, 1),
                    ],
                    weldment: true,
                    ..Features::default()
                })),
            ],
            ..Plan::default()
        };
        // a part named Welds: the beads take the next free name
        plan.beads = vec![BeadSolid {
            name: bead_name(&plan, 1),
            ..beads("")
        }];
        assert_eq!(plan.beads[0].name, "Welds (2)");
        assert_eq!(bead_occurrence(&plan.assemblies[1]), Ok(1));
        let w = write(&mut plan);
        let comps = w.json["components"].as_array().unwrap();
        let names: Vec<&str> = comps.iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["top", "frame", "Welds", "bar", "Welds (2)"]);
        assert_eq!(comps[4]["parent"], comps[1]["id"]);
        assert!(comps[4].get("metadata").is_none() && comps[4].get("properties").is_none());
        let features = w.json["features"].as_array().unwrap();
        let f: Vec<(&str, &str, &str)> = features
            .iter()
            .map(|f| {
                (
                    f["name"].as_str().unwrap(),
                    f["file"].as_str().unwrap(),
                    f["step"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(f[2], ("Welds (2)", "Welds (2).step", "STEP of the beads"));
        assert_eq!(w.bead_features, [0]);
        let occs = w.json["occurrences"].as_array().unwrap();
        let bead_occ: Vec<&Value> = occs
            .iter()
            .filter(|x| x["component"] == comps[4]["id"])
            .collect();
        assert_eq!(
            bead_occ.len(),
            1,
            "one occurrence in the weldment's one component"
        );
        assert_eq!(
            (bead_occ[0]["name"].as_str(), &bead_occ[0]["parent"]),
            (Some("Welds (2):1"), &comps[1]["id"])
        );
        assert!(w.json["assembly"]["rigid_groups"][0]["members"]
            .as_array()
            .unwrap()
            .contains(&bead_occ[0]["id"]));
        let placed: Vec<(String, [f64; 3])> = w
            .bead_instances
            .iter()
            .map(|i| (i.path.join("/"), i.placement.translation))
            .collect();
        assert_eq!(
            placed,
            [
                ("top:1/frame:1/Welds (2):1".to_string(), [0.0; 3]),
                ("top:1/frame:2/Welds (2):1".to_string(), [100.0, 0.0, 0.0])
            ]
        );
        assert_eq!(w.instances.len(), 4, "the parts' bodies only");
        assert_eq!(w.totals["placed"], 5);
        assert!(w.totals["left_out"].as_object().unwrap().is_empty());
        assert_eq!(w.totals["assembly_features"]["welds_as_solid"], 2);
        assert_eq!(w.totals["assembly_features"]["bead_placements"], 2);
        assert_eq!(w.beads[0]["file"], "Welds (2).step");
        let said: Vec<(&str, &str, &str)> = w
            .losses
            .iter()
            .filter(|l| l.code.contains("weld") || l.code.starts_with("assembly-feature"))
            .map(|l| (l.severity, l.code, l.message.as_str()))
            .collect();
        assert_eq!(
            said.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>(),
            [
                ("degraded", "assembly-weld-as-solid"),
                ("degraded", "assembly-weld-as-solid"),
                ("info", "assembly-feature-not-imported")
            ]
        );
        assert!(said[0].2.starts_with("fillet weld of the weldment frame.iam, welds: its bead is placed as part of Welds (2) (the one solid the weldment file stores for all its fillet and groove welds, where the file has it, 3 bodies); the weld itself is not imported"), "{}", said[0].2);
        // the texts go back; beads SolidCraft refuses: the occurrence left out, the welds not imported
        w.give_back(&mut plan);
        assert_eq!(
            plan.beads[0].body.as_ref().unwrap().step,
            "STEP of the beads"
        );
        plan.beads[0].body = Err(vec!["SolidCraft does not import it (bad face)".into()]);
        let w = write(&mut plan);
        assert_eq!(w.json["components"].as_array().unwrap().len(), 4);
        assert_eq!(
            w.totals["left_out"][BEADS_NOT_PLACED], 1,
            "each file's occurrences once"
        );
        assert_eq!(w.totals["placed"], 4);
        let l = w
            .losses
            .iter()
            .find(|l| l.code == BEADS_NOT_PLACED)
            .unwrap();
        assert!(l.message.starts_with("the weld beads of the weldment frame.iam, one solid the file stores for all its fillet and groove welds, are not placed: SolidCraft does not import it (bad face)"), "{}", l.message);
        let l = w
            .losses
            .iter()
            .find(|l| l.code == "assembly-feature-not-imported" && l.severity == "dropped")
            .unwrap();
        assert!(l.message.ends_with("that solid is not placed: the solid is not carried over: SolidCraft does not import it (bad face)"), "{}", l.message);
        // without the beads the design is the one it was before
        plan.beads.clear();
        let w = write(&mut plan);
        assert_eq!(w.json["components"].as_array().unwrap().len(), 4);
        assert_eq!(w.totals["left_out"]["occurrence-no-document"], 1);
        // the occurrence is told only when it is the one without a document, at the origin
        let mut off = plan.assemblies[1].clone();
        if let Ok(list) = &mut off.occurrences {
            list[0].placement = Ok(moved);
        }
        assert!(bead_occurrence(&off)
            .unwrap_err()
            .contains("not placed at the weldment's origin"));
        if let Ok(list) = &mut off.occurrences {
            list[1].target = no_document("");
        }
        assert!(bead_occurrence(&off)
            .unwrap_err()
            .contains("2 occurrences without a document"));
        // nor when the file does not mark it so
        let mut unmarked = plan.assemblies[1].clone();
        if let Ok(list) = &mut unmarked.occurrences {
            list[0].weld_beads = false;
        }
        assert!(bead_occurrence(&unmarked)
            .unwrap_err()
            .contains("not marked"));
    }

    /// A weldment without fillet or groove welds (none, or cosmetic ones only): its bead
    /// occurrence stands for nothing; it is not placed and not a loss, and counted apart
    /// (MAPPING.md "A weldment without beads"). Not proved a bead occurrence, or in a weldment
    /// with such welds, it stays a loss.
    #[test]
    fn the_bead_occurrence_of_a_weldment_without_beads_is_no_loss() {
        use crate::assembly_features::{Feature, Group, Kind};
        let o = |id: u32, name: &str, target: Target| PlanOcc {
            id,
            ..occ(name, target, Placement::IDENTITY)
        };
        let weld = |kind| Feature {
            kind,
            group: Group::Welds,
            number: 1,
            renamed: None,
            flags: 0,
            participants: vec![],
            sketches: 0,
        };
        let frame = |welds: Vec<Feature>| {
            Some(Ok(Features {
                features: welds,
                weldment: true,
                ..Features::default()
            }))
        };
        let mut plan = Plan {
            assemblies: vec![
                AsmDef {
                    name: "top".into(),
                    file: "top.iam".into(),
                    occurrences: Ok(vec![
                        o(1, "frame:1", Target::Assembly(1)),
                        o(2, "frame:2", Target::Assembly(1)),
                        o(3, "bar:1", Target::Part(0)),
                    ]),
                },
                AsmDef {
                    name: "frame".into(),
                    file: "frame.iam".into(),
                    occurrences: Ok(vec![
                        PlanOcc {
                            weld_beads: true,
                            ..o(1, "", no_document(""))
                        },
                        o(2, "bar:1", Target::Part(0)),
                    ]),
                },
            ],
            parts: vec![part("bar")],
            features: vec![Some(Ok(Features::default())), frame(vec![])],
            ..Plan::default()
        };
        let before = write(&mut plan);
        for welds in [vec![], vec![weld(Kind::CosmeticWeld)]] {
            plan.features[1] = frame(welds);
            let w = write(&mut plan);
            assert!(
                w.totals["left_out"].as_object().unwrap().is_empty(),
                "{}",
                w.totals
            );
            assert_eq!(
                (
                    &w.totals["bead_standins"],
                    &w.totals["occurrences"],
                    &w.totals["placed"]
                ),
                (&json!(1), &json!(5), &json!(4)),
                "each file once"
            );
            assert!(w
                .losses
                .iter()
                .all(|l| l.code != NO_DOCUMENT && l.code != BEADS_NOT_PLACED));
            assert_eq!(w.json["components"], before.json["components"]);
            assert_eq!(
                w.json["occurrences"], before.json["occurrences"],
                "nothing more is placed"
            );
            assert!(w.bead_instances.is_empty());
        }
        // not marked, or not a weldment, or in a weldment with a fillet weld: a loss as before
        let unmarked = |plan: &mut Plan, marked: bool| {
            plan.assemblies[1].occurrences.as_mut().unwrap()[0].weld_beads = marked
        };
        for case in 0..3 {
            plan.features[1] = frame(vec![]);
            match case {
                0 => unmarked(&mut plan, false),
                1 => plan.features[1] = Some(Ok(Features::default())),
                _ => plan.features[1] = frame(vec![weld(Kind::FilletWeld)]),
            }
            let w = write(&mut plan);
            assert_eq!(w.totals["left_out"][NO_DOCUMENT], 1, "case {case}");
            assert!(w.totals.get("bead_standins").is_none(), "case {case}");
            unmarked(&mut plan, true);
        }
    }

    /// Within the plugin's limits a changed solid is read after the parts' solids, only for an
    /// occurrence that is placed; one the limits do not pay for leaves its occurrence placed
    /// as its part, and the feature's item says why.
    #[test]
    fn a_changed_solid_the_limits_do_not_pay_for_leaves_the_part() {
        use crate::assembly_features::{Changed, Feature, Group, Kind};
        /// A folder that holds an assembly file far too large to read again.
        struct Huge;
        impl Folder for Huge {
            fn resolve(&self, path: &[String]) -> Option<finder::Path> {
                Some(path.to_vec())
            }
            fn named(&self, _name: &str) -> Option<Vec<finder::Path>> {
                None
            }
            fn read(&self, _path: &[String]) -> Option<Vec<u8>> {
                panic!("not to be read")
            }
            fn size(&self, _path: &[String]) -> Option<u64> {
                Some(400_000_000_000)
            }
        }
        let o = |id: u32, name: &str, target: Target| PlanOcc {
            id,
            ..occ(name, target, Placement::IDENTITY)
        };
        let mut plan = Plan {
            assemblies: vec![AsmDef {
                name: "top".into(),
                file: "top.iam".into(),
                occurrences: Ok(vec![
                    o(1, "bar:1", Target::Part(0)),
                    o(2, "gone:1", Target::Part(1)),
                ]),
            }],
            parts: vec![
                part("bar"),
                PartDef::unread("gone".into(), "gone.ipt".into()),
            ],
            features: vec![Some(Ok(Features {
                features: vec![Feature {
                    kind: Kind::Extrusion,
                    group: Group::Assembly,
                    number: 2,
                    renamed: None,
                    flags: 0,
                    participants: vec![vec![1], vec![2]],
                    sketches: 0,
                }],
                changed: vec![
                    Changed {
                        path: vec![1],
                        index: 1,
                    },
                    Changed {
                        path: vec![2],
                        index: 2,
                    },
                ],
                ..Features::default()
            }))],
            changed: vec![
                ChangedSolid {
                    assembly: 0,
                    path: vec![1],
                    body: Err(vec![NOT_READ.into()]),
                    index: 1,
                },
                ChangedSolid {
                    assembly: 0,
                    path: vec![2],
                    body: Err(vec![NOT_READ.into()]),
                    index: 2,
                },
            ],
            ..Plan::default()
        };
        let mut every = |_: usize, _: usize| true;
        let mut reading = Reading {
            limits: Some(budget::Limits::PLUGIN),
            ..Reading::plain(&mut every)
        };
        let mut costs = budget::Assembly::new(&budget::Limits::PLUGIN, 1000, 2, 2);
        read_changed(
            &mut plan,
            &[vec!["top.iam".to_string()]],
            &Huge,
            &mut reading,
            Some(&mut costs),
        );
        let why = plan.changed[0].body.as_ref().unwrap_err()[0].clone();
        assert!(
            why.starts_with(&format!(
                "{CHANGED_OVER_BUDGET}: reading the assembly file top.iam again for them: "
            )),
            "{why}"
        );
        // the occurrence whose part is not placed: not read at all
        assert_eq!(
            plan.changed[1].body.as_ref().unwrap_err(),
            &vec![NOT_READ.to_string()]
        );
        let w = write(&mut plan);
        assert_eq!(w.instances[0].placed_as, None);
        assert_eq!(w.instances[0].changed, Some(0));
        let item = w
            .losses
            .iter()
            .find(|l| l.code == "assembly-feature-not-imported")
            .unwrap();
        assert!(item.message.contains(&format!("(2 occurrences: bar:1, gone:1): the solid the assembly stores for it is not carried over: {why}")), "{}", item.message);
    }
}

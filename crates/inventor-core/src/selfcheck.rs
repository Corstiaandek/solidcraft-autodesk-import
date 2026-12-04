//! The check of a design document against the solid stored in the part, as the plugin runs it
//! in SolidCraft and `autodesk2sc --as-plugin` models it (docs/inventor/MAPPING.md "Checking a rebuild",
//! "The plugin's loop"): the document is opened and measured, a feature SolidCraft cannot
//! build is left out and named, a fillet it refuses is asked another way and kept only when
//! the body after it is proven equal to the file's, a feature that leaves a body SolidCraft
//! cannot measure is found and left out; all of it within a budget, so that what is left
//! undone is said and never costs the user the design.
//!
//! Nothing here runs SolidCraft: the caller gives a [`Host`] (the plugin: the `evaluate`
//! interface; `autodesk2sc`: `solidcraft-cli`).

use serde_json::{json, Value};

use crate::budget::{self, Level};

use crate::document;
use crate::model::{FilletWay, Loss, Part, Step};
use crate::oracle::{self, Measure, Verdict};
use crate::Reference;

/// What opens and measures a design document.
pub trait Host {
    /// Opens `document` (`bytes`: the same as compact JSON) in place of the one before.
    fn open(&mut self, document: &Value, bytes: &[u8]) -> Result<(), String>;
    /// What SolidCraft says of the open design with its timeline rolled to just after the
    /// feature with the id `after` (`None`: to the end): `bodies` as the command
    /// `inspect.measure` gives them (a body it cannot measure has an `error` and no volume)
    /// and `timeline` (`id`, `name`, `error`, `warning`, `ms` of each feature), as
    /// `solidcraft-cli eval` prints both. `Err` when the design cannot be opened or measured.
    fn look(&mut self, after: Option<u64>) -> Result<Value, String>;
    /// The same for a body given as STEP text, opened in place of the design before: the
    /// solid stored in the part (`stored`), or the body the file had after a feature.
    fn solid(&mut self, step: &str, stored: bool) -> Result<Value, String>;
    /// Whether the user gave up; the check then ends with what it has.
    fn cancelled(&mut self) -> bool {
        false
    }
    /// The `timeline` of the open design as [`Host::look`] gives it, without measuring its
    /// bodies where the host can (`assembly_history::in_prefixes`: only the features' times
    /// are wanted).
    fn timeline(&mut self) -> Result<Value, String> {
        self.look(None)
    }
}

/// The most fillets asked of SolidCraft another way in one part.
pub const MAX_WAYS: usize = 8;

/// How much the helps may cost (docs/inventor/MAPPING.md "The budget"). The plugin cannot read its
/// clock or its fuel, so both are estimated from what the host says and from sizes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Budget {
    /// Estimated time in SolidCraft (ms) for everything the check opens, the first look at
    /// the history and the stored solid included ([`Budget::time`]). The helps open nothing
    /// more once the next design would go past it.
    pub ms: f64,
    /// Estimated fuel for the helps alone ([`Budget::design`], [`Budget::staging`], [`Budget::proof`]).
    pub fuel: f64,
    /// The most designs the helps open.
    pub rounds: usize,
}

impl Budget {
    /// The plugin's budget, and so `autodesk2sc --as-plugin`'s: 30 s for SolidCraft's part (its
    /// time limit of 600 s is there for the two measures every import needs, which take
    /// what they take), 500 000 000 of its 100 000 000 000 fuel for the helps
    /// (`budget::HELPS_FUEL`, counted in `budget::plan`).
    pub const PLUGIN: Budget = Budget {
        ms: 30_000.0,
        fuel: budget::HELPS_FUEL,
        rounds: 12,
    };

    /// No helps (`budget::Level::NoHelps`): nothing more is opened than the stored solid
    /// and the history as it is written. A feature SolidCraft refuses is still left out
    /// and named, without a look at the design without it.
    pub const NO_HELPS: Budget = Budget {
        ms: 0.0,
        fuel: 0.0,
        rounds: 0,
    };

    /// No limit: for tests.
    pub const NONE: Budget = Budget {
        ms: f64::INFINITY,
        fuel: f64::INFINITY,
        rounds: usize::MAX,
    };

    /// The time (ms) SolidCraft takes to open and measure a design of `bytes` whose features
    /// took `timeline_ms` to build, estimated: measured on 21 parts, the whole took at most
    /// twice the features' own time plus a second for each megabyte.
    pub fn time(timeline_ms: f64, bytes: usize) -> f64 {
        2.0 * timeline_ms + bytes as f64 / 1000.0
    }

    /// The time (ms) to open and measure a STEP text of `bytes`, before it is done: up to
    /// 3 s for each megabyte were measured.
    pub fn time_of_solid(bytes: usize) -> f64 {
        3.0 * bytes as f64 / 1000.0
    }

    /// The fuel the plugin burns to hand a design of `bytes` to SolidCraft and to read the
    /// answer: 60 for each byte were measured on a design of 6.4 MB, 0.5 to 5 million on
    /// small ones.
    pub fn staging(bytes: usize) -> f64 {
        STAGING_FUEL + STAGING_FUEL_PER_BYTE * bytes as f64
    }

    /// The fuel the plugin burns to write the part as a design of `bytes` and to hand it to
    /// SolidCraft: writing took 170 to 290 for each byte on 15 parts (24 when the design is
    /// mostly the STEP text of a body brought in).
    pub fn design(bytes: usize) -> f64 {
        Budget::staging(bytes) + WRITING_FUEL_PER_BYTE * bytes as f64
    }

    /// The fuel the plugin burns to read the body the file had after a feature out of the
    /// stored history and to write it as STEP, estimated from the STEP text of the final
    /// solid (`bytes`): 370 to 1070 for each of those bytes were measured on 7 parts.
    pub fn proof(bytes: usize) -> f64 {
        PROOF_FUEL_PER_BYTE * bytes as f64
    }
}

/// Fuel for one design opened and looked at, whatever its size (reading the answer).
const STAGING_FUEL: f64 = 3e6;
/// Fuel for each byte of a design handed to SolidCraft.
const STAGING_FUEL_PER_BYTE: f64 = 70.0;
/// Fuel for each byte of a design written from the part.
const WRITING_FUEL_PER_BYTE: f64 = 330.0;
/// Fuel for each byte of the final solid's STEP text when a body of the stored history is
/// read and written.
const PROOF_FUEL_PER_BYTE: f64 = 1500.0;

/// What the helps have cost so far.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spent {
    /// Estimated time in SolidCraft, ms.
    pub ms: f64,
    /// Estimated fuel of the helps.
    pub fuel: f64,
    /// Designs the helps opened.
    pub rounds: usize,
}

/// Why a feature is not in the design although the converter wrote it.
#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// SolidCraft could not build it: its error.
    Refused(String),
    /// SolidCraft built it without an error, but cannot measure the body it leaves: the
    /// body's error.
    Unmeasured(String),
    /// It is built from a sketch or feature that is left out: that one's name.
    Needs(String),
}

/// A sketch or feature left out of the design.
#[derive(Debug, Clone, PartialEq)]
pub struct LeftOut {
    pub name: String,
    pub sketch: bool,
    pub why: Why,
}

/// The loss item for a feature SolidCraft refuses (code `feature-refused`, dropped).
pub fn refused_loss(name: &str, reason: &str) -> Loss {
    Loss {
        severity: "dropped",
        subject: name.to_string(),
        message: format!(
            "feature {name} is left out: SolidCraft could not build it ({})",
            short(reason)
        ),
        code: "feature-refused",
    }
}

/// The loss item for a feature that leaves a body SolidCraft cannot measure (code
/// `feature-refused`, dropped).
pub fn unmeasured_loss(name: &str, reason: &str) -> Loss {
    Loss {
        severity: "dropped",
        subject: name.to_string(),
        message: format!(
            "feature {name} is left out: SolidCraft built it without an error, but cannot measure the body it leaves ({})",
            short(reason)
        ),
        code: "feature-refused",
    }
}

/// The loss item for a sketch SolidCraft refuses (code `sketch-refused`, dropped).
pub fn refused_sketch_loss(name: &str, reason: &str) -> Loss {
    Loss {
        severity: "dropped",
        subject: name.to_string(),
        message: format!(
            "sketch {name} is left out: SolidCraft refused a part of it ({})",
            short(reason)
        ),
        code: "sketch-refused",
    }
}

fn short(reason: &str) -> String {
    reason.chars().take(300).collect()
}

impl LeftOut {
    pub fn loss(&self) -> Loss {
        let name = &self.name;
        match (&self.why, self.sketch) {
            (Why::Refused(reason), true) => refused_sketch_loss(name, reason),
            (Why::Refused(reason), false) => refused_loss(name, reason),
            (Why::Unmeasured(reason), _) => unmeasured_loss(name, reason),
            (Why::Needs(other), sketch) => Loss {
                severity: "dropped",
                subject: name.clone(),
                message: format!(
                    "{} {name} is left out: it is built from {other}, which SolidCraft could not build",
                    if sketch { "sketch" } else { "feature" }
                ),
                code: if sketch { "sketch-refused" } else { "feature-refused" },
            },
        }
    }
}

/// What the comparison with the stored solid gave.
#[derive(Debug, Clone, PartialEq)]
pub enum Compared {
    /// The stored solid cannot be carried over (the reader's reasons; the history was not
    /// opened), or SolidCraft does not read it right ([`oracle::unusable`]).
    NoReference(Vec<String>),
    /// The file holds no solid body ([`oracle::no_solid`]): what the history builds.
    NoSolid(Option<Measure>),
    /// The stored solid, the history, the verdict, its differences and its note.
    Solid {
        want: Measure,
        got: Option<Measure>,
        verdict: Verdict,
        differences: Vec<String>,
        note: Option<String>,
    },
    /// The history or the stored solid could not be measured at all: which, and
    /// SolidCraft's error.
    Failed(String),
    /// Nothing was opened or measured: the part is too large for the check
    /// ([`Checked::level`] says how much was left out).
    Skipped,
}

/// The design the user can be given and what is known of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    /// The part as it is written: fillets asked another way, refused features left out.
    pub part: Part,
    /// Its design document.
    pub document: Value,
    /// The losses of the document's writer and of the helps, to go after the part's own.
    pub losses: Vec<Loss>,
    pub compared: Compared,
    /// The history as it was last measured, and the stored solid as SolidCraft reads it,
    /// when they were.
    pub history: Option<Measure>,
    pub stored: Option<Measure>,
    /// How far the stored solid may be from the true part, mm (`Reference::tolerance`); 0
    /// without one.
    pub tolerance_mm: f64,
    /// How far the stored solid's edges lie off their faces, mm (`oracle::edge_gap`); 0
    /// when it was not compared.
    pub edge_gap_mm: f64,
    /// What was left out because SolidCraft could not build or measure it.
    pub left_out: Vec<LeftOut>,
    /// The fillets asked another way, each proven.
    pub ways: Vec<(String, FilletWay)>,
    /// Features with an error in the design as it was last looked at that are still in
    /// `document` (name, error). Empty unless the design could not be looked at again.
    pub failed: Vec<(String, String)>,
    /// Bodies SolidCraft cannot measure in the design as it was last looked at (name,
    /// error), for which no feature could be blamed.
    pub unmeasured: Vec<(String, String)>,
    /// Whether `document` is the design that was looked at last: false when the budget
    /// ended the helps after features were left out, before the design without them was
    /// opened.
    pub looked_at: bool,
    /// Why the helps stopped before they were through, when they did.
    pub stopped: Option<String>,
    pub spent: Spent,
    /// How much of the import was done ([`planned`]); `Full` unless the part is too large.
    pub level: Level,
}

impl Checked {
    /// The comparison as the rule looks at it ([`oracle::given`]).
    pub fn checked(&self) -> oracle::Checked {
        match &self.compared {
            Compared::NoReference(_) => oracle::Checked::NoReference,
            Compared::NoSolid(got) if oracle::builds_solid(got.as_ref()) => {
                oracle::Checked::SolidWhereNone
            }
            Compared::NoSolid(_) => oracle::Checked::NoSolid,
            Compared::Solid { verdict, .. } => oracle::Checked::Compared(*verdict),
            Compared::Failed(_) | Compared::Skipped => oracle::Checked::Failed,
        }
    }

    /// Every loss: the part's, the writer's and the helps'.
    pub fn all_losses(&self) -> impl Iterator<Item = &Loss> {
        self.part.losses.iter().chain(&self.losses)
    }

    /// Every lost feature ([`oracle::lost_features`]).
    pub fn lost(&self) -> Vec<String> {
        oracle::lost_features(&self.part.features, self.all_losses())
    }

    /// The lost features that stand in the way of the history ([`oracle::lost_that_count`]).
    pub fn lost_that_count(&self) -> Vec<String> {
        oracle::lost_that_count(&self.part.features, self.all_losses())
    }

    /// Which design the user gets ([`oracle::given`]).
    pub fn given(&self) -> oracle::Given {
        match (self.level, &self.compared) {
            (Level::SketchesOnly, _) => return oracle::Given::SketchesOnly,
            (_, Compared::Skipped) => return oracle::Given::ExactBodyUnchecked,
            _ => {}
        }
        oracle::given(
            self.checked(),
            !self.lost_that_count().is_empty(),
            self.part.import_only(),
        )
    }
}

/// The features of a reply's timeline that have an error: id, name, error.
pub fn failed_features(reply: &Value) -> Vec<(u64, String, String)> {
    let timeline = reply.get("timeline").and_then(Value::as_array);
    timeline
        .into_iter()
        .flatten()
        .filter_map(|f| {
            Some((
                f.get("id")?.as_u64()?,
                f.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                f.get("error")?.as_str()?.to_string(),
            ))
        })
        .collect()
}

/// The bodies of a reply that SolidCraft could not measure: name, error.
pub fn unmeasured_bodies(reply: &Value) -> Vec<(String, String)> {
    let bodies = reply.get("bodies").and_then(Value::as_array);
    bodies
        .into_iter()
        .flatten()
        .filter_map(|b| {
            Some((
                b.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                b.get("error")?.as_str()?.to_string(),
            ))
        })
        .collect()
}

/// The time the features of a reply's timeline took, ms.
fn timeline_ms(reply: &Value) -> f64 {
    let timeline = reply.get("timeline").and_then(Value::as_array);
    timeline
        .into_iter()
        .flatten()
        .filter_map(|f| f.get("ms").and_then(Value::as_f64))
        .sum()
}

/// The part's document as it is opened.
struct Written {
    part: Part,
    document: Value,
    losses: Vec<Loss>,
    bytes: Vec<u8>,
}

impl Written {
    fn new(part: Part, name: &str) -> Written {
        let written = document::write(&part, name);
        Written::of(part, written)
    }

    /// `written`: the document of `part`.
    fn of(part: Part, written: document::Document) -> Written {
        let bytes = serde_json::to_vec(&written.json).unwrap_or_default();
        Written {
            part,
            document: written.json,
            losses: written.losses,
            bytes,
        }
    }

    /// The id the document gives the step at `at`.
    fn id(at: usize) -> u64 {
        at as u64 + 1
    }

    /// The step with the document id `id`.
    fn step(&self, id: u64) -> Option<&Step> {
        self.part
            .steps
            .get(usize::try_from(id).ok()?.checked_sub(1)?)
    }
}

/// The run of the helps on one part.
struct Run<'a> {
    name: &'a str,
    host: &'a mut dyn Host,
    /// The body the file had just after the step of the feature with that index
    /// (`inventor_core::body_after`).
    after: &'a mut dyn FnMut(u32) -> Result<Reference, Vec<String>>,
    /// The bytes of the final solid's STEP text, for the fuel a proof costs.
    solid_bytes: usize,
    budget: Budget,
    spent: Spent,
    /// The estimated time of the history's design when it was opened last.
    history_ms: f64,
    stopped: Option<String>,
}

impl Run<'_> {
    /// Whether one more design that should take `ms` in SolidCraft and `fuel` in the plugin
    /// may be opened; if not, `undone` (what is not done for it) and the reason go to
    /// `stopped`.
    fn affords(&mut self, ms: f64, fuel: f64, undone: &str) -> bool {
        let why = if self.host.cancelled() {
            "the import was cancelled"
        } else if self.budget.rounds == 0 {
            "the part is too large for it within the limits SolidCraft sets the plugin"
        } else if self.spent.rounds >= self.budget.rounds {
            "the check had opened as many designs as it may"
        } else if self.spent.ms + ms > self.budget.ms {
            "the time the check may take in SolidCraft was used up"
        } else if self.spent.fuel + fuel > self.budget.fuel {
            "it would have taken more work in the plugin than the check may do"
        } else {
            return true;
        };
        self.stopped
            .get_or_insert_with(|| format!("{undone}: {why}"));
        false
    }

    /// Opens `written` and looks at it rolled to `after`; the cost is booked.
    fn open(&mut self, written: &Written, after: Option<u64>) -> Result<Value, String> {
        self.spent.rounds += 1;
        self.spent.fuel += Budget::design(written.bytes.len());
        self.host.open(&written.document, &written.bytes)?;
        let reply = self.host.look(after);
        // a design that cannot be looked at took its time all the same
        let ms = reply.as_ref().map_or(self.history_ms, |r| {
            Budget::time(timeline_ms(r), written.bytes.len())
        });
        self.spent.ms += ms;
        if reply.is_ok() && after.is_none() {
            self.history_ms = ms;
        }
        reply
    }

    /// The feature whose step leaves the first body SolidCraft cannot measure, among the
    /// features with a document id below `before` (`None`: all), found by rolling the open
    /// design to one feature and to another, halving the range each time: its id and the
    /// body's error. `None` when the bodies are measured at the end of the range, or are
    /// already unmeasurable before its first feature (a body brought in whole).
    fn unmeasured_at(&mut self, written: &Written, before: Option<u64>) -> Option<(u64, String)> {
        let features: Vec<u64> = (0..written.part.steps.len())
            .filter(|&at| !matches!(written.part.steps[at], Step::Sketch(_) | Step::Import(_)))
            .map(Written::id)
            .filter(|&id| before.map_or(true, |b| id < b))
            .collect();
        let mut reason = None;
        // whether the design rolled to just after the feature `id` holds such a body
        let mut bad = |run: &mut Run<'_>, id: u64| {
            // a look at a design that is open already is cheap: a twentieth is booked
            run.spent.ms += run.history_ms / 20.0;
            let found = run
                .host
                .look(Some(id))
                .ok()
                .and_then(|r| unmeasured_bodies(&r).into_iter().next());
            let is = found.is_some();
            if let Some((_, error)) = found {
                reason = Some(error);
            }
            is
        };
        let last = *features.last()?;
        if !bad(self, last) {
            return None;
        }
        // after features[good] the bodies are measured (-1: before the first), after features[at] not
        let (mut good, mut at) = (-1_isize, features.len() as isize - 1);
        while at - good > 1 {
            let middle = (good + at) / 2;
            if bad(self, features[middle as usize]) {
                at = middle;
            } else {
                good = middle;
            }
        }
        let found = features[at as usize];
        // a body brought in whole can be the one: then no feature is to blame
        if good < 0 && found > 1 && bad(self, found - 1) {
            return None;
        }
        Some((found, reason.unwrap_or_default()))
    }

    /// For the fillet step at `at` that SolidCraft refuses as the file has it: another way
    /// to ask for it whose body SolidCraft builds and measures equal to the body the file
    /// had just after the fillet's own step, with the part written that way and the look at
    /// its end. `None` when there is none, when it cannot be proven (no single readable
    /// body of that moment in the file) or when the budget does not reach.
    fn another_way(&mut self, written: &Written, at: usize) -> Option<(FilletWay, Written, Value)> {
        let Step::Fillet(asked) = &written.part.steps[at] else {
            return None;
        };
        let feature = asked.feature?;
        let fillet = asked.name.clone();
        // a mirror or a pattern that repeats the fillet names it: it would repeat one edge only
        let repeated = written.part.steps.iter().any(|s| {
            matches!(s, Step::Mirror(_) | Step::Pattern(_)) && s.needs().contains(&fillet.as_str())
        });
        let mut ways = vec![FilletWay::PickedOnly];
        if asked.edges.len() > 1 && !repeated {
            ways.push(FilletWay::EdgeByEdge);
        }
        // the body the file had after the fillet, as SolidCraft measures it
        let proof = Budget::proof(self.solid_bytes) + Budget::staging(self.solid_bytes);
        let undone = format!("fillet {fillet} was not asked of SolidCraft another way");
        if !self.affords(
            Budget::time_of_solid(self.solid_bytes) + self.history_ms,
            proof + Budget::design(written.bytes.len()),
            &undone,
        ) {
            return None;
        }
        self.spent.fuel += Budget::proof(self.solid_bytes);
        let body = (self.after)(feature).ok()?;
        self.spent.rounds += 1;
        self.spent.fuel += Budget::staging(body.step.len());
        let reply = self.host.solid(&body.step, false);
        self.spent.ms += reply
            .as_ref()
            .map_or(Budget::time_of_solid(body.step.len()), |r| {
                Budget::time(timeline_ms(r), body.step.len())
            });
        let want = Measure::from_reply(&reply.ok()?)
            .filter(|m| oracle::unusable(m, body.solids, body.faces).is_empty())?
            .with_pieces(body.pieces);
        for way in ways {
            // the design asked that way is about as long as the one before
            if !self.affords(
                self.history_ms,
                Budget::design(written.bytes.len()),
                &undone,
            ) {
                return None;
            }
            let Some(part) = written.part.with_fillet_asked(&fillet, way) else {
                continue;
            };
            let other = Written::new(part, self.name);
            // the design up to the last step of the fillet's feature
            let Some(end) = other
                .part
                .steps
                .iter()
                .rposition(|s| matches!(s, Step::Fillet(f) if f.feature == Some(feature)))
            else {
                continue;
            };
            let Ok(cut) = self.open(&other, Some(Written::id(end))) else {
                continue;
            };
            let built = failed_features(&cut)
                .iter()
                .all(|(id, _, _)| *id > Written::id(end));
            // equal, or as equal as a body with approximated faces can be shown to be
            let equal = oracle::verdict(&want, Measure::from_reply(&cut).as_ref(), &body.tolerance)
                .0
                != Verdict::Differs;
            if built && unmeasured_bodies(&cut).is_empty() && equal {
                let reply = self.host.look(None).ok()?;
                self.history_ms = Budget::time(timeline_ms(&reply), other.bytes.len());
                return Some((way, other, reply));
            }
        }
        None
    }
}

/// The part without the steps at `out` and without every step built from one of them or
/// from one left out with them, and what was left out, in the steps' order. `why` gives the
/// reason for each of `out`.
fn without(part: &Part, out: &[(usize, Why)]) -> (Part, Vec<LeftOut>) {
    let mut left: Vec<LeftOut> = Vec::new();
    let mut kept = Vec::new();
    for (at, step) in part.steps.iter().enumerate() {
        let name = step.name();
        let sketch = matches!(step, Step::Sketch(_));
        let why = match out.iter().find(|(o, _)| *o == at) {
            Some((_, why)) => Some(why.clone()),
            None => step
                .needs()
                .into_iter()
                .find(|n| left.iter().any(|l| l.name == *n))
                .map(|n| Why::Needs(n.to_string())),
        };
        match why {
            Some(why) => left.push(LeftOut {
                name: name.to_string(),
                sketch,
                why,
            }),
            None => kept.push(step.clone()),
        }
    }
    let mut part = part.clone();
    part.steps = kept;
    for l in left.iter().filter(|l| !l.sketch) {
        // the feature of that name is no longer carried over
        let note = part
            .features
            .iter_mut()
            .find(|f| f.name == l.name && f.lost.is_none());
        if let Some(note) = note {
            note.lost = Some(match &l.why {
                Why::Refused(reason) => {
                    format!("SolidCraft could not build it ({})", short(reason))
                }
                Why::Unmeasured(reason) => {
                    format!(
                        "SolidCraft cannot measure the body it leaves ({})",
                        short(reason)
                    )
                }
                Why::Needs(other) => {
                    format!("it is built from {other}, which SolidCraft could not build")
                }
            });
        }
    }
    (part, left)
}

/// The history opened and looked at, then helped: see the module's text. `reply` is the
/// first look at `written`.
fn helped(
    run: &mut Run<'_>,
    mut written: Written,
    mut reply: Value,
    checked: &mut Checked,
) -> (Written, Value) {
    let mut asked: Vec<String> = Vec::new();
    let mut probed = false;
    loop {
        let failed = failed_features(&reply);
        let unmeasured = unmeasured_bodies(&reply);
        // The first feature that fails may only be the first to meet a body that an earlier
        // feature left unmeasurable: then that one is to blame (looked for once per part,
        // as in the script route); with no failed feature, the one that leaves such a body
        let first = failed.first().map(|(id, _, _)| *id);
        let culprit = if !unmeasured.is_empty() && (first.is_none() || !probed) {
            probed |= first.is_some();
            run.unmeasured_at(&written, first)
        } else {
            None
        };
        let out: Vec<(usize, Why)> = match (&culprit, failed.is_empty()) {
            (Some((id, error)), _) => vec![(*id as usize - 1, Why::Unmeasured(error.clone()))],
            (None, true) => break,
            (None, false) => failed
                .iter()
                .filter(|(id, _, _)| written.step(*id).is_some())
                .map(|(id, _, error)| (*id as usize - 1, Why::Refused(error.clone())))
                .collect(),
        };
        let Some(&(at, _)) = out.first() else {
            break;
        };
        // a fillet, with nothing left out before it: the body it works on can be the file's
        let name = written.part.steps[at].name().to_string();
        let fillet = matches!(written.part.steps[at], Step::Fillet(_))
            && checked.left_out.is_empty()
            && checked.ways.len() < MAX_WAYS
            && !asked.contains(&name);
        if fillet {
            asked.push(name.clone());
            if let Some((way, other, end)) = run.another_way(&written, at) {
                checked.ways.push((name, way));
                written = other;
                reply = end;
                continue;
            }
        }
        // left out, with what is built from it
        let (part, left) = without(&written.part, &out);
        let other = Written::new(part, run.name);
        checked.left_out.extend(left);
        let undone =
            "the design without the features SolidCraft could not build was not opened again";
        // what is left took its time before, and a feature that fails can take long to fail
        let timeline = reply.get("timeline").and_then(Value::as_array);
        let kept: f64 = timeline
            .into_iter()
            .flatten()
            .filter(|f| {
                other
                    .part
                    .steps
                    .iter()
                    .any(|s| Some(s.name()) == f.get("name").and_then(Value::as_str))
            })
            .filter_map(|f| f.get("ms").and_then(Value::as_f64))
            .sum();
        if !run.affords(
            Budget::time(kept, other.bytes.len()),
            Budget::staging(other.bytes.len()),
            undone,
        ) {
            // written it is, whatever it cost: it is the design without what is known to fail
            written = other;
            checked.looked_at = false;
            break;
        }
        match run.open(&other, None) {
            Ok(again) => {
                written = other;
                reply = again;
            }
            Err(e) => {
                // SolidCraft opened the design with the features and not without them:
                // nothing more is known of it
                run.stopped.get_or_insert(format!("the design without the features SolidCraft could not build could not be measured ({})", short(&e)));
                written = other;
                checked.looked_at = false;
                break;
            }
        }
    }
    (written, reply)
}

/// Whether `got`, the check of a part with its sheet base carried over as a living base, shows
/// that base to be given: the history with it measures equal to the stored solid (exactly or
/// within the tolerance: a design that only comes closer still differs), and is no worse than
/// `base`, the history without it, in the features that stand in the way of the history and
/// the features SolidCraft refused.
fn living_confirmed(got: &Checked, base: &Checked) -> bool {
    let (
        Compared::Solid { verdict: v, .. },
        Compared::Solid { verdict: w, .. },
    ) = (&got.compared, &base.compared)
    else {
        return false;
    };
    let rank = |v: &Verdict| match v {
        Verdict::Exact => 0,
        Verdict::WithinTolerance => 1,
        Verdict::Differs => 2,
    };
    rank(v) < 2
        && rank(v) <= rank(w)
        && got.lost_that_count().len() <= base.lost_that_count().len()
        && got.left_out.len() <= base.left_out.len()
        && got.failed.is_empty()
        && got.unmeasured.is_empty()
}

/// What of `budget` is left after `spent`.
fn budget_left(budget: Budget, spent: Spent) -> Budget {
    Budget {
        ms: (budget.ms - spent.ms).max(0.0),
        fuel: (budget.fuel - spent.fuel).max(0.0),
        rounds: budget.rounds.saturating_sub(spent.rounds),
    }
}

/// As [`check_one`], and a part that has a living sheet base ([`Part::living_sheet`]: the part
/// converted again with its Plate carried over as a base built from its sketch) is checked in
/// that conversion too, after the design as it is written (with the helps). That conversion
/// replaces the first only when its history measures equal to the stored solid
/// ([`living_confirmed`]). Without a check against the stored solid (no reference, skipped,
/// failed) or without the room to open one more design, the part stands as the converter wrote
/// it: the Plate is a lost feature.
///
/// One check has one budget. The living design is opened with the stored solid measured again,
/// and what it costs is booked as a round, in fuel and in time like any other design the check
/// opens. It is not started when the time it is estimated to take (what the design before it
/// took) would use up more than is left, nor when the rounds or the fuel are used up;
/// `stopped` then says so.
pub fn check(
    mut part: Part,
    document: document::Document,
    name: &str,
    reference: &Result<Reference, Vec<String>>,
    host: &mut dyn Host,
    after: &mut dyn FnMut(u32) -> Result<Reference, Vec<String>>,
    budget: Budget,
) -> Checked {
    let Some(living) = part.living_sheet.take() else {
        return check_one(part, document, name, reference, host, after, budget);
    };
    let solid_bytes = reference.as_ref().map_or(0, |r| r.step.len());
    let mut best = check_one(part, document, name, reference, host, after, budget);
    let total = best.spent;
    // only a design compared with the stored solid can show that a living base equals it
    if !matches!(best.compared, Compared::Solid { .. }) {
        return best;
    }
    let base = living.base;
    let variant = living.part;
    let written = document::write(&variant, name);
    let bytes = serde_json::to_vec(&written.json).map_or(0, |b| b.len());
    let fuel = Budget::design(bytes) + Budget::staging(solid_bytes);
    // the next design is estimated to cost as much in SolidCraft as the check has taken so far
    let why = if host.cancelled() {
        Some("the import was cancelled")
    } else if total.rounds >= budget.rounds {
        Some("the check had opened as many designs as it may")
    } else if total.ms + total.ms > budget.ms {
        Some("the time the check may take in SolidCraft would be used up")
    } else if total.fuel + fuel > budget.fuel {
        Some("it would take more work in the plugin than the check may do")
    } else {
        None
    };
    if let Some(why) = why {
        best.stopped
            .get_or_insert_with(|| format!("{base} was not tried as a living sheet base: {why}"));
        return best;
    }
    let left = budget_left(budget, total);
    let got = check_one(variant, written, name, reference, host, after, left);
    let spent = Spent {
        ms: total.ms + got.spent.ms,
        fuel: total.fuel + got.spent.fuel + fuel,
        rounds: total.rounds + got.spent.rounds + 1,
    };
    if living_confirmed(&got, &best) {
        best = got;
    }
    best.spent = spent;
    best
}

/// Checks the history of `part` (`document`: its design document, named `name`) against the
/// solid stored in the file (`reference`: `inventor_core::reference`), with the helps, in `host`.
/// `after` gives the body the file had just after the step of the feature with an index
/// (`inventor_core::body_after`).
fn check_one(
    part: Part,
    document: document::Document,
    name: &str,
    reference: &Result<Reference, Vec<String>>,
    host: &mut dyn Host,
    after: &mut dyn FnMut(u32) -> Result<Reference, Vec<String>>,
    budget: Budget,
) -> Checked {
    let written = Written::of(part, document);
    let mut checked = Checked {
        part: written.part.clone(),
        document: Value::Null,
        losses: Vec::new(),
        compared: Compared::NoReference(Vec::new()),
        history: None,
        stored: None,
        tolerance_mm: reference.as_ref().map_or(0.0, |r| r.tolerance.mm),
        edge_gap_mm: 0.0,
        left_out: Vec::new(),
        ways: Vec::new(),
        failed: Vec::new(),
        unmeasured: Vec::new(),
        looked_at: true,
        stopped: None,
        spent: Spent::default(),
        level: Level::Full,
    };
    let finish = |mut checked: Checked, written: Written, compared: Compared| {
        checked.losses = written.losses;
        checked
            .losses
            .extend(checked.left_out.iter().map(LeftOut::loss));
        checked.part = written.part;
        checked.document = written.document;
        checked.compared = compared;
        checked
    };
    // no reference from the reader ends it, but for a file with no solid body: whether the
    // history builds one is measured
    let stored = match reference {
        Err(reasons) if !oracle::no_solid(reasons) => {
            let compared = Compared::NoReference(reasons.clone());
            return finish(checked, written, compared);
        }
        Err(_) => None,
        Ok(r) => Some(r),
    };
    let mut run = Run {
        name,
        host,
        after,
        solid_bytes: stored.map_or(0, |r| r.step.len()),
        budget,
        spent: Spent::default(),
        history_ms: 0.0,
        stopped: None,
    };
    // The stored solid, then the history as it is written: both whatever they cost. The
    // history is the design that stays open: the helps roll it.
    let want = stored.map(|r| {
        let solid = run.host.solid(&r.step, true);
        run.spent.ms += solid
            .as_ref()
            .map_or(Budget::time_of_solid(r.step.len()), |s| {
                Budget::time(timeline_ms(s), r.step.len())
            });
        match solid {
            Err(e) => Err(format!("the stored solid could not be measured: {e}")),
            Ok(s) => Measure::from_reply(&s)
                .ok_or_else(|| "SolidCraft finds no body in the stored solid".to_string()),
        }
    });
    let first = run
        .host
        .open(&written.document, &written.bytes)
        .and_then(|()| run.host.look(None));
    let reply = match first {
        Ok(reply) => reply,
        Err(error) => {
            let compared = match reference {
                Err(reasons) => Compared::NoReference(vec![
                    reasons.join(", "),
                    format!("the history could not be measured: {error}"),
                ]),
                Ok(_) => Compared::Failed(format!("the history could not be measured: {error}")),
            };
            return finish(checked, written, compared);
        }
    };
    run.history_ms = Budget::time(timeline_ms(&reply), written.bytes.len());
    run.spent.ms += run.history_ms;
    let (written, reply) = helped(&mut run, written, reply, &mut checked);
    checked.spent = run.spent;
    checked.stopped = run.stopped.take();
    checked.failed = failed_features(&reply)
        .into_iter()
        .filter(|(_, name, _)| written.part.steps.iter().any(|s| s.name() == name))
        .map(|(_, name, error)| (name, error))
        .collect();
    checked.unmeasured = unmeasured_bodies(&reply);
    let got = Measure::from_reply(&reply);
    checked.history = got.clone();
    checked.stored = want.as_ref().and_then(|w| w.as_ref().ok().cloned());
    let compared = match (stored, want) {
        (Some(r), Some(Ok(want))) => {
            let why = oracle::unusable(&want, r.solids, r.faces);
            if why.is_empty() {
                let want = want.with_pieces(r.pieces);
                let (verdict, differences) = oracle::verdict(&want, got.as_ref(), &r.tolerance);
                // the tolerance the verdict used: with the gap SolidCraft reports on the stored body
                checked.tolerance_mm = oracle::tolerance_mm(&want, &r.tolerance);
                checked.edge_gap_mm = oracle::edge_gap(&want, &r.tolerance);
                let notes: Vec<String> = oracle::note(&want, got.as_ref(), verdict)
                    .into_iter()
                    .chain(oracle::gap_note(&want, got.as_ref(), &r.tolerance))
                    .collect();
                let note = Some(notes.join("; ")).filter(|n| !n.is_empty());
                Compared::Solid {
                    want,
                    got,
                    verdict,
                    differences,
                    note,
                }
            } else {
                Compared::NoReference(why)
            }
        }
        (Some(_), Some(Err(error))) => Compared::Failed(error),
        _ => Compared::NoSolid(got),
    };
    finish(checked, written, compared)
}

/// As [`check`], done as far as `plan` says (docs/inventor/MAPPING.md "When a part is too large for
/// the plugin"): without the helps, or without opening anything at all. Then the exact body
/// is what the user gets when there is a reference; without one the history as it is
/// written (there is nothing else to give), and with the stored solid left unread
/// (`Level::SketchesOnly`) `document` must be the sketches and parameters only
/// (`document::sketches_only`). The proofs are left out by the caller, before the
/// conversion (`Source::without_proofs`).
pub fn planned(
    plan: &budget::Plan,
    part: Part,
    document: document::Document,
    name: &str,
    reference: &Result<Reference, Vec<String>>,
    host: &mut dyn Host,
    after: &mut dyn FnMut(u32) -> Result<Reference, Vec<String>>,
) -> Checked {
    let mut checked = match plan.level {
        Level::Full | Level::NoProofs => {
            check(part, document, name, reference, host, after, Budget::PLUGIN)
        }
        Level::NoHelps => check(
            part,
            document,
            name,
            reference,
            host,
            after,
            Budget::NO_HELPS,
        ),
        Level::ExactBody | Level::SketchesOnly => {
            let compared = match reference {
                _ if plan.level == Level::SketchesOnly => Compared::Skipped,
                Err(reasons) if oracle::no_solid(reasons) => Compared::NoSolid(None),
                Err(reasons) => Compared::NoReference(reasons.clone()),
                Ok(_) => Compared::Skipped,
            };
            Checked {
                part,
                document: document.json,
                losses: document.losses,
                compared,
                history: None,
                stored: None,
                tolerance_mm: reference.as_ref().map_or(0.0, |r| r.tolerance.mm),
                edge_gap_mm: 0.0,
                left_out: Vec::new(),
                ways: Vec::new(),
                failed: Vec::new(),
                unmeasured: Vec::new(),
                looked_at: false,
                stopped: None,
                spent: Spent::default(),
                level: plan.level,
            }
        }
    };
    checked.level = plan.level;
    checked
}

/// The report item that says how much of the import was left out because the part is too
/// large (code `too-large`), when anything was.
pub fn too_large_loss(plan: &budget::Plan) -> Option<Loss> {
    Some(Loss {
        severity: "degraded",
        subject: "import".into(),
        message: plan.words()?,
        code: "too-large",
    })
}

/// The report item that says the helps stopped early (code `check-stopped`, info), when
/// they did.
pub fn stopped_loss(checked: &Checked) -> Option<Loss> {
    let why = checked.stopped.as_ref()?;
    let message = format!(
        "The check of the rebuilt history did less than it does when it has the time: {why}"
    );
    Some(Loss {
        severity: "info",
        subject: "feature history".into(),
        message,
        code: "check-stopped",
    })
}

/// The facts of a check as JSON, for `NAME.plugin.json` and the plugin's report.
pub fn facts(checked: &Checked) -> Value {
    let named = |list: &[(String, String)]| -> Vec<Value> {
        list.iter()
            .map(|(name, error)| json!({ "name": name, "error": short(error.lines().next().unwrap_or("")) }))
            .collect()
    };
    let left: Vec<Value> = checked
        .left_out
        .iter()
        .map(|l| {
            let (why, text) = match &l.why {
                Why::Refused(e) => ("refused", e),
                Why::Unmeasured(e) => ("unmeasured body", e),
                Why::Needs(n) => ("needs", n),
            };
            json!({ "name": l.name, "why": why, "error": short(text.lines().next().unwrap_or("")) })
        })
        .collect();
    let ways: Vec<Value> = checked
        .ways
        .iter()
        .map(|(name, way)| {
            json!({ "name": name, "way": match way {
                FilletWay::PickedOnly => "picked edges only",
                FilletWay::EdgeByEdge => "one fillet for each edge",
            } })
        })
        .collect();
    json!({
        "left_out": left,
        "fillet_ways": ways,
        "failed_features": named(&checked.failed),
        "unmeasured_bodies": named(&checked.unmeasured),
        "looked_at": checked.looked_at,
        "stopped": checked.stopped,
        "designs_opened": checked.spent.rounds,
        "estimated_ms": checked.spent.ms.round(),
        "estimated_fuel": checked.spent.fuel.round(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Fillet, FilletWay, Part, Step};
    use crate::oracle::Tolerance;

    /// SolidCraft, played: `says` answers a look at the open design (the design, the feature
    /// id it is rolled to), `bodies` the look at a STEP text.
    struct Stub<F: FnMut(&Value, Option<u64>) -> Result<Value, String>> {
        says: F,
        open: Value,
        opened: usize,
    }

    impl<F: FnMut(&Value, Option<u64>) -> Result<Value, String>> Host for Stub<F> {
        fn open(&mut self, document: &Value, bytes: &[u8]) -> Result<(), String> {
            assert_eq!(serde_json::from_slice::<Value>(bytes).unwrap(), *document);
            self.open = document.clone();
            self.opened += 1;
            Ok(())
        }
        fn look(&mut self, after: Option<u64>) -> Result<Value, String> {
            (self.says)(&self.open, after)
        }
        fn solid(&mut self, step: &str, _: bool) -> Result<Value, String> {
            self.open = Value::Null;
            Ok(json!({ "bodies": [body(step.len() as f64)] }))
        }
    }

    /// A body of the volume `v`.
    fn body(v: f64) -> Value {
        json!({ "name": "Body1", "volume_mm3": v, "area_mm2": 6.0 * v, "faces": 6, "closed": true,
                "bbox": { "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, v] }, "center_of_mass": [0.5, 0.5, v / 2.0] })
    }

    /// The stored solid, or the body after a feature: its STEP text is as long as its volume.
    fn stored(volume: usize) -> Reference {
        Reference {
            step: "x".repeat(volume),
            solids: 1,
            faces: 6,
            pieces: 1,
            tolerance: Tolerance::default(),
        }
    }

    /// The features of the design `d` up to the id `after`, as a timeline; `error` gives the
    /// error of a feature.
    fn timeline(
        d: &Value,
        after: Option<u64>,
        error: impl Fn(&Value) -> Option<&'static str>,
    ) -> Vec<Value> {
        let features = d["features"].as_array().unwrap().iter();
        features
            .filter(|f| after.map_or(true, |a| f["id"].as_u64().unwrap() <= a))
            .map(|f| {
                let mut t =
                    json!({ "id": f["id"], "name": f["name"], "type": f["type"], "ms": 10.0 });
                if let Some(e) = error(f) {
                    t["error"] = json!(e);
                }
                t
            })
            .collect()
    }

    fn built(timeline: &[Value], name: &str) -> bool {
        timeline
            .iter()
            .any(|t| t["name"] == name && t.get("error").is_none())
    }

    fn sample(feature: Option<u32>, edges: usize) -> Part {
        let mut part = crate::model::tests::sample();
        for step in &mut part.steps {
            if let Step::Fillet(f) = step {
                f.feature = feature;
                f.edges = (0..edges).map(|i| [i as f64, 0.0, 2.5]).collect();
            }
        }
        part
    }

    fn run<F: FnMut(&Value, Option<u64>) -> Result<Value, String>>(
        part: Part,
        says: F,
        after: Result<usize, Vec<String>>,
        budget: Budget,
    ) -> (Checked, usize) {
        let mut host = Stub {
            says,
            open: Value::Null,
            opened: 0,
        };
        let document = document::write(&part, "plate");
        let mut after = |_: u32| after.clone().map(stored);
        let checked = check(
            part,
            document,
            "plate",
            &Ok(stored(100)),
            &mut host,
            &mut after,
            budget,
        );
        (checked, host.opened)
    }

    /// The plate is 100 mm³ and the fillet takes 4 off; SolidCraft refuses the fillet.
    fn refuses_the_fillet(d: &Value, after: Option<u64>) -> Result<Value, String> {
        let timeline = timeline(d, after, |f| {
            (f["type"] == "fillet").then_some("no edge at the point\nmore")
        });
        Ok(json!({ "bodies": [body(100.0)], "timeline": timeline }))
    }

    /// The check asks for a fillet another way on the part it has; the converter does the
    /// same when it is told the way (`import_with`, the script route). Both must give the
    /// same part, but for the place of the loss in the list.
    #[test]
    fn a_fillet_asked_another_way_is_the_converters() {
        let path = format!(
            "{}/../../tests/fixtures/bar.ipt",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(path).unwrap();
        let part = crate::import(&data, None).unwrap();
        let fillets: Vec<&Fillet> = part
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Fillet(f) => Some(f),
                _ => None,
            })
            .collect();
        assert!(!fillets.is_empty());
        let mut split = 0;
        for fillet in fillets {
            for way in [FilletWay::PickedOnly, FilletWay::EdgeByEdge] {
                let Some(mut here) = part.with_fillet_asked(&fillet.name, way) else {
                    assert!(way == FilletWay::EdgeByEdge && fillet.edges.len() < 2);
                    continue;
                };
                split += usize::from(way == FilletWay::EdgeByEdge);
                let mut there =
                    crate::import_with(&data, None, &[], &[(fillet.name.clone(), way)]).unwrap();
                assert_eq!(here.steps, there.steps, "{} {way:?}", fillet.name);
                let key = |l: &Loss| (l.subject.clone(), l.code, l.message.clone());
                here.losses.sort_by_key(key);
                there.losses.sort_by_key(key);
                assert_eq!(here, there, "{} {way:?}", fillet.name);
            }
        }
        assert!(split > 0, "the fixture has a fillet of more than one edge");
    }

    #[test]
    fn a_refused_feature_is_left_out_and_named() {
        let (checked, opened) = run(
            sample(None, 1),
            refuses_the_fillet,
            Err(vec![]),
            Budget::NONE,
        );
        assert_eq!(opened, 2, "the history, and the history without the fillet");
        assert_eq!(
            checked.left_out,
            [LeftOut {
                name: "Fillet1".into(),
                sketch: false,
                why: Why::Refused("no edge at the point\nmore".into())
            }]
        );
        let features = checked.document["features"].as_array().unwrap();
        assert!(features.iter().all(|f| f["type"] != "fillet"));
        assert!(checked.part.steps.iter().all(|s| s.name() != "Fillet1"));
        let loss = checked.losses.last().unwrap();
        assert_eq!(
            (loss.code, loss.severity, loss.subject.as_str()),
            ("feature-refused", "dropped", "Fillet1")
        );
        assert_eq!(loss.message, "feature Fillet1 is left out: SolidCraft could not build it (no edge at the point\nmore)");
        assert!(checked
            .part
            .features
            .iter()
            .any(|f| f.name == "Fillet1" && f.lost.is_some()));
        // the design that is handed out holds no failed feature, and the lost one is named
        assert!(checked.failed.is_empty() && checked.looked_at && checked.stopped.is_none());
        assert_eq!(checked.lost_that_count(), ["Fillet1"]);
        assert!(matches!(
            &checked.compared,
            Compared::Solid {
                verdict: Verdict::Exact,
                ..
            }
        ));
        assert_eq!(checked.given(), oracle::Given::ExactBodyLost);
        assert_eq!(
            facts(&checked)["left_out"][0],
            json!({ "name": "Fillet1", "why": "refused", "error": "no edge at the point" })
        );
    }

    #[test]
    fn what_is_built_from_a_refused_sketch_goes_with_it() {
        let says = |d: &Value, after: Option<u64>| {
            let timeline = timeline(d, after, |f| match f["type"].as_str() {
                Some("sketch") => Some("invalid value"),
                Some("extrude") => Some("no profile"),
                Some("fillet") => Some("no body"),
                _ => None,
            });
            Ok(json!({ "bodies": [], "timeline": timeline }))
        };
        let (checked, opened) = run(sample(None, 1), says, Err(vec![]), Budget::NONE);
        assert_eq!(opened, 2);
        let left: Vec<(&str, &Why)> = checked
            .left_out
            .iter()
            .map(|l| (l.name.as_str(), &l.why))
            .collect();
        assert_eq!(
            left,
            [
                ("Sketch1", &Why::Refused("invalid value".into())),
                ("Extrusion1", &Why::Refused("no profile".into())),
                ("Fillet1", &Why::Refused("no body".into()))
            ]
        );
        let codes: Vec<&str> = checked.losses.iter().map(|l| l.code).collect();
        assert_eq!(
            codes,
            ["sketch-refused", "feature-refused", "feature-refused"]
        );
        assert!(checked.document["features"].as_array().unwrap().is_empty());
        // without the sketch alone, the extrusion would go too
        let (_, left) = without(&sample(None, 1), &[(0, Why::Refused("x".into()))]);
        assert_eq!(
            left[1],
            LeftOut {
                name: "Extrusion1".into(),
                sketch: false,
                why: Why::Needs("Sketch1".into())
            }
        );
        assert_eq!(left.len(), 2);
    }

    /// SolidCraft refuses the fillet as the file has it and builds it from the picked edges
    /// alone, taking `off` from the plate.
    fn builds_the_picked(off: f64) -> impl FnMut(&Value, Option<u64>) -> Result<Value, String> {
        move |d, after| {
            let timeline = timeline(d, after, |f| {
                (f["type"] == "fillet" && f.get("tangent_chain").is_none())
                    .then_some("the chain cannot be rounded")
            });
            let volume = if built(&timeline, "Fillet1") {
                100.0 - off
            } else {
                100.0
            };
            Ok(json!({ "bodies": [body(volume)], "timeline": timeline }))
        }
    }

    #[test]
    fn a_fillet_asked_another_way_is_kept_when_its_body_is_the_files() {
        // the file's body after the fillet is 96 mm³, and so is the final solid
        let part = sample(Some(7), 2);
        let mut host = Stub {
            says: builds_the_picked(4.0),
            open: Value::Null,
            opened: 0,
        };
        let document = document::write(&part, "plate");
        let mut asked = Vec::new();
        let mut after = |feature: u32| {
            asked.push(feature);
            Ok(stored(96))
        };
        let checked = check(
            part,
            document,
            "plate",
            &Ok(stored(96)),
            &mut host,
            &mut after,
            Budget::NONE,
        );
        assert_eq!(asked, [7]);
        assert_eq!(
            checked.ways,
            [("Fillet1".to_string(), FilletWay::PickedOnly)]
        );
        assert!(checked.left_out.is_empty() && checked.failed.is_empty());
        assert!(matches!(
            &checked.part.steps[2],
            Step::Fillet(Fillet {
                tangent_chain: false,
                ..
            })
        ));
        assert_eq!(
            checked.document["features"][2]["tangent_chain"],
            json!(false)
        );
        assert!(checked
            .part
            .losses
            .iter()
            .any(|l| l.code == "fillet-way" && l.severity == "degraded"));
        assert!(matches!(
            &checked.compared,
            Compared::Solid {
                verdict: Verdict::Exact,
                ..
            }
        ));
        assert_eq!(checked.given(), oracle::Given::HistoryExact);
        assert_eq!(
            host.opened, 2,
            "the history, and the history with the fillet asked the other way"
        );
    }

    #[test]
    fn a_fillet_way_that_is_not_proven_is_not_kept() {
        // SolidCraft builds a fillet from the picked edges, but not the file's: 90, not 96
        let (checked, opened) = run(
            sample(Some(7), 2),
            builds_the_picked(10.0),
            Ok(96),
            Budget::NONE,
        );
        assert!(checked.ways.is_empty());
        assert_eq!(checked.left_out.len(), 1);
        assert_eq!(
            checked.left_out[0].why,
            Why::Refused("the chain cannot be rounded".into())
        );
        // picked only, edge by edge (refused: no tangent_chain key), then without the fillet
        assert_eq!(opened, 4);
        assert!(checked.part.losses.iter().all(|l| l.code != "fillet-way"));
        // nor when the file has no readable body of that moment
        let (checked, opened) = run(
            sample(Some(7), 2),
            builds_the_picked(4.0),
            Err(vec!["no".into()]),
            Budget::NONE,
        );
        assert!(checked.ways.is_empty() && checked.left_out.len() == 1);
        assert_eq!(opened, 2);
        // nor a fillet of which the file's feature is not known
        let (checked, _) = run(
            sample(None, 2),
            builds_the_picked(4.0),
            Ok(96),
            Budget::NONE,
        );
        assert!(checked.ways.is_empty() && checked.left_out.len() == 1);
    }

    #[test]
    fn a_used_up_budget_ends_the_helps_with_a_design() {
        for budget in [
            Budget {
                rounds: 0,
                ..Budget::NONE
            },
            Budget {
                ms: 1.0,
                ..Budget::NONE
            },
            Budget {
                fuel: 1.0,
                ..Budget::NONE
            },
        ] {
            let (checked, opened) = run(sample(Some(7), 2), builds_the_picked(4.0), Ok(96), budget);
            assert_eq!(opened, 1, "the history alone");
            assert!(checked.ways.is_empty());
            // what is known to fail is left out and named all the same, and said not to be looked at
            assert_eq!(checked.left_out.len(), 1);
            assert!(checked.document["features"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f["type"] != "fillet"));
            assert!(checked.failed.is_empty() && !checked.looked_at);
            assert!(checked.losses.iter().any(|l| l.code == "feature-refused"));
            let item = stopped_loss(&checked).unwrap();
            assert_eq!((item.code, item.severity), ("check-stopped", "info"));
            assert!(
                item.message
                    .contains("fillet Fillet1 was not asked of SolidCraft another way"),
                "{}",
                item.message
            );
            assert_eq!(checked.given(), oracle::Given::ExactBodyLost);
        }
        // nothing to help: nothing is said
        let (checked, opened) = run(
            sample(None, 1),
            |d, a| Ok(json!({ "bodies": [body(100.0)], "timeline": timeline(d, a, |_| None) })),
            Err(vec![]),
            Budget {
                rounds: 0,
                ..Budget::NONE
            },
        );
        assert_eq!(
            (opened, checked.stopped.is_none(), checked.given()),
            (1, true, oracle::Given::HistoryExact)
        );
    }

    #[test]
    fn the_feature_that_leaves_an_unmeasurable_body_is_left_out() {
        // no feature fails, but after Extrusion1 the body cannot be measured
        let says = |d: &Value, after: Option<u64>| {
            let timeline = timeline(d, after, |_| None);
            let bodies = if built(&timeline, "Extrusion1") {
                json!([{ "name": "Body1", "error": "the body has no volume" }])
            } else if timeline.iter().any(|t| t["type"] == "fillet") {
                json!([body(100.0)])
            } else {
                json!([])
            };
            Ok(json!({ "bodies": bodies, "timeline": timeline }))
        };
        let (checked, _) = run(sample(None, 1), says, Err(vec![]), Budget::NONE);
        assert_eq!(
            checked.left_out[0],
            LeftOut {
                name: "Extrusion1".into(),
                sketch: false,
                why: Why::Unmeasured("the body has no volume".into())
            }
        );
        assert!(checked.losses.iter().any(|l| l.message.starts_with("feature Extrusion1 is left out: SolidCraft built it without an error, but cannot measure the body it leaves (")));
        assert!(checked.unmeasured.is_empty());
    }

    #[test]
    fn no_reference_and_a_history_that_cannot_be_opened_end_with_the_design() {
        let part = sample(None, 1);
        let mut host = Stub {
            says: |_: &Value, _| Err("no".to_string()),
            open: Value::Null,
            opened: 0,
        };
        let mut after = |_: u32| Err(vec![]);
        let document = || document::write(&part, "plate");
        let blocked = Err(vec!["a face is not read".to_string()]);
        let checked = check(
            part.clone(),
            document(),
            "plate",
            &blocked,
            &mut host,
            &mut after,
            Budget::NONE,
        );
        assert_eq!((host.opened, &checked.document), (0, &document().json));
        assert_eq!(checked.given(), oracle::Given::HistoryNoReference);
        let checked = check(
            part.clone(),
            document(),
            "plate",
            &Ok(stored(100)),
            &mut host,
            &mut after,
            Budget::NONE,
        );
        assert_eq!(
            checked.compared,
            Compared::Failed("the history could not be measured: no".into())
        );
        assert_eq!(checked.document, document().json);
    }

    /// A part whose Plate is a lost feature, with the part converted again with that Plate as a
    /// living base from its sketch (`Part::living_sheet`).
    fn with_a_living_base() -> Part {
        use crate::model::{LivingSheet, SheetBase, SheetRule};
        let mut part = sample(None, 1);
        part.losses.push(Loss {
            severity: "dropped",
            subject: "Base1".into(),
            message: "feature Base1 is not carried over".into(),
            code: "feature-error",
        });
        let mut living = sample(None, 1);
        living.steps.push(Step::SheetRule(SheetRule {
            name: "Sheet 2 mm R2 mm".into(),
            thickness: "2 mm".into(),
            bend_radius: "2 mm".into(),
        }));
        living.steps.push(Step::SheetBase(SheetBase {
            name: "Base1".into(),
            sketch: Some("Sketch1".into()),
            ..Default::default()
        }));
        for (code, message) in [
            ("sheet-base", "Base1 is a living sheet base"),
            ("sheet-k-factor", "no unfold factor"),
        ] {
            living.losses.push(Loss {
                severity: "degraded",
                subject: "Base1".into(),
                message: message.into(),
                code,
            });
        }
        part.living_sheet = Some(Box::new(LivingSheet {
            base: "Base1".into(),
            part: living,
        }));
        part
    }

    /// The history builds `without` mm3 without a living base and `volume` with one (the stored
    /// solid is 100); every feature takes `ms`.
    fn living_builds(
        volume: f64,
        without: f64,
        ms: f64,
    ) -> impl FnMut(&Value, Option<u64>) -> Result<Value, String> {
        move |d, after| {
            let mut timeline = timeline(d, after, |_| None);
            for t in &mut timeline {
                t["ms"] = json!(ms);
            }
            let living = d["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["type"] == "sheet_base");
            let volume = if living { volume } else { without };
            Ok(json!({ "bodies": [body(volume)], "timeline": timeline }))
        }
    }

    fn has_a_living_base(checked: &Checked) -> bool {
        checked
            .part
            .steps
            .iter()
            .any(|s| matches!(s, Step::SheetBase(f) if f.name == "Base1"))
    }

    #[test]
    fn a_living_sheet_base_that_equals_the_solid_is_given() {
        let (checked, opened) = run(
            with_a_living_base(),
            living_builds(100.0, 100.0, 10.0),
            Err(vec![]),
            Budget::NONE,
        );
        assert_eq!(opened, 2, "the history without the base, then the living one");
        assert!(has_a_living_base(&checked));
        let types: Vec<_> = checked.document["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["type"].as_str().unwrap())
            .collect();
        assert!(types.contains(&"sheet_base"));
        let codes: Vec<_> = checked
            .part
            .losses
            .iter()
            .filter(|l| l.subject == "Base1")
            .map(|l| l.code)
            .collect();
        // (the loss that the base is not carried over is the other conversion's)
        assert_eq!(codes, ["sheet-base", "sheet-k-factor"]);
        assert!(matches!(
            &checked.compared,
            Compared::Solid {
                verdict: Verdict::Exact,
                ..
            }
        ));
    }

    #[test]
    fn a_living_sheet_base_that_differs_is_never_given() {
        // the history without the base is the stored solid, with it 130: the history stays
        let (checked, opened) = run(
            with_a_living_base(),
            living_builds(130.0, 100.0, 10.0),
            Err(vec![]),
            Budget::NONE,
        );
        assert_eq!(opened, 2);
        assert!(!has_a_living_base(&checked));
        assert!(checked.part.losses.iter().any(|l| l.code == "feature-error"));
        assert!(matches!(
            &checked.compared,
            Compared::Solid {
                verdict: Verdict::Exact,
                ..
            }
        ));
    }

    /// A living base that comes closer to the stored solid and still differs is not given: the
    /// features after it would stand on a body that is not the file's.
    #[test]
    fn a_living_sheet_base_that_only_comes_closer_is_never_given() {
        let (checked, opened) = run(
            with_a_living_base(),
            living_builds(90.0, 50.0, 10.0),
            Err(vec![]),
            Budget::NONE,
        );
        assert_eq!(opened, 2);
        assert!(!has_a_living_base(&checked));
        assert!(matches!(
            &checked.compared,
            Compared::Solid {
                verdict: Verdict::Differs,
                ..
            }
        ));
    }

    /// Without the stored solid to compare with, a living base is not tried: the part stands
    /// as the converter wrote it.
    #[test]
    fn a_living_sheet_base_is_not_given_without_a_reference() {
        let mut host = Stub {
            says: living_builds(100.0, 100.0, 10.0),
            open: Value::Null,
            opened: 0,
        };
        let part = with_a_living_base();
        let document = document::write(&part, "plate");
        let checked = check(
            part,
            document,
            "plate",
            &Err(vec!["no solid".into()]),
            &mut host,
            &mut |_| Err(Vec::new()),
            Budget::NONE,
        );
        assert!(matches!(checked.compared, Compared::NoReference(_)));
        assert!(!has_a_living_base(&checked));
        assert!(checked.part.losses.iter().any(|l| l.code == "feature-error"));
        assert_eq!(host.opened, 0);
    }

    /// The living design counts as a design the check opens: with no round left it is not
    /// tried, and the stop says so.
    #[test]
    fn the_living_sheet_base_counts_as_a_round() {
        let budget = Budget {
            ms: f64::INFINITY,
            fuel: f64::INFINITY,
            rounds: 0,
        };
        let (checked, opened) = run(
            with_a_living_base(),
            living_builds(100.0, 100.0, 10.0),
            Err(vec![]),
            budget,
        );
        assert_eq!(opened, 1, "the history without the base only");
        assert!(!has_a_living_base(&checked));
        assert!(checked.stopped.as_deref().unwrap().contains("Base1"));
        let budget = Budget { rounds: 1, ..budget };
        let (checked, opened) = run(
            with_a_living_base(),
            living_builds(100.0, 100.0, 10.0),
            Err(vec![]),
            budget,
        );
        assert_eq!(opened, 2);
        assert_eq!(checked.spent.rounds, 1);
        assert!(has_a_living_base(&checked));
    }

    /// The first design takes over half the time the check may take here (each feature takes
    /// 3 s): the living design is started only where the time left holds one more, so a check
    /// never goes past `Budget::PLUGIN`.
    #[test]
    fn a_check_with_a_living_base_stays_within_the_time_it_may_take() {
        let (checked, opened) = run(
            with_a_living_base(),
            living_builds(100.0, 100.0, 3000.0),
            Err(vec![]),
            Budget::PLUGIN,
        );
        assert_eq!(opened, 1, "a second design would have gone past the time the check may take");
        assert!(checked.spent.ms <= Budget::PLUGIN.ms, "{}", checked.spent.ms);
        assert!(!has_a_living_base(&checked));
        assert!(checked.stopped.is_some());
        // the same check with room for both opens both
        let (checked, opened) = run(
            with_a_living_base(),
            living_builds(100.0, 100.0, 3000.0),
            Err(vec![]),
            Budget::NONE,
        );
        assert_eq!(opened, 2);
        assert!(has_a_living_base(&checked));
    }
}

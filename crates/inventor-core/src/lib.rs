//! Reads Autodesk Inventor part files (`.ipt`) from memory and writes what SolidCraft needs to
//! rebuild the part's feature history: a command script or a design document.
//!
//! The steps: compound file ([`cfb`]) → release and layout table ([`layouts`], the only place
//! with release-dependent numbers) → segments and raw nodes ([`container`]) → decoded nodes
//! ([`nodes`]) → the neutral model ([`model`], built by the converter) → a writer ([`script`]
//! or [`document`]). Nothing here touches files or processes.

pub mod appearance;
pub mod assembly;
pub mod assembly_check;
pub mod assembly_constraints;
pub mod assembly_design;
pub mod assembly_features;
pub mod assembly_history;
pub mod assembly_import;
pub mod assembly_joints;
pub mod blend;
pub mod brep;
pub mod budget;
pub mod cfb;
pub mod constraints;
pub mod container;
mod convert;
pub mod document;
pub mod drill;
pub mod finder;
pub mod formula;
pub mod iprops;
pub mod layouts;
pub mod model;
pub mod nodes;
pub mod occurrences;
pub mod oracle;
pub mod pick;
pub mod regions;
pub mod script;
pub mod selfcheck;
pub mod sketch3d;
pub mod status_colors;

pub use autodesk_core::{curve, geom, helix, step, winding};

use std::cell::OnceCell;

use serde_json::{json, Value};

/// The system this crate reads.
pub const SYSTEM: autodesk_core::System = autodesk_core::System::Inventor;

pub const DESIGN_SEGMENT: &str = "PmDCSegment";
pub const SOLID_SEGMENT: &str = "PmBRepSegment";
/// Why a part has no stored solid when its solid segment is larger than the memory allows
/// ([`Source::of`]).
pub const SOLID_TOO_LARGE: &str =
    "the solid stored in the part is larger than the memory an import may use";

/// The file is not what this crate can read.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Format(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Format(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

/// Decodes the part in `data` and converts it to the neutral model. `year` overrides the
/// release the layout is chosen for.
pub fn import(data: &[u8], year: Option<u32>) -> Result<model::Part, Error> {
    import_avoiding(data, year, &[])
}

/// As [`import`], after SolidCraft refused to project the body edges at `avoid` (sketch name,
/// the point given for the edge) when an earlier result was rebuilt: those projections are
/// made another way (docs/inventor/MAPPING.md "What SolidCraft refuses").
pub fn import_avoiding(
    data: &[u8],
    year: Option<u32>,
    avoid: &[(String, geom::V3)],
) -> Result<model::Part, Error> {
    import_with(data, year, avoid, &[])
}

/// As [`import_avoiding`], with the fillets named in `fillets` (by the name of their command)
/// asked of SolidCraft another way, after it refused them as the file has them
/// (docs/inventor/MAPPING.md "A fillet SolidCraft refuses, asked for another way").
pub fn import_with(
    data: &[u8],
    year: Option<u32>,
    avoid: &[(String, geom::V3)],
    fillets: &[(String, model::FilletWay)],
) -> Result<model::Part, Error> {
    Source::open(data, year)?.import_with(avoid, fillets)
}

/// A part file opened once for everything that is asked of it: the conversion, the stored
/// solid as STEP and the bodies of its history. The solid segment is unpacked and split
/// into nodes once, the solid node into its records once ([`brep::Parsed`]) and the final
/// solid is read once, whoever asks. (Asked one by one of the file's bytes, a large part
/// was unpacked four times and its solid read twice: most of what an import cost.)
pub struct Source {
    file: container::PartFile,
    /// The nodes of the solid segment (`None`: the part has no such segment), or why they
    /// cannot be read.
    stored: Result<Option<Vec<container::RawNode>>, Error>,
    /// The bounding box of the stored vertices ([`oracle::bounding_box`]).
    file_bbox: Option<[geom::V3; 2]>,
    solid_left_out: bool,
    /// Whether lost features are looked up in the stored solid's history; if not, why.
    proofs: bool,
    no_proofs: String,
    parsed: OnceCell<Result<brep::Parsed, brep::Blocked>>,
    solid: OnceCell<Result<brep::Solid, brep::Blocked>>,
    /// The file properties (iProperties) and what the user chose for them.
    properties: iprops::Properties,
    properties_options: iprops::Options,
    /// The active appearance the property sets name ([`appearance::active`]).
    active_appearance: Option<appearance::Active>,
}

impl Source {
    /// Opens the part held in `data`; nothing of `data` is kept. `year` overrides the
    /// release the layout is chosen for.
    pub fn open(data: &[u8], year: Option<u32>) -> Result<Source, Error> {
        Ok(Source::of(
            container::PartFile::open(data, year)?,
            usize::MAX,
        ))
    }

    /// As [`Source::open`], of a file that is opened already. A solid segment that unpacks
    /// to more than `solid_limit` bytes is left alone: the part then has no stored solid
    /// that can be read ([`Source::solid_left_out`]).
    pub fn of(mut file: container::PartFile, solid_limit: usize) -> Source {
        let property_streams = file.take_property_streams();
        let active_appearance = appearance::active(&property_streams);
        let properties = iprops::Properties::of(&property_streams);
        drop(property_streams);
        let mut solid_left_out = false;
        let mut file_bbox = None;
        let stored = match file.inflated_within(SOLID_SEGMENT, solid_limit) {
            Ok(container::Unpacked::Data(brep)) => {
                // within an assembly's limits its memory counts with the grids' (no effect on a part alone)
                budget::hold_solid(brep.len());
                file_bbox = oracle::bounding_box(&brep);
                file.segment_of(SOLID_SEGMENT, brep)
            }
            Ok(container::Unpacked::None) => Ok(None),
            Ok(container::Unpacked::TooLarge) => {
                solid_left_out = true;
                Err(Error::Format(SOLID_TOO_LARGE.into()))
            }
            Err(e) => Err(e),
        };
        Source {
            file,
            stored,
            file_bbox,
            solid_left_out,
            proofs: true,
            no_proofs: String::new(),
            parsed: OnceCell::new(),
            solid: OnceCell::new(),
            properties,
            properties_options: iprops::Options::default(),
            active_appearance,
        }
    }

    /// The part's Inventor appearance with the colour the file defines for it, or why it
    /// is not known (docs/inventor/MAPPING.md "Appearance").
    pub fn appearance(&self) -> appearance::Found {
        let nodes = self.file.segment(appearance::SEGMENT);
        appearance::read(
            nodes.as_ref().map(Option::as_deref).map_err(Error::to_string),
            self.file.release.year,
            self.active_appearance.as_ref(),
        )
    }

    /// What the design gets of the file properties from now on (the default:
    /// [`iprops::Mode::Mapped`] with the default mapping).
    pub fn set_properties(&mut self, options: iprops::Options) {
        self.properties_options = options;
    }

    /// Whether the solid segment was left alone because it is larger than the limit given
    /// to [`Source::of`].
    pub fn solid_left_out(&self) -> bool {
        self.solid_left_out
    }

    /// From now on a lost feature is not looked up in the history kept with the stored
    /// solid ([`brep::effects_on_solids`]): what it did to the solid is then not known
    /// (`why`), which counts as a change.
    pub fn without_proofs(&mut self, why: &str) {
        self.proofs = false;
        self.no_proofs = why.to_string();
    }

    /// What the work on the part grows with ([`budget::Sizes`]).
    pub fn sizes(&self, file_bytes: usize) -> budget::Sizes {
        budget::Sizes {
            file: file_bytes,
            solid: self.solid_node().map_or(0, |n| n.data.len()),
        }
    }

    /// The nodes of the solid segment; none when the part has none or it cannot be read.
    fn stored(&self) -> &[container::RawNode] {
        match &self.stored {
            Ok(Some(nodes)) => nodes,
            _ => &[],
        }
    }

    /// The node that holds the solid.
    fn solid_node(&self) -> Option<&container::RawNode> {
        self.stored().iter().find(|n| n.type_id == brep::SOLID_NODE)
    }

    /// The solid node `node` ([`Source::solid_node`]) split into its records.
    fn parsed(&self, node: &container::RawNode) -> Result<&brep::Parsed, &brep::Blocked> {
        self.parsed
            .get_or_init(|| brep::Parsed::of(&node.data))
            .as_ref()
    }

    /// The final bodies stored in the part, or why they cannot be carried over.
    pub fn stored_solid(&self) -> Result<&brep::Solid, &brep::Blocked> {
        let blocked = |reason: String| brep::Blocked {
            reasons: vec![reason],
        };
        let read = || {
            let nodes = match &self.stored {
                Err(e) => return Err(blocked(e.to_string())),
                Ok(None) => return Err(blocked(format!("no {SOLID_SEGMENT} in the file"))),
                Ok(Some(nodes)) => nodes,
            };
            let node = self
                .solid_node()
                .ok_or_else(|| blocked(format!("no solid node in {SOLID_SEGMENT}")))?;
            let descriptors = nodes
                .iter()
                .filter(|n| n.type_id == brep::BODY_NODE)
                .map(|n| n.data.as_slice());
            let ids = brep::solid_ids(descriptors)?;
            brep::read_in(
                self.parsed(node).map_err(brep::Blocked::clone)?,
                &node.data,
                &ids,
            )
        };
        self.solid.get_or_init(read).as_ref()
    }

    /// Lets go of the solid segment unread, as [`Source::of`] does with one that is too
    /// large: the part then has no stored solid that can be read.
    pub fn leave_out_solid(&mut self) {
        self.stored = Err(Error::Format(SOLID_TOO_LARGE.into()));
        self.solid_left_out = true;
        self.parsed.take();
        self.solid.take();
    }

    /// Lets go of the final solid ([`Source::stored_solid`]) once the conversion and the
    /// reference are made: it is read again if it is asked for again.
    pub fn forget_solid(&mut self) {
        self.solid.take();
    }

    /// The part's component properties as [`Source::import`] gives them
    /// (`model::Part::component`), without converting the part, and what is said of them.
    pub fn component_properties(&self) -> (serde_json::Map<String, Value>, Vec<model::Loss>) {
        let (_, component, said) = iprops::metadata(&self.properties, &self.properties_options);
        (component, said)
    }

    /// Decodes the part and converts it to the neutral model.
    pub fn import(&self) -> Result<model::Part, Error> {
        self.import_with(&[], &[])
    }

    /// As [`Source::import`]; `avoid` and `fillets` as for [`import_with`].
    pub fn import_with(
        &self,
        avoid: &[(String, geom::V3)],
        fillets: &[(String, model::FilletWay)],
    ) -> Result<model::Part, Error> {
        self.import_named(avoid, fillets, "")
    }

    /// As [`Source::import_with`], every parameter named with `prefix` in front (a part
    /// inside an assembly, `document::parameter_prefix`; empty: as the file names them).
    pub fn import_named(
        &self,
        avoid: &[(String, geom::V3)],
        fillets: &[(String, model::FilletWay)],
        prefix: &str,
    ) -> Result<model::Part, Error> {
        let file = &self.file;
        let raw = file
            .segment(DESIGN_SEGMENT)?
            .ok_or_else(|| Error::Format(format!("no {DESIGN_SEGMENT} in the file")))?;
        let nodes = nodes::Model::new(&raw, &file.layout);
        // the final body, when it can be read: its edges tell where projected sketch curves come from
        let solid = self.stored_solid().ok();
        // a body that a feature brings in whole, as it was then (the stored solid's history)
        let stored = self.stored();
        // the solid node and its records, for a question to the stored solid's history
        let history = || -> Result<(&[u8], Result<&brep::Parsed, &brep::Blocked>), &'static str> {
            let node = self.solid_node().ok_or("the file stores no solid")?;
            Ok((&node.data, self.parsed(node)))
        };
        let reasons = |blocked: &brep::Blocked| blocked.reasons.join(", ");
        let made = |index: u32| -> Result<brep::Solid, String> {
            let descriptors = stored
                .iter()
                .filter(|n| n.type_id == brep::BODY_NODE)
                .map(|n| n.data.as_slice());
            let id = brep::solid_id_of(descriptors, index)
                .ok_or("its body is not one of the solid bodies stored in the file")?;
            let (node, parsed) = history()?;
            parsed
                .map_err(brep::Blocked::clone)
                .and_then(|parsed| brep::read_as_made_in(parsed, node, id))
                .map_err(|blocked| {
                    format!(
                        "its body as it came into the part cannot be carried over ({})",
                        blocked.reasons.join(", ")
                    )
                })
        };
        // the bodies as they were just before a shell feature hollowed one
        let before_shell = |index: u32| -> Result<Vec<brep::Solid>, String> {
            let (node, parsed) = history()?;
            brep::read_before_shell(parsed.map_err(reasons)?, node, index)
                .map_err(|blocked| reasons(&blocked))
        };
        // the edges a fillet or chamfer was given, as they were just before it
        let given_edges = |index: u32| -> Result<Vec<brep::GivenEdge>, String> {
            let (node, parsed) = history()?;
            brep::read_given_edges_in(parsed.map_err(reasons)?, node, index)
                .map_err(|blocked| reasons(&blocked))
        };
        // the edges that carried an edge id just before a feature (at the end, without one): the
        // edges a sketch projects
        let edges_then = |index: Option<u32>| -> Result<Vec<brep::IdEdge>, String> {
            let (node, parsed) = history()?;
            brep::read_edges_before_in(parsed.map_err(reasons)?, node, index)
                .map_err(|blocked| reasons(&blocked))
        };
        // the bodies just before and just after a feature's own step
        let around = |index: u32| -> Result<brep::Around, String> {
            let (node, parsed) = history()?;
            brep::read_around(parsed.map_err(reasons)?, node, index)
                .map_err(|blocked| reasons(&blocked))
        };
        let convert = |inert: &std::collections::HashSet<u32>, living: bool| {
            convert::Converter::new(
                &nodes,
                solid,
                &made,
                &before_shell,
                &given_edges,
                &edges_then,
                &around,
                avoid,
                fillets,
                inert,
            )
            .with_parameter_prefix(prefix)
            .with_living_sheet(living)
            .run()
        };
        let converted = |living: bool| {
            let mut out = convert(&Default::default(), living);
            // a split that is carried over although the history kept with the stored solid
            // proves that it left the solid as it was: SolidCraft would refuse it (its tool
            // cuts nothing off), so the part is converted again without it (MAPPING.md "Split")
            let inert = self.solid_effects(&mut out.features, &out.unlisted, &mut out.losses);
            if !inert.is_empty() {
                out = convert(&inert, living);
                self.solid_effects(&mut out.features, &out.unlisted, &mut out.losses);
            }
            out
        };
        // the file properties, after everything the conversion says (MAPPING.md "File properties")
        let (metadata, component, said) =
            iprops::metadata(&self.properties, &self.properties_options);
        let part = |out: convert::Output| {
            let mut losses = out.losses;
            losses.extend(said.iter().cloned());
            model::Part {
                release: file.release.clone(),
                layout: file.layout.status.clone(),
                health: nodes.health(),
                counts: out.counts,
                parameters: out.parameters,
                text_parameters: out.text_parameters,
                steps: out.steps,
                features: out.features,
                losses,
                file_bbox: self.file_bbox,
                bodies: out.bodies,
                metadata: metadata.clone(),
                component: component.clone(),
                // (a part inside an assembly: the assembly's writer gives its component the look)
                appearance: prefix.is_empty().then(|| self.appearance()),
                living_sheet: None,
            }
        };
        let out = converted(false);
        let plate = out.sheet_plate;
        let mut given = part(out);
        // A part with a sheet-metal Plate is converted once more with the Plate as a living
        // base, when it can be one (MAPPING.md "Sheet metal"): the part as the file has it
        // (the Plate a lost feature) stays the conversion, and the check gives the other only
        // when it measures equal to the file's solid.
        if plate {
            let out = converted(true);
            if let Some(base) = out.living_base.clone() {
                given.living_sheet = Some(Box::new(model::LivingSheet {
                    base,
                    part: part(out),
                }));
            }
        }
        Ok(given)
    }

    /// The stored solid as STEP (product name `name`), or why there is no reference.
    pub fn reference(&self, name: &str) -> Result<Reference, Vec<String>> {
        let solid = self
            .stored_solid()
            .map_err(|blocked| blocked.reasons.clone())?;
        Ok(Reference::of(solid, name))
    }

    /// As [`body_after`].
    pub fn body_after(&self, feature: u32, name: &str) -> Result<Reference, Vec<String>> {
        if let Err(e) = &self.stored {
            return Err(vec![e.to_string()]);
        }
        if let Ok(None) = &self.stored {
            return Err(vec![format!("no {SOLID_SEGMENT} in the file")]);
        }
        let node = self
            .solid_node()
            .ok_or_else(|| vec![format!("no solid node in {SOLID_SEGMENT}")])?;
        let parsed = self
            .parsed(node)
            .map_err(|blocked| blocked.reasons.clone())?;
        body_after_in(parsed, &node.data, feature, name)
    }

    /// Every solid body of the part as the file had it just after the step of the feature
    /// with the `index` `feature`, each as STEP of its own (product name `name`), and why
    /// bodies of that moment are missing ([`brep::read_after`]); or why there is nothing to
    /// give: the history kept with the stored solid has no step of the feature, or it cannot
    /// be read. [`Source::body_after`] gives the same body when there is exactly one.
    pub fn bodies_after(
        &self,
        feature: u32,
        name: &str,
    ) -> Result<(Vec<Reference>, Vec<String>), Vec<String>> {
        let nodes = match &self.stored {
            Err(e) => return Err(vec![e.to_string()]),
            Ok(None) => return Err(vec![format!("no {SOLID_SEGMENT} in the file")]),
            Ok(Some(nodes)) => nodes,
        };
        let node = self
            .solid_node()
            .ok_or_else(|| vec![format!("no solid node in {SOLID_SEGMENT}")])?;
        let descriptors = nodes
            .iter()
            .filter(|n| n.type_id == brep::BODY_NODE)
            .map(|n| n.data.as_slice());
        let ids = brep::solid_ids(descriptors).map_err(|blocked| blocked.reasons)?;
        let parsed = self
            .parsed(node)
            .map_err(|blocked| blocked.reasons.clone())?;
        let (solids, left_out) = brep::read_after(parsed, &node.data, feature, &ids)
            .map_err(|blocked| blocked.reasons)?;
        Ok((
            solids
                .iter()
                .map(|solid| Reference::of(solid, name))
                .collect(),
            left_out,
        ))
    }

    /// Notes on every feature that is not carried over what the history kept with the stored
    /// solid says it did to the solids of the part
    /// (`FeatureNote::solid`), and says so in the feature's loss. `unlisted`: the places in
    /// `features` of those whose place in the history is not known. The same is asked of
    /// every split that is carried over; the result is the `index` of each of those that
    /// the history proves to have left the solids as they were.
    fn solid_effects(
        &self,
        features: &mut [model::FeatureNote],
        unlisted: &[usize],
        losses: &mut [model::Loss],
    ) -> std::collections::HashSet<u32> {
        let mut inert = std::collections::HashSet::new();
        let asked = |f: &model::FeatureNote| f.lost.is_some() || f.kind == "split";
        if !features.iter().any(asked) {
            return inert;
        }
        let placed: Vec<brep::Placed> = features
            .iter()
            .enumerate()
            .map(|(place, f)| brep::Placed {
                index: f.index,
                listed: !unlisted.contains(&place),
                wanted: asked(f),
            })
            .collect();
        let descriptors = self
            .stored()
            .iter()
            .filter(|n| n.type_id == brep::BODY_NODE)
            .map(|n| n.data.as_slice());
        let node = self.solid_node();
        let effects = match (node, brep::solid_ids(descriptors)) {
            _ if !self.proofs => {
                let answer = |f: &brep::Placed| {
                    f.wanted
                        .then(|| model::SolidEffect::NotKnown(self.no_proofs.clone()))
                };
                placed.iter().map(answer).collect()
            }
            (Some(node), Ok(ids)) => {
                brep::effects_on_solids_in(self.parsed(node), &node.data, &ids, &placed)
            }
            (found, _) => {
                let why = if found.is_none() {
                    "the file stores no solid"
                } else {
                    "the bodies of the stored solid could not be read"
                };
                let answer =
                    |f: &brep::Placed| f.wanted.then(|| model::SolidEffect::NotKnown(why.into()));
                placed.iter().map(answer).collect()
            }
        };
        // the loss of the k-th lost feature of a name is the k-th of its kind on that name
        let mut told = vec![false; losses.len()];
        for (f, effect) in features.iter_mut().zip(effects) {
            if f.lost.is_none() {
                if let (Some(effect), Some(index)) = (effect, f.index) {
                    if effect.unchanged() {
                        inert.insert(index);
                    }
                }
                continue;
            }
            f.solid = effect;
            let Some(effect) = &f.solid else { continue };
            let own = losses.iter().enumerate().position(|(i, l)| {
                !told[i]
                    && l.severity == "dropped"
                    && l.subject == f.name
                    && matches!(l.code, "feature-kind" | "feature-error")
            });
            if let Some(i) = own {
                told[i] = true;
                losses[i].message.push_str(&format!("; {}", effect.words()));
            }
        }
        inert
    }
}

/// The final bodies stored in the part, or why they cannot be carried over.
pub fn stored_solid(data: &[u8], year: Option<u32>) -> Result<brep::Solid, brep::Blocked> {
    let blocked = |reason: String| brep::Blocked {
        reasons: vec![reason],
    };
    let file = container::PartFile::open(data, year).map_err(|e| blocked(e.to_string()))?;
    solid_of(&file)
}

fn solid_of(file: &container::PartFile) -> Result<brep::Solid, brep::Blocked> {
    let blocked = |reason: String| brep::Blocked {
        reasons: vec![reason],
    };
    let nodes = file
        .segment(SOLID_SEGMENT)
        .map_err(|e| blocked(e.to_string()))?
        .ok_or_else(|| blocked(format!("no {SOLID_SEGMENT} in the file")))?;
    let node = nodes
        .iter()
        .find(|n| n.type_id == brep::SOLID_NODE)
        .ok_or_else(|| blocked(format!("no solid node in {SOLID_SEGMENT}")))?;
    let descriptors = nodes
        .iter()
        .filter(|n| n.type_id == brep::BODY_NODE)
        .map(|n| n.data.as_slice());
    brep::read(&node.data, &brep::solid_ids(descriptors)?)
}

/// The stored solid as STEP, with what was written, for checking SolidCraft's reading of it.
pub struct Reference {
    pub step: String,
    pub solids: usize,
    pub faces: usize,
    /// The separate pieces of the solids ([`brep::Solid::pieces`]): more than `solids` when a
    /// solid's pieces touch only along an edge or at a point. See [`oracle::verdict`].
    pub pieces: usize,
    /// How far the STEP may be from the true part (`tolerance.mm`: the larger of the faces'
    /// fit tolerance and the gaps of tolerant vertices and edges); all 0 when it is exact. See
    /// [`oracle::verdict`].
    pub tolerance: oracle::Tolerance,
}

/// The stored solid as STEP (product name `name`), or why there is no reference.
pub fn reference(data: &[u8], year: Option<u32>, name: &str) -> Result<Reference, Vec<String>> {
    let solid = stored_solid(data, year).map_err(|blocked| blocked.reasons)?;
    Ok(Reference::of(&solid, name))
}

impl Reference {
    /// `solid` as STEP with the product name `name`.
    fn of(solid: &brep::Solid, name: &str) -> Reference {
        Reference {
            step: step::write(solid, name),
            solids: solid.solids.len(),
            faces: solid.solids.iter().map(Vec::len).sum(),
            pieces: solid.pieces(),
            tolerance: oracle::Tolerance::of(solid),
        }
    }
}

/// The body as the file had it just after the step of the feature with the `index` `feature`
/// (`model::Fillet::feature`), as STEP with product name `name`, or why it cannot be given:
/// the history kept with the stored solid has no such step, a body of that moment cannot be
/// carried over, or there was more than one solid body.
pub fn body_after(
    data: &[u8],
    year: Option<u32>,
    feature: u32,
    name: &str,
) -> Result<Reference, Vec<String>> {
    let file = container::PartFile::open(data, year).map_err(|e| vec![e.to_string()])?;
    let nodes = file
        .segment(SOLID_SEGMENT)
        .map_err(|e| vec![e.to_string()])?
        .ok_or_else(|| vec![format!("no {SOLID_SEGMENT} in the file")])?;
    let node = nodes
        .iter()
        .find(|n| n.type_id == brep::SOLID_NODE)
        .ok_or_else(|| vec![format!("no solid node in {SOLID_SEGMENT}")])?;
    let parsed = brep::Parsed::of(&node.data).map_err(|blocked| blocked.reasons)?;
    body_after_in(&parsed, &node.data, feature, name)
}

/// [`body_after`] of the solid node `node`, split into `parsed`.
fn body_after_in(
    parsed: &brep::Parsed,
    node: &[u8],
    feature: u32,
    name: &str,
) -> Result<Reference, Vec<String>> {
    let around = brep::read_around(parsed, node, feature).map_err(|blocked| blocked.reasons)?;
    if !around.left_out.is_empty() {
        return Err(around.left_out);
    }
    let [solid] = around.after.as_slice() else {
        return Err(vec![format!(
            "{} solid bodies after the feature's step",
            around.after.len()
        )]);
    };
    Ok(Reference::of(solid, name))
}

/// The loss items as JSON objects (`severity`, `subject`, `message`, `code`).
pub fn loss_items(losses: &[model::Loss]) -> Vec<Value> {
    losses.iter().map(|l| json!({ "severity": l.severity, "title": l.title(), "subject": l.subject, "message": l.message, "code": l.code })).collect()
}

/// The features that are not carried over, each with the reason and what the history kept
/// with the stored solid says it did to the solids of the part: `solid` (`unchanged`,
/// `changed`, `not known`), `history` (`no step`, `no part solid changed`, `faces divided
/// only`, `changed the solid`, `not known`) and the finding in words.
pub fn not_carried_over(part: &model::Part) -> Vec<Value> {
    let lost = part
        .features
        .iter()
        .filter_map(|f| Some((f, f.lost.as_ref()?)));
    lost.map(|(f, why)| {
        let mut item = json!({ "name": f.name, "reason": why });
        if let Some(effect) = &f.solid {
            item["solid"] = json!(effect.as_str());
            item["history"] = json!(effect.finding());
            item["finding"] = json!(effect.words());
        }
        item
    })
    .collect()
}

/// Release, layout status, decoding health, feature counts, the features that are not carried
/// over ([`not_carried_over`]) and the bounding box of the stored
/// vertices (`bbox_only`: the weak fallback check, see [`oracle`]) as JSON.
/// (`appearance`: the part's Inventor appearance as the file defines it, MAPPING.md
/// "Appearance".)
pub fn summary(part: &model::Part) -> Value {
    let (r, h, c) = (&part.release, &part.health, &part.counts);
    json!({
        "release": { "major": r.major, "year": r.year, "schema": r.schema },
        "layout": part.layout,
        "health": { "nodes": h.nodes, "decoded": h.decoded, "failed": h.failed, "failed_types": h.failed_types, "unnamed_types": h.unnamed_types },
        "features": { "extrude": c.extrude, "revolve": c.revolve, "fillet": c.fillet, "chamfer": c.chamfer, "mirror": c.mirror, "hole": c.hole, "pattern": c.pattern, "import": c.import, "shell": c.shell, "sweep": c.sweep, "loft": c.loft, "split": c.split, "unsupported": c.unsupported },
        "not_carried_over": not_carried_over(part),
        "bbox_only": part.file_bbox,
        // what the file gives; a design document holds it as its component's appearance
        "appearance": part.appearance.as_ref().map(appearance::Found::facts),
    })
}

//! A part's Inventor appearance as the colour of its component (docs/inventor/FORMAT.md "The
//! part's appearance and material", docs/inventor/MAPPING.md "Appearance"). The file names
//! the part's active appearance and holds its definition (a style node of the segment
//! `PmAppSegment`) with its colour; nothing here is guessed from a name.

use serde_json::{json, Map, Value};

use crate::container::{Cursor, RawNode};
use crate::iprops;
use crate::layouts::StyleLayout;
use crate::model::Loss;

/// The segment that holds the styles of a part.
pub const SEGMENT: &str = "PmAppSegment";
/// The node of an appearance (colour style), of a material, and the segment's first node.
pub const STYLE_NODE: &str = "6759d86f";
pub const MATERIAL_NODE: &str = "6759d86e";
pub const ROOT_NODE: &str = "11fbeccd";
/// The property set "_Private Model Information" and its property with the active style.
const PRIVATE_SET: &str = "bb586990-af3e-11d3-95a9-00a0c9b6e37a";
const ACTIVE_STYLE: u32 = 16;

/// What the file says is the part's active appearance (the XML of the private property set).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Active {
    pub name: String,
    /// The id of the appearance in Inventor's library (`MaterialId`), empty when none.
    pub asset: String,
}

/// Which way the appearance's definition was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// The style of the active appearance's name.
    Name,
    /// The style the segment refers to, with the library id of the active appearance (its
    /// name is written in another language than the style's).
    Asset,
    /// The style the segment refers to: releases up to 2010 name no active appearance.
    Reference,
}

/// An appearance as the file defines it.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The appearance's name as Inventor shows it.
    pub name: String,
    /// The diffuse colour.
    pub color: [u8; 3],
    /// 1 = opaque.
    pub opacity: f64,
    /// The image the appearance lays over its colour, when it has one (not carried over).
    pub texture: Option<String>,
    pub by: By,
}

/// The appearance of a part: found, or why not.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Look(Look),
    /// The name the file gives (empty: none) and why its colour is not known.
    Unknown { name: String, why: String },
}

/// One style node.
#[derive(Debug, Clone, PartialEq)]
struct Style {
    name: String,
    asset: String,
    /// Ambient, diffuse, specular, emissive: red, green, blue, alpha, each 0 to 1.
    colors: [[f32; 4]; 4],
    texture: String,
}

fn between<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let from = text.find(&open)? + open.len();
    let to = from + text[from..].find(&close)?;
    Some(&text[from..to])
}

/// A text of the XML without its character references.
fn unescaped(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The active appearance named in the property-set streams of a part (the root streams whose
/// names start with 0x05); none in releases up to 2010.
pub fn active(streams: &[Vec<u8>]) -> Option<Active> {
    let sets = streams.iter().filter_map(|s| iprops::read_stream(s).ok());
    for set in sets.flatten().filter(|s| s.fmtid == PRIVATE_SET) {
        for (id, item) in &set.items {
            let (ACTIVE_STYLE, iprops::Item::Text { text, .. }) = (*id, item) else {
                continue;
            };
            let Some(style) = between(text, "PartActiveColorStyle") else {
                continue;
            };
            let name = unescaped(between(style, "StyleName")?);
            let asset = between(style, "MaterialId").map(unescaped);
            return Some(Active {
                name,
                asset: asset.unwrap_or_default(),
            });
        }
    }
    None
}

fn f32_of(c: &mut Cursor) -> Result<f32, crate::Error> {
    Ok(f32::from_le_bytes(c.take(4)?.try_into().unwrap_or([0; 4])))
}

/// The style in `node`, as release `year` writes it.
fn style(node: &[u8], year: u32) -> Result<Style, String> {
    let layout = StyleLayout::for_year(year);
    let read = || -> Result<Style, crate::Error> {
        let mut c = Cursor::new(node);
        c.skip(layout.name_at)?;
        let name = c.text16()?;
        c.text16()?; // what kind of material it is, in words
        c.skip(2)?;
        c.text16()?; // its key in the style library
        let mut asset = String::new();
        if layout.library_ids {
            c.text16()?;
            asset = c.text16()?;
            c.text16()?;
        }
        c.skip(layout.before_colors)?;
        let mut colors = [[0f32; 4]; 4];
        for color in &mut colors {
            for channel in color.iter_mut() {
                *channel = f32_of(&mut c)?;
            }
            c.skip(layout.after_color)?;
        }
        f32_of(&mut c)?; // shininess
        c.skip(layout.after_color)?;
        let texture = c.text16()?;
        Ok(Style {
            name,
            asset,
            colors,
            texture,
        })
    };
    let style = read().map_err(|e| e.to_string())?;
    let sound = |v: &f32| v.is_finite() && (0.0..=1.0).contains(v);
    if !style.colors.iter().flatten().all(sound) {
        return Err("its colours are not numbers from 0 to 1".into());
    }
    Ok(style)
}

fn look(style: Style, by: By) -> Look {
    let [red, green, blue, alpha] = style.colors[1];
    let byte = |v: f32| (v * 255.0).round() as u8;
    Look {
        name: style.name,
        color: [byte(red), byte(green), byte(blue)],
        opacity: (f64::from(alpha) * 1000.0).round() / 1000.0,
        texture: Some(style.texture).filter(|t| !t.is_empty()),
        by,
    }
}

/// The style the segment's first node refers to as the part's.
fn referenced<'a>(nodes: &'a [RawNode], year: u32) -> Option<&'a RawNode> {
    let root = nodes.first().filter(|n| n.type_id == ROOT_NODE)?;
    let at = StyleLayout::for_year(year).root_style_at;
    let bytes: [u8; 4] = root.data.get(at..at + 4)?.try_into().ok()?;
    let number = u32::from_le_bytes(bytes) & 0x7fff_ffff;
    nodes
        .iter()
        .find(|n| n.number == number && n.type_id == STYLE_NODE)
}

/// The part's appearance from the nodes of its segment [`SEGMENT`] (`None`: the file has
/// none, `Err`: it cannot be read), saved by release `year`, and the appearance its
/// property set names (`active`).
pub fn read(
    nodes: Result<Option<&[RawNode]>, String>,
    year: u32,
    active: Option<&Active>,
) -> Found {
    let named = active.map_or(String::new(), |a| a.name.clone());
    let unknown = |why: String| Found::Unknown {
        name: named.clone(),
        why,
    };
    let nodes = match nodes {
        Ok(Some(nodes)) => nodes,
        Ok(None) => return unknown(format!("the file has no segment {SEGMENT}")),
        Err(e) => return unknown(format!("the segment {SEGMENT} cannot be read ({e})")),
    };
    let mut why = None;
    if let Some(active) = active {
        // the style of that name: one in every part seen that has one
        let mut of_name = nodes.iter().filter(|n| n.type_id == STYLE_NODE).filter_map(
            |n| match style(&n.data, year) {
                Ok(s) => (s.name == active.name).then_some(s),
                Err(e) => {
                    why.get_or_insert(e);
                    None
                }
            },
        );
        if let Some(found) = of_name.next() {
            return Found::Look(look(found, By::Name));
        }
    }
    let Some(node) = referenced(nodes, year) else {
        return unknown(why.map_or_else(
            || "the file holds no definition of it".to_string(),
            |e| format!("a style of the file cannot be read ({e})"),
        ));
    };
    match (style(&node.data, year), active) {
        (Err(e), _) => unknown(format!("the part's style cannot be read ({e})")),
        (Ok(s), None) => Found::Look(look(s, By::Reference)),
        (Ok(s), Some(a)) if !a.asset.is_empty() && a.asset == s.asset => {
            let mut look = look(s, By::Asset);
            look.name = a.name.clone();
            Found::Look(look)
        }
        (Ok(_), Some(_)) => {
            unknown("the file holds no definition of that name or library id".into())
        }
    }
}

impl Look {
    /// `#rrggbb`.
    pub fn hex(&self) -> String {
        let [r, g, b] = self.color;
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// The look as a design document holds it.
    pub fn to_json(&self) -> Value {
        json!({ "color": self.color, "name": self.name, "opacity": self.opacity })
    }
}

impl Found {
    /// What a report holds of it beside its items: `name`, `color`, `opacity`, `texture`,
    /// `found_by`; or `name` and `unknown`.
    pub fn facts(&self) -> Value {
        match self {
            Found::Look(l) => json!({
                "name": l.name, "color": l.hex(), "opacity": l.opacity, "texture": l.texture,
                "found_by": match l.by { By::Name => "name", By::Asset => "library id", By::Reference => "reference" },
            }),
            Found::Unknown { name, why } => json!({ "name": name, "unknown": why }),
        }
    }

    pub fn look(&self) -> Option<&Look> {
        match self {
            Found::Look(l) => Some(l),
            Found::Unknown { .. } => None,
        }
    }
}

/// `looks` written into `document` as the appearances of those components
/// (`appearances.components`, keyed by the component's id; one per component: the first
/// given wins). An appearance already in the document is kept.
pub fn apply(document: &mut Value, looks: &[(u64, &Look)]) {
    if looks.is_empty() {
        return;
    }
    if !document["appearances"].is_object() {
        document["appearances"] = json!({});
    }
    if !document["appearances"]["components"].is_object() {
        document["appearances"]["components"] = Value::Object(Map::new());
    }
    let components = document["appearances"]["components"]
        .as_object_mut()
        .expect("an object, made above");
    for (id, look) in looks {
        components
            .entry(id.to_string())
            .or_insert_with(|| look.to_json());
    }
}

/// The words for one appearance in a report: its name, its colour, and what of it is not
/// carried over.
fn words(look: &Look) -> String {
    let mut out = format!("\"{}\" ({}", look.name, look.hex());
    if look.opacity < 1.0 {
        out.push_str(&format!(", {:.0} % opaque", look.opacity * 100.0));
    }
    out.push(')');
    if let Some(texture) = &look.texture {
        out.push_str(&format!(
            "; its image {texture} is not carried over, the colour is the one stored with it"
        ));
    }
    out
}

/// The report's item for the appearance of a part opened alone: what its component got, or
/// that the colour is not known.
pub fn item(found: &Found, subject: &str) -> Loss {
    match found {
        Found::Look(look) => Loss {
            severity: "info",
            subject: subject.to_string(),
            message: format!(
                "The part's component has the colour of the Inventor appearance {}, read from the file{}. Single faces or bodies with an appearance of their own are not looked at",
                words(look),
                match look.by {
                    By::Name => "",
                    By::Asset => " (found by its library id)",
                    By::Reference => " (the style the file refers to; this release names no active appearance)",
                }
            ),
            code: "appearance",
        },
        Found::Unknown { name, why } => unknown_item(name, why, subject),
    }
}

/// The items of `losses` that say an appearance was set ([`item`], [`items`]) say instead
/// that the colours of the import result take its place (the option `status_colors`).
pub fn replaced_by_status(losses: &mut [Loss]) {
    for l in losses.iter_mut().filter(|l| l.code == "appearance") {
        l.message = format!(
            "Not shown while the option \"Colour by import result\" is on: its colours take the place of the Inventor appearances. Without the option: {}",
            l.message
        );
    }
}

fn unknown_item(name: &str, why: &str, subject: &str) -> Loss {
    Loss {
        severity: "info",
        subject: subject.to_string(),
        message: if name.is_empty() {
            format!("The part's Inventor appearance is not known ({why}): its component keeps SolidCraft's default colour")
        } else {
            format!("The part's Inventor appearance \"{name}\" has no colour that can be read ({why}): its component keeps SolidCraft's default colour")
        },
        code: "appearance-unknown",
    }
}

/// The report's items for the parts of an assembly (`parts`: component name and what its
/// file gives): one that lists the appearances with how many parts have each, and one per
/// reason for the parts whose colour is not known.
pub fn items(parts: &[(&str, &Found)], subject: &str) -> Vec<Loss> {
    let mut applied: Vec<(String, usize)> = Vec::new();
    let mut unknown: Vec<(String, Vec<&str>)> = Vec::new();
    for (part, found) in parts {
        match found {
            Found::Look(look) => {
                let words = words(look);
                match applied.iter_mut().find(|(w, _)| *w == words) {
                    Some((_, n)) => *n += 1,
                    None => applied.push((words, 1)),
                }
            }
            Found::Unknown { name, why } => {
                let words = if name.is_empty() {
                    why.clone()
                } else {
                    format!("\"{name}\": {why}")
                };
                match unknown.iter_mut().find(|(w, _)| *w == words) {
                    Some((_, parts)) => parts.push(part),
                    None => unknown.push((words, vec![part])),
                }
            }
        }
    }
    let mut out = Vec::new();
    if !applied.is_empty() {
        let count: usize = applied.iter().map(|(_, n)| n).sum();
        applied.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let more = applied.len().saturating_sub(MAX_LISTED);
        let mut list: Vec<String> = applied
            .iter()
            .take(MAX_LISTED)
            .map(|(w, n)| format!("{w} × {n}"))
            .collect();
        if more > 0 {
            list.push(format!("and {more} more"));
        }
        out.push(Loss {
            severity: "info",
            subject: subject.to_string(),
            message: format!(
                "{count} parts have the colour of their Inventor appearance, read from each part's file, as the appearance of their component: {}. An appearance given to a part in the assembly only, or to single faces or bodies, is not looked at",
                list.join("; ")
            ),
            code: "appearance",
        });
    }
    for (words, parts) in unknown {
        let more = parts.len().saturating_sub(5);
        let mut names = parts[..parts.len().min(5)].join(", ");
        if more > 0 {
            names.push_str(&format!(", and {more} more"));
        }
        out.push(Loss {
            severity: "info",
            subject: subject.to_string(),
            message: format!(
                "The Inventor appearance of {} parts has no colour that can be read ({words}): their components keep SolidCraft's default colour ({names})",
                parts.len()
            ),
            code: "appearance-unknown",
        });
    }
    out
}

/// How many appearances an assembly's item lists by name.
const MAX_LISTED: usize = 12;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::PartFile;

    fn of(name: &str) -> Found {
        let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        crate::Source::open(&std::fs::read(path).unwrap(), None)
            .unwrap()
            .appearance()
    }

    #[test]
    fn a_parts_appearance_is_the_style_its_property_set_names() {
        // "Vorgabe", 0.75 three times, opaque, no image
        assert_eq!(
            of("verbinder copy.ipt"),
            Found::Look(Look {
                name: "Vorgabe".into(),
                color: [191, 191, 191],
                opacity: 1.0,
                texture: None,
                by: By::Name
            })
        );
        // an appearance with an image: the colour stored with it, and the image named
        let Found::Look(wood) = of("bar.ipt") else {
            panic!()
        };
        assert_eq!(
            (wood.name.as_str(), wood.color, wood.opacity, wood.by),
            ("Cherry - Natural Low Gloss", [255, 173, 105], 1.0, By::Name)
        );
        assert!(wood.texture.is_some_and(|t| !t.is_empty()));
        let Found::Look(nist) = of("nist/INV_nist_ctc_01_asme1_2021.ipt") else {
            panic!()
        };
        assert_eq!((nist.name.as_str(), nist.color), ("Default", [191, 191, 191]));
    }

    /// The nodes of the fixture's segment, its release and its active appearance.
    fn parts(name: &str) -> (Vec<RawNode>, u32, Active) {
        let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let mut file = PartFile::open(&std::fs::read(path).unwrap(), None).unwrap();
        let active = active(&file.take_property_streams()).unwrap();
        (
            file.segment(SEGMENT).unwrap().unwrap(),
            file.release.year,
            active,
        )
    }

    #[test]
    fn a_name_without_a_style_is_found_by_its_library_id_or_not_at_all() {
        let (nodes, year, active) = parts("verbinder copy.ipt");
        assert_eq!(active.name, "Vorgabe");
        // the name in another language, the library id the same: the style the file refers to
        let other = Active {
            name: "Default".into(),
            asset: active.asset.clone(),
        };
        let Found::Look(look) = read(Ok(Some(&nodes)), year, Some(&other)) else {
            panic!()
        };
        assert_eq!(
            (look.name.as_str(), look.color, look.by),
            ("Default", [191, 191, 191], By::Asset)
        );
        // neither: named, not guessed
        let neither = Active {
            name: "Rot".into(),
            asset: "none".into(),
        };
        let found = read(Ok(Some(&nodes)), year, Some(&neither));
        assert_eq!(
            found,
            Found::Unknown {
                name: "Rot".into(),
                why: "the file holds no definition of that name or library id".into()
            }
        );
        assert_eq!(item(&found, "p").code, "appearance-unknown");
        // no active appearance named (releases up to 2010): the style the file refers to
        let Found::Look(look) = read(Ok(Some(&nodes)), year, None) else {
            panic!()
        };
        assert_eq!(look.by, By::Reference);
        // no segment, or one that cannot be read
        assert!(matches!(read(Ok(None), year, Some(&active)), Found::Unknown { name, .. } if name == "Vorgabe"));
        assert!(matches!(read(Err("cut".into()), year, None), Found::Unknown { name, why } if name.is_empty() && why.contains("cut")));
    }

    #[test]
    fn the_look_is_written_once_per_component_and_one_there_stays() {
        let look = Look {
            name: "Glass".into(),
            color: [204, 204, 204],
            opacity: 0.15,
            texture: None,
            by: By::Name,
        };
        let other = Look {
            name: "Red".into(),
            color: [255, 0, 0],
            opacity: 1.0,
            texture: Some("surfaces\\Rust.bmp".into()),
            by: By::Reference,
        };
        let mut d = json!({ "appearances": { "components": { "5": { "color": [1, 2, 3], "name": "mine", "opacity": 1.0 } } } });
        apply(&mut d, &[(4, &look), (4, &other), (5, &other)]);
        assert_eq!(
            d["appearances"]["components"]["4"],
            json!({ "color": [204, 204, 204], "name": "Glass", "opacity": 0.15 })
        );
        assert_eq!(d["appearances"]["components"]["5"]["name"], "mine");
        let mut plain = json!({});
        apply(&mut plain, &[]);
        assert!(plain.get("appearances").is_none());
        // the items: a part alone, and the parts of an assembly
        let told = item(&Found::Look(look.clone()), "p");
        assert_eq!((told.code, told.severity), ("appearance", "info"));
        assert!(told.message.starts_with("The part's component has the colour of the Inventor appearance \"Glass\" (#cccccc, 15 % opaque), read from the file."), "{}", told.message);
        let mut rust = vec![item(&Found::Look(other.clone()), "p")];
        assert_eq!(rust[0].message, "The part's component has the colour of the Inventor appearance \"Red\" (#ff0000); its image surfaces\\Rust.bmp is not carried over, the colour is the one stored with it, read from the file (the style the file refers to; this release names no active appearance). Single faces or bodies with an appearance of their own are not looked at");
        replaced_by_status(&mut rust);
        assert!(rust[0].message.starts_with("Not shown while the option \"Colour by import result\" is on: its colours take the place of the Inventor appearances. Without the option: The part's component has"), "{}", rust[0].message);
        let unknown = Found::Unknown {
            name: String::new(),
            why: "the file has no segment PmAppSegment".into(),
        };
        let (a, b) = (Found::Look(look), Found::Look(other));
        let all = items(&[("a", &a), ("b", &a), ("c", &b), ("d", &unknown)], "top");
        assert_eq!(all.len(), 2);
        assert!(all[0].message.starts_with("3 parts have the colour of their Inventor appearance, read from each part's file, as the appearance of their component: \"Glass\" (#cccccc, 15 % opaque) × 2; \"Red\" (#ff0000); its image"), "{}", all[0].message);
        assert_eq!((all[1].code, all[1].message.as_str()), ("appearance-unknown", "The Inventor appearance of 1 parts has no colour that can be read (the file has no segment PmAppSegment): their components keep SolidCraft's default colour (d)"));
        assert!(items(&[], "top").is_empty());
    }
}

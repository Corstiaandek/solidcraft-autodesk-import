//! Each imported part coloured by how it came in: the import option `status_colors`
//! (docs/inventor/MAPPING.md "Colours by import result"). Off by default. The colour is an appearance
//! of the part's component (`appearances.components`, keyed by the component's id: SolidCraft
//! saves a component's appearance so, WORKING-NOTES), shared by every placement of it.

use serde_json::{json, Map, Value};

use crate::model::Loss;

/// How a part came in, from the best to the worst for a user who wants the history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// The feature history, and it equals the solid stored in the file (exact or within its
    /// tolerance).
    Verified,
    /// The feature history, not compared with the stored solid (none could be carried over,
    /// or the check could not run).
    Unchecked,
    /// The stored solid as an imported body, without the feature history.
    ExactSolid,
    /// The feature history although it does not give the stored solid (kept on request).
    Differs,
}

impl Status {
    pub const ALL: [Status; 4] = [
        Status::Verified,
        Status::Unchecked,
        Status::ExactSolid,
        Status::Differs,
    ];

    /// The colour: the Okabe-Ito palette (told apart with the common colour blindnesses).
    pub fn color(self) -> [u8; 3] {
        match self {
            Status::Verified => [0, 158, 115],
            Status::Unchecked => [240, 228, 66],
            Status::ExactSolid => [230, 159, 0],
            Status::Differs => [213, 94, 0],
        }
    }

    /// The appearance's name, as the app lists it.
    pub fn name(self) -> &'static str {
        match self {
            Status::Verified => "Inventor import: history matches",
            Status::Unchecked => "Inventor import: history not checked",
            Status::ExactSolid => "Inventor import: exact solid, no history",
            Status::Differs => "Inventor import: history differs",
        }
    }

    /// The colour and what it means, for the legend.
    pub fn words(self) -> &'static str {
        match self {
            Status::Verified => "green: feature history that equals the solid stored in the file",
            Status::Unchecked => "yellow: feature history not compared with the stored solid",
            Status::ExactSolid => "orange: the exact stored solid, without the feature history",
            Status::Differs => {
                "red: feature history kept although it differs from the stored solid"
            }
        }
    }
}

/// `looks` written into `document` as the appearances of those components (one per
/// component: the first given wins). An appearance the document holds for such a component
/// (the part's Inventor appearance) is replaced: the option is a view of the import's result.
pub fn apply(document: &mut Value, looks: &[(u64, Status)]) {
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
    for (i, (id, status)) in looks.iter().enumerate() {
        if looks[..i].iter().any(|(before, _)| before == id) {
            continue;
        }
        components.insert(
            id.to_string(),
            json!({ "color": status.color(), "name": status.name(), "opacity": 1.0 }),
        );
    }
}

/// The report's item that gives the legend: the colours in use first (`count`: with how many
/// components have each, for an assembly), then the others.
pub fn item(looks: &[(u64, Status)], subject: &str, count: bool) -> Loss {
    let used: Vec<String> = Status::ALL
        .iter()
        .filter_map(|&s| {
            let n = looks.iter().filter(|(_, l)| *l == s).count();
            (n > 0).then(|| {
                if count {
                    format!("{} ({n})", s.words())
                } else {
                    s.words().to_string()
                }
            })
        })
        .collect();
    let message = if used.is_empty() {
        "The option to colour parts by the import result is on, but no part has a body to colour"
            .to_string()
    } else {
        format!(
            "Coloured by the import result, as the appearance of {}: {}. The colours of the other results: {}. Change or remove them with Appearance like any other",
            if count { "each part's component" } else { "the part's component" },
            used.join("; "),
            Status::ALL.iter().filter(|s| !looks.iter().any(|(_, l)| l == *s)).map(|s| s.words()).collect::<Vec<_>>().join("; ")
        )
    };
    Loss {
        severity: "info",
        subject: subject.to_string(),
        message,
        code: "status-colors",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_gets_its_status_as_its_appearance_in_place_of_the_one_it_has() {
        let mut d = json!({ "components": [{ "id": 4 }, { "id": 5 }], "appearances": { "components": { "5": { "color": [1, 2, 3], "name": "mine", "opacity": 1.0 } } } });
        apply(
            &mut d,
            &[
                (4, Status::Verified),
                (4, Status::Differs),
                (5, Status::ExactSolid),
            ],
        );
        assert_eq!(
            d["appearances"]["components"]["4"],
            json!({ "color": [0, 158, 115], "name": "Inventor import: history matches", "opacity": 1.0 })
        );
        assert_eq!(
            d["appearances"]["components"]["5"]["name"],
            "Inventor import: exact solid, no history"
        );
        let mut plain = json!({ "features": [] });
        apply(&mut plain, &[]);
        assert!(plain.get("appearances").is_none());
    }

    #[test]
    fn the_colours_differ_and_the_legend_names_those_in_use_first() {
        let colors: Vec<[u8; 3]> = Status::ALL.iter().map(|s| s.color()).collect();
        assert!(colors
            .iter()
            .enumerate()
            .all(|(i, c)| !colors[..i].contains(c)));
        let told = item(
            &[
                (1, Status::Verified),
                (2, Status::ExactSolid),
                (3, Status::ExactSolid),
            ],
            "top",
            true,
        );
        assert_eq!((told.code, told.severity), ("status-colors", "info"));
        assert!(told.message.contains("green: feature history that equals the solid stored in the file (1); orange: the exact stored solid, without the feature history (2). The colours of the other results: yellow"), "{}", told.message);
        assert!(item(&[], "p", false).message.contains("no part has a body"));
    }
}

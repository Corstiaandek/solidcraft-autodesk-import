//! What the importers for the Autodesk systems share.
//!
//! Each system is one crate (`inventor-core`, `fusion-core`) that reads its own files; the
//! command line (`autodesk2sc`) and the plugin choose the system by the file's name with
//! [`System::of_file_name`]. Code that more than one system needs moves here from the system
//! that has it, when the second one needs it (docs/DEVELOPMENT.md "Systems").

pub mod brep;
pub mod budget;
pub mod curve;
pub mod design;
pub mod geom;
pub mod helix;
pub mod host_log;
pub mod layouts;
pub mod measure;
pub mod step;
pub mod winding;

/// An Autodesk program whose files are imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Inventor,
    Fusion,
}

impl System {
    pub const ALL: [System; 2] = [System::Inventor, System::Fusion];

    /// The system's name as users know it.
    pub fn name(self) -> &'static str {
        match self {
            System::Inventor => "Inventor",
            System::Fusion => "Fusion",
        }
    }

    /// The extensions of the files the system's importer is for, lower case.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            System::Inventor => &["ipt", "iam"],
            System::Fusion => &["f3d", "f3z"],
        }
    }

    /// Whether the system's files are imported today (Fusion: as exact solids, no history
    /// yet). The plugin's manifest names the extensions of these systems only.
    pub fn imports(self) -> bool {
        match self {
            System::Inventor | System::Fusion => true,
        }
    }

    /// The system the file `name` belongs to by its extension, any case.
    pub fn of_file_name(name: &str) -> Option<System> {
        let (_, extension) = name.rsplit_once('.')?;
        let extension = extension.to_ascii_lowercase();
        System::ALL
            .into_iter()
            .find(|s| s.extensions().contains(&extension.as_str()))
    }
}

/// The extensions the plugin opens: those of every system that imports, in order.
pub fn imported_extensions() -> Vec<&'static str> {
    System::ALL
        .into_iter()
        .filter(|s| s.imports())
        .flat_map(|s| s.extensions().iter().copied())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_belongs_to_the_system_of_its_extension() {
        assert_eq!(System::of_file_name("a.b.IPT"), Some(System::Inventor));
        assert_eq!(System::of_file_name("frame.iam"), Some(System::Inventor));
        assert_eq!(System::of_file_name("printer.f3d"), Some(System::Fusion));
        assert_eq!(System::of_file_name("printer.F3Z"), Some(System::Fusion));
        assert_eq!(System::of_file_name("part.step"), None);
        assert_eq!(System::of_file_name("ipt"), None);
    }

    #[test]
    fn no_extension_belongs_to_two_systems() {
        let mut all: Vec<&str> = System::ALL
            .iter()
            .flat_map(|s| s.extensions())
            .copied()
            .collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
        assert_eq!(imported_extensions(), ["ipt", "iam", "f3d", "f3z"]);
    }
}

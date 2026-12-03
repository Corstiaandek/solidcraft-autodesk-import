//! Everything that depends on the Inventor release that saved a file. A [`Layout`] is picked
//! from the detected year; decoders ask it for sizes and never look at a year.

pub const FIRST_YEAR: u32 = 2013;
pub const LAST_YEAR: u32 = 2024;
/// Releases with parts that rebuild and match their stored solid.
pub const CONFIRMED: [u32; 3] = [2019, 2022, 2024];

// (first year that has the value, value); the last entry whose year <= the file's year applies
const CONTENT_PAD: [(u32, usize); 2] = [(FIRST_YEAR, 0), (2024, 4)]; // "C": extra bytes inside header A
const HEADER_PAD: [(u32, usize); 3] = [(FIRST_YEAR, 0), (2019, 4), (2021, 8)]; // "H": bytes after header A in header B
const NODE_TAIL: [(u32, bool); 2] = [(FIRST_YEAR, false), (2015, true)]; // property tail after each node
                                                                         // what follows the points of an ellipse or spline of a sketch: one list, or a count with two lists when it is 1
const CURVE_COUNTED: [(u32, bool); 2] = [(FIRST_YEAR, false), (2020, true)];
// in a point, line or arc of a 3D sketch: bytes between the reference to the sketch and what follows
const SKETCH3D_EXTRA: [(u32, usize); 2] = [(FIRST_YEAR, 0), (2018, 4)];
/// In a point, line or arc of a 3D sketch, from the end of header B: the entity flags and a
/// u32 before the reference to the sketch.
pub const SKETCH3D_SKETCH_AT: usize = 8;
/// In a 3D sketch `3ae9d8da`, after header AS: a u32 before the list of its entities.
pub const SKETCH3D_LIST_AT: usize = 4;
/// What ends a 3D sketch after its list: 8 bytes and the box of its geometry.
pub const SKETCH3D_TAIL: usize = 56;
/// A formula's number, a reference to a parameter and its operators with two operands and
/// one: 6 bytes, then the reference to the unit; the lengths of the whole nodes.
pub const FORMULA_HEAD: usize = 6;
pub const FORMULA_NUMBER_LEN: usize = 24;
pub const FORMULA_PARAMETER_LEN: usize = 14;
pub const FORMULA_BINARY_LEN: usize = 18;
pub const FORMULA_UNARY_LEN: usize = 14;

pub use autodesk_core::layouts::{solid_coedge_numbered, solid_version_known, SOLID_MM_PER_UNIT};

/// The node that describes a body of the stored solid: where the `index` of its body node in
/// the design segment, its kind byte and the body's identifier lie, and the kind of a solid
/// body of the part. The same in every release seen.
pub const BODY_INDEX_AT: usize = 6;
pub const BODY_KIND_AT: usize = 10;
pub const BODY_ID_AT: usize = 15;
pub const BODY_KIND_SOLID: u8 = 0;
/// The length of that node in the releases 2008 to 2010 (23 bytes from 2011 on), where a u32
/// more lies in front of the `index` (FORMAT.md "The stream of releases 2008 to 2013").
const BODY_NODE_LEN_OLD: usize = 27;
const BODY_NODE_OLD_SHIFT: usize = 4;

/// The `index`, the kind byte and the body's identifier of a node that describes a body of
/// the stored solid, given as its bytes; `None` when the node is too short.
pub fn body_descriptor(node: &[u8]) -> Option<(u32, u8, i32)> {
    let shift = if node.len() == BODY_NODE_LEN_OLD {
        BODY_NODE_OLD_SHIFT
    } else {
        0
    };
    let four =
        |at: usize| -> Option<[u8; 4]> { node.get(at + shift..at + shift + 4)?.try_into().ok() };
    Some((
        u32::from_le_bytes(four(BODY_INDEX_AT)?),
        *node.get(BODY_KIND_AT + shift)?,
        i32::from_le_bytes(four(BODY_ID_AT)?),
    ))
}

fn pick<T: Copy>(table: &[(u32, T)], year: u32) -> T {
    table
        .iter()
        .rev()
        .find(|(first, _)| year >= *first)
        .map_or(table[0].1, |(_, v)| *v)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The year the file says (or the caller asked for).
    pub file_year: u32,
    /// The year whose layout is used: `file_year` clamped to the supported range.
    pub year: u32,
    pub content_pad: usize,
    pub header_pad: usize,
    pub node_tail: bool,
    pub curve_counted: bool,
    pub status: String,
}

impl Layout {
    pub fn for_year(file_year: u32) -> Layout {
        let year = file_year.clamp(FIRST_YEAR, LAST_YEAR);
        let status = if file_year > LAST_YEAR {
            format!("newer than known (read as {LAST_YEAR})")
        } else if file_year < FIRST_YEAR {
            format!("older than supported (read as {FIRST_YEAR})")
        } else if CONFIRMED.contains(&file_year) {
            "verified".to_string()
        } else {
            "untested".to_string()
        };
        Layout {
            file_year,
            year,
            content_pad: pick(&CONTENT_PAD, year),
            header_pad: pick(&HEADER_PAD, year),
            node_tail: pick(&NODE_TAIL, year),
            curve_counted: pick(&CURVE_COUNTED, year),
            status,
        }
    }

    /// Length of header A.
    pub fn head_a(&self) -> usize {
        22 + self.content_pad
    }

    /// Length of header B.
    pub fn head_b(&self) -> usize {
        self.head_a() + self.header_pad
    }

    /// See `SKETCH3D_EXTRA`.
    pub fn sketch3d_extra(&self) -> usize {
        pick(&SKETCH3D_EXTRA, self.year)
    }
}

/// Where an empty list of referenced files stands in an assembly's `UFRxDoc` (FORMAT.md
/// section 8, "Reading it"): after a stamp and a u16 (from 2022), after a 54-byte table
/// (2015 to 2021), after a 22-byte table (up to 2014).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EmptyListAt {
    AfterStamp,
    After54,
    After22,
}

// (first year that has the value, value), as for parts but from the first release seen
const STAMP_MARK: [(u32, u16); 2] = [(0, 0x8000), (2012, 0x4000)];
const OWN_GAP: [(u32, usize); 2] = [(0, 2), (2009, 4)];
const EMPTY_LIST: [(u32, EmptyListAt); 3] = [
    (0, EmptyListAt::After22),
    (2015, EmptyListAt::After54),
    (2022, EmptyListAt::AfterStamp),
];

/// The first release whose blocks after the list of references are decoded (FORMAT.md
/// section 8, "After the list"); release 2007 frames their sections another way.
const BLOCKS_FROM: u32 = 2009;
/// The first release whose occurrence nodes are decoded (FORMAT.md section 8, "Occurrences").
const OCCURRENCES_FROM: u32 = 2011;

/// What follows the name in the head of a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockHead {
    /// u32 0, u8 1, then `extra` bytes: `f` (0 or 1) and zeros. Sections follow when the
    /// block names a reference.
    Short { extra: usize },
    /// u32 0, u32 flags, u32 `k`, u8 `has` (sections follow when 1), 7 zero bytes.
    Flags,
}

/// The end of a block's trailer, after `member`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockEnd {
    /// That many zero bytes; the links stand in every block.
    Zeros(usize),
    /// u16 0, u32, text16, u8 0; the links stand only in a block with sections.
    Named,
}

/// The framing of the other files and the blocks after the list of references.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockLayout {
    /// A zero byte before the count of other files and before the count of blocks.
    pub lead: bool,
    /// Bytes of an other-file entry before its path.
    pub other_head: usize,
    pub head: BlockHead,
    pub end: BlockEnd,
}

/// Flag bits a block's flags word (from 2022) always has, and those it may have.
pub const BLOCK_FLAGS_ALWAYS: u32 = 0x2080_0000;
pub const BLOCK_FLAGS_MAY: u32 = 0x4008_0000;

const BLOCK_LEAD: [(u32, bool); 2] = [(0, false), (2015, true)];
const OTHER_HEAD: [(u32, usize); 2] = [(0, 20), (2016, 24)];
const BLOCK_HEAD: [(u32, BlockHead); 4] = [
    (0, BlockHead::Short { extra: 0 }),
    (2015, BlockHead::Short { extra: 1 }),
    (2017, BlockHead::Short { extra: 2 }),
    (2022, BlockHead::Flags),
];
const BLOCK_END: [(u32, BlockEnd); 3] = [
    (0, BlockEnd::Zeros(2)),
    (2015, BlockEnd::Zeros(3)),
    (2022, BlockEnd::Named),
];

/// The size of a value in a block's sections, by its key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SectionValue {
    Byte,
    Word,
    Text,
    Guid,
}

pub fn section_value(key: u8) -> SectionValue {
    match key {
        0x07 | 0x0D | 0x0F | 0x10 | 0x1D => SectionValue::Byte,
        0x19 => SectionValue::Word,
        0x05 | 0x1E => SectionValue::Text,
        _ => SectionValue::Guid,
    }
}

/// The occurrence nodes of an assembly's segments (FORMAT.md section 8, "Occurrences").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OccurrenceLayout {
    /// "C": extra bytes inside header A.
    pub content_pad: usize,
    /// Where the placement node holds the occurrence id, from its end.
    pub placement_id_back: usize,
    /// Where it holds the occurrence's `index`, from its end (from 2015).
    pub placement_index_back: Option<usize>,
}

/// In a component record, from its end: the reference to the occurrence, to the box, and
/// the occurrence id. The same in every release from 2011.
pub const COMPONENT_OCCURRENCE_BACK: usize = 26;
pub const COMPONENT_BOX_BACK: usize = 22;
pub const COMPONENT_ID_BACK: usize = 16;
/// In the record of a weldment's bead occurrence (`33f69125`, FORMAT.md "The bead occurrence's
/// record"), from its end: the reference to the occurrence and the occurrence id. The same in
/// every release from 2011.
pub const BEAD_RECORD_OCCURRENCE_BACK: usize = 18;
pub const BEAD_RECORD_ID_BACK: usize = 8;
/// What a component record and a browser entry of an occurrence end with after the id:
/// text16 `DCx` or `BRx`, u16 1.
pub const COMPONENT_END: [u8; 12] = [3, 0, 0, 0, b'D', 0, b'C', 0, b'x', 0, 1, 0];
pub const BROWSER_END: [u8; 12] = [3, 0, 0, 0, b'B', 0, b'R', 0, b'x', 0, 1, 0];
/// In a browser entry: the occurrence id from the end, and the bytes that may lie between
/// the entry's class and the id.
pub const BROWSER_ID_BACK: usize = 16;
pub const BROWSER_CLASS_GAPS: [usize; 2] = [7, 11];
/// Zero bytes between the list of a box node and its `set` byte.
pub const BOX_ZEROS: usize = 44;
/// The stored unit of an assembly's lengths: cm.
pub const ASSEMBLY_MM_PER_UNIT: f64 = 10.0;

/// The constraint nodes of an assembly and the geometry they refer to (FORMAT.md section 8,
/// "Constraints and joints").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConstraintLayout {
    /// "C": extra bytes inside header A.
    pub content_pad: usize,
    /// "H": bytes after header A in header B.
    pub header_pad: usize,
    /// The bytes of the number that a geometry copy holds after its context and a proxy in
    /// its head (from 2018).
    pub extra: usize,
    /// The bytes after a constraint node's bits, before what only some node types hold.
    pub end: usize,
}

const CONSTRAINT_EXTRA: [(u32, usize); 2] = [(0, 0), (2018, 4)];
// the byte that ends a constraint node's common fields (3), before an add-in's owner text
const CONSTRAINT_END: [(u32, usize); 2] = [(0, 0), (2013, 1)];

impl ConstraintLayout {
    pub fn for_year(year: u32) -> ConstraintLayout {
        ConstraintLayout {
            content_pad: pick(&CONTENT_PAD, year),
            header_pad: pick(&HEADER_PAD, year),
            extra: pick(&CONSTRAINT_EXTRA, year),
            end: pick(&CONSTRAINT_END, year),
        }
    }
}

/// Where the numbers of a geometry copy start, from the node's end: plane (origin, u, v),
/// line (point, direction), direction, circle (centre, normal, major, radius), cylinder
/// (radius, point, axis). The same in every release from 2011.
pub const COPY_PLANE_BACK: usize = 72;
pub const COPY_LINE_BACK: usize = 49;
pub const COPY_DIRECTION_BACK: usize = 24;
pub const COPY_CIRCLE_BACK: usize = 100;
pub const COPY_CYLINDER_BACK: usize = 128;
/// In a joint's frame `55ce9b23`: where the masks of its matrix stand, from the end of header
/// B, without the number of releases from 2018 (`extra`). The same in every release seen
/// (2015 to 2027).
pub const COPY_FRAME_MATRIX_AT: usize = 12;
/// In a copy of a projected reference (`f076940a`, `76cf355f`, `f076940b`, `ead04921`): where
/// its 16-byte id stands, from the end of header B, without `extra`; the list of its curves
/// follows the id.
pub const COPY_CURVES_ID_AT: usize = 12;
/// The codes of a curve node `8b253ef4`: point, segment, circle or arc, ellipse, spline.
pub const CURVE_POINT: u32 = 5;
pub const CURVE_SEGMENT: u32 = 0x17;
pub const CURVE_CIRCLE: u32 = 0x0b;
pub const CURVE_ELLIPSE: u32 = 0x11;
pub const CURVE_SPLINE: u32 = 0x2a;
/// In a context node: where its two texts start, without "C".
pub const CONTEXT_TEXT_AT: usize = 20;
/// In a label node: where its position stands, without "C"; a list and the name follow.
pub const LABEL_POSITION_AT: usize = 26;

/// The features of an assembly (FORMAT.md section 8, "Features of the assembly"). The first
/// release whose feature items are read (the layouts of the occurrence nodes before it are
/// not decoded either).
pub const FEATURE_ITEMS_FROM: u32 = OCCURRENCES_FROM;
/// In a feature item (`6b19c0d9`, `2ebc1160`, `b8e70bb5`), from the end of header A: where
/// the reference to its holder stands (after a u32 and a reference); its number follows.
pub const FEATURE_ITEM_HOLDER_AT: usize = 8;
/// In a participant's body node `659be14e`, from the end of header A: where its list of one
/// participant stands (after a u32, a reference and two u32); the context follows the list.
pub const PARTICIPANT_BODY_LIST_AT: usize = 16;
/// After that context: a list of kind 6 with one entry (8 bytes of head, 8 of prefix) and
/// a u32, then the reference to the body node.
pub const PARTICIPANT_BODY_REF_AT: usize = 20;
/// In `1f213de0` (a feature applied in an occurrence): where the references to the holder
/// and the context stand.
pub const APPLIED_IN_HOLDER_AT: usize = 10;
/// The origin's planes, axes and point come first among the entries of the browser.
pub const ORIGIN_PLANES: usize = 3;
pub const ORIGIN_AXES: usize = 3;
pub const ORIGIN_POINTS: usize = 1;
/// The header flag of a work plane, axis or point of the assembly that is shown (presumed:
/// set on nearly all the user's, on few of the origin's; FORMAT.md "Features of the
/// assembly"). Its geometry has the layout of a constraint side's copy (`COPY_PLANE_BACK`,
/// `COPY_LINE_BACK`, the point after the context as [`ConstraintLayout`] places it).
pub const WORK_SHOWN: u32 = 0x4000;
/// In a work point of the assembly, from the end of header B: a u32, the context reference
/// and 4 bytes before its three numbers (the 4 more bytes of releases from 2018, `extra`,
/// follow).
pub const WORK_POINT_AT: usize = 12;
/// The header flags that tell a weldment's three folders `26445303` apart.
pub const WELD_FOLDER_MASK: u32 = 0x0380_0000;
pub const WELD_FOLDER_PREPARATIONS: u32 = 0x0080_0000;
pub const WELD_FOLDER_WELDS: u32 = 0x0100_0000;
pub const WELD_FOLDER_MACHINING: u32 = 0x0200_0000;
/// The `index` of the body node that holds a weldment's weld beads (all its fillet and groove
/// welds as one solid, FORMAT.md "Features of the assembly"); the same in every weldment seen
/// (2014 to 2026).
pub const WELD_BEAD_BODY_INDEX: u32 = 1;

/// The release-dependent sizes of the feature nodes of an assembly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeatureItemLayout {
    /// "C": extra bytes inside header A.
    pub content_pad: usize,
}

impl FeatureItemLayout {
    pub fn for_year(year: u32) -> FeatureItemLayout {
        FeatureItemLayout {
            content_pad: pick(&CONTENT_PAD, year),
        }
    }

    /// Length of header A.
    pub fn head_a(&self) -> usize {
        22 + self.content_pad
    }
}

const PLACEMENT_ID_BACK: [(u32, usize); 2] = [(0, 8), (2015, 12)];
const PLACEMENT_INDEX_BACK: [(u32, Option<usize>); 2] = [(0, None), (2015, Some(4))];

/// The release-dependent numbers of an assembly's (or a part's) `UFRxDoc`.
#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyLayout {
    pub year: u32,
    /// The release number N of the file (year − 1996): no stamp names a later one.
    pub major: u32,
    /// The high byte of a stamp's first u16.
    pub stamp_mark: u16,
    /// Bytes between the two guids of the own record.
    pub own_gap: usize,
    pub empty_list: EmptyListAt,
    /// The blocks after the list; none for a release whose framing is not decoded.
    pub blocks: Option<BlockLayout>,
    /// The occurrence nodes; none for a release whose nodes are not decoded.
    pub occurrences: Option<OccurrenceLayout>,
}

impl AssemblyLayout {
    /// The even offsets the first stamp is looked for in (0x2C to 0x3C seen).
    pub const FIRST_STAMP: (usize, usize) = (0x20, 0x80);

    pub fn for_year(year: u32) -> AssemblyLayout {
        AssemblyLayout {
            year,
            major: year.saturating_sub(1996),
            stamp_mark: pick(&STAMP_MARK, year),
            own_gap: pick(&OWN_GAP, year),
            empty_list: pick(&EMPTY_LIST, year),
            blocks: (year >= BLOCKS_FROM).then(|| BlockLayout {
                lead: pick(&BLOCK_LEAD, year),
                other_head: pick(&OTHER_HEAD, year),
                head: pick(&BLOCK_HEAD, year),
                end: pick(&BLOCK_END, year),
            }),
            occurrences: (year >= OCCURRENCES_FROM).then(|| OccurrenceLayout {
                content_pad: pick(&CONTENT_PAD, year),
                placement_id_back: pick(&PLACEMENT_ID_BACK, year),
                placement_index_back: pick(&PLACEMENT_INDEX_BACK, year),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_by_release() {
        let sizes = |y| {
            let l = Layout::for_year(y);
            (l.content_pad, l.header_pad, l.node_tail)
        };
        assert_eq!(sizes(2013), (0, 0, false));
        assert_eq!(sizes(2014), (0, 0, false));
        assert_eq!(sizes(2015), (0, 0, true));
        assert_eq!(sizes(2018), (0, 0, true));
        assert_eq!(sizes(2019), (0, 4, true));
        assert_eq!(sizes(2020), (0, 4, true));
        assert_eq!(sizes(2021), (0, 8, true));
        assert_eq!(sizes(2023), (0, 8, true));
        assert_eq!(sizes(2024), (4, 8, true));
        assert_eq!(Layout::for_year(2024).head_a(), 26);
        assert!(!Layout::for_year(2019).curve_counted && Layout::for_year(2020).curve_counted);
    }

    #[test]
    fn status_and_clamping() {
        assert_eq!(Layout::for_year(2024).status, "verified");
        assert_eq!(Layout::for_year(2023).status, "untested");
        let new = Layout::for_year(2026);
        assert_eq!(
            (new.year, new.status.as_str(), new.content_pad),
            (2024, "newer than known (read as 2024)", 4)
        );
        let old = Layout::for_year(2009);
        assert_eq!(
            (old.year, old.status.as_str(), old.node_tail),
            (2013, "older than supported (read as 2013)", false)
        );
    }

    #[test]
    fn assembly_layout_by_release() {
        let l = |y| {
            let l = AssemblyLayout::for_year(y);
            (l.stamp_mark, l.own_gap, l.empty_list)
        };
        assert_eq!(l(2007), (0x8000, 2, EmptyListAt::After22));
        assert_eq!(l(2011), (0x8000, 4, EmptyListAt::After22));
        assert_eq!(l(2014), (0x4000, 4, EmptyListAt::After22));
        assert_eq!(l(2015), (0x4000, 4, EmptyListAt::After54));
        assert_eq!(l(2022), (0x4000, 4, EmptyListAt::AfterStamp));
        assert_eq!(AssemblyLayout::for_year(2027).major, 31);
    }

    #[test]
    fn block_and_occurrence_layout_by_release() {
        let b = |y| {
            AssemblyLayout::for_year(y)
                .blocks
                .map(|b| (b.lead, b.other_head, b.head, b.end))
        };
        assert_eq!(b(2007), None);
        assert_eq!(
            b(2014),
            Some((false, 20, BlockHead::Short { extra: 0 }, BlockEnd::Zeros(2)))
        );
        assert_eq!(
            b(2015),
            Some((true, 20, BlockHead::Short { extra: 1 }, BlockEnd::Zeros(3)))
        );
        assert_eq!(
            b(2016),
            Some((true, 24, BlockHead::Short { extra: 1 }, BlockEnd::Zeros(3)))
        );
        assert_eq!(
            b(2021),
            Some((true, 24, BlockHead::Short { extra: 2 }, BlockEnd::Zeros(3)))
        );
        assert_eq!(b(2022), Some((true, 24, BlockHead::Flags, BlockEnd::Named)));
        let o = |y| {
            AssemblyLayout::for_year(y)
                .occurrences
                .map(|o| (o.content_pad, o.placement_id_back, o.placement_index_back))
        };
        assert_eq!(o(2009), None);
        assert_eq!(o(2014), Some((0, 8, None)));
        assert_eq!(o(2015), Some((0, 12, Some(4))));
        assert_eq!(o(2026), Some((4, 12, Some(4))));
        assert_eq!(section_value(0x19), SectionValue::Word);
        assert_eq!(section_value(0x2e), SectionValue::Guid);
    }
}

// The styles of a part's segment `PmAppSegment` (FORMAT.md "The part's appearance and
// material"): where a style's name stands, whether the ids of Inventor's library follow its
// texts, the bytes between the texts and the colours, the bytes after each colour and after
// the shininess, and where the segment's first node refers to the part's appearance.
const STYLE_NAME_AT: [(u32, usize); 3] = [(0, 29), (2011, 25), (2020, 27)];
const STYLE_LIBRARY_IDS: [(u32, bool); 2] = [(0, false), (2013, true)];
const STYLE_BEFORE_COLORS: [(u32, usize); 3] = [(0, 4), (2011, 0), (2013, 20)];
const STYLE_AFTER_COLOR: [(u32, usize); 2] = [(0, 4), (2011, 0)];
const STYLE_ROOT_AT: [(u32, usize); 2] = [(0, 14), (2011, 10)];

/// The release-dependent numbers of a style node (`appearance`). Read for the release the
/// file names, 2008 to 2027: not clamped to the releases whose parts are converted.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleLayout {
    pub name_at: usize,
    pub library_ids: bool,
    pub before_colors: usize,
    pub after_color: usize,
    pub root_style_at: usize,
}

impl StyleLayout {
    pub fn for_year(year: u32) -> StyleLayout {
        StyleLayout {
            name_at: pick(&STYLE_NAME_AT, year),
            library_ids: pick(&STYLE_LIBRARY_IDS, year),
            before_colors: pick(&STYLE_BEFORE_COLORS, year),
            after_color: pick(&STYLE_AFTER_COLOR, year),
            root_style_at: pick(&STYLE_ROOT_AT, year),
        }
    }
}

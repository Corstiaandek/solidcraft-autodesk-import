# Inventor format notes

What this project knows about the Inventor part format (`.ipt`), stated as facts about the bytes.
The implementation in `crates/inventor-core` is written from this document and from sample files, and from
nothing else. Everything is little-endian. Lengths are stored in **cm**, angles in **radians**.

Basic encodings used below:

- `u8 u16 u32`, `s16 s32` (signed), `f64` (IEEE double)
- `text8`: u32 byte count, then that many bytes (Latin-1)
- `text16`: u32 character count, then UTF-16LE (2 bytes per character)
- `guid`: 16 bytes in Microsoft layout (first three groups little-endian). Node types are named
  here by the first 8 hex digits of the canonical text form, e.g. `90874d26`.

## 1. Container

An `.ipt` is an OLE2 compound file (unpack with any OLE2 reader; this project calls `7z x`).

| Stream | Content |
|---|---|
| `RSeStorage/RSeDb` or `RSeStorage/<folder>/RSeDb` (`V8`, `V4`, ...) | database header |
| `RSeStorage/M<id>` and `RSeStorage/B<id>` | one segment: metadata stream and data stream with the same id |

**Release.** In `RSeDb`, the u32 at offset 16 is a schema number (0x1F in all files seen) and the
byte at offset 22 is the major version. Year = major + 1996 (28 is Inventor 2024, 23 is 2019,
30 is 2026).

**Files that are no Inventor file** (seen 2026-11-26 on the 43 assemblies that run 52 could not
read): a file of 4096 bytes starting `00 05 16 07` and `Mac OS X` is a macOS resource fork
(AppleDouble) saved under the file's name with `__` in front, not the file (4). Files cut or
wiped by their download (35, all in one repository): 8 are zeros throughout, 27 keep the OLE2
header and their first 64 KiB to 768 KiB (most often exactly 256 KiB) and are zeros from there to
their end, so their sector chains lead past the data. Four assemblies of releases 2001 and 2002
(database header in `RSeStorage/V4`, `RSeStorage/V6`, M and B streams beside it) have no stream
`UFRxDoc`; where they keep their references is not studied.

**Compression.** Compressed blocks are zlib up to Inventor 2025 and Zstandard from 2026. Tell them
apart by the first four bytes: `28 B5 2F FD` is Zstandard, anything else zlib.

## 2. Segments

A segment has a name. A part has, among others, `PmDCSegment` (parameters, sketches, features;
the one this project decodes) and `PmBRepSegment` (the solid).

5 GitHub files of the corpus (run 30) have no `PmDCSegment`.

### M stream (metadata)

1. text8 (`RSe Meta Stream Version 8`)
2. u16 version, then 16 bytes
3. text16: the segment name
4. guid, then 12 bytes
5. text8, text8 (two dates), 1 byte
6. the rest of the stream is one compressed block. Inflated:
   - 14 bytes
   - **block list**: u32 count, then per entry one u32: top bit set = this entry is a node, low
     31 bits = the node's length in bytes. Then one u32.
   - u32 count, count × 10 bytes, one u32
   - u32 count, count × 28 bytes, one u32
   - **type list**: u32 count, then per entry a guid and 12 bytes

### B stream (data)

18 bytes (guid, u16), then one compressed block. Inflated, it holds the nodes in the order of the
block list, skipping entries whose top bit is clear. Per node:

1. u32: the low byte is the index of the node's type in the type list
2. the node's bytes (length from the block list)
3. u32: the node's length again (equal to the block list's value in every node checked)
4. Inventor 2015 and later: a **tail**. u8 flag; if 0 nothing follows. Otherwise u32 n; if its top
   bit is set nothing follows. Otherwise n properties, each: text8 name, u32 kind, then by kind
   1 → 3 bytes; 3, 7 → 4 bytes; 8, 10 → 6 bytes; 11 → 10 bytes; 14 → 2 bytes, u32 c, c bytes.
   After the properties: 4 bytes, u32 c, and if c > 0: 8 bytes and c × (text8, 4 bytes).

Nodes are numbered from 1 in stream order. That number is the **node number**. After the last
node some bytes are left over (14 in every `PmDCSegment` seen, 18 in `PmBRepSegment`); ignore them.
Every block list entry seen has its top bit set.

The tail is known from releases 2016 to 2026 only: the "no tail before 2015" rule and the layouts
before 2016 are untested.

## 3. Inside a node

**Reference.** A u32: the low 31 bits are the node number of the target (0 = none); ignore the
top bit.

**List.** u16 kind, u16 (ignore), u32 count. If count > 0 a prefix follows: 8 bytes for kind 2 and
kind 6, 4 bytes for kind 8. Then the items. "List of references" below means kind 2 unless stated.

**Release-dependent sizes.** Two numbers depend on the release that saved the file:

| Name | Value |
|---|---|
| `C` | 4 for Inventor 2024 and later, else 0 |
| `H` | 0 up to 2018; 4 for 2019 and 2020; 8 for 2021 and later |

Files newer than 2024 have been read successfully with the 2024 values (one 2026 file).

**Headers.** Most nodes start with one of these (offsets from the start of the node):

- *header A*: 6 bytes; reference `first_attribute`; u32 flags; `C` bytes; reference `parent`;
  u32 `index`. (22 + C bytes.) The `index` is the number by which other places in the file refer
  to this node (not the node number).
- *header B*: header A, then `H` bytes.
- *header BF*: header B, then u32 `entity_flags`. Bit 0x00080000 = construction geometry,
  bit 0x40 = reference geometry (projected from the model).
- *header AS*: header A, then one s32.
- *constraint header*: header A; s32; reference; a kind-6 list of (reference, f64); a kind-6 list of
  (reference, reference); u32 `parameter`: a reference to the parameter driving a dimension **only
  when its top bit is set**. Constraints without a parameter hold a small plain number there
  (0x10 in every one seen).

Where a field is given "from the end" it sits at that distance before the node's last byte in
every release seen; read it from the end.

## 4. Node types

### Parameters

| Type | Layout |
|---|---|
| `90874d26` parameter | header B; text16 name; 4 bytes; reference unit; reference `formula`; f64 nominal; f64 `value` (the evaluated value) |
| `8367b125` text parameter | header B; text16 name; u32; text16 `text`; nothing after it |
| `f8a77a04` formula: a number | 6 bytes; reference `unit`; f64 value (cm, radians or plain); u16; 4 bytes (24 bytes) |
| `f8a77a05` formula: another parameter | 6 bytes; reference `unit`; reference `operand` (a parameter; 14 bytes) |
| `f8a77a06` + , `f8a77a07` − , `f8a77a08` × , `f8a77a09` ÷ | 6 bytes; reference `unit`; reference left; reference right (18 bytes) |
| `f8a77a0c` minus sign, `f8a77a0d` brackets | 6 bytes; reference `unit`; reference `operand` (14 bytes) |
| `f8a779fd` unit | 6 bytes; numerator: u16 3, u16, u32 count, 4 bytes if count > 0, then count u32 node numbers (top bit clear) of unit factors; denominator: the same again; 5 bytes |

**Formulas** (2026-12-03, the 17649 readable parts of the corpus of releases from 2010; they
reach to 2027). A
parameter's `formula` is the root of a tree. The references between the nodes of a tree
(`unit`, left, right, `operand` of a sign) have the top bit clear; the reference of `f8a77a05`
to its parameter has it set. Every value in the tree is in cm, radians or plain, as the
parameters' values are, so a tree worked out as it stands gives the parameter's `value`.

- Roots: a number 352347, another parameter 40828, ÷ 10440, × 5003, minus sign 3337, − 2707,
  + 2668, a function `f8a77a03` 1511, brackets 276.
- Which operator a type is was found by working out every root whose two operands are
  numbers or parameters and comparing with the parameter's `value` (within 1e-9): `06` fits +
  in 2009 of 2009 (154 of them also −, an operand being 0), `07` fits − in 1127 of 1127, `08`
  × in 4468 of 4468, `09` ÷ in 6742 of 6742; none fits nothing. `0c` over a number or a
  parameter gives the negated value in 3028 of 3250 and the value itself in the other 222 (all
  zero); `0d` gives the value in 251 of 251, so it changes nothing: taken as brackets.
- `f8a77a03` is a function: 6 bytes; reference `unit`; a kind-2 list of its arguments; u32
  (3, 0x14, 0x1a seen: which function). `f8a77a0b` has the layout of an operator with two
  operands (6 nodes in 3 files; a power, presumably). Neither is decoded.
- The u16 after a number's value: 0 in 178947 numbers, then 1, 2, 0xffff, 3, 6, 8, 4; not
  decoded (which unit the number was typed in, presumably: `tag_length = 5.25 in` has 2 and
  the value 13.335).
- Releases up to 2008 write longer nodes (a number 28 bytes, a reference 22, an operator
  34): not decoded.
- Shown by `MIDWAY JOB LABEL.ipt` (issue 2, release 2016; the reporter's own export of the
  part names the formula): `d15 = tag_width / 2 ul` is a `09` whose left is an `05` to
  `tag_width` and whose right is the number 2 with a unit of the one factor `5f9d0023`; the
  unit of the `09` itself has `624120bc` over `5f9d0023`.

**Text parameters** (the same day and parts). A parameter whose value is a text is a node of
its own type, `8367b125`, not a `90874d26`: 452 nodes in 52 parts (releases 2016, 2017, 2020 to
2022, 2024 to 2026), every one read to its last byte by the layout above. The u32 between
name and text is 0 in 438 and 1 in 14 (not understood). 184 texts are empty. No name occurs
twice in a part, none is also the name of a `90874d26`. The file holds the text as it was at
the last save: the export of the issue's part, made later, shows other texts for the same
names (`JOBNUM` `F-6803` against the file's `F-6802`); the newer ones are nowhere in the file.
Most of the corpus's text parameters are `Finish<N>_Appearance` and `Finish<N>_Comment` of
releases 2025 and 2026 (written by the program itself, by the look of it).

A parameter's value is stored in cm or radians whatever its unit. What the unit measures follows
from the type of its factor when the numerator has one factor and the denominator none:

| Factor type | Measures | Evidence |
|---|---|---|
| `624120bc`, `f8a779f5`, `f8a779f6` | length | sketch distances; values that are round in mm or in inches |
| `5c30cdf0`, `5c30cdf6` | angle | angle dimensions, tapers; values that are round in degrees |
| `5f9d0022` | a plain number | values are small integers (counts) |
| `5f9d0023` | no unit (`ul`), as the unit of a number inside a formula | the `2 ul` of the issue's `tag_width / 2 ul`; the one factor of 41512 numbers in formulas (the fourth most frequent after `f8a779f5` 220171, `5c30cdf6` 81092 and `f8a779f6` 56723), 32052 of them whole numbers |
| `f8a779f1`, `5c30cdf2`, `5f9d0025`, `f8a779f3`, `f8a779f7` | not known | `5c30cdf2` is the one factor of 1554 numbers in formulas |

Whether a **parameter** whose own unit is the one factor `5f9d0023` is a plain number too has
not been looked at (the importer writes such a parameter as a length).

### Sketch

| Type | Layout |
|---|---|
| `90874d11` 2D sketch | header AS; u32; kind-8 list of references `entities` (geometry, constraints and dimensions); reference `transform`; reference |
| `90874d18` transform | header B; u16 `m1`; u16 `m2`; then the 16 cells of a 4 × 4 matrix in row-major order, cell *j* decided by bit *j* of the masks: `m2` clear and `m1` set → 1; `m2` clear and `m1` clear → an f64 is read from the stream; `m2` set and `m1` set → −1; `m2` set and `m1` clear → 0. Columns 0–2 are the sketch's x, y and normal directions in the part, column 3 its origin (cm). |
| `90874d23` face placement | header AS; reference; reference `transform`. Its presence means the sketch with that transform was placed on a face of the body. |
| `ce52df35` point | header BF; reference `sketch`; f64 x; f64 y; list of references; list of references |
| `ce52df3a` line | header BF; reference `sketch`; list of references `points`: the first two are the end points, any further ones are points lying on the line |
| `ce52df3b` circle or arc | header BF; reference `sketch`; list of references `points`; from the end of the node: reference `center` 13 bytes before the end, f64 `radius` 9 bytes before the end, then one last byte `closed`: 1 full circle, 0 arc. A full circle's `points` are two null references. An arc's first two `points` are its end points: the arc runs **counter-clockwise** (in the sketch frame) from the first to the second. Further `points` lie on the same circle, not necessarily between the ends. Other lists may sit between `points` and `center`; read `center` and `radius` from the end. |
| `4507d460` ellipse or piece of one | header BF; reference `sketch`; list of references `points`; the *curve tail* (below); reference `center`; f64 dx; f64 dy: the unit direction of the first half-axis in the sketch; f64 `a`: the half-axis along it; f64 `b`: the other one (`b` > `a` occurs); u8 `closed`: 1 whole ellipse, 0 a piece. See "Ellipses and splines" |
| `f9372fd4` spline with fit points | header BF; reference `sketch`; list of references `points`; the curve tail; two handles, each a reference and 10 bytes; a list (kind 2) of u32: the order of `points` along the curve; 8 bytes; a *spline block*: the curve; more follows (below) |
| `317b7346` any other curve, as a spline | header BF; reference `sketch`; list of references `points`; the curve tail; u32 `kind`; u32 0; u32 `id`; when bit 0 of `kind` is clear: a spline block and an empty array, to the node's end |
| `90874d15` entity attribute | at offset 14 + C: reference `owner`; from the end: u32 `number` at −8, u32 kind at −4 (1 point, 2 curve). `number` is the owner's number inside its sketch, used by profiles and by the name table. |
| `64de16f3` projection link | header A; 4 bytes; reference `curve` (sketch curve: a line, an arc or a circle); reference; reference `edge_item` (the model edge it was projected from) |

Constraints and dimensions (all start with the constraint header):

| Type | Meaning | After the header |
|---|---|---|
| `90874d94` | coincident | 2 references |
| `90874d95` | parallel | 2 references |
| `90874d96` | perpendicular | 2 references |
| `c681c2e0` | equal length | 2 references |
| `442c7dd0` | equal radius | 2 references |
| `e1108c00` | ties a circle or arc to a centre point, or two circles/arcs to one centre (concentric) | reference circle; reference point or circle |
| `90874d97` | tangent | 2 references (line, arc or circle); u32 (3 seen) |
| `0ddd7c10` | symmetric about a line | reference a, reference b, reference line; a and b are two points, two lines or two circles |
| `64da5250` | two points with equal x (vertically aligned) | 2 references |
| `8f55a3c0` | two points with equal y (horizontally aligned) | 2 references |
| `90874d98` | horizontal | 1 reference |
| `90874d99` | vertical | 1 reference |
| `21e870bf` | midpoint | reference line, reference point |
| `4e4b14bc` | offset | 4 references: source, copy, source, copy |
| `11058558` | distance dimension | u32; reference; reference (the two entities) |
| `590d0a10` | angle between two lines | u32; reference; reference |
| `74df96e0` | diameter dimension | from the end: reference circle at −20 |
| `671bb700` | radius dimension | from the end: reference circle at −20 |
| `00acc000` | dimension between two points | reference; reference; reference `parameter`; 16 bytes. The header's `parameter` field is not a reference here. Whether it measures the aligned, horizontal or vertical distance is not known: compare the parameter's value with the stored positions. |

A `90874d94` coincident between a circle and a point also occurs with the point at the circle's
centre instead of on it. A linear dimension between a point and a centre line occurs whose
parameter is twice the stored distance (a diameter across the centre line).

**Ellipses and splines.** Counted over the 622 parts of the corpus that have such a curve
(1165 ellipses, 2013 splines with fit points, 3214 other curves; 1160, 1999 and 3213 of them in releases from 2013 on); the layouts hold for every
node of releases 2013 to 2027 (the few nodes of 2008, 2011 and 2012 differ after the header and
are not decoded).

- *Curve tail* (what follows `points` in all three types). Up to 2019: one list of references
  (kind 2; empty in every node seen). From 2020: u32 n (0 or 1), u32 0, and when n = 1 two
  lists of references (the first empty in every node; the second holds references in 222
  nodes; what they refer to was not looked at).
- *Ellipse.* A point of it is centre + `a` cos t · d + `b` sin t · d⊥, with d = (dx, dy) and
  d⊥ = (−dy, dx). d has length 1 in all but one. A whole ellipse (`closed` = 1, 271) has two
  null references first in `points`; further ones are points on it. A piece (889) has its two
  end points first and runs **counter-clockwise** (t rising) from the first to the second,
  as an arc does (checked on the solids of the parts that extrude such a piece: they rebuild
  equal with this rule). The points lie on the ellipse within 1e-6 of its size in 1884 of
  1898 cases (the others are sketches that were not solved again). Most ellipses are
  reference geometry (entity flag 0x40 in 974 of 1160): a circular edge seen at a slant.
- *Array.* u32 count, u32 room (≥ count), u32 8 (the size of a number), then the numbers.
- *Spline block.* u32 `degree`; f64 (1e-9 in every one); array `knots`; array `weights`
  (empty when there are none); the array of control points, two numbers (x, y in the sketch,
  cm) for each counted item; f64 (1e-12); u32 1; u32 1; f64, f64: the range of the parameter
  that is the curve. The block is an ordinary B-spline: knots = control points + degree + 1,
  the first and the last `degree` + 1 knots equal (in every block read as "the curve"),
  no knot in between more often than `degree` times. The range is the whole knot range
  except in 15 fit splines (a piece of the spline is the curve).
- *Spline with fit points.* The first block is the curve as it is. After it: u8; two lists
  of references; 22 bytes; a second block; u32 2 and four f64 (two directions of length 1 or
  0: the directions at the two ends where a handle is set). The second block equals the first
  in 1308 of 2010 nodes; where they differ, the first is the one through the points (through
  all of them wherever one of the two is; never the second alone). 6 nodes
  have numbers in an array after the range of the first block and do not fit this layout
  behind it. `points`: the first two are the ends where the order list says 0, 2, 3, ..., 1
  (1735 of 1999). The
  points are fit points (they lie on the curve; fewer than control points) or control
  points (as many, off the curve): which of the two is not stored in a field that was found.
  Degrees: 1 (46), 2 (574; 349 of them with weights, three points: a conic), 3 (530),
  4 (791), 5 (69). Weights occur with degree 2 only, all positive.
- *Other curves* (`317b7346`). `kind` 0 or 4 (843 nodes, entity flag 0x40000 in all but one): the
  block is in the node, `id` is 0; degree 3 in 837, 2 with weights in 4, 4 in 2. `kind` 1 or 5
  (2370 nodes): the node holds no geometry. It is in the part's **store of sketch curves**,
  the one node of type `f645595c` in this segment: 6 bytes, then a stream of the same form
  as the stored solid (section 6: `ASM BinaryFile4`, `asmheader`, records `body`,
  `intcurve-curve`, `ellipse-curve`, `straight-curve`, surfaces), where the second common
  field of a record (an s32 after the attribute reference) is a number of its own; the
  curve's record is the `intcurve-curve` with `id` there (a record with that number is in
  the store for all 2370 nodes; names: `exact_int_cur` 1193, `int_int_cur` 370,
  `proj_int_cur` 329, `par_int_cur` 297, `ref` 104 (it points to an earlier definition),
  `blend_int_cur` 39, `law_int_cur` 24, `comp_int_cur` 10, `spring_int_cur` 4). Most of
  these are projected edges (flag 0x40 in 2336); the 34 drawn ones are the `law_int_cur`
  and `comp_int_cur`. The records read as those of the stored solid do (section 6,
  "Spline curves"): the spline's points are in the **part's space** (cm), not in the
  sketch; a drawn curve lies in its sketch's plane there (`CE-2.1.1.ipt`: both ends equal
  the node's two end points), a projected one is the edge itself (`korba.ipt`: a closed
  edge 375 mm above the sketch) and the sketch shows it along its normal. The record's fit
  tolerance is 0 when the spline is the curve and above 0 when it only stays near it (541
  curves in the 227 parts looked at for this, e.g. 0.0018 mm in `Base Plate.ipt`). A node with two different end points on a closed spline, or with ends
  that are not the spline's, uses a piece of it; where the piece is said was not looked
  for. Not read: the store of the 2013 files looked at, which lacks the text
  `ASM BinaryFile4` at its start (40 curves); one store of 2019 with a tag byte `09`
  (`Lower Seat Cushion.ipt`); the definition `comp_int_cur` (10 curves).

A reference arc (flag 0x40) without a projection link occurs where a drawn arc of another sketch
of the part lies in exactly the same place (bar.ipt: three sketches each hold such a copy of an
arc of the sketch "base geometry"; the copy's end points are reference points too). No field
naming the source sketch or arc has been found; the importer finds it by position.

A reference line (flag 0x40) without a projection link whose entity flags have bit 0x200000 set
lies, in most cases seen, where an origin axis projects into the sketch.

**Which reference curves come from the body.** A reference curve (flag 0x40) has a projection
link exactly when it was projected from an edge of this part's body: its `edge_item` (a
`375c6982`) then leads through an edge id to a name table entry (section 5), and the stored
solid carries that edge id on the edge itself (section 6, "Edges that a sketch projects"). Reference curves
without a link are about as frequent (in 1118 distinct parts with projections: 6166 lines, 745
arcs and 519 circles without a link against 9344, 1970 and 1786 with one). They have no source
in the body: some are the arcs and axes described above, and they also occur in the first sketch
of a part, before any body exists (`Process Transfer Plate.ipt`: three reference circles where a
later cut makes its holes; presumably geometry of another part of the assembly). What they were
projected from is not stored in a way that has been found.

The stored 2D geometry of a reference curve is the projection of the whole source edge along the
sketch normal, as the edge was when the sketch was last worked out. A circular edge whose plane
is perpendicular to the sketch is stored as a line across the circle (a reference line whose
name table entry names a sketch circle); an arc seen that way as the line of its whole shadow.

**Shown or hidden: the flags of a sketch's header A** (2026-12-03; every part of the corpus
that reads, 32904 files, releases 2011 to 2027; 75399 2D sketches `90874d11`, 1457 3D sketches
`3ae9d8da`). The u32 `flags` of header A (offset 10) holds three bits that say where a sketch
stands:

| Bit | Meaning | Evidence |
|---|---|---|
| `0x4000` | the sketch is **shown** (Inventor's "Visibility" of the sketch) | below |
| `0x400000` | a feature uses the sketch (it is "consumed") | set on all 5647 shared sketches and on 63769 of the 66782 that stand below another entry only; clear on 4426 of the 4427 at the top only. The 3013 below an entry without it stand under a derived part `255d7ed7`, a client feature `4ef32ef0`, `cd7c1c53` or `fbc6c635`: entries that hold a sketch without consuming it |
| `0x40` | the sketch is listed in more than one label (a shared sketch: under the feature that uses it and at the top of the history) | set on every sketch with two labels or more (5921) and on one other |

The values that occur: `00400200` used by a feature, `00400240` shared, `00404240` shared and
shown, `00000200` at the top and hidden, `00004200` at the top and shown. `0x4000` is the
same bit as on a work plane, axis or point ("The assembly's own work planes, axes and
points"), and it is the only bit of the header that divides the sketches no feature uses.

Why `0x4000` is "shown":

- It follows what Inventor does by itself. A sketch is shown while no feature uses it, hidden
  when one consumes it, and shown again when the user shares it or switches it on:

  | Where the sketch stands (labels that list it) | 2D with `0x4000` | 3D with `0x4000` |
  |---|---|---|
  | below another entry only, with `0x400000` (a feature uses it) | 70 of 63545 (0.1 %) | 3 of 224 |
  | below another entry and at the top (shared) | 212 of 4852 (4.4 %) | 498 of 795 (63 %) |
  | at the top only (no feature uses it) | 1759 of 4076 (43 %) | 233 of 351 (66 %) |
  | below a derived part `255d7ed7` only | 435 of 1727 | 2 of 38 |
  | below `cd7c1c53` only | 32 of 63 | 0 of 4 |
  | below `fbc6c635` only | | 17 of 21 |
  | below a client feature `4ef32ef0` only | 0 of 1136 | 0 of 24 |

- The thumbnail agrees where nothing else can be drawn: parts without a solid whose sketches
  all stand at the top (321 distinct files; 188 of them hold no solid and no feature, 109 of
  those a thumbnail). Ten thumbnails were judged by eye. With the bit on every sketch, six of six draw the sketch
  lines (`Curves Samples/Catenary.ipt` of the 2017 samples, `SSB 01.01.00 - Skeleton.ipt`,
  `collecter geometry.ipt`, `Basic Frame.ipt`, `Traseu.ipt`, `UMTRI joint centers 5th
  female.ipt`). With the bit on none, four of four draw no sketch line (`Switch
  Mold_Cover_IS.ipt`, `Fan Cover Mold_Fan Cover_IS.ipt`, `Carriage Skeleton.ipt` of the 2017
  samples, which draws its one shown work plane and nothing else, and of the 2022 samples).
  A thumbnail is as old as the last save that made one: it is evidence, not a rule to read
  from.
- The fixtures: `bar.ipt` "base geometry" (no feature uses it) `00000200`, its other sketches
  `00400200`; NIST CTC 05 `Sketch12` (unused) `00004200`, `Sketch9` and `Sketch10` (shared)
  `00400240`.

Not found: a second place that could overrule the bit in a part, and what the 70 used and
shown 2D sketches have in common beyond the bit. In an assembly the active design view
overrules a work node's flag, by item and by kind ("What a design view hides"); a part's
`DesignViewSegment` was looked at there and its active view not found.
**A part's own work planes, axes and points** are the same node types as the assembly's
(`ce52df42`, `8ef06c89`, `ce52df3e`), in the same places of the history: the user's are
children of the root's label, the origin's three planes, three axes and point children of
the label of `2b241309`, a UCS's of its `4aca204d`. The later u32 of the node has the kind
byte of the assembly's nodes (`00808000` a user plane, `00804200` an origin plane). Header
flag `0x4000`, counted over the same 32904 parts:

| | planes | axes | points |
|---|---|---|---|
| origin | 118 of 98712 | 163 of 98712 | 75 of 32904 |
| the user's (children of the root's label) | 1950 of 19366 (10 %) | 559 of 7342 (8 %) | 3112 of 6797 (46 %) |

In assemblies nearly every user plane has the bit (846 of 857), in parts one in ten: that
fits a part's work plane being switched off once the feature built on it is done, but it was
not proved (no thumbnail was compared for parts). Not done: whether the geometry reads with
the assembly's offsets (`COPY_PLANE_BACK`, `COPY_LINE_BACK`, `WORK_POINT_AT`, context 0) in a
part, where the node may also name what it was built from; the test is the assembly's: the
origin's items must come out as the identity.

### 3D sketches

(2026-12-03; the 460 parts of the corpus with a `3ae9d8da`, 1142 sketches, releases 2009 to
2026. Ground truth for one of them: the reporter's export of `MIDWAY JOB LABEL.ipt`, issue 2,
whose 214 lines and 3 arcs agree with the bytes within the export's six decimals.)

| Type | Layout |
|---|---|
| `3ae9d8da` 3D sketch | header AS; u32 (the number of entities of one kind? 654 in the issue's part, which has 654 `4f240e1c`); kind-8 list of references `entities`; 8 bytes; 6 × f64: the box of its geometry, least corner then greatest (cm). 56 bytes after the list in 1134 of 1134 sketches; the 8 sketches of release 2009 have a list of another kind and are not read |
| `ce52df3e` point | header B; u32 entity flags; u32 0; reference `sketch`; from release 2018 a u32; 3 × f64 position (cm, in the part); kind-2 list: the curves that end here; kind-2 list: the arcs centred here |
| `8ef06c89` line | header B; u32 flags; u32; reference `sketch`; from 2018 a u32; kind-2 list `points`: its two ends first, then points that lie on it (43 lines have 3, 41 have 4); 3 × f64 start; 3 × f64 the vector from start to end (not a unit vector); u8: 1 (0 in the 25 lines without points, which are not segments) |
| `c1a45d98` line with its middle | as `8ef06c89`; `points` are its two ends and the point at its middle. 1193 in 43 parts (the segments of harness and tube-and-pipe routes), flags 0x4000001 in every one; the ends lie at start and start + vector and the third point half-way in 1193 of 1193 |
| `9e43716a` arc or circle | header B; u32 flags; u32; reference `sketch`; from 2018 a u32; kind-2 list `points`: its two ends; 3 × f64 centre; 3 × f64 normal (unit); 3 × f64 the direction of angle 0 (unit, square to the normal); f64 radius; f64 start angle; f64 end angle (radians); reference to the centre point |

- These are the node types of the work point, the axis and the circle of a constraint's
  geometry copy; in a 3D sketch they are told by their place in the sketch's list and by the
  reference to the sketch. The reference stands 8 bytes after header B in every release
  (18551 of 18551 points, 6323 of 6323 lines and 184 of 184 arcs read to their last byte
  this way, releases 2012 to 2026).
- **An arc runs counter-clockwise about its normal** from the start angle to the end angle:
  the point at angle t is centre + radius × (cos t × direction + sin t × (normal ×
  direction)). The two points of its list lie at the start and the end angle in 181 of 181
  arcs (within 1e-6 cm); the 3 with a sweep of 2π are circles. No sweep is negative or
  above 2π. The centre point named last is there in 54 of 184.
- **A line** runs from its start to start + vector; its first two points lie there in 6295
  of 6298 (the 3 others: a line of length 0 and two whose points lie elsewhere, in a part
  whose sketch did not solve, presumably).
- A point's two lists name the curves that use it. The end points of every line and arc are
  entities of the sketch too (the issue's sketch: 437 points for 217 curves); the program
  does not show them as points of their own (the reporter's export lists the 217 curves
  only).
- Entity flags seen: points 0 (9873), 0x840 (4135), 0x40 (3962); lines 1 (3746), 0x841
  (2026), 0x4000021, 0x4000001. 0x40 is the reference bit of 2D entities (section "Sketch");
  the others are not understood.
- **Other entities of the list, not decoded.** Geometry (the reference to the sketch 8 bytes
  after header B, flags like those of points and lines): `7c44abde` a spline (1008 in 146
  parts; 631 to 647 bytes for the smallest: degree, knots, weights and control points in
  arrays as a 2D spline has them, with three coordinates); `0b86ad43` (545 in 101 parts: two points and 7 bytes, no geometry of its own;
  flags 0x41, so a curve taken from the model, presumably); `9e43716b` (26 in 13 parts: two
  points, a centre, directions and four numbers, the last two angles: an arc of an ellipse
  or a bend, presumably); a plane `ce52df42` (52 in 12 parts). Constraints and dimensions
  (header A, s32 −1, a reference, a kind-2 list of the entities, u8, the reference to the
  sketch, two kind-6 lists): `c5538931` two entities, a point and a curve it lies on (11978,
  two for each line and arc); `4f240e1c` one entity (9297 in 17 parts; one for each point and
  curve of the issue's sketch: fixed in place, presumably); `0e8c5360`, `48c52258`,
  `10b6adef`, `63266191`, `7457bb19`, `33ec1003`, `3384e515` (ends with a text16 GUID),
  `b71cbec9`, `d13107fe`, `de818cc0`, `e8d30910`, `2574c505`, `93a7da91`, `6a3eea31`,
  `e00b8846`, `f94ff0d9`, `1c0758c6`.
- 22 sketches are empty. The largest hold 16200, 6075 and 2928 entities.
- A `3ae9d8da` that is not an entry of the history is not looked at: 857 of the 1142
  sketches are entries. The others stand under another entry, such as the `Repaired
  Geometry1` of an imported model (the fixture `INV_nist_ftc_07`; the three largest sketches
  of the corpus, `NONE_69.ipt` and `__LowerArm__product-name_30.ipt` among them).

### Labels

`2b48a42b` label: at offset 14 + C a reference `owner`; at offset 26 + C a u32 `position`, then a
list (kind 2) of references `children`, then text16 `name`, then 16 bytes `class`. This is the
browser name of features and sketches (`Extrusion1`, `Sketch2`), and the labels together are
the history tree of the part: see *History*.

### History

The history of a part is a tree of labels. Checked on the 1110 distinct parts of the corpus.

- Node 1 is the part root `90874d16`. Its label has no name; its `children` are the top-level
  entries of the browser **in history order**. 1095 parts have one labelled root. 15 parts
  (sheet metal, release 2016) have a second root whose only content is `Definition1` (class
  `aaf21093`): the flat pattern, a second body description, not part of the folded history.
- The children of the root's label are owners (the nodes the labels belong to), in this order:
  folders `3c7f67aa` (`Solid Bodies`, `Surface Bodies`), the origin `2b241309`, then the
  entries, and one end-of-part marker `8f41fd24` (its label has `position` 0xFFFFFFFF).
- `position` rises along the history. For top-level entries, list order, `position` order and
  node-number order agree (0 violations). The order was checked against the browser segment
  (`PmBrowserSegment`, children of its root `f7676ab1`) in 782 parts: equal in all.
- **Node order is not history order for nested entries.** An entry may have children of its
  own (its label's `children`): the sketch consumed by a feature, and also features: 915
  feature nodes are nested, e.g. `Plate1` under a Face `c4c14b90`, surfaces under Sculpt and
  Stitch, the `TaggingFeature` and `Solid1::x.ipt` under a derived part `255d7ed7`, features
  under client features `4ef32ef0`, Flange `c3dddc08`, Contour Flange `a03874b0`, Direct Edit
  `1f6d59f6`. A nested feature acts where its parent stands. The document node `90874d63`
  also lists nodes, in creation order: not the history.
- Every feature node of every part is in some label's `children`: there are no features
  outside the tree.
- **Below the end-of-part marker**: entries listed after `8f41fd24` (4 parts) are rolled back.
  Their features have header flags 0x86200 and made nothing in the stored solid (0 of 156
  appear as makers in the name table; of ordinary features, flags 0x6200, 3519 of 3552 do).
- **Suppressed**: bit 0x4 of the header flags, see *Features that are not in the body*.
- `class` tells the kind of an entry independent of its name (first four bytes, hex):
  Extrusion `3111a90c`, Fillet `dc15f7f1`, Hole `1a7d751f`, Revolution `5f015400`, Chamfer
  `3f7100f9`, Sculpt `e653f237`, Rectangular Pattern `dac27a76`, Circular Pattern `9426c2b6`,
  Mirror `a326c2b6`, Thread `0619aa28`, TaggingFeature `e899dbdf`, Split `baa87183`, Loft `2f54efe0` (a surface loft: `af008b80`), Sweep
  `05daba90` (a surface sweep, `SweepSrf…`: `424542cc`), Shell `12963cb8`, Cut `55dbdf16`, Plate `c65f5855`, derived body `eecb298e`,
  Base (the body of an imported file) `2d11a90c`. It
  is all zeros in older and converted files (550 features): then only the node type tells.

Entries that do not change the body (makers = the features named in the stored solid's name
table, FORMAT.md 5):

| Entry | Evidence |
|---|---|
| Thread (class `0619aa28`, a `90874d91` feature) | 132 at top level; a maker of anything in the stored solid in 1 part. A cosmetic thread: the body keeps the plain cylinder. 45 parts were already EXACT with the thread left out. |
| TaggingFeature (class `e899dbdf`) | always nested under a derived part `255d7ed7` (126 of 126). It is a maker in 115 parts but never the last one: it carries names over from the source part, and makes no geometry of its own. |
| work plane `ce52df42`, work axis `8ef06c89`, work point `ce52df3e`, UCS `4aca204d`, sketch, 3D sketch `3ae9d8da`, decal `7f936baa`, annotations folder `b8cb3560`, folders | never makers |
| `26287e96` (a folder without a name, 1 of 77 with content) | never a maker; what it is is not known |

### Sheet metal: the Plate

The classes are those of *History* (Face `c4c14b90`, Plate `c65f5855`, Flange `c3dddc08`,
Contour Flange `a03874b0`, flat pattern `aaf21093`, A-Side Definition `cadc79f0`). The class of
a Bend or a Corner is not known. Facts below are from the six sheet-metal samples of Autodesk's
published punch tool files (`inventor-sheet-metal-punchtool-new-ide-files.zip`,
https://damassets.autodesk.net/content/dam/autodesk/external-assets/support-articles/inventor-sample-files/inventor-sheet-metal-punchtool-new-ide-files.zip),
read as of 2026-12-04: `Inch/bridge_Double_Up_Inch.ipt`, `Inch/bridge_Single_Up_Inch.ipt`,
`Inch/round emboss2.ipt`, `Metric/bridge_Double_Up_Metric.ipt`,
`Metric/bridge_Single_Up_Metric.ipt`, `Metric/round emboss2_metric.ipt`.

- The first sheet-metal entry of each is `Plate1`, class `c65f5855`, a `90874d91` feature node
  with no children of its own. Its sketch (`90874d11`) is not its child: the sketch and the
  Plate are the two children of one label, the sketch first. (All six.)
- The part's parameters (`90874d26`) hold the sheet-metal style's `Thickness` (3.048 mm in
  `Inch/bridge_Double_Up_Inch.ipt`, `Inch/round emboss2.ipt` and
  `Metric/bridge_Single_Up_Metric.ipt`; 2 mm in `Inch/bridge_Single_Up_Inch.ipt` and
  `Metric/bridge_Double_Up_Metric.ipt`; 0.5 mm in `Metric/round emboss2_metric.ipt`) and
  `BendRadius`, whose formula is the parameter `Thickness` in all six.
- None of the six has a parameter named `KFactor` or `K_Factor`: the unfold factor is not read.

Not studied: which side of its sketch the Plate's material lies on, the profile of a Plate (no
`BOUND` of its own was looked for), a Face (none of the six has one) and anything about a Bend
or a Corner.

### Client features (entries made by an add-in)

`4ef32ef0` is an entry that an add-in put into the history. 655 nodes in 215 files (releases
2014 to 2023), all at top level, class all zeros. Layout, read without an error on all 655:

| Field | Content |
|---|---|
| header AS | the s32 is −1 in every node; flags 0x4200 (0x4204 on switched-off ones) |
| list of references | what the entry holds, the same nodes as its label's `children` (605 of 655; the other 50 were not looked at) |
| u32 | 0 |
| text16 | the add-in's identifier, a GUID as text, with braces or without: `AC211AE0-A7A5-4589-916D-81C529DA6D17` (148 nodes), `{24E39891-3782-448F-8C33-0D8D137148AC}` (365), `{BB8FE430-83BF-418D-8DF9-9B323D3DB9B9}` (142) |
| text16 | the kind of entry in the add-in's words: `Driven Length`, `Hole`, `Hole Patch`, `Runner Segment`, `Runoff`, `Cooling Segment`, `Keyway`, `Spur Gear Teeth`, `Client Feature`, ... The label's name is this text plus a number, or this text alone (`Driven Length`) |
| u8 | 0; 1 on `Hole Patch` and `Runoff` |
| reference | a node `2fa5918b` (30 bytes: header AS, then a reference back to this node; 655 of 655) |
| two lists of kind 8 | empty in 555 nodes (in every `Driven Length`) |
| u32, text16, u32 | where the lists are empty: 8; the add-in's name (`Frame Generator`, `Design Accelerator`, `Mold Design`, `Autodesk Mold Design`; empty in 72 nodes); a small number (4 to 25) |

Every client feature but `Driven Length` holds features (`90874d91`, with their sketches and
work features): the add-in's hole, keyway, runner and so on is built from ordinary features,
and those are what changes the body.

**`Driven Length`** (148 parts, 64 file names, releases 2014 to 2022: the members of frames
made by the add-in `AC211AE0…`, `ANSI 2x2x 3_16 00000001.ipt`, `AISC C 4 x 7.25 …`; one per
part). Every statement holds on all 148:

- It holds no feature: a sketch, a work plane and a second sketch, in that order
  (`Sketch3`, `Work Plane3`, `Sketch4` in most). It stands right after the member's first
  extrude (`Body`, from `Start plane` to `End plane`; 2 parts have no feature before it),
  before the cuts at the member's ends (`Split1`, `Extrusion2`, holes).
- The first sketch lies on an origin plane and holds one line from the origin, and the work
  plane goes through an axis at an angle, a parameter of 90° (looked at in
  `1604946900143.ipt` only). The second sketch lies on that work plane and holds two
  reference lines (entity flags 0x200040), each tied by a node
  `76ec185b` (three references from the end: the line, the sketch's transform, the source)
  to a work plane: the extrude's start plane and its end plane (`Start plane`, `End plane`,
  `Płaszczyzna początkowa`, ...). Its one dimension (`11058558`) lies between these two
  lines: nothing it could move, it can only measure.
- That dimension's parameter (`d19`, `d9`, ...) has a number as its formula and the value
  of the distance between the two planes (equal in the 145 parts where both planes are the
  first two work planes of the history). Its header flags are 0x1024200, against 0x34200 on
  the dimensions that drive the profile. Bit 0x1000000 does not by itself say "measured":
  16435 parameters of 1590 corpus files have it, with formulas of every kind and as inputs
  of features; what it means is not known.
- A parameter `G_L` (flags 0x6024200) has that parameter as its formula (`f8a77a05`): the
  member's length under a fixed name, read from the model.
- It makes nothing in the stored solid. Its `index` is the maker of no name in any of the
  148 parts, and the history kept with the stored solid has no step for it: the 32 parts
  whose only feature is `Body` have one step that makes faces (3 of them a second, newest
  step that changes 36 or 48 edges and no face), the 35 parts with `Body` and one `Split1`
  have one too.

### Features that bring in a finished body

Some features do not build a body, they bring one in: the solid of a file that was imported
(STEP, another CAD system) and a solid derived from another part. Studied on the 2785 such
features of 1055 parts (567 distinct names), releases 2009 to 2027.

| Feature | Class | Properties | Where it stands in the history |
|---|---|---|---|
| Base (labelled `Base1`, `Body1`, `Basis1`, in imports from other systems also by the name of that system's last feature, `Cut-Extrude4`) | `2d11a90c` | 3: body `90874d47`, body `90874d47`, nothing or a boolean | at top level (1889), or in a holder `c2ef1cc7` with the same label (280): the holders are the children of an entry `fbc6c635` named after the imported file (`4347K3111` for `4347K311.stp`); 2 under a `9c9e3cb3` |
| derived solid (labelled `Solid1::source.ipt`) | `eecb298e` | 3: body, body, `2148c03c` | under a derived part `255d7ed7` (614 of 614), one feature for each solid taken over, followed by the `TaggingFeature` |

No such feature has the class zero. Other features start with two bodies too and are something
else: `Surface` (class `798f4de3`, third property a boolean: an imported surface), derived
surfaces (class `cd6c55f1`, two properties), and 4 features of class `2f96d7b9` under a
derived part. A derived part that takes over no solid has no feature below it, only sketches
or nothing (71 of 631).

- **Body node** `90874d47`: header A, then a few bytes that differ by release (not decoded).
  The solid bodies of the part are the labelled children of the folder `Solid Bodies`.
- **Property 1 is the body the feature made**, a body node of the folder. Its `index`
  (header A) is the u32 at offset 6 of one body descriptor `cc0f7521` in `PmBRepSegment`
  (section 6, "Which bodies are the part"), and that descriptor gives the identifier of the
  `body` record in the stored solid. Of the 2747 features in the 1049 parts whose stored
  solid can be read, 2746 have such a descriptor, 2744 of kind 0 (2 of kind 2, one with
  identifier −1).
- Property 0 is a body node without a label (its `index` has no descriptor): presumably the
  body as the source gave it. Not used.
- The body record with that identifier was made in one step of the stored solid's history
  (section 6, "The history behind the model") in 2743 of 2744, and the names on the faces
  made in that step have this feature's `index` as their maker in 2692. The other 51 are
  second features on the same body (`…_Bodies` in the mould design samples, beside the
  `Solid1::…` that made it); they are not read.
- Nothing in the feature says where the body came from that could be opened again: the
  imported file is named only by the label of `fbc6c635`, the source of a derived part by
  the label of `255d7ed7` (its path stands in the stream `UFRxDoc`, not decoded).

### Patterns

`20673244` rectangular pattern, `06977131` circular pattern: features of their own node types.

Header AS; u32; list (kind 2, empty); u32 0; list (kind 2) of references `features`: the
repeated entries (features, also mirrors, other patterns, work planes and work points; empty
in 6 patterns, probably a pattern of the whole solid). Then six references `head`: transform
`90874d18`, `8d6ef0be`, `bb1dd5df`, a boolean (circular) or none (rectangular), `99684a5a`,
`d83ef271`. Then one byte (0; 1 in one variant that stores no flags, not understood), then
references to the end of the node, `tail`. Newer releases put six or more empty references
at its start; find the fields by their types:

- rectangular: count 1 `bb1dd5df`, count 2 or none, spacing 1 (parameter `90874d26`), spacing
  2 or none, direction 1, direction 2 or none, then booleans in pairs (one for each
  direction): three pairs (older, followed by eight zero bytes) or four.
- circular: count `bb1dd5df`, angle (parameter), axis `8ef06c89`, an enum `8b2be62e` (values
  2 and 3; meaning not known, no effect found), then one to three booleans.

| Type | Layout |
|---|---|
| `bb1dd5df` whole number | header B; text16 name; u32 0; u32 value; u32 value again |
| `17b3e814` | header A; u32 0xFFFFFFFF; reference to a parameter `90874d26`; reference to the whole number it gives. 363 of 689 pattern counts have one |
| `a244457b` direction along an edge | header AS; reference to a boolean `reversed`; reference (`ce52df3e`); 10 bytes; 3 × f64 point; 3 × f64 `vector`; 3 × f64 point; u8 1; reference to the edge item `375c6982`; reference `509fb5cc`. So `vector` is at −57 from the end |

What the fields mean, from the places of the copies in the stored solid (a face made by copy
k of a pattern has the makers (pattern, k), (feature, −1); k starts at 2):

- A direction is a `ce52df40` (the copies run along its vector: 19 of 19) or an `a244457b`
  (along `vector`, against it when `reversed` is set: 42 of 42). One pattern has a direction
  of type `d2d440c0`, not read.
- First boolean of a direction: 0, the parameter is the distance from one copy to the next;
  1, it is the whole length, and the step is value / (count − 1) (13 of 13). The other
  booleans are 0 in all but two patterns; meaning not known.
- Copies are numbered along direction 1 first (k = 2 … n1), then row by row.
- Circular, boolean in `head` 0: the angle is the whole angle. A full turn (2π) is shared out
  evenly, step = angle / count (37 patterns); a smaller angle has a copy at both ends, step =
  angle / (count − 1) (3). Boolean 1: the angle is the step from one copy to the next (2).
  The turn is right-handed about the axis direction; the first boolean of the tail turns it
  round (3 of 3 where it is set).
- **Copies that are left out** (found 2026-11-21). The second reference of `head`,
  `8d6ef0be`: header A; one u32 0xFFFFFFFF in the files of 2019, two in those of 2022, none
  up to 2018; a list of kind 4 (u16 4, u16 0x3000, u32 n; when n > 0, eight zero bytes and n pairs of
  u32). Empty in 1877 of the 1905 patterns of the corpus; 28 patterns
  (7 file names) list pairs. A pair names one copy the pattern does not make: (place along
  direction 2, place along direction 1), counted from 1 with the original as (1, 1); a
  circular pattern has (place, 1). `M178-1001.ipt` `Rectangular Pattern1`: 3 along y, 4
  along x, pairs (2, 2) and (3, 2); the stored solid has 10 of the 12 holes, the two
  missing at the middle y and the second and third x. `Motherboard PCB.ipt`
  `Rectangular Pattern4`: one direction, count 5, pair (1, 3); the pattern removes 3 × 350
  mm³ in the file's history where 4 copies would remove 1400. `PCI Slot.ipt`: count 65,
  pairs (1, 55), (1, 56). `SICK_AFM60A_S1LA000256__1_.ipt` `Circular Pattern1`: count 9,
  pair (2, 1); the file's pattern adds 7 times the 3.796 mm³ of a copy, not 8.
- Not explained: 10 rectangular and about 25 circular patterns whose measured places do not
  fit these rules. The measurement takes the centre of the faces a copy made; where a
  pattern repeats several features, or copies merge into other faces, it may be the
  measurement that is off. The rebuild check decides (MAPPING.md "Patterns").

### Features

| Type | Layout |
|---|---|
| `90874d91` feature | header AS; u32; list of references `properties`. What kind of feature it is follows from the types of its properties; the position of a property in the list is its meaning. |
| `fad9a9b5` mirror feature | header AS; u32; list of references; u32; list of references `features` (the mirrored features); from the end: reference `plane` at −4 |
| `ce52df42` plane | from the end, 9 × f64 at −72: origin, and the two directions spanning the plane (normal = first × second) |
| `729abe28` operation | header B; s16; u16 value: 1 new body, 2 cut, 3 join, 4 intersect; 5 occurs on features labelled `ExtrusionSrf…` (presumably a surface) |
| `92637d29` extent | header B; s16; u16 value: 1 and 2 distance, 5 through all, 7 up to a plane or face, 6 from one plane or face to another, 4 up to the next face of the body, 12 a distance from a plane or face (see *Extrude*); 3 a full turn (revolves) |
| `90874d28` boolean | the last byte |
| `ce52df40` direction | from the end, 3 × f64 at −24 |
| `8ef06c89` axis | a line in the part: from the end, 6 × f64 at −49: a point on it (cm) and its direction; then the last byte `from_sketch`. The origin axes (`X Axis`: point (−1, 0, 0), direction (2, 0, 0)) and work axes are nodes of this type, and every revolve has its own. Between the header and these fields lie references and lists that differ by kind of axis and by release; read from the end. |
| `c7a06ac2` revolve side | header B; s16 (3); u16 value: 0 to 3, see *Revolve* |
| `cefd3973` | header B; s16 (4); u16 value: 0 in all but two revolves of the corpus (1 there); meaning not known. Extrudes have one too (property 21). |
| `7daa0032` chamfer kind | header B; s16 (2); u16 value: 0 one distance, 1 distance and angle, 2 two distances, see *Chamfer* |
| `20673244`, `06977131` | rectangular and circular pattern features, see *Patterns*. They are features of their own node types, not `90874d91`. |

**The bodies a feature works on** (`0e6870ae`, found 2026-11-21). Extrudes (property 26),
revolves (17), sweeps (15), holes (24), fillets (15, 16) and other features have a node
`0e6870ae`: **header B**, then a list of kind 2 of references, and nothing after it. Up to 2018
`H` is 0 and header B is header A; from 2019 the `H` bytes lie between header A and the list:
u32 0xFFFFFFFF in 2019 and 2020, that and one more u32 (not decoded; no node of the design
segment has it as number) from 2021 (corrected 2026-11-21: the list was first read after header
A, which fails on every file from 2019 on). Read with header B on the 10711 parts of run 30:
57472 lists in 8952 parts, every one decodes and ends at the end of the node (with header A
only the 26762 of the files up to 2018); 57394 name body nodes `90874d47` only. 495 parts name
more than one body node in their lists (230 up to 2018, 265 from 2019). The counts below
are those of the first survey (7629 parts, read by a survey program of its own and not by the
importer; 40796 lists on features that start with an operation; 150 not read):

- The references are body nodes `90874d47` in 40769 of 40796 (27 name a `ca02411f` or an
  `eb9e49b0`); the list has one reference in 40179, two in 81, three in 4, four in 43.
- A feature with operation 1 (new body) names a body that no feature before it (in the
  order of the nodes) names in 5350 of 5382: **the body it makes**.
- A feature with operation 2, 3 or 4 names bodies that a feature before it named in 15753
  of 16506: **the bodies it cuts, joins to or intersects**. (The others name a body made
  by a feature that is no extrude, revolve or sweep, or stand before its maker in the
  order of the nodes.)
- 6517 parts name one body in all their features, 291 more than one. In 70 parts a cut or
  join names only some of the bodies that the features before it named: the feature
  leaves the other bodies alone, also where its tool reaches them.
  `Arm - effector hinge.ipt`: `Extrusion7` (operation 1) names a second body (node 578;
  the first is node 8), and `Extrusion8` to `Extrusion11` (operation 3) name that body
  alone. In the history kept with the stored solid `Extrusion8` adds 1056 mm³ and
  836 mm² and the part has two bodies after it: the whole surface of the new piece, though
  it lies flat on the first body over 106 mm². Joined to every body it touches it would
  give one body and 623 mm² more.

**Features that are not in the body.** The u32 `flags` of the header A of a feature
(`90874d91`; offset 10) has bit 0x4 set on features that are switched off (suppressed; whether features below the
end-of-part marker have it too is not known). Such a feature has left nothing in the stored
solid: of 215 holes with the bit none has its cylinder there (163 with flags 0x6604, 52 with
0x6a04), against 1253 of the 1280 holes without it; 10 parts whose history was rebuilt
equal to the stored solid have a feature with the bit that was left out for another reason
(`Emboss1` in `TP-150.ipt`); and `40 Series Profiles.ipt`, with 21 extrusions that have the
bit (the other sizes of the profile), rebuilds equal to its stored solid only without them.
Mirrors and patterns start with the same header and the bit means the same there: of the
top-level entries of the 1110 distinct parts, 7 rectangular patterns (flags 0x6a04) and 5
mirrors (0x6604, 0x6a04) have it and none of them is named as a maker in the stored solid's
name table, against 163 of 163 circular patterns, 150 of 156 rectangular patterns and 139 of
139 mirrors without it; of `90874d91` features, 0 of 169 with the bit, 4918 of 5116 without.
Features listed below the end-of-part marker do not have the bit (flags 0x86200) and are
not in the body either (0 of 4): see *History*.
A mirror (`fad9a9b5`) has the same header and the same bit (`Fan Cover Mold_Fan
Cover_SA1_LLBCS.ipt`: `Mirror1` has it and the part rebuilds equal without it). Pattern nodes
were not checked. The bit comes together with 0x400 or 0x800. Flag values seen on
the 7953 `90874d91` features of 586 parts: 0x6200 (6588), 0x2200 (701), 0x6604 (337), 0x406200 (132),
0x6a04 (71), 0x2a04 (52), 0x402200 (50), 0x806604 (18), 0x2240 (4); what the other bits say is
not known.

**Extrude**: a feature whose properties are, by position: 0 operation (`729abe28`), 1 boundary patch
(`22947391`), 2 direction (`ce52df40`), 3 boolean *reversed*, 4 distance parameter, 5 taper angle
parameter, 6 extent (`92637d29`), 7 boolean *symmetric about the sketch plane*. The types at
positions 0, 1, 2 and 6 identify it. "Has an operation, a patch and an extent somewhere" is not
enough: a revolve has them too.

Extents of the 10965 extrudes of the corpus (4985 files): 1 (7547), 2 (999), 5 (1044), 7 (869),
6 (266), 4 (233), 12 (7). Kinds 6 and 7 name planes; kinds 1, 2, 4 and 5 have nothing at
positions 8 to 18.

- **Extent 7, up to a plane.** The plane is at position 11, a work plane `ce52df42` (177; it
  has a label such as `Work Plane1`), or at 18, the surface `151280f0` of a face (645, with a
  `3d8924fd` at 13 whose last byte is 1), or the face is named at 12 by a face item `509fb5cc`
  (47, with a `3d8924fd` at 13 whose last byte is 0) and no surface is stored. Of the 869: the
  plane is parallel to the sketch in 172 (work plane) + 582 (planar face); slanted in 5 + 10;
  the surface is not a plane in 53; a face item in 47. The extrude runs from the sketch plane to
  that plane, **on whichever side the plane lies**: in 100 of the 754 parallel ones the
  *reversed* boolean (3) points the other way, and those rebuild equal to the stored solid
  going towards the plane (e.g. `Clutch Gear 20t.ipt` `Extrusion2`: not reversed, the work
  plane 5.08 mm behind the sketch; 5 of 5 releases exact). The distance parameter (4) keeps a
  value that is not used (often 1 cm). *Symmetric* (7) is false in all 869.
- **Extent 6, from one plane to another.** It starts at the plane at 8 (work plane) or 17
  (surface `151280f0`) and ends at the one at 11 or 18; the surfaces come with a `3d8924fd` at
  10 and 13 (last byte 1). 156 have two work planes, all parallel to the sketch (mostly the
  frame members of frame generator parts, `ANSI 2x2x 3_16 00000001.ipt` `Body`: from 6.35 mm
  behind the sketch to 514.35 mm in front of it); 110 two surfaces: 75 parallel planes, 10
  slanted planes, 25 other surfaces. The start plane may lie on either side of the sketch and
  either side of the end plane (`Tote Base.ipt` `Extrusion3`: −120 to −140 mm).
- **Extent 7, the face is not a plane or is not stored.** The surface `151280f0` at 18
  holds another surface than a plane in 89 extrudes (tags other than (1, 25); not decoded),
  and 14 have nothing at 11, 12 and 18 but a `ce52df3e` at 25 (not decoded). What these end
  on is in the stored solid: section 6, "What an extrude's step shows".
- **Extent 4, up to the next face of the body** (349 extrudes in 308 files, 182 distinct; the
  corpus of run 18 has 17492 extrudes in 5178 files: extent 1 12279, 2 1436, 5 1783, 7 1272,
  6 361, 4 349, 12 12). No property beyond those of a distance extrude; the distance
  parameter (4) keeps a value that is not used. Evidence, from the feature's own step in the
  stored solid's history (section 6, "What an extrude's step shows"; 327 have a step, 322 of
  them made walls): the walls run from the sketch plane to the side *reversed* (3) gives in
  322 of 322 (in 10 they begin further on, where the body begins); they end on faces the
  body had before the step and never in a cap of their own (0 of 322; a start cap, kind 4,
  in 77); they stop before the end of the body in 297 (join 236 of 236, new body 10 of 10,
  cut 51 of 76) and equal the unused distance parameter in 11 (chance). *Symmetric* (7) is
  false in all. The faces they end on: one plane parallel to the sketch or several at one
  height (81), one cone (99: the `Slot` of the socket screws `ISO 4762`, `ANSI B18.3`, which
  fills a drilled hole back to a hexagon down to the cone of the drill point), one sphere
  (25), one cylinder (25), one slanted plane (5), one spline surface (4), several faces of
  different kinds or at different heights (83). 118 are named `Slot`, 206 `Extrusion…`. A cut of this kind takes away the first
  wall the profile meets (`C9G5 connector.ipt` `Extrusion2`: 0.5 mm of a body 8 mm deep,
  down to the inner face of a shelled wall).
- **Extent 12, a distance from a plane or face** (12 extrudes in 7 files of 2019 to 2024).
  The plane is at 8 (a work plane `ce52df42`, 7) or its surface at 17 (`151280f0` with a
  `3d8924fd` at 10: a plane parallel to the sketch in 3, a cylinder and a cone in 2). The
  extrude starts in that plane and runs the distance (4) to the side *reversed* (3) gives;
  3 have a second side (27 a parameter, 29 an extent 1) and run that distance the other way
  from the same plane. Evidence: the walls of the step in 8 of the 9 with a plane and walls
  (`Rear Casing.ipt` `Extrusion1`: face 190 mm behind the sketch, 8 mm, not reversed: walls
  from −190 to −182; `Extrusion4`: work plane at −6.716, 3 mm, reversed: −9.716 to −6.716;
  `Wellplate_Mount_Darkfieldillumination_rail.ipt` `Extrusion5`: work plane at 5, 5 mm and a
  second 5 mm: 0 to 10; `AISC 4 x 3 x 5_16 00000005.ipt` `Body`: plane at 0, 457.2 and
  254 mm: −254 to 457.2); the ninth is a cut whose walls end where the material does. From
  a curved face the walls begin on that face and end on a copy of it moved by the distance
  along the sketch normal (`Compression Fan-1.ipt` `Extrusion3`: from 72.45…72.50 on a
  cylinder to 112.45…112.50 for 40 mm; the end cap is named with kind 2052). A boolean at
  30 exists only with this extent: true in 2 (both start at a face and are not reversed),
  false in 10; meaning not known. Start caps are named with kind 1028.

- **A second side** (positions 27 to 29; the property list has 30 or 31 entries in all but
  624 of the 18980 extrude nodes, which have 18, 20 or 34). An extrude that goes to both sides
  of its sketch plane with a length of its own on each has, beside the properties above, 27
  a second distance parameter, 28 a second taper angle parameter and **29 a second extent**
  (`92637d29`, value 1 in all). 111 extrudes in 83 files (72 distinct names) have the extent
  at 29: 108 with extent 1 at 6 and 3 with extent 12; *symmetric* (7) is false and the second
  taper 0 in all. The first distance (4) runs along the direction that *reversed* (3) gives,
  the second (27) the other way from the sketch plane. Evidence: the body after the
  feature's step in the stored solid's history ("The history behind the model") against the
  rebuilt one. `pulley.ipt` `axle` (a join, 5.08 mm, second 12.7 mm, on a wheel 7.62 mm
  thick): the step adds 463.33 mm³, twice what 5.08 mm to one side adds (231.67), because
  the second side runs through the wheel and stands 5.08 mm out of its back.
  `13-M3-Screw.ipt` `Extrusion2` (a cut, 5 and 5 mm): the step takes 48.13 mm³, one side
  24.07. Five extrudes have a parameter at 27 and **nothing at 29** (`Piston.ipt`
  `Extrusion1`, `HDPE_Tank.ipt`, `bottom idler housing.ipt`): they are one-sided, the
  parameter is a leftover (`Piston.ipt`: the body after the step is the one-sided one).
  The edges such an extrude makes are named like those of a symmetric one: of the 111, the
  entries `9bb4281c` with one maker have kind 10 (34 extrudes), 4106 (27), 18 (11) and
  2 (3 extrudes, type `f4360d18`); one-sided extrudes have 10, 2 and 18, symmetric ones 10,
  4106 and 18 (section 5).

| Type | Layout |
|---|---|
| `151280f0` surface of a face | header A; ...; from the end: a tag, u8 at −81 and u32 at −80; with the tag (1, 25) the last 72 bytes are 9 × f64 as in `ce52df42`: origin (cm) and the two directions spanning the plane. All 763 surfaces with this tag have two orthonormal directions; the 105 with other tags (0 or 63, 0) hold other surfaces (a cylinder's axis and radius, by the look of the numbers) and are not read. A `748fbd64` node refers to it and to the name table (not decoded). |
| `3d8924fd` | 23 bytes up to 2018, 27 in 2019, 31 in 2022; the last byte: 1 next to a stored plane or surface, 0 next to a face item; meaning not known |
| `509fb5cc` face item | as an edge item `375c6982`: header B; list (kind 2) of u32, the `index` values of face ids. One value in all 47 extrudes. Also property 14 of a hole. |
| `03aa812c` face id | header A; ...; from the end: a reference (to the face item); n × (reference to the name table, u32 key), the keys of the face's edges; u32 n; (reference to the name table, u32 key), the key of the **face**. Read from the end this way, exactly one n fits in 47 of 47 (n from 2 to 82). |

The face key is a key of the name table the pair refers to (keys are per table, section 5) and
leads to its entry: in the 11 distinct parts with a face item, 8 are `56a95f20` (a face made
from a sketch entity), the others `0645c2a5` and `537799e0` (not decoded). `TP-150.ipt` `Extrusion5` (a cut) names the `56a95f20` entry with maker `Extrusion3`,
entity 0, kind 4: the start cap of `Extrusion3`; cut to that plane, the part rebuilds equal to
its stored solid (5 releases).

**Revolve** (labelled `Revolution…`, `RevolutionFull…`): a feature with 20 properties, by position:
0 operation (`729abe28`), 1 boundary patch (`22947391`, the profile, as for an extrude), 2 axis
(`8ef06c89`), 3 extent (`92637d29`), 4 angle parameter, 5 revolve side (`c7a06ac2`), 7 `d83ef271`,
9 `cefd3973`, 10 boolean (true), 11 the boundary patch again or nothing, 12 boolean (false),
16 boolean, 17 `0e6870ae`; the others are null. The types at positions 0, 1, 2, 3 and 5 identify
it (a coil also has operation, patch and axis at 0 to 2, but `4fb10cb8` at 5). Operation 5 has
a `90874d47` at position 8 and no `0e6870ae`; it is labelled `RevolutionSrf…` (a surface).

- **Axis.** The axis node holds the line in part coordinates, also when it was picked from a
  sketch: then `from_sketch` is 1, the point is the sketch line's start and the direction the
  vector to its end (not a unit vector). With `from_sketch` 0 (an origin axis, a work axis, a
  projected line) the direction is a unit vector. No reference from the revolve to the sketch
  line was found (`d83ef271` at 7 refers to a `797737b1` node with coordinates). In every
  revolve seen the axis lies in the plane of the profile's sketch.
- **Extent.** Only two values occur in the corpus (416 distinct revolves): 3 = full turn; the
  angle parameter is then left at whatever it was (π/2 in most, 0 in some). 1 = by the angle
  parameter (radians; 2π occurs).
- **Side** (matters for extent 1 only; 0 or 1 on full turns): 0 = the profile turns about the
  stored axis direction by the right-hand rule, 1 = the other way, 2 and 3 = symmetric: half the
  angle to either side of the sketch plane. Evidence: where the vertices of the stored solid
  lie on the circles the profile's corners sweep (8 revolves with side 0 or 1: `louvre_Inch`,
  `Exhaust Manifold`, `VE-150 Cladding`, `Engine Case Rear`; 9 with side 2 or 3, e.g.
  `VE-150 Cladding` `Revolution8`: ±35° for 70°), and `VE-151 LiftingLug` (side 3) rebuilding
  equal to its stored solid. What tells 2 from 3 is not known. No part with side 0 or 1 and an
  angle below 2π rebuilds completely yet, so that rule rests on the vertices alone.
- Boolean 16 is false in 40 revolves (e.g. `Kettle Lid`, `Rear Compression Bearing`, which
  rebuilds equal with it). `cefd3973` is 1 in two revolves (`FLC-LCD-1600x1200-17`, where
  boolean 10 is false too, and `Engine Case Rear` `Revolution3`); boolean 12 is false in all.
  Their meanings are not known. Extents "to a face" or "between" were not found in the corpus.

**Fillet** (constant radius): a feature with a property of type `1b48e9da`; it is property 0.
All 4426 such fillets of the 1866 corpus parts that have one (run 20) have 17 properties. By
position: 0 the sets; 2, 3, 4, 5 and 8 booleans (2: true in 4345, false in 81, of which 72 are
named `Corner Round1` or `Zaokrąglenie narożnika1`; 3: true in 4418; 4: true in all; 5: true in 903;
8: true in 11); 7 `d83ef271`; 11 `78f28827`; 15 `0e6870ae` (missing in 4); 16 `0e6870ae` in
2944 and nothing in the others; 12 a parameter of value -1 and 13 a boolean (true) in the 20
fillets of `ac-motor.ipt` only; 1, 6, 9, 10 and 14 nothing. What the booleans stand for is not
known. They do not tell which fillets SolidCraft can build: the 114 distinct fillets that
0.45.0 refuses on a body equal to the file's all have 2, 3 and 4 true and 8 false, and
5 either way.
A set (`aad64116`) is 38 bytes long in 2519 sets and 46, 50 or 54 in the others: after the
references `edges` and `radius` come two more references in the short form and more fields in
the long ones; not decoded. 4277 fillets have one set, 140 two, 9 three.

**Chamfer**: a feature with 12 or 13 properties whose property 0 is an edge collection
(`90874d51`, as inside a fillet set) and property 4 a chamfer kind (`7daa0032`). By position:
0 the edges, 1 nothing or a face collection `24bcb2f1` (the face of the first distance, see
below), 2 parameter *distance*, 3 parameter *second distance*, 4 the kind, 5 and 6 booleans (true in
all 219 chamfers of 1500 parts), 8 `d83ef271`, 9 boolean (false), 10 parameter *angle*,
11 `0e6870ae`. All three parameters are always there; the kind says which count (the others
keep a default such as 0.2 cm or π/4):

| Kind | Meaning | Evidence |
|---|---|---|
| 0 | the cut reaches *distance* along both faces | the face the chamfer left in the stored solid (section 6, "Names on faces"): its two long edges lie that far from where the two faces beside it meet |
| 2 | *distance* along one face, *second distance* along the other | the same measurement gives the two values, one per face |
| 1 | *distance* along one face; the cut face stands at *angle* to that face (the angle between their outward normals) | the same measurement; e.g. the 30° chamfers of the hexagon nuts `ANSI B18.2.2` |

**The first face** (the one *distance* lies on, and from which *angle* is measured) is the
face that property 1 names. Property 1 is empty in every chamfer of kind 0 and a face collection
`24bcb2f1` with one face item `509fb5cc` holding one face id in every chamfer of kinds 1 and 2
(411 chamfers of 1229 parts whose history up to the chamfer can be read, releases 2013 to 2025;
kind 0: 1354 chamfers). The face id stands on a face of the stored solid as for a shell
(section 6, "Faces that a feature refers to"): on the body just before the chamfer's own step,
and still on that face after it.

Evidence: the body just after the chamfer's step (section 6, "The history behind the model")
has the face the chamfer left for each edge; its two long edges lie at the stored distances
from where the two faces beside it meet, which tells the face of each distance. Of the 402
edges of kinds 1 and 2 measured this way, 139 are cut alike on both faces (45° or two equal
distances), so either face fits; on 239 (108 of kind 1 in 36 distinct parts, 131 of kind 2 in 54; releases
2014 to 2025) only one face fits as the first, and it is the named face every time, never the other;
on 23 (`Cover.ipt` of the Switch mold samples, `BUSS-COVER.ipt`) neither face beside the edge
carries the id: the chamfer has several edges in a chain and the named face lies beside
another of them (the first face of such an edge continues the named face smoothly: a flat
face that runs on from the named cylinder); on 1 (`Arm - effector joint.ipt` `Chamfer7`) no
pair of faces gives the stored distances. Booleans 5 and 6 are true in all, boolean 9 is true
in 35 of the 411 and in 367 of kind 0; no link with the first face was found.

On an edge where the faces do not meet at a right angle and one of them is curved the measured
distances are close to the parameter but not equal (`screw.ipt`: 0.12695 and 0.127 mm for
0.127): how the distance is measured there is not known.

**Hole** (labelled `Hole…`, also user names): a feature with 26 properties (2016, 2017) or 28
(2018 and later) whose property 0 is a hole kind (`43cd7c11`), 8 a transform, 9 an extent and
16 a direction. Studied on 1588 holes of 586 distinct parts, releases 2016 to 2024. By position:

| Position | Content |
|---|---|
| 0 | hole kind `43cd7c11` (header B; s16 3; u16 value): 0 plain (drilled), 1 countersink, 2 counterbore, 3 spotface (one hole seen) |
| 1 | parameter *diameter* of the drilled hole |
| 2 | parameter *depth* (counts for extent 1) |
| 3 | parameter: diameter of the counterbore, the countersink or the spotface |
| 4 | parameter: depth of the counterbore (of the spotface) |
| 5 | parameter: angle of the countersink (the full angle of the cone) |
| 6 | parameter: angle of the drill point (the full angle; 0 = flat bottom) |
| 7 | centres `936522b1` (header B; list of references to sketch points), or nothing when the hole has a placement (21) |
| 8 | transform `90874d18`: with centres, the transform of their sketch; with a placement, a frame whose origin is the centre of the hole |
| 9 | extent `92637d29` (its s16 is 11 up to 2017, 12 later): 1 by the depth, 5 through all, 7 up to a plane or face (13 to 15) |
| 13 | with extent 7: a plane `ce52df42` where the hole ends |
| 14 | with extent 7 in place of 13: a `509fb5cc` (not decoded; presumably a face) |
| 15 | with extent 7: a `3d8924fd` (not decoded) |
| 16 | direction `ce52df40`: equal to the normal of the transform (8) in all 1588 holes |
| 17 | boolean *flip*: false = the hole runs **against** that normal, true = along it |
| 19, 24 | `d83ef271`, `0e6870ae` as in other features |
| 20 | a parameter (presumably the depth of a thread), missing in 65 holes |
| 21 | placement `7256922c`, when there are no centres (below) |
| 22, 23 | parameters in one hole only (values 0.62 mm and 62°); not understood |
| 26, 27 | on 67 holes of the files of 2019 and later: booleans. 26 is false in all; 27 = *the start is extended* (below) |

The other positions are null. All parameters are always there; the kind says which count
(the others keep defaults).

- **Where it starts and how deep.** Each centre is a sketch point; the hole starts in the
  sketch plane there. Depth (2) is measured from that plane to the end of the full-diameter
  cylinder: a counterbore lies inside the depth, the cone of the drill point beyond it.
  Evidence: the cylinder and cone faces of the stored solid about the axis through each centre
  (`FLC-LCD-1600x1200-17.ipt` `Hole3`: diameter 2.159, depth 9.525, point 118°: a cylinder of
  radius 1.0795 and behind it a cone with half angle 59° whose middle lies 9.849 below the
  plane; `Turbine Shaft.ipt`: countersink 11.4 at 90° on a 6 mm hole, 5 deep, point 110°).
  Of the 2128 centres in the parts whose stored solid can be read, the solid has a cylinder
  of radius diameter / 2 about the axis for 1865; the others are mostly blind holes in mould
  parts (what became of them was not looked into).
- **The start is the plane whatever lies at the centre.** No property says where the body's
  surface is, and the hole does not look for it: the cylinder is taken out of the body from
  the plane of the centres on, also where a centre lies in the air above the body. Evidence:
  the bodies the history kept with the stored solid has just before the hole's step
  (`brep::read_around`) say where each centre lies, and in each of these parts a cut of the
  hole's circle from the plane (through all, or by the depth parameter) rebuilds the stored
  solid, where a hole that starts on the face its axis enters by does not:
  - `30_Cube_sampleholder.ipt` `Bohrung1` (through): the centre lies 5.5 mm above the floor
    of a slot narrower than the hole; the slot's walls go from the plane on.
    `20_Cube_Sampleholder.ipt`, `30_Cube_sampleholder_v3.ipt` the same.
  - `rotNema23Mount.ipt` `Bohrung2` (through, two centres): one 20 mm above the face its axis
    enters by, with material beside the axis on the way.
  - `Small Angled.ipt` `Hole1` (blind, depth 6.35 mm): the depth counts from the plane, not
    from the face below it. `472-6540c.ipt` `Hole4`, `3620-06.ipt` `Hole3` (through).
  Not looked at on the stored solid itself, only told by the same reading of the body before
  the hole and a rebuild that differs: counterbores whose plane lies above the body at the
  centre (`02-Prisma.ipt` `Bohrung1` 30 mm, `T1 Accel Mount.ipt` `Hole1` 4 mm, `10274.ipt`
  `Hole7` 5.588 mm).
  Where the centres lie against the body before the hole, on 500 parts with a hole that
  rebuild equal to their stored solid: of the 481 hole features the history answers for, 388
  have every centre on a face of the body in the plane. The others seen: in the hollow of an
  earlier hole or bore, so that the axis never meets material (a hole widened: `Clutch Prop
  Mount.ipt` `Hole2`, `00_NEMA23_holder.ipt` `Hole2`); in the air above a face with nothing
  beside the axis; in a bore, the plane through the bore's axis (`Synchrone
  RiemenscheibeT5_z48.ipt` `Bohrung2`); on an edge of the body; and the axis through a face
  that was not followed (a sphere, a torus, a spline face).
  **Open:** a centre inside the material (the plane runs through the body there:
  `22-134.ipt` `Hole1`, through; `KURBEL PART 8.ipt` `Hole3`, blind). Whether a through hole
  then leaves what lies behind the plane was not looked at.
- **Counterbore** (kind 2): a cylinder of diameter (3) from the plane down to depth (4).
  **Countersink** (kind 1): a cone that has diameter (3) in the plane and the full angle (5).
  **Spotface** (kind 3, `Combustion C-Ring.ipt` `Hole4`): a cylinder of diameter (3) and depth
  (4) like a counterbore; whether the hole's depth counts from the plane is not known.
- **Extent 7.** In all 396 holes with a plane at 13 the plane is parallel to the sketch plane
  and lies on the side the hole runs to (1.5 to 70 mm away; in sheet metal parts by the
  thickness of the sheet). 394 of them have a `3d8924fd` at 15 too, 36 other holes a
  `509fb5cc` at 14 in place of the plane. The plane has a label in two holes.
- **Extended start** (27 true, 11 holes of the 2019 samples): the stored solid has one more
  cylinder on the other side of the sketch plane, with the diameter of the countersink or
  counterbore (`Rear Casing.ipt` `Hole4`: radius 3.765 from the plane 0.7 mm outwards).
- **Placement** `7256922c` (header B; reference transform; reference to a `ce52df3e` point;
  reference to a definition), 141 holes. The definition's type and what it refers to:
  `3a083c7b` a plane, two edge items, two parameters and two booleans (presumably the
  distances from two edges); `1ef28758` a plane and a `509fb5cc` or an edge item (presumably
  concentric with a round edge or face); `c428db42` a work point and a direction (presumably
  on a point). None of the three is decoded. The centre and the normal are in the transform
  (8): the stored solid has the hole's cylinder about that line (`Exhaust_02.ipt` `Hole1`:
  depth 3.048, the cylinder's origin 1.524 behind the frame's origin, against its normal;
  `2X-YYY Universal Fastner.ipt` with flip: along the normal).
- **Thread.** A tapped hole has a thread note `a4087e1f` whose owner is the hole feature (no
  property refers to it): at offset 14 + C a reference `owner`, two more references, then
  text16 fields: the nominal size (`4`), the designation (`M4x0.7`, `5/16-18 UNC`), the
  standard (`ANSI Metric M Profile`, `ISO Metric profile`, `ANSI Unified Screw Threads`), and
  further on more texts, 4 to 11 of them, not all present in every note: a number (`0.30`),
  the class (`6H`, `2B`), and numbers as decimal text, in `M4x0.7`: `4.219`, the size again,
  `3.663`, `3.545`, `3.422`, the minor diameter `3.242`, the tap drill `3.3` and the pitch
  `0.7` (threads per inch in inch sizes). 394 of the 1588 holes have one. The thread is not in the solid: the hole is a plain cylinder, and its diameter is the
  diameter parameter (1), which holds the **minor diameter** in the parts seen (`CHUCK JAW BASE
  RH.ipt`: M4x0.7 → 3.242, M6x1 → 4.917, both the radius of the stored cylinder; the tap
  drill 3.3 is in the note only). So the diameter parameter is the body's diameter for tapped
  holes too (438 of 483 tapped centres have that cylinder in the stored solid).

**Shell** (labelled `Shell…`, `Wandung…`, also user names; class `12963cb8`, zero in 20): a
feature with 10 properties (11 in the five files of 2027) whose property 0 is a shell side
(`b3a169e4`), 1 a face collection (`24bcb2f1`) and 3 a parameter. Studied on the 306 shells
of 296 parts, releases 2013 to 2027; the layout is the same in all. By position:

| Position | Content |
|---|---|
| 0 | shell side `b3a169e4` (header B; s16 2; u16 value): 0 (297 shells) the wall is put on the **inside** of the body's faces, 1 (9) on the **outside**. No other value occurs (Inventor also offers both sides) |
| 1 | face collection `24bcb2f1` (header B; list of references to face items `509fb5cc`): the faces that are **removed**, where the hollow is open. 0 faces in 18 shells (a closed hollow; the header flags of the collection are then 4, else 0), 1 in 104, 2 in 105, 3 in 53, up to 35. Each face item has exactly one face id (796 of 796). A chamfer has a node of this type as property 1 |
| 2 | `eff2257a` (header B; list of references): the sets of faces with a **thickness of their own**, empty in 291 shells (header flags 4). A set is a `bf8b8868`: header B; reference to a face collection; reference to the thickness parameter of those faces (30 sets in 15 shells: `IDE Male Connector.ipt`, `J9B1 Connector.ipt`, `Bottom Plastic.ipt`) |
| 3 | parameter *thickness* of the wall |
| 4 | null in all |
| 5, 9 | `d83ef271`, `0e6870ae` as in other features |
| 6 | a parameter of its own (`RDxVar…`) with the value 10 in all 306; not understood (the tolerance of an approximated offset, by its place beside 7 and 8?) |
| 7 | `a3b0404c` (header B; s16 3; u16 value): 0 in 202 shells, 3 in 104 (all shells of the files of 2015, 2020, 2021 and later than 2022, and some of every other release); not understood |
| 8 | `637b1cc1` (header B; s16 1; u16 value): 0 in all; not understood |
| 10 | 2027 only: `74768907`, ends with u32 1; not understood |

- **Which faces are removed.** A face id `03aa812c` names its face by a name table key
  (above); the entries are `56a95f20` (530), `0645c2a5` (131), `0bdc96e0` (the round of a
  fillet, 115) and `6250d222` (20, not decoded). The entry need not be read: the stored
  solid has the same link from the other side, an attribute on the face itself that holds
  the face id's `index` (section 6, "Faces that a feature refers to"). In the model as it
  was just before the shell's step, every one of the 795 face ids of the 305 shells whose
  history can be read is on exactly one face.
- **Side.** With 0 the body keeps its outer faces and a wall of the thickness is left
  behind them (`Head Tube.ipt`: a cylinder of radius 14.2875 mm, both ends removed,
  thickness 1.27: the step adds one cylinder of radius 13.0175; `Boil Over Tray.ipt`,
  `ebox.ipt`: the box of the vertices is the same before and after). With 1 the faces the
  body had become the inside of the wall and the body grows by the thickness (`VE-150
  Body.ipt`: radius 300 → 306 with thickness 6; `box.ipt`: every side but the open one
  moves out by 5; `Kettle Lid.ipt`: 12.7 → 15.24 with 2.54). The removed faces stay where
  they were on either side.
- The faces the shell made carry the name `NMx_shell_face_tag` (section 6) with the
  thickness they were offset by: the thickness parameter on every face without a
  thickness of its own (1398 of 1398 names), the parameter of its set on the others.

**Sweep** (labelled `Sweep…`, `スイープ…`, also user names; class `05daba90`, `424542cc`
on surface sweeps, zero in 5): a feature whose property 0 is a boundary patch (`22947391`),
1 a path (`a477243b`), 2 an operation and 4 an extent. It has 16 properties up to 2018, 18
in 2019 and 20 from 2020; the added ones are null. Studied on the 505 sweeps of 314 files
(93 distinct file names), releases 2013 to 2026. By position:

| Position | Content |
|---|---|
| 0 | boundary patch `22947391`: the **profile**, with bounds and loops as for an extrude (below). One bound in all 505, with 1 loop (229), 2 (275) or 4 (1) |
| 1 | the **path** `a477243b` (below) |
| 2 | operation `729abe28`: 1 new body (175), 3 join (286), 2 cut (26), 5 a surface (18, labelled `SweepSrf…`); 4 does not occur |
| 3 | a parameter of its own with the value 0 in all 505 (presumably the taper angle) |
| 4 | extent `92637d29` with the value 3 in all (its first number is 11 or 12 as on other features) |
| 6 | a body `90874d47` on the 18 surface sweeps, else null |
| 7, 15 | `d83ef271`, `0e6870ae` as in other features (no `0e6870ae` on surface sweeps) |
| 8 | `a29c84b7` (header B; s16 3; u16 value): 0 the profile follows the path alone (493), 1 path and **guide rail** (12: these have property 11). Values 2 and 3 do not occur (a guide surface, by the look of the options) |
| 9 | `31f02eed` (header B; s16; u16 value): how the profile is held along the path. 0 in 499: it turns with the path (below). 1 in 6 (`StairHandrail-L.ipt` `Sweep2` in five releases, `Rear Casing.ipt` `Sweep2`): presumably it keeps its direction; both paths seen are straight, where that makes no difference, so the meaning is not verified. The s16 is 1 in 480 sweeps and 2 in 25 (files of 2020 and later only; value 0 in all 25) |
| 10 | `5cb011e2` (header B; s16 2; u16 value): 0 in all 505; not understood |
| 11 | on the 12 sweeps with a guide rail: a second `a477243b`, the rail. Their labels have three sketches below them, the others two |
| 5, 12 to 14, 16 to 19 | null in all |

In every enumeration of this kind the s16 before the value looks like the largest value
the enumeration has in the release that made the feature (operation 5 with values 1 to 5,
4 on five older features; extent 11, later 12, with values up to 12).

| Type | Layout |
|---|---|
| `a477243b` path | header B; reference to a `cc0f7521` (23 bytes, not decoded); u8 0. Its first attribute is a `54829655` (not decoded). 27 bytes up to 2018, 31 in 2019, 35 from 2021, 39 from 2024 |
| `424eb7d7` path bound | laid out as a profile's bound `f9884c43`: header AS; list of references `loops`; from the end: reference `sketch` at −8, reference `path` at −4. Exactly one refers to each path (505 of 505), and it has one loop |

- **The path is always drawn in a 2D sketch**: the `sketch` of the path bound is a
  `90874d11` in 505 of 505, and the entries below a sweep's label are 2D sketches only (two;
  three with a guide rail). **No sweep of the corpus has its path in a 3D sketch** (42
  sweeps are in files that have a 3D sketch `3ae9d8da`; none uses it), and none takes
  edges of the body as its path other than through curves projected into a 2D sketch.
- **The path's loop** is a `a3277869` with flags 0x8 whose entity references are the path's
  pieces in order: each piece starts at the point where the one before it ends (505 of
  505), with `forward` as in a profile loop. 435 paths are open; 70 are closed (43 chains
  that end where they start, 27 a single closed curve with `start` and `end` 0). Pieces: 1
  (137 paths), 2 (39), 3 (229), 4 (41), 5 to 12 (59). Every piece that is a line, an arc
  or a circle is a **whole curve** of the sketch, from one of its ends to the other (1454
  of 1454 pieces). 17 paths have a curve of another type (`317b7346`, `f9372fd4`,
  `4507d460`: splines and ellipses, see "Ellipses and splines" in *Sketch*).
- **Where the profile stands.** The path need not start at the profile. Of the 450 solid
  sweeps whose profile and path are lines, arcs and circles: the path goes through the
  plane of the profile's sketch inside the profile's outline at one end of an open path
  (230), somewhere along an open path (94), or on a closed path (56); beside the outline
  (69: the profile is carried at that offset, e.g. a kick plate beside the line it
  follows); one path stops 5.45 mm short of the plane (`groundingPerimeter.ipt`
  `Sweep4`). A piece of the path may lie in the plane (25: the profile stands at a corner
  of the path).
- **The whole path is swept**, to both sides of the profile when it stands along the path:
  parts with such sweeps rebuild equal to their stored solid in volume and area
  (`S3.ipt`: a ring of radius 3 about a closed rounded rectangle; `Handrail-A.ipt`).
- **The profile turns with the path** (value 0 at 9): its plane stays square to the path.
  In 434 of the 450 the path leaves the plane at a right angle. 15 leave it at a slant
  (`Chip block.ipt` 29.6°, `winding_staircase.ipt` 40° and 50°, `Choke.ipt` 2.8°,
  `bpSupArc.ipt` 3.7° on a straight path, `Heat Sink.ipt` 15°): what the body is then is
  not understood. On `Chip block.ipt` (a bent pin whose path ends in the plane it started
  in) the stored solid reaches 0.176 mm below that plane; SolidCraft's sweep of the same
  profile along the same path reaches 0.457 mm below it (MAPPING.md "Sweep").

**Loft** (labelled `Loft…`, a surface loft `LoftSrf…`, also user names; class `2f54efe0`,
`af008b80` on surface lofts, zero in 12; found 2026-11-21): a feature whose property 0 is a list
of sections (`312f9e50`) and 1 an operation. It has 14 properties in every release. Studied on
the 464 lofts of 263 corpus files (185 distinct file names), releases 2013 to 2027; one file of
2008 has lofts too, with another layout, and was not read. By position:

| Position | Content |
|---|---|
| 0 | the **sections** `312f9e50`, in the order the loft goes through them: 2 (309 of the 336 solid lofts), 3 (9), 4 (9), 5, 6 or 8 (3 each) |
| 1 | operation `729abe28`: 1 new body (75), 3 join (187), 2 cut (74), 5 a surface (128, the class `af008b80`); 4 does not occur |
| 2 | a boolean, false in all 464; not understood |
| 6 | a body `90874d47` on the 128 surface lofts, else null |
| 7 | a second `312f9e50`, by the value at 10: the **guide rails** (value 0; 34 lofts, with 1 to 5 rails), the **centre line** (value 1; 53, one entry) or the centre line of an area loft (value 2; 16, one entry). Null on the other 361 |
| 8 | `04b1fcf0`: **points mapped by hand** (51 lofts), else null. Header B; a list of kind 2 of references to `cdf78ec0` (header B; a reference to a sketch curve; f64, 0 or 1 in all looked at: the curve's start or end). Looked at in `Rotor-inventor-1-blade.ipt` (2 points) and `Cooling Fan.ipt` (8); how the points pair up was not worked out |
| 9 | a boolean: **closed loop**, the last section is joined to the first (true in 5: `fairibg.ipt` `Loft1` and `Loft2`, `Prop.ipt`, `Branch.ipt` `Loft2`) |
| 10 | `e0e3e202` (header B; s16 2; u16 value): what the loft follows. 0 nothing or rails (395), 1 a centre line (53), 2 an area loft (16; these have 11 and 12) |
| 11, 12 | on the 16 area lofts: `e558f428` and `d83ef271` (not decoded: presumably the areas along the centre line) |
| 13 | the list of bodies `0e6870ae` as in other features (none on surface lofts) |
| 3, 4, 5 | null in all |

| Type | Layout |
|---|---|
| `312f9e50` list of sections | header B; a list of kind 2 of references to sections `4b3150e8`; nothing after it |
| `4b3150e8` section (also a rail, a centre line) | header B; reference to a `cc0f7521`; u8 0; reference `condition` (`3c6c1c6c`); reference `weight` (a parameter); reference `angle` (a parameter, π/2 in all but one); u32 0; a list of kind 7, empty in all 738 sections of solid lofts; u32, 1 on every section drawn in a sketch and on a point, another number on the others; reference to a boolean (false in all; null on rails). 37 bytes after header B in every release. Its first attribute is a `54829655` |
| `3c6c1c6c` condition | header B; s16 2; u16 value: 0 free (642 of the 738 sections of solid lofts), 1 (90) or 2 (6): the faces leave the section in a given direction, with the `weight` (0.25 to 2; 0 in 67 of the 96). Which condition 1 and 2 are was not worked out. A free section has the weight 0 in 614 and another weight, presumably without effect, in 28 |
| `4fd0dc2a` | header A; u32 0xFFFFFFFF; reference to a section; reference to the patch `22947391` that holds its profile |
| `0c12cbf2` | header A; u32 0xFFFFFFFF; references to a section, its weight and its angle; u32 0. One for every section |

- **A section drawn in a 2D sketch** (600 of the 738 sections of solid lofts, 34 of the 88
  rails): its `4fd0dc2a` names a patch that is laid out and bound as an extrude's profile: one
  bound `f9884c43` (its sketch a `90874d11`) with one loop (599) or two (1: a section with a
  hole, `A2.1.ipt`). The patch's own list holds one path `a477243b` for each loop.
- **A section taken from the model** (121 sections; 54 rails): the patch's list holds a
  `fc203f47` and the patch has no bound. The label of the loft then has an edge item
  `375c6982`, a `b382a87c` or a 3D sketch `3ae9d8da` among its children where a 2D sketch
  stands otherwise: edges of the body, a face of it, curves of a 3D sketch. Not decoded.
- **A section that is a point** (17) has no `4fd0dc2a`.
- The children of the loft's label are the sketches (and the entries above) of its sections,
  rails and centre line.
- Of the 336 solid lofts 135 have every section drawn in a 2D sketch, all conditions free,
  no rails, no centre line, no mapped points and no closed loop (49 new body, 33 cut, 53
  join; 2 more are switched off); 19 more have that and a condition.
- **What the body is** between two free sections, from the stored solid: a ruled surface.
  Pieces of the two outlines are paired, and where a line faces an arc the points are paired
  by equal fractions of the length along each (`Wednsday02-09-2026.ipt`: a square of 50 mm
  to a circle of 25 mm, 25 mm apart; the stored solid has 34299.94 mm³, its four side faces
  fitted within 0.004 mm; pairing by length gives 34302.21 mm³, pairing by the parameter of
  a rational arc 34258.49). Between two circles it is the cone through both
  (`Beveled Sleeve.ipt`, `P FLange.ipt`), between two rectangles four planes
  (`Talon for encoder.ipt`): the rebuilds of these parts equal their stored solids.

**Split** (labelled `Split…` in all; class `baa87183`): a feature with 10 properties
in every release, the first a `b8e19019`. Studied on the 634 Splits of 417 corpus parts
(releases 2011 to 2026), 2026-11-21. By position:

| Position | Content |
|---|---|
| 0 | `b8e19019` (header B; s16 3; u16 value): **what the split does**. 1 trims a solid: what lies on one side of the tool is removed (441). 2 divides faces (164; these have property 2). 3 divides a solid into two bodies (29; these have property 9) |
| 1 | a boolean `90874d28`, false in all 634; not understood |
| 2 | face collection `24bcb2f1`: the faces to divide, on value 2 only; else null |
| 3 | `b8e19017` (header B; s16 4; u16 value): **the kind of tool**. 1 curves of a 2D sketch (106), 2 a work plane (480), 3 a surface body (40), 4 (8, only with value 2 at position 0; the patch at 4 then lists a `fc203f47`, not looked at) |
| 4 | boundary patch `22947391`. Tool 1: its list holds one path `a477243b`, laid out and bound to its sketch as a sweep's path (a path bound `424eb7d7` with one loop of entity references). Else its list is empty |
| 5 | tool 2: the work plane `ce52df42` (an origin plane is one too); else null |
| 6 | `402a8f9f` (header B; 8 bytes 0; u8): **the side that is removed**, on a trim (below). 0 in every Split with value 2 or 3 at position 0 |
| 7 | `d5daaa83` (header B; list of kind 2 of references): one reference in all 634, the body `90874d47` the split works on |
| 8 | tool 3: the surface body, a `90874d47` (24) or an `eb9e49b0` (16); else null |
| 9 | value 3 at position 0: the list of bodies `0e6870ae` with two references, **the two bodies the split makes** (new body nodes; the body at 7 is in no later feature's list). Else null |

- **A trim by a plane** (value 1 at 0, tool 2; 387). With n = `dir_u` × `dir_v` of the work
  plane's record: side 0 leaves the part of the body on the side n points away from, side 1
  the part on the side n points to. Read from the history kept with the stored solid (the
  body after the Split's own step, vertices and points on edges against the plane): 101
  Splits with side 0 lie on the side against n and 118 with side 1 on the side along n, in
  173 parts (96 file names), none the other way. Not decided by that: 155 Splits without a step of their
  own, 5 in parts without a readable solid, and 8 in parts of several bodies, where bodies
  the Split does not name (position 7) lie on both sides.
- A trim removes everything on that side, also when the body is then in several pieces;
  the part has the same number of bodies before and after it (1 → 1 in 213 Splits).
- **The members of frames** made by the add-in (`Split1` after `Body` and `Driven Length`,
  see *Client features*) are trims by a plane like any other, with side 0. In 73 parts
  the history kept with the stored solid has no step in which they changed the solid (the
  table in "The history behind the model"): the plane touches the member's end or misses
  it. In others the same feature cuts the end at an angle (`CE-5.2.3-01-001.ipt`,
  `A3.3-01-002.ipt`: four Splits, 11 % of the volume).
- **A split into two bodies by a plane** (value 3 at 0, tool 2; 24 Splits of 15 file
  names). The first body of the list at 9 is the piece on the side n points to, the second
  the piece on the other side (each body read as it was made, 24 of 24). Their labels are
  the names in the `Solid Bodies` folder (`Solid2`, `Solid3`; `core`, `top` in `Arm -
  mounting v2.ipt`); the body at 7 (`Solid1`) is gone after the Split. A later Split names
  one of the pieces at 7 (`5P.00.01.01-IB-VTP-Body.ipt`: `Split2` to `Split8` in a chain).
- Tool 1 (curves of a sketch) trims (15: `Shell.ipt`, `Upper - Front.ipt`, `3inch
  OmniWheel.ipt`, `Servo mount top v2.ipt`, `Nut Thin Nylock.ipt`; side 1 in 14) and divides
  into two bodies (4). The curves are extended along the sketch's normal into the tool.
  Which side the side byte names is not worked out (14 of 15 have the same value).
- Tool 3 (a surface body) trims in 39 Splits (`Rim.ipt`, `MyBoxEdgeWB.ipt`, mould parts)
  and divides into two bodies in 1; the side was not worked out.

Profile of an extrude:

| Type | Layout |
|---|---|
| `22947391` boundary patch | referenced by the feature and by its bounds |
| `f9884c43` bound | header AS; list of references `loops`; from the end: reference `sketch` at −8, reference `patch` at −4. All bounds whose `patch` is the feature's boundary patch form the profile (one bound in every feature seen). |
| `a3277869` loop | header A without its last two fields: 6 bytes; reference; u32 `flags` (at offset 10); `C` bytes; then a list of references to entity references; u32 `position` (0 for the first loop of its bound, 1 for the next, ...); u32 |
| `90874d13` entity reference | at offset 18 + C: u32 `entity` , u32, u32, u32 `start`, u32, u32, u32 `end`, u32, u8 `forward`, reference sketch. `entity`, `start` and `end` are entity-attribute numbers in that sketch: the curve and the two points between which the loop runs along it. |

**Loops.** A loop is a closed chain: each entity reference is one piece of a sketch curve, from
its `start` point to its `end` point, and the next piece starts where it ends (5306 of 5313 loops
of lines, arcs and circles in 1110 distinct parts; the 7 others belong to surface features and
one part). The piece need not be the whole curve: the points are any points of the sketch that
lie on the curve, e.g. where another curve crosses it (`KickplateVessel.ipt`: a line from 0 to
850 mm used from 845 to 850).

- `forward` is 1 when the piece runs in the curve's own direction (a line from its first point to
  its second; an arc or circle counter-clockwise), 0 when against it. It agrees with `start` and
  `end` in every whole line and arc (11248 + 1298 forward, 3777 + 1135 backward; 15 lines
  disagree). On a circle or on a piece of an arc it is the only thing that tells which of the
  two ways from `start` to `end` is meant.
- A circle that is a loop by itself has no points: `start` and `end` are 0.
- `flags` bit 0x8: set on an **outer** loop (the outline of an area that belongs to the profile),
  clear on an **inner** loop (a hole). The first loop of a bound always has it. Of 1009 inner
  loops 1004 lie inside an outer loop of the same bound. Bit 0x10 is set on some loops; its
  meaning is not known.
- Outer loops overlap and nest freely: `Joint.ipt` has a rectangle and a circle about each of
  its ends as three outer loops (the solid is the slot shape they cover together), `Exhaust.ipt`
  a disc and a smaller disc inside it. So the profile is the area the outer loops cover together,
  less the holes; an outer loop inside a hole is material again (8 seen).
- An inner loop that lies beside its outer loop and not in it occurs (5 seen, `KickplateVessel.ipt`:
  a thin half ring as the outer loop and the half disc it bends around as an inner loop; the
  solid is the half ring). It takes nothing away.

Fillet:

| Type | Layout |
|---|---|
| `1b48e9da` fillet sets | header B; list of references to sets |
| `aad64116` one set | header B; reference `edges` (edge collection); reference `radius` (parameter) |
| `90874d51` edge collection | header B; list of references to edge items. Also property 0 of a chamfer |
| `375c6982` edge item | header B; list (kind 2) of u32: the `index` values (header A) of edge ids |
| `90874d53` edge id | header A; from the end: u32 `key` at −4 (low 31 bits) |

## 5. How edges are named

Inventor does not store "the edge at these coordinates". An edge id carries a key into the
**name table**, and the table entry says what made the edge.

| Type | Layout |
|---|---|
| `cce92042` name table | 6 bytes; reference; u32; u32 count; count × (u32 key, reference entry). A file may have several, see below. |
| `9bb4281c` entry made by a sketch entity | 6 bytes; u32; list of references; 7 × s32; reference, u32; reference, u32; u8; list (kind 2) of (u32, u32) `makers`; u32 n, n × (reference, u32, u8); list (kind 2) of (u32, u32); reference, u32; then u32, u32 `entity`, u32 `kind` |

**A key belongs to one table.** A part can have several tables with entries, and they use
the same keys for different things (`WallMount.ipt`: node 4 with 54 entries and node 545 with
11, both with keys 1 to 11; in the first, key 1 is the end cap of `Extrusion1`, in the second
the end cap of `Extrusion3`). Of 128 distinct parts with fillets 88 have a second table with
entries, 76 of them with keys that the first table has too. So wherever a key is stored the
reference to its table stands in front of it: an edge id ends with (reference `table` at −8,
u32 `key` at −4), and entries name other entries as (reference, key). Every edge id of those
128 parts refers to the first table (node 4). What the other tables are for is not known.

`makers[0][0]` is the `index` of the feature that made the edge, `entity` the entity-attribute
number in that feature's sketch. `kind`:

| Kind | Edge |
|---|---|
| 18 | the edge swept by a sketch **point** along the extrusion |
| 10 | the edge a sketch **line** leaves on the end cap |
| 2 | the same on the start cap |
| 4106 (0x1000 + 10) | on a symmetric extrude: the line's edge on the cap of the far (negative) side |

The entity of kinds 10, 2 and 4106 can also be a sketch **circle or arc**: the edge is then that
curve on the cap.

**`f4360d18`** is laid out like `9bb4281c` (same fields in the same order, `makers`, `entity` and
`kind` with the same meaning). Evidence: read that way, the edge it names projects onto the
reference line that links to it in 2817 of 3237 lines of 1118 distinct parts whose maker is an
extrude that was rebuilt and whose entity is a point or a line (`9bb4281c`: 256 of 353). What
sets the two types apart is not known. The
misses of both types are not explained yet (an edge that later features cut shorter is one
cause: the entry still names the whole sketch line).

All entry types seen start alike: 6 bytes; u32; a list of references; 7 × s32. In `9bb4281c`,
`f4360d18` and `bf32e0a6` two pairs (reference to the name table, u32 key of another entry)
follow, then a u8.

**`bf32e0a6`** names an edge as the place where two faces meet; it has no sketch entity and
no kind. After the common start, the two pairs and the u8: a kind-2 list of (u32, u32)
`makers` (none to three; as in the other entries); u32 m, m × (reference to the name table,
u32 key, u8); u32 n (2 in every entry); n × (reference to the name table, u32 key) `faces`.
Read like this every one of the 5760 entries of 128 distinct parts ends exactly at the end
of its node.

- `faces`: the keys of two entries that name **faces** (below): the edge ran where those two
  faces met when the feature that uses the edge was made. The faces may be gone from the
  final body. The pairs of face entry types seen most: `0bdc96e0` + `56a95f20`, `56a95f20`
  twice, `0645c2a5` twice, `0645c2a5` + `8e5d4198`, `357d669c` + `8e5d4198`.
- The m keys in front are face entries too, faces of the maker that touch the edge, each
  with a u8 (1 to 5 seen; `WallMount.ipt`: the swept face with 4 on the edge at its far
  end, with 5 and the cap with 3 on the edge that a `f4360d18` entry names). Not used.
- The two pairs after the common start hold keys of entries of type `05c619b6` (not
  decoded): neighbouring edges of a loop share one of them (`WallMount.ipt`: 59 and 60, 60
  and 62, 62 and 64, ...), a closed edge has the same key twice. Presumably the two ends of
  the edge.
- Evidence for the meaning: the round that a fillet left for such an edge in the stored
  solid (section 6, "Names on faces") lies against the two faces named: a ball of the
  fillet's radius with its centre on the axis of that round touches both surfaces, where
  the surface of a face is taken from the face of that name in the stored solid, or built
  from the sketch entity it names. 9 parts (5 distinct) whose fillet edges are all named
  this way rebuild equal to their stored solid with the edge taken where the two surfaces
  meet (`Chip 15 x15.ipt` in five releases, `WallMount.ipt`, `Turbine Bearing.ipt`).

**`56a95f20`** and **`0645c2a5`** name a face made from a sketch entity. After the common
start (6 bytes; u32; list of references; 7 × s32): a kind-2 list of (u32, u32) `makers`;
u32 s, s × 8 bytes (s is 0 in most entries, up to 3 seen; not understood); u32 (0 in 98 %);
u32 `entity`; u32 `kind`; then one u32 (0, rarely 1 or 2) in `56a95f20`, seven or more u32
in `0645c2a5`. The makers are as on the faces of the stored solid: the last one is the
feature that made the face, with 0xFFFFFFFF as its second number; before it stand the
features that copied it with the number of the copy (`Turbine Bearing.ipt`: (`Mirror1`, 2),
(`Extrusion2`, 0xFFFFFFFF)). `entity` is the entity-attribute number in the feature's
sketch, as for edges. `0645c2a5` stands where the stored solid names the face with
`NMx_Sweep_Generated_Brep_tag`, `56a95f20` where it uses `NMx_Generated_Brep_tag`; parts of
one release have either, so it goes with the release the feature was made in, not the one
the file was saved in. `kind`:

| Kind | Face |
|---|---|
| 20 | the face swept by a sketch **curve** (line, arc, circle) |
| 12 | the end cap (entity 0) |
| 4 | the start cap (entity 0) |
| 4116, 4108 (0x1000 + 20, + 12) | as 20 and 12, by analogy with edge kind 4106; not checked |

Other kinds occur (132, 2052, 1028, 260) and are not understood. Evidence: the faces of the
stored solid carry the same three numbers (section 6, "Names on faces"): of 6692 entries with
one maker in 1200 parts, 5048 have a face with exactly their (feature, entity, kind) in the
final body; the others name faces that later features removed.

**`0bdc96e0`** names the face a fillet or chamfer left: after the common start a kind-2 list
`makers` (the `index` of the fillet or chamfer), u32 s and s × 8 bytes as in `56a95f20`
(s = 0 in 1169 of 1170 entries), u32 `key`: the name table key of the edge that was rounded
or cut.

**`8e5d4198`** names such a face in the way the stored solid's `NMx_blend_tag` does: `makers`;
u32 s, s × 8 bytes; u8 a; u32 m; m × u32 `key`; then more bytes (13 zeros in most). With
a = 1 and m = 1 it is the round of the one edge `key` (`bar.ipt`: the rounds of `Fillet1`
that the edges of `Fillet2` are named by). The key need no longer be one of the feature's
edge ids: after an edit the feature's edges have new keys and the face names keep the old
ones (`bar.ipt`: 11539 and 11544 against the edge ids 235260 to 235269).

**Edge items without ids.** An edge item `375c6982` can have an empty list. The edge is
still rounded: `Clutch Shoe - 2.ipt` `Fillet4` has 30 items, 18 of them empty, and the
stored solid has its rounds for the 12 keys the other items give and for 8 more keys that
no edge id of the file has. So an empty item is an edge whose name the feature has lost,
not an edge that is gone; which of the rounds belongs to which item is not stored.

`90f4820a`, `2e04a208`, `357d669c`, `31d7a200`, `ae0e267a` (the wall of a hole) and others also
start with the common fields and a `makers` list; they are not decoded.

Other entry types (`05c619b6`, `22178c64`, `40236c89`, `6e2bcb60`, `ff46726c`) and other kinds
exist and are not understood yet.

## 6. The stored solid

Found by studying the bytes of the sample files only (4985 parts, releases 2016 to 2026). The
layout below is the same in every release seen; only the version number in the stream differs.
The releases 2008 to 2013 write the same stream under another text; what differs is in "The
stream of releases 2008 to 2013" below.

### Where it is

`PmBRepSegment` is read like any segment (section 2). Exactly one of its nodes has the type
`f645595c`; it holds the solid. The node starts with 14 bytes, then the ASCII text
`ASM BinaryFile4` (15 bytes, no length in front), then four u32: a version (22100 for Inventor
2016, 22200 for 2017, ... one hundred per release, 22900 for 2024, 23100 for 2026), 0, a count
and 3 or 5. After that the node is a **tagged stream** up to its end marker; a few bytes follow
the marker (17 or 18) and are ignored.

### The tagged stream

Every value starts with one tag byte that says what follows:

| Tag | Value |
|---|---|
| `04` | s32 |
| `06` | f64 |
| `07` | text: u8 length, bytes |
| `08` | text: u16 length, bytes |
| `12` | text: u32 length, bytes |
| `0A`, `0B` | a two-valued flag, no bytes. What the two values mean depends on the field (below) |
| `0C` | reference: s32, the number of a record, −1 = none |
| `0D` | record name, last part: u8 length, bytes |
| `0E` | record name, a leading part: u8 length, bytes |
| `0F`, `10` | open and close a nested group (inside spline records) |
| `11` | end of the record |
| `13` | position: 3 × f64 |
| `14` | direction or vector: 3 × f64 |
| `15` | s32 (an enumeration inside spline records) |
| `16` | 2 × f64 |
| `17` | 8 bytes (a 64-bit number; one occurrence) |

Tags `13`/`14` carry lengths in **cm**. One more tag byte occurs, `09` (a long text, in five parts of 2019:
"Open questions"); no others in the corpus; the lengths above
are confirmed by every stream of the corpus parsing exactly up to its end marker.

The stream starts with three texts (`Inventor`, `ASM 229.6.0.65535 NT`, a date) and three f64
(10, 1e-6, 1e-10 in every file: millimetres per unit and two tolerances). Then **records**
follow. A record is: its name (zero or more `0E` parts, then one `0D` part, written here joined
with `-`, e.g. `plane-surface`), its fields, and tag `11`. Records are numbered from 0 in stream
order; the first one (`asmheader`) is number 0. A reference is such a number.

The stream has three parts:

1. the records of the current model, starting with `asmheader`;
2. the name `Begin-of-ASM-History-Data` (not closed by `11`: the fields of a `history_stream`
   record follow directly), then `delta_state` records;
3. in most files the name `End-of-ASM-History-Section` (again not closed), then copies of
   records of earlier states of the part, and finally the name `End-of-ASM-data`.

Only part 1 describes the final body. The record numbers in part 1 are consistent on their own.
Record names ending in `attrib` are attributes hung on other records (naming of faces and
edges, colours); they are not needed for the shape. See "Names on faces" below.

### The stream of releases 2008 to 2013

Worked out 2026-11-27 on the 731 corpus parts of those releases (2008: 17, 2009: 6, 2010: 6,
2011: 110, 2012: 419, 2013: 173). Their solid node is the tagged stream described above, with
the same tags (every one of the 731 streams parses to its end marker with the tag table
above, the history behind the model included), the same three texts and three f64 at the
start (10, 1e-6, 1e-10) and the same record names. What differs:

- **The text.** In place of `ASM BinaryFile4` stands `ACIS BinaryFile`: 15 bytes as well, no
  length in front, followed by the same four u32. The version is 21300 for Inventor 2008 and
  one hundred more per release (21400, 21500, 21600, 21700, 21800 for 2013; 21900 for 2014,
  the first release with the text `ASM BinaryFile4`). The second u32 is 0, the third the
  count, the fourth 19, 9, 25, 9, 5, 13 for the six releases.
- **In front of the text** lie 14 bytes from 2011 on, as in the later releases, and 22 bytes
  in 2008 to 2010 (u32 0, u16, u32 6, u32 29, u32 14, u32 24 / 30 / 36 by release).
- **The three marker names** say `ACIS` for `ASM`: `Begin-of-ACIS-History-Data`,
  `End-of-ACIS-History-Section`, `End-of-ACIS-data`. The second text of the stream still
  starts with `ASM` (`ASM 217.0.2.230 NT`; in 2008 `ASM 13.0.0.5500 NT`).
- **`coedge`** of the versions 21300 to 21700 (2008 to 2012) has no s32 between the `loop`
  reference and the `pcurve` reference: after the common fields it is 4 references, the flag
  and 2 references. From 21800 (2013) the s32 is there, as later. Counted over all records of
  the 731 streams: 142 098 coedges without it in 21300 to 21700 and none with it; 313 101
  with it in 21800 and none without.
- **`tcoedge-coedge`** follows its coedge: in 21300 to 21700 the record ends after the two
  f64 and the reference (5376 records, no exception); from 21800 an s32 and, in most, more
  fields follow them, as later.
- **The node that says what a body is** (`cc0f7521`, "Which bodies are the part") is 27 bytes
  in 2008 to 2010, not 23: a u32 (6 in every one seen) lies after the u16, so the `index` is
  at offset 10, the kind at 14, the reference at 15 and the identifier at 19. All 27
  descriptors of the 22 such parts that have one name a `body` record of their stream by that
  identifier. From 2011 on the node is as described below. Its last u32 is 24, 30, 36 for
  2008 to 2010, 37 for 2011 and 38 for 2012 and 2013.

Every other record of the topology and of the analytic geometry (`body`, `lump`, `shell`,
`face`, `loop`, `edge`, `vertex`, `point`, `tedge-edge`, `tvertex-vertex`, `transform`,
`plane-surface`, `cone-surface`, `sphere-surface`, `torus-surface`, `straight-curve`,
`ellipse-curve`) has, in all six versions, the same sequence of tags as in the later releases
(compared with 200 parts of 2014, 2015, 2016, 2019 and 2022), and so have `history_stream`
and `delta_state`.

Not settled: the insides of some spline records of the versions 21300 and 21400 (2008,
2009). In 4 of the 29 parts of 2008 to 2010 definitions named `blend_int_cur`, `par_int_cur`,
`rb_blend_spl_sur` or `rot_spl_sur` are not read by the layouts of "Spline curves" and
"Spline surfaces", which read those kinds in the later releases; their bytes are not worked
out. No part of 2011 to 2013 shows this.

### Topology records

Every record below starts with three common fields: reference `attribute` (first attribute or
none), s32, reference (none in every record seen). The fields after those:

| Record | Fields |
|---|---|
| `body` | reference `lump` (first), reference `wire`, reference `transform` |
| `lump` | reference `next` lump, reference `shell` (first), reference `body` |
| `shell` | reference `next` shell, reference `subshell`, reference `face` (first), reference `wire`, reference `lump` |
| `face` | reference `next` face, reference `loop` (first), reference `shell`, reference `subshell`, reference `surface`, flag `sense`, flag `sides`; when `sides` is `0A` one more flag follows |
| `loop` | reference `next` loop, reference `coedge` (first), reference `face` |
| `coedge` | reference `next`, reference `previous`, reference `partner`, reference `edge`, flag `sense`, reference `loop`, s32 (from 2013; not in 2008 to 2012), reference `pcurve` |
| `edge` | reference `start` vertex, f64 start parameter, reference `end` vertex, f64 end parameter, reference `coedge`, reference `curve`, flag `sense`, text (`unknown`, `tangent`, `convex`, ...) |
| `vertex` | reference `edge`, s32, reference `point` |
| `point` | position |
| `transform` | (only the first two common fields) 3 vectors (matrix rows), vector (translation), f64 scale, 3 flags. Every one seen is the identity (rows 1 0 0, 0 1 0, 0 0 1, no translation, scale 1, flags `0B`) |

A stream has a `body` record for every body; they are not chained, find them by name. Parts
without a body exist (6 % of the corpus), and parts with up to 131.

### Which bodies are the part

Not every body in the stream is a solid of the part. `PmBRepSegment` has one node of type
`cc0f7521` per body (23 bytes in every release from 2011 on; 27 in 2008 to 2010, see "The
stream of releases 2008 to 2013"):

| Offset | Content |
|---|---|
| 0 | u32 (0 in nearly all), u16 |
| 6 | u32: the `index` (header A) of the body's node `90874d47` in `PmDCSegment`; 2 on the solid of a single-solid part |
| 10 | u8 **kind**: 0 or 3 |
| 11 | reference to the node holding the solid (0 when the part has no body) |
| 15 | s32: the body's **identifier** = the s32 among the common fields of its `body` record (−1 when the part has no body) |
| 19 | u32 (40 to 44, rising with the release) |

Kind 0 marks the solid bodies of the part: every such body checked (1188) is closed and made of
one-sided faces, and a part with one solid has exactly one. Kind 3 bodies are something else:
surfaces (open, with one- or two-sided faces) and also closed bodies, among them inside-out
ones (in `Fan Cover Mold_LR-100-36.ipt` a cylinder with all normals pointing inwards next to the
real solid). What exactly they are for is not known; they are not part of the final solid. A
few bodies have no such node at all (open ones in the cases seen).

How the pieces relate (each statement checked on a fifth of the corpus without exception
unless a number is given):

- **Flags.** For every `sense`: `0B` = forward, `0A` = reversed. Face `sides`: `0B` = the face
  bounds material on one side (a solid); `0A` = a face of a surface body.
- **Edge.** Its curve is parametrised as in "Geometry records". A forward edge runs from
  curve(start parameter) at its start vertex to curve(end parameter) at its end vertex, with
  start < end. A reversed edge runs against the curve: its start vertex lies at
  curve(−start parameter), its end vertex at curve(−end parameter). An edge with the same start
  and end vertex and a curve is a closed curve (a full circle). An edge without a curve has the
  same start and end vertex: it is a point (the tip of a cone, the pole of a sphere).
- **Coedge.** The use of an edge in one loop. Forward = along the edge from start to end.
  Following `next` walks the loop: the end of each coedge is the start of the next (359 005 of
  359 005). `partner` is the coedge of the neighbouring face on the same edge and has the
  opposite sense; in a closed solid the partner's partner is the coedge itself. A coedge without
  a partner is a free edge of a surface body; a ring of four partners occurs where the body touches
  itself along the edge ("Edges where the body touches itself" below).
- **Loop.** A face has one or more loops chained by `next`; outer boundary and holes are not
  told apart. Seen against the face's outward normal, a loop runs with the face on its left
  (counter-clockwise around the face, clockwise around a hole).
- **Face.** The outward normal (pointing out of the material) is the surface normal when `sense`
  is forward and its opposite when reversed.
- **Shell, lump.** Faces of a shell are chained by `next`, the shells of a lump too. A lump is
  one connected piece of material; a body with more than one lump occurs. A lump with more
  than one shell (2 % of the parts, up to 5 shells; closed hollow sections of welded frames)
  has one outer shell and voids inside it. In 98 of the 99 such lumps of the corpus the
  **first** shell is the outer one: the box around its vertices contains the boxes of the
  others with room on every side. The faces of a void follow the rule of all faces: their
  outward normal points out of the material, here into the void. The one other lump
  (`NSK 30BER20HV1V.ipt`, a bearing) has two shells of which neither contains the other; what
  that means is not known.

**Tolerant records.** `tvertex-vertex`, `tedge-edge` and `tcoedge-coedge` (168 of 4985 parts)
stand where a `vertex`, `edge` or `coedge` would and start with the same fields. They mark
places where the pieces do not meet exactly; the extra fields say by how much:

| Record | After the fields of the plain record |
|---|---|
| `tvertex-vertex` | f64 (−1 in every record), 2 × f64: the tolerance in cm (the two are equal; 4e-11 to 0.043, mostly below 1e-4), in a fifth of the records one more s32 (0) |
| `tedge-edge` | f64: the tolerance in cm (up to 0.026), s32 (a version, e.g. 22300), in a fifth of the records one more s32 |
| `tcoedge-coedge` | 2 × f64 (a parameter range), reference, s32, then a curve of its own written out in place (`null_curve` names or an `intcurve` with its definition group, which counts in the numbering of groups); not decoded past the s32 |

The edge of a tolerant coedge still has its `curve`; the vertices of a tolerant edge lie
within the tolerances of its curve.

### Edges where the body touches itself

In 115 parts of the corpus (66 distinct names, releases 2014 to 2026) a solid body has edges
whose coedges do not come in twos: 868 such edges. All coedges of such an edge lie in **one
shell** of one lump (868 of 868): these are not two bodies or two lumps on one edge record.

- **694 edges, in 113 of the parts: four coedges.** `partner` leads round all four and back
  (a ring of four); the senses alternate (forward, reversed, forward, reversed; 694 of 694);
  every face is one-sided. The curve is a line (506) or a circle or ellipse (188); the four
  coedges belong to four faces (353 edges), three (285) or two (56).
- **174 edges, in 4 parts: three coedges (132) or one (42)**, always with a two-sided face
  (`sides` = `0A`) among them: a face of a surface hangs on a solid body. Not decoded further.

**What the ring of four is.** The body touches itself along the edge: two pieces of material
meet there with two gaps between them (two blocks edge to edge, a hole or a rod that touches
a wall along a line, the balls of a bearing in their grooves). Checked on all 694 edges by the
direction in which each face leaves the edge (normal × direction of the coedge, and for
faces that leave in the same direction a point a little way into each face):

- Followed by `partner`, the four faces go **round the edge counter-clockwise seen against
  the direction of the edge** (the right-hand rule about start → end). 682 edges strictly; on
  the other 12 (3 names) two of the faces leave in exactly the same direction (two faces
  lying on each other: a gap or a wall of no thickness), which fits the order too.
- **The material lies between a reversed coedge and its partner**, a gap between a forward
  coedge and its partner. This follows from the order and the rule for a face's side
  (the material is behind the face), and holds on all 694.
- The two pieces of material take up less than half a turn each on 347 edges; on 335 one
  takes more (a ball in its groove: 180.03° and 179.83°, the gaps 0.07° each).
- The faces at the edge: plane and cylinder (358: tangent along a line), four planes (105),
  cylinder and torus (90), sphere and torus (52: ball bearings), plane and cone (42),
  cone and cylinder (25), four cylinders (14), others (8).

**A face on both sides.** On the 662 edges without a loop on both sides of a gap (below),
the two coedges of a piece of material lie in two loops on 966 of the 1324 pieces. On 358
they lie in one loop of one face: the face carries on across the edge, where
something touches its outside, and its loop runs there and back along the edge. Such a loop
has only these two coedges on 136 pieces (a closed line across the face; on a sphere a
circle: 52) or runs on (a spur from the boundary into the face: 174; 48 are the seam of a
cylinder or cone, or a cut from a hole of a plane to its outer boundary). In the same way a
loop holds both sides of a **gap** on 32 edges (16 names): a round pocket whose bottom
touches the face below it has the line in its loop twice, with a piece of material on either
side. No edge has both (694 of 694): a loop on both sides of a piece and a loop on both
sides of a gap.

After the two pieces are told apart the faces of a shell may fall into several closed sets
(up to 20 in one shell; 34 of the 113 parts): the pieces of such a lump hold together only
along edges.

### Names on faces

The first common field of a topology record refers to its first **attribute**, a record whose
name ends in `attrib`. Every attribute starts with: reference (none), s32 (−1), reference
`next` attribute of the same owner, reference `previous`, reference `owner`. Among them are
the names that tie faces, edges and vertices of the final body to the features of the design
segment. Up to Inventor 2022 each kind of name is a record name
(`NMx_Generated_Brep_tag-NMx_Brep_Name_tag-NMx_Brep_tag-NamingMatching-attrib`, written
here by its first part); in the files of 2024 and 2026 the record is `ATTRIB_CUSTOM-attrib`
and starts, after the five fields above, with a text that says the kind (`INV_NMX_GEN_TAG`,
`INV_NMX_BLEND_TAG`, `INV_NMX_SWEEPGENERATED_TAG`, `INV_NMX_HOLE_TAG`, ...) and an s32 (1);
what follows is the same as in the named records.

A name is: s32 version (40 to 44, rising with the release); s32 n; n × (s32 `feature`,
s32 `instance`): the **makers**; then numbers that depend on the kind. `feature` is the `index`
(header A) of a feature node. The last maker is the feature that made the face and has
`instance` −1; makers before it are features that copied the result: a pattern or mirror
(then `instance` is the number of the copy, 2, 3, ...), a derived part or a `TaggingFeature`.
A face a feature made itself has one maker.

| Kind | After the makers | Meaning |
|---|---|---|
| `NMx_Generated_Brep_tag` (`INV_NMX_GEN_TAG`), on faces, edges and vertices | s32 `entity`, s32 0, s32 `kind` (more numbers in longer variants) | made from a sketch entity: the same `entity` and `kind` as in the name table entries `56a95f20` (faces: 20 swept by a curve, 12 end cap, 4 start cap) and `9bb4281c` (edges: 2, 10, 18) |
| `NMx_Sweep_Generated_Brep_tag` (`INV_NMX_SWEEPGENERATED_TAG`), on faces | s32 `entity`, s32 0, s32 `kind`, five more s32 (0 in most; 1 and 4096 on the faces of a symmetric extrude) | the same, in the parts whose name table uses `0645c2a5` (`Turbine Bearing.ipt`, `Small Burner.ipt`, `bar.ipt`) |
| `NMx_edge_blend_tag`, on faces | s32 `key` | the face a fillet or chamfer left where the edge with that name table key was |
| `NMx_blend_tag` (`INV_NMX_BLEND_TAG`), on faces | s32 a, s32 m, m × s32 `key`, then more numbers (four zeros in most) | with a = 1 and m = 1: as `NMx_edge_blend_tag`. a = 2 occurs with keys that no edge of the feature has, and m = 2 on `Rule Fillet` features; not understood |
| `NMx_vertex_blend_tag`, `NMx_entity_entity_blend_tag` | | faces of a fillet at a corner or between two faces; not decoded |
| `NMx_shell_face_tag` (`INV_NMX_SHELL_TAG`), on faces | s32 `source`, f64 `thickness` (cm), s32 `side`, s32 (3; 1 or 2 on some faces of shells with thicknesses of their own) | a wall face a shell made, see *Shell* in section 4. `source` is the number the shell gave the face it was offset from (below). `side` is 0 on every such face of an inside shell; an outside shell makes faces with 0 and with 1 from the same source |

Both blend kinds occur in files of every release; which one a face gets is not known (the
feature's age is a guess). Evidence for `key`: in 1500 distinct parts, the face named
(fillet or chamfer index, key of one of its edges) exists for 3506 of 4693 filleted edges and
is a cylinder (1392), a torus (1216), a sphere (88) or a spline surface (1240); the radius of
the cylinder, the tube or the sphere equals the fillet's radius parameter on all but 8 torus
faces. For chamfers the face is a cone (278) or a plane (77). The edges without such a face
are those whose round a later feature removed, and those of features that were copied
(more than one maker). A fillet also has rounds for keys that none of its edge items has:
the edges it rounded along with a picked one because they run on smoothly from it, and
the edges of items that lost their ids (section 5). A round as wide as the face beside it
takes that face away altogether: the stored solid then has the round between two other
faces and no face with the swept face's name (`WallMount.ipt`: 3.175 mm rounds on both
sides of a wall 6.35 mm thick; `bar.ipt`: 15 mm rounds on both sides of a 30 mm plate took
every side face, with them the rounds of `Fillet1`). Other kinds (`NMx_Hole_Brep_tag`, `NMx_Sweep_Generated_Brep_tag`,
`NMx_Matched_Entity`, `NMx_shell_face_tag`, `NMx_mold_tag`, ...) follow the same start and
are not decoded.

### Faces that a feature refers to

A feature that takes a face as input (the faces a shell removes; presumably every face item
`509fb5cc`) leaves a link on that face in the stored solid: the attribute
`NMx_Matched_Entity` (2024 and later: `ATTRIB_CUSTOM-attrib` with the text
`INV_NMX_MATCHED_ATTRIB`). It starts like a name: s32 version; s32 1; (s32 `id`, s32 −1);
then s32 `key`, s32 (1 in all on shell faces; 0 occurs elsewhere). `id` is the `index`
(header A) of the face id `03aa812c` in the design segment and `key` the name table key
that the face id ends with (equal in 795 of 795 faces removed by shells).

- The attribute is made in a history step of its own before the step of the feature that
  uses the face (`Head Tube.ipt`: the extrude's step, then a step that only adds the two
  attributes for the face ids 58 and 60 on the two caps, then the shell's step).
- A feature also hangs such attributes on faces with its own `index` as `id` and a
  number of its own as `key` (a shell on every face it offsets; that number is the
  `source` in the names of the wall faces). So an `id` is a face id or a feature.
- The faces a shell removes are not removed from the stream when a wall stands around
  them: the record stays and becomes the rim of the wall (in 241 of the 287 shells with
  removed faces every such face record is still part of the model after the step).

### Edges that a feature refers to

The same attribute (`NMx_Matched_Entity`, `INV_NMX_MATCHED_ATTRIB`) ties the **edge ids** of
the design segment to edges: `id` is the `index` of an edge id `90874d53`, `key` the name
table key it ends with, and the owner is an `edge` (or `tedge-edge`) record. Found on the
2456 parts (1157 names, releases 2014 to 2027) whose history can be read and that have a
fillet or chamfer with edge items; 6351 such features.

- The attributes are made in a step of their own before the feature's step and removed in
  the feature's step (`Handle.ipt`: extrude; a step that adds the attributes of the edge ids
  62 and 64, keys 4 and 7, on two circular edges; the step of `Chamfer1`, which removes the
  two edges with their attributes and makes two faces named `NMx_blend_tag` (65, key 4) and
  (65, key 7); then the same for `Fillet1`). The step of attributes can stand further back,
  with other steps between it and the feature's, and holds the ids of several features
  (`Grooved Pulley31.ipt`: one step for the ids of two fillets).
- **The feature's own step** is the oldest step in which a face gets a name with the
  feature's `index` as its only maker. In that step every such name is one of the blend
  kinds (`NMx_edge_blend_tag`, `NMx_blend_tag`, `NMx_vertex_blend_tag`,
  `NMx_entity_entity_blend_tag`; `INV_NMX_BLEND_TAG`, `INV_NMX_EDGE_BLEND_TAG`). 133 of the
  6351 features have no such step (not built in the file).
- In the model as it was just before that step, 38484 of the 38500 edge ids of those
  features stand on at least one edge, always with the id's own key (39611 edges). 476 ids
  stand on several edges (2 to 9): the edge the id names had been cut into pieces.
- The feature's step removes the edge in 39583 of the 39611 cases and changes it in 10.
  In 18 (3 names: `Engine Case Rear.ipt`, `front side plate r.ipt`, `Housing of gripper.ipt`)
  the edge is neither removed nor changed: the feature did not work on it.
- For 35788 of the 38484 ids the step also makes a face named as the round or cut of that
  key ("Names on faces"); the others get faces of the kinds without a key.
- On the same step the two ends of the edge get the attribute too: owner `vertex`, the same
  `id`, the key of an entry `05c619b6`, last number 1. On edges the last number is 0 in
  39071 cases and 1 in 540; what it says is not known.
- An edge item without ids (section 5) has no attribute, so nothing ties it to an edge.

### Edges that a sketch projects

A projection link `64de16f3` (section 4) names an edge item `375c6982`, and the edge ids of
that item are tied to edges of the stored solid by the same attribute as above
(`NMx_Matched_Entity`, `id` = the `index` of the edge id, `key` = its name table key; owner
`edge` or `tedge-edge`). Counted on the 3758 parts (1918 names) that have projection links,
37560 links:

- **What a link names.** The projected curve is a line (26550), a circle (6142), an arc
  (4197) or a curve of another type (`317b7346` 387, `4507d460` 226, `f9372fd4` 36, two
  others; 20 not read). The third reference is an edge item in every link (22 are read
  wrong). 37117 items hold exactly one edge id, 443 none. No link names a face or a vertex:
  whatever was picked in Inventor, the sketch holds one link per edge. Reference curves
  without a link (section 4) have no id at all.
- **Where the id stands.** In the 3709 parts whose history was read, 34786 of the 35055 ids
  (99.2 %) are hung on an edge in some step, with the id's own key in 56879 of 56882
  attributes; 269 never are. The two ends of the edge get the attribute too (owner `vertex`,
  key of an entry `05c619b6`, last number 1), as with fillets.
- **When it is hung.** As soon as the edge exists, not when the sketch is used: in a step of
  its own after the step of the feature that made the edge (35893 attributes are made in a
  step that makes or removes no face, edge or vertex), or in a feature's step when that
  feature replaces the edge by another record (20989). `Flare Lever-3.ipt`: the step after
  `Extrusion1` hangs the id of `Sketch2` (used by the next feature) and the id of `Sketch5`
  (used by `Revolution2`, four features later) on two edges of the first body. A step can
  remove and make again the attributes of all ids (`HW 6 Part 5.ipt`, the step before
  `Extrusion3`).
- **How long it stays.** Until the edge goes: 17803 ids are removed in a later step (in the
  step of the feature that takes the edge away), 16983 still stand on an edge of the final
  model. While the edge is cut shorter or into pieces the attribute stays on each piece.
- **The sketch's place.** Nothing found ties a sketch to a step. The model just before the
  step of the feature that uses the sketch (the oldest step in which a face gets a name of
  any kind with that feature as its only maker) was compared with the curve the sketch
  stores, on the 20484 links of sketches with no lost feature before them: for 18532 (90.5 %)
  an edge with the id is there and projects along the sketch normal exactly onto the stored
  curve (ends, centre and radius within 1e-5 of its size). For 643 the edge with the id
  projects onto another curve; for 287 no edge has the id then; for 675 the feature has no
  such step; 137 parts store no solid, 19 have a body with a transform, 191 links have no id.
  - The 643: in 220 the edge is a piece of the stored line (the edge was cut after the
    sketch was made and before its feature: a sketch can stand earlier in the history than
    the feature that uses it; `Ch5_tut9.ipt` `Sketch5`). In 135 the edge is a circular
    arc seen from its side and the stored line is its whole shadow, not the line between its
    ends (`HW 6 Part 2.ipt` `Sketch4`: an arc about x = 33.5 with radius 23 whose ends are at
    10.84 and 56.16 is stored as the line from 10.5 to 56.5). The rest are ids on several
    edges of both kinds, arcs with other ends, a whole circle for a stored arc and the
    reverse, and slanted circles.
  - The 675: a feature that only takes material away down to faces that are there already
    makes no face, so no name carries its `index` (`HW 6 Part 5.ipt` `Extrusion3`: its step
    removes three faces and makes none).
- A vertex id `b8dbef70` in a vertex item `c1887310` gets the attribute on a `vertex` in the
  same way. In `Flare Lever-3.ipt` the item is referred to by nodes `ee792053` and `2d86fc26`
  together with a face item and an edge item, not by a projection link. Not decoded.

### What an extrude's step shows

The step of an extrude (as above: the oldest step in which a face gets a name with the
feature's `index` as its only maker) holds the faces it made, and the models before and
after it tell where the extrude went. Read for all 17492 extrudes of the corpus (5178
files): 16746 have such a step, 557 have none (a cut that makes no face, features not
built), 189 are in streams that are not read.

- **Names of the faces an extrude makes** (`NMx_Generated_Brep_tag`, kind): 20 the walls
  swept by the profile's curves (planes 59915, cylinders 27967, cones 656); 12 the end cap
  (16102) and 4 the start cap (6992) of a distance extrude, 4108 the second cap of a
  symmetric one (1463), all planes parallel to the sketch; 2052 the end cap of an extrude
  that ends at a plane or face (extents 6, 7, 12: 629, of them 10 on slanted planes and 10 on
  cones), 1028 its start cap when it starts away from the sketch plane (112). The kinds are
  sums: 16 a wall, 8 the far end, 4 in all, 1024, 2048 and 4096 as named.
- **Where the walls end.** The edges of a wall that are not shared with another wall lie in
  the faces it ends on: a cap of its own, or faces of the body that were there before the
  step. Along the sketch normal (heights from the sketch plane) the walls of a new body made
  by a distance (extents 1 and 2, one side, with an end cap) reach exactly the distance
  parameter in 3303 of 3305: the measure is sound.
- **Extent 7 against the plane it names.** With a plane parallel to the sketch (work plane
  at 11 or planar surface at 18) the walls reach that plane in 935 of 978 extrudes with
  walls; in the other 43 they stop short of it on faces of the body (24 cuts whose material
  ends before the plane, 19 joins whose walls run into the body before it; 15 of the 43 are
  in parts that rebuild equal). So an extent 7 ends in the plane it names, and a part that
  still differs does so for another reason.
- **Extent 7 without a readable plane** (surface that is no plane, 89; nothing at 11, 12
  and 18, 14; face item, 44): of the 89 with a non-planar surface the walls end on one cylinder (41), one cone (10),
  one torus (3) or one sphere (1) of the body, and on several faces in 34.
  The face is the one the extrude was told to end at, or, for a cut, the face where the
  material ends before it.
- **Extents 4 and 12**: see *Extrude* in section 4.
- A face that an extent names by a face item (`509fb5cc`) carries the item's face id as
  `NMx_Matched_Entity` in the model before the step ("Faces that a feature refers to").

### Geometry records

After the three common fields. A **range end** is a flag: `0B` = unbounded, nothing follows;
`0A` = bounded, one f64 follows.

| Record | Fields |
|---|---|
| `straight-curve` | position `origin`, vector `direction`; 2 range ends. curve(t) = origin + t · direction |
| `ellipse-curve` | position `centre`, direction `normal`, vector `major` (its length is the radius along it), f64 `ratio` (minor / major; 1 for a circle); 2 range ends. curve(t) = centre + cos t · major + sin t · ratio · (normal × major) |
| `plane-surface` | position `origin`, direction `normal`, vector `u`; flag; 4 range ends. The flag does not change the normal (42 000 faces checked against their loops, 3 exceptions not looked into) |
| `cone-surface` | the fields of an `ellipse-curve` (centre, `axis` in place of the normal, major, ratio, 2 range ends): the cross-section at the centre; then f64 `sine`, f64 `cosine`, f64 (the major radius again); flag; 4 range ends |
| `sphere-surface` | position `centre`, f64 `radius` (signed), direction `u` (where the equator starts), direction `pole`; flag; 4 range ends |
| `torus-surface` | position `centre`, direction `axis`, f64 `major` (signed), f64 `minor` (signed), direction `u` (perpendicular to the axis); flag; 4 range ends |

`cone-surface` covers cylinders and cones. With h the height of a point above the centre along
`axis`, the radius there is |major| + h · sine / cosine. A cylinder has sine 0 and cosine ±1.
The surface normal points **away from the axis when cosine > 0 and towards the axis when
cosine < 0** (36 000 faces, no exception; the flag after the three numbers has no influence).
A ratio other than 1 is an elliptical cylinder or cone (5 % of the cone records): the
cross-section at the centre is the ellipse of the leading fields, with the half-axes |major|
along `major` and ratio · |major| along axis × major (every vertex of the 309 faces on such
cylinders in the solids of the corpus fits that ellipse within 1e-8 mm). The normal rule is
the same.

With sine ≠ 0 and a ratio other than 1 the surface is an **elliptical cone**: the
cross-section at height h is that ellipse scaled about the axis by s = 1 + h · sine / (cosine ·
|major|), both half-axes alike, so every point lies on a line through the apex at
h = −|major| · cosine / sine (the radius rule above is the major half-axis). Checked on all 70
corpus parts with such records (18 file names: the Fan Cover mold parts of the Inventor samples
2016 to 2022, `beak.ipt`, `beak_upper.ipt`, `beak_lower.ipt`, `spot_arm_v2.ipt`,
`motor3+fan.ipt`): 1305 faces, each edge's ends, 32 even pieces and the quarters of its knot
spans. Lines and ellipses lie on it within 1e-12 mm; spline edges within 5.5e-7 mm, except
one face each in `beak_lower.ipt` (9.6e-4) and `motor3+fan.ipt` (4.0e-3), where the spline
edges are approximations. The other reading, both half-axes growing by the same h · sine /
cosine, misses on the three parts tried: by 1.6e-3 to 8.3e-3 mm (`Fan Cover Mold_Fan
Cover_IN8_Base.ipt`, ratio 0.9946), 0.14 mm (`spot_arm_v2.ipt`, 0.958) and 80 mm
(`beak_upper.ipt`, 0.624). The third float is |major| again and the range ends are unbounded in every such record
looked at. The faces lie on the side of the apex where s > 0; in `beak.ipt` and
`beak_upper.ipt` a face reaches the apex itself (two straight edges along the cone meet in a
vertex there, s = 0 within 2e-16).

**Sphere.** The surface is the sphere of radius |radius| about `centre`. Its normal points
**away from the centre when radius > 0 and towards it when radius < 0** (a quarter of the
records are negative: hollows). Checked on every edge marked `tangent` between a sphere face and
a plane or cylinder face, whose normal is known (836 edges in a quarter of the corpus, no
exception; the flag has no influence). `u` and `pole` are unit vectors and perpendicular. A
sphere face always has at least one loop; where a face reaches a pole it has an edge without
curve there.

**Torus.** A circle of radius |minor| (the tube) whose centre runs around `axis` at the
distance |major| from `centre`: with r̂ a unit vector perpendicular to the axis,
point = centre + (major + minor · cos v) · r̂ + minor · sin v · axis. The normal points **away
from the centre line of the tube when minor > 0 and towards it when minor < 0** (5634 `tangent`
edges, no exception; a third of the records are negative: fillets in inner corners). Three
shapes occur:

- |minor| < major: a ring (95 % of the records).
- |minor| ≥ major > 0: the tube reaches the axis (equal: it touches it) and the full surface
  cuts through itself. The face lies on the **outer** part (the "apple": the points with
  (ρ − |major|)² + h² = minor², ρ the distance from the axis, h the height above the centre).
  4 % of the records.
- major < 0 (then always |minor| > |major|): the face lies on the **inner** part (the "lemon":
  (ρ + |major|)² + h² = minor²), which ends in two tips on the axis. 0.5 % of the records.

  Checked on the vertices of every such face in a third of the corpus: 237 outer with major > 0,
  36 inner with major < 0, none the other way round. A face that reaches a tip has an edge
  without curve there.

A face that is a whole ring has no loop at all (7 faces in a third of the corpus).

### Spline curves (`intcurve-curve`)

An edge where two curved faces meet (or any edge that is no line, circle or ellipse) has an
`intcurve-curve`. 32 % of the parts have one. After the three common fields:

1. flag `sense`: `0B` = the curve runs as its spline, `0A` = against it: curve(t) = spline(−t);
2. a **definition** in a group (`0F` ... `10`), see below;
3. 2 range ends.

A definition starts with a name (tag `0D`, as inside every group: words such as `nubs`,
`null_surface`, `cone` are written as names). Either it is `ref` followed by an s32 and the
close tag: the definition is the same as an earlier one. All groups of the stream that do not
start with `ref` are numbered from 0 in the order of their open tags, nested ones and those
of other records (`spline-surface`, `pcurve`) included; the s32 is that number (896 references
in a sixth of the corpus, each to an earlier group whose name ends in `int_cur`). Or it is:

| Field | Content |
|---|---|
| name | how the curve was made: `exact_int_cur`, `int_int_cur` (two surfaces cut each other), `blend_int_cur` (edge of a fillet), `par_int_cur`, `defm_int_cur`, `off_surf_int_cur`, `spring_int_cur`, `surf_int_cur`; `helix_int_cur` has no spline and other fields: see "Helix curves and surfaces" |
| s32 | a version (20900 to 22300) |
| tag `15` | 0 in every record |
| name | `nubs` (polynomial B-spline) or `nurbs` (rational) |
| s32 | degree (1 to 7) |
| tag `15` | 0 = open, 1 = closed, 2 = periodic |
| s32 | number n of distinct knots |
| n × (f64, s32) | knot and its multiplicity. The first and last knot are stored with multiplicity = degree; the full knot vector has one more of each (also for closed and periodic curves) |
| control points | (sum of the stored multiplicities − degree + 1) points; each is 3 f64 (cm) and, for `nurbs`, a fourth f64, the weight. The coordinates are the point itself, not multiplied by the weight |
| f64 | the fit tolerance in cm: how far the spline may be from the true curve. 0 for an exact curve, else up to some µm |
| ... | what the curve was made from: the two surfaces (written out in place, `null_surface` when absent), curves in their parameter space (`nubs ...` or `nullbs`) and more. Not decoded and not needed: skipped up to the end of the record |

So every such curve carries its points; the procedural part behind them is only the recipe.
For the curves that are not exact the spline is an approximation within the stored tolerance
of the true intersection of the two faces.

Checked on the ends of every edge with such a curve in a sixth of the corpus (16 000 edges):
with the edge rule above (forward edge: start vertex at curve(start parameter); reversed edge:
at curve(−parameter)) and the `sense` flag, both vertices lie on the spline within 1e-5 mm or
three times the tolerance, except 5 edges that are 0.5 µm off. On a periodic curve the
parameters of an edge may lie outside the knot range: add or subtract the period (last knot −
first knot); 28 edges do. Reading the weights as homogeneous coordinates fails on 400 edges.

Not decoded: `pcurve` (a curve in the parameter space of a surface, referenced by coedges only;
not needed when the edge has a curve).

### Spline surfaces (`spline-surface`)

Every face that is no plane, cone, sphere or torus lies on a `spline-surface`: fillets with a
changing cross-section, lofts, sweeps, offsets, deformed and imported faces. 17 % of the parts
have one (834 of 4985). After the three common fields:

1. flag `sense`: `0B` = forward, `0A` = reversed (see "Normal" below);
2. a **definition** in a group (`0F` ... `10`);
3. 4 range ends (u from, u to, v from, v to).

The definition is `ref` + s32 as for curves (the number counts the same groups; 72 % of the
records are such references, and the group referred to may be one nested in another record's
definition), or it is: a name (the sub-kind, table below), an s32 version (20900 to 22800), and
then two things in an order that depends on the sub-kind: the **recipe** (what the surface was
made from: surfaces and curves written out in place, nested groups, numbers, texts) and the
**net**, a B-spline surface in the same parameters. The recipe is not decoded. The net is found
without it: it is the first place directly inside the definition (not inside a nested group)
where the following fields stand; the recipe has curves (`nubs` + one degree) but nothing else
of this shape:

| Field | Content |
|---|---|
| tag `15` | 0 in every record |
| name | `nubs` (polynomial) or `nurbs` (rational) |
| 2 × s32 | degree in u, degree in v (1 to 7) |
| name | only for `nurbs`: `both`, `u` or `v` (the directions in which it is rational; the storage is the same) |
| 2 × tag `15` | closure in u, in v: 0 = open, 1 = closed, 2 = periodic |
| 2 × tag `15` | where the surface shrinks to a point, in u and in v: 0 = nowhere, 1 = at the start, 2 = at the end, 3 = at both ends of that parameter |
| 2 × s32 | numbers nu, nv of distinct knots |
| nu × (f64, s32), nv × (f64, s32) | knots with multiplicities, u then v. As for curves the first and last are stored with multiplicity = degree and the full knot vector has one more of each (no exception in 10 345 nets) |
| control points | cu · cv points with c = (sum of the stored multiplicities − degree + 1) of that direction, **u running fastest** (the first cu points are the row at the first v). Each is 3 f64 (cm) and, for `nurbs`, a fourth f64, the weight; the coordinates are the point itself, not multiplied by the weight |
| f64 | the fit tolerance in cm: how far the net may be from the true surface; 0 = the net is the surface |
| ... | lists of numbers (count, values) and flags; not decoded |

The order of the points and the closure and shrink fields were checked on the nets themselves:
with u fastest, every net marked closed or periodic in a direction has equal first and last
rows there (1449 of 1449; with v fastest only 160), and every net marked as shrinking has
equal points along that boundary (458 of 458). 70 nets are closed or shrink without saying so.

| Sub-kind | Definitions | Net | Fit tolerance (mm) |
|---|---|---|---|
| `rb_blend_spl_sur` (rolling-ball fillet) | 4730 | after the recipe | 7e-7 to 0.48, median 0.007 |
| `cyl_spl_sur` (a curve swept along a direction) | 1438 | after | 0 in 98 %, else up to 0.01 |
| `exact_spl_sur` | 1231 | no recipe: the net is the surface (88 % `nurbs`) | 0 |
| `sweep_spl_sur` | 885 | after | 0.01 |
| `defm_spl_sur` | 795 | after | 1e-5 to 0.007 |
| `ortho_spl_sur` | 290 | after | 2e-8 to 0.09 |
| `skin_spl_sur` | 281 | after | 3e-4 to 0.01 |
| `loft_spl_sur` | 170 | after | up to 0.008 |
| `off_spl_sur` (offset of a spline surface) | 133 | after | 0.002 to 0.1 |
| `srf_srf_v_bl_spl_sur` (fillet with a changing radius) | 122 | after, `nurbs` | 0.004 to 0.01 |
| `t_spl_sur` | 102 | before the recipe | 0 |
| `rot_spl_sur` (a curve turned about an axis) | 98 | after, `nurbs` | 1e-7 to 0.01 |
| `g2_blend_spl_sur` | 30 | after | 7e-4 to 0.23 |
| `scaled_cloft_spl_sur`, `cl_loft_spl_sur` | 15 each | before | 0.006 to 0.008 |
| `sss_blend_spl_sur`, `sweep_sur` | 5 each | after | 0.05, 0.01 |
| `VBL_SURF` (a patch filling a corner between fillets) | 15 in 5 parts | **none** | |
| `helix_spl_line`, `helix_spl_circ` (a line or a circle carried along a helix) | 165 in 37 parts | **none**: see "Helix curves and surfaces" | |

So all sub-kinds but three store their points (the two helix kinds store exact numbers instead). Where the tolerance is not 0 the net is an
approximation of the true surface: the file does not hold that surface in any other form than
the recipe.

**Vertices.** Every vertex of a face on such a surface lies on the net within 0.001 mm + 3 ×
the tolerance: 24 364 of 24 364 faces of the solids of all parts that can be read
(18 752 within 1e-6 mm). Reading the weights as homogeneous coordinates puts the vertices of
the `rot_spl_sur` faces off.

**Normal.** With S the net, the surface normal is ∂S/∂u × ∂S/∂v when `sense` is forward and the
opposite when reversed; the face's `sense` then applies as for every surface. One exception:
in an `off_spl_sur` the recipe starts with the surface it is an offset of (name `spline`, that
surface's own `sense` flag, its definition group); when that inner flag is reversed the normal
is the opposite again. Checked on every face with one loop on a surface that is not closed:
seen against the outward normal the loop must run counter-clockwise in (u, v). 22 956 of 22 956
faces agree (without the `off_spl_sur` rule 105 faces of two parts disagree).

### Helix curves and surfaces

Threads, springs, coils, worms and the edges of helical gear teeth. 68 parts of the corpus (51
distinct names, releases 2014 to 2026) have such records in their solid. Three definition names;
none of them stores points, each stores the exact numbers. Worked out on all 68 parts
(2026-11-21).

**`helix_int_cur`** (a definition of an `intcurve-curve`; 4889 definitions, 4471 of them the
curve of a record, the others inside the recipes of other curves and surfaces). After the name:

| Field | Content |
|---|---|
| s32 | a version (20900 to 23100) |
| 2 range ends | the range of the parameter t, the angle in radians. Both bounded in every record; from 0.06 to 116 turns |
| position `centre` | a point on the axis |
| vector `major` | from the centre to the helix at t = 0; its length is the radius (0.5 mm to 4.1 m) |
| vector `minor` | the same a quarter turn on: as long as `major` and perpendicular to it and to the axis (every record) |
| vector `pitch` | the advance of one turn; along `axis` in every record |
| f64 | 0 in every record (5054 helices). Not known; a taper would be the guess |
| direction `axis` | unit vector; `pitch` · `axis` > 0 in every record |
| 4 names | `null_surface`, `null_surface`, `nullbs`, `nullbs` in every record: the places where other curves name their two surfaces and the curves in their parameter space |

helix(t) = centre + cos t · major + sin t · minor + t / 2π · pitch

`major`, `minor`, `axis` are a right-handed frame in 2793 helices and a left-handed one in 2261:
the turning sense is in `minor`, not in a flag. The edge rule of "Spline curves" holds with t:
both vertices of all 4224 edges on such curves lie on the helix within 6e-10 mm (all of them
forward edges on curves with a forward `sense`; a reversed one was not seen).

**`helix_spl_line`** and **`helix_spl_circ`** (definitions of a `spline-surface`; 93 and 72
definitions, 52 and 48 of them the surface of a record): a straight line or a circle carried
along a helix. After the name:

| Field | Content |
|---|---|
| s32 | a version |
| 4 range ends | u from, u to, v from, v to; all bounded. v is the helix angle and its range equals the range of the helix below in every record |
| f64 `angle` | only `helix_spl_circ`: where on the circle u = 0 lies (below) |
| the helix | the fields of a `helix_int_cur` from its 2 range ends to its 4 names |
| vector `line` (x, y, z) | only `helix_spl_line`: the direction of the line in the frame that turns with the helix: x times the radius vector, z along the axis. y = 0 in every record, and (x · radius, z) is a unit vector, so u is a length (cm) |
| f64 `radius` | only `helix_spl_circ`: the radius of the circle (cm) |

With R(v) = cos v · major + sin v · minor (the radius vector at the angle v, of length r):

- line: S(u, v) = helix(v) + u · (x · R(v) + z · axis)
- circle: S(u, v) = helix(v) + radius · (−cos(u + angle) · R(v) / r + sin(u + angle) · axis)

So the profile stays in the plane through the axis and turns with it (a screw motion); it is
not kept normal to the helix. A thread flank is a line (x · r = ±cos 30°, z = ±0.5 for a 60°
thread), the rounded root and crest of a thread are arcs of a circle (u over 1.05 or 1.09
radians), a spring wire is a whole circle (u from −π to π, or 0 to 2π: 11 of the 130 faces).

Checked on the faces of the solids (126 on lines in 25 distinct parts, 130 on circles in 20):
every vertex and 9 points of every edge lie on the surface: within 1e-12 mm for the edges that
are lines, circles or helices (5700 points), within 0.002 mm for spline edges (which have a fit
tolerance of their own); in u and v every point is inside the stored ranges. The surface normal
is ∂S/∂u × ∂S/∂v when the record's `sense` is forward (for a circle: away from the helix), the
opposite when reversed: the loop of every face with one loop runs counter-clockwise in (u, v)
seen against the outward normal (246 faces; for the whole circles SolidCraft's reading of the
loops says the same). The frames of the circle surfaces on faces are all right-handed, those of
the lines are both (10 faces left-handed): the circle formula is not checked for a left-handed
frame.

Not seen and not decoded: a value other than 0 in the f64 after `pitch`, a line with y ≠ 0, an
unbounded range, other names than the four.

### The history behind the model

Parts 2 and 3 of the stream (above) are a complete record of how the model became what it
is: every change ever made to a record, with the record as it was before. Found on the 1049
parts with a feature that brings in a body (the other 6 are of releases before 2014 and have
no stream of this form); every statement below holds on all 1049 unless a number is given.

**`history_stream`.** The name `Begin-of-ASM-History-Data` is followed by a second name,
`history_stream`, and its fields: 4 × s32 (the first two are the largest step identifier
in all but 3 parts, the third is 0), 4 references, tag `11`. References in this part count
the `delta_state` records from 0 in stream order (not the model's records). The second
reference is the **current step**, the newest one (the first is the same or none); the
third is the first step, the fourth none.

**`delta_state`**, one record for each step:

| Field | Content |
|---|---|
| s32 | the step's identifier; later steps have larger ones, with gaps (presumably work that was undone). In 266 parts the newest step has the identifier 0 and no changes; 2 parts have another order |
| 2 × s32 | 1, 0 (1, 1 in 35 steps) |
| reference | the step after this one (none in the current step) |
| reference | the **step before** this one (none in the first) |
| 3 × reference | itself; none; 0 |
| flag | `0B` |
| boards | repeated: s32 1, reference (the step itself), s32 2, then the changes, each s32 1, reference `before`, reference `after`, ended by s32 0. The boards end with s32 0. No step has more than one board (7884 boards) |
| s32 | 0 |

Following "the step before" from the current step reaches every `delta_state` of the stream
once and ends at a step without changes (identifier 2, in 35 parts 3): the steps are one
line, there are no branches. Order is taken from these references, never from the identifiers.

**A change** is a pair of references to model records (part 1 and part 3 counted together:
the records after `End-of-ASM-History-Section` carry on the numbering of part 1):

| `before` | `after` | Meaning |
|---|---|---|
| none | n | record n was **made** in this step |
| n | none | record n was **removed**. It still stands in the stream (in part 3), as it was when it was removed |
| b | n | record n was **changed**: b (in part 3) is a copy of n as it was before the step |

No record is named twice in one step, and `before` and `after` of a change are records of
the same name (8.6 million changes).

**Going back.** Undoing the steps from the newest one gives the model as it was after any
earlier step: for each change of a step, in reverse order, a made record is no longer part
of the model, a removed record is part of it again, and a changed record n is read from the
bytes of b. Record numbers stay: references inside b are numbers of records of that older
model. Evidence that this is the whole truth: after undoing any number of steps, **every
reference of every record of the model points to a record of the model** (checked after
each of the 9199 steps of the 1049 parts, 0 references left hanging), and after undoing
all steps nothing is left but the `asmheader`. The definition groups that `ref` counts
(spline curves and surfaces) are numbered through part 3 as well: bodies read from older
models pass the reader's checks (vertices on their curves and surfaces) and SolidCraft
measures them closed.

**Which step belongs to which feature** is not stored in a way that was decoded. What the
steps show:

- The `body` record a feature made appears in exactly one step (as made). The names on the
  faces made in that step carry the feature's `index` as maker ("Names on faces").
- A feature that changes the body is one step with changes to faces, edges or their
  geometry, and the names made there carry its `index`. A mirror or pattern of the whole
  solid changes points and geometry and makes no names (`jenga_L.ipt`: `Mirror1`).
- **A mirror or pattern of the feature that made the body leaves one body.** The copy of a
  step with operation 1 (`729abe28`: new body) is not a body of its own: the step of the
  mirror keeps the body count, and where the copy touches the body the two are one lump with
  the faces between them gone. `00_lightshit_ray1.ipt`: `Extrusion1` (operation 1, the first
  feature) 431.449 mm³, after `Extrusion2` (a join) one body of 608.163 mm³ and 8 faces, after
  `Mirror1` of `Extrusion1` about a plane through one of its side faces one body of
  1039.612 mm³ (608.163 + 431.449) with 8 faces and an area of 1206.092 mm², where two bodies
  side by side would have 1838.676 mm². 36 corpus parts whose mirror or pattern names the
  feature that made the body rebuild equal to their stored solid only when the copies join
  it (among them `Frame Support.ipt`, a sweep in `Aluminum Tube Bent 0.500 OD 0.436 ID.ipt`,
  a pattern in `3030 extrusion 450mm.ipt`), and none that was equal before needs them apart.
  The mirror node (`fad9a9b5`) has no field that was found to say it.
- Between them lie steps that touch only attributes (`NMx_Matched_Entity`: sketches that
  project edges, and the `TaggingFeature`), and steps that only add the curves of tolerant
  coedges (3 parts).
- **A shell is one step**, the one that makes faces with `NMx_shell_face_tag` names of its
  `index`: every one of the 305 shells whose history can be read has such a step (one
  2013 file has no stream of this form). 145 shells have more than one, the later ones
  made when later features cut a wall face in two (the new piece gets a copy of the
  name); the oldest is the shell's own. The model before that step is the body the shell
  worked on.
- **A feature that brings in a body is one step**: in the 521 parts whose only feature is
  one such feature, no step after the one that made the body changes anything but
  attributes and those curves. So the body as the feature brought it in is the model at
  the end of the step that made its `body` record.
- `PmBRepSegment` has one node `09780457` for most steps: a reference to the node
  `f78b08d5`, the step's identifier as s32 (−1 in the last one), then a list of numbers
  (node numbers of the segment in the cases looked at). `f78b08d5` lists the identifiers
  and these nodes. Some steps have no such node (the ones that only add curves, some
  attribute steps). What the lists say was not worked out; they are not used.

**What the steps of features that are not carried over show** (2026-11-21; the 324 parts of
run 23 whose rebuilt history equals the stored solid although a feature is lost: 988 lost
entries besides the 130 `Driven Length`). A feature's own step is the one that makes names with its `index` as the last
maker. The bodies were read after and before that step: a body the reader takes as a closed
solid is compared by its faces, edges and geometry, and where those differ, by SolidCraft's
volume, area and box of the two; "part solid" is a body that is a solid of the part at the
end (descriptor kind 0), "other body" one that is kind 3 or has no descriptor at the end.
A feature without a step of its own was given the steps without any maker that lie between
the steps of its neighbours in the history ("nameless"; where several such features stand
together the step may belong to any of them).

| Entry (class) | Parts / file names / entries | Own step | What the step did |
|---|---|---|---|
| Split `baa87183` of a frame member (a trim by a work plane, see *Split*: no face collection, the plane as property 5) | 73 / 17 / 106 | none (95); nameless (11) | nothing: no body changed (6), or one face of the part solid changed with the same faces, edges, volume and area, an attribute only (5) |
| Split `baa87183` with a face collection (property 2) | 20 / 4 / 20 | yes | divides faces of the part solid (+3 to +18 faces); volume and area equal |
| surface extrude `f0a497e5`, operation 5 | 85 / 37 / 110 | yes | surface bodies only (50); in mould parts also a closed body that is not a part solid (60, in 10 of them such a body lost volume) |
| `ExtrusionSrf…` `f0a497e5` without an operation among its first properties (parts that bring in a body) | 12 / 12 / 247 | none (97); nameless (150) | no body changed (101); attributes on faces of the part solid, same faces, volume and area (49) |
| surface revolve `3a6fed36`, operation 5 | 20 / 4 / 115 | yes | a closed body that is not a part solid |
| Boundary Patch `8fbf948a` | 61 / 13 / 130 | yes | surface bodies, and in mould parts a closed body that is not a part solid (123); in `Spur Gear21.ipt` the part solid gained or lost volume (6) or was closed from an open body (1) |
| Stitch Surface `608ba39e` | 61 / 13 / 61 | yes | a closed body that is not a part solid (60); `Spur Gear21.ipt`: closed an open body into the part solid (1) |
| derived surface `cd6c55f1` (`Srf1::Derived`) | 24 / 24 / 88 | nameless | no body changed (87); attributes on a body that is not a part solid (1) |
| Composite `0843c7c2` | 4 / 4 / 4 | yes | surface bodies only |
| Move Body `e99f832b` | 1 / 1 / 7 | yes | moved a closed body that is not a part solid; volume equal |
| `Solid1::x.ipt` `2f96d7b9` | 3 / 3 / 3 | yes | made a closed body that is not a part solid |
| derived part entry `255d7ed7` (`…_IS`), `A-Side Definition` `cadc79f0`, flat pattern `Definition1` `aaf21093`, a second derived body `eecb298e` | 10, 3, 4, 1 parts | none | nothing |
| Rectangular Pattern `dac27a76` of a lost feature | 19 / 15 / 40 | none (24, 17 of them named as the copier on faces); nameless (16) | no body changed (7); attributes on the part solid (9) |
| Sculpt `e653f237`, `Spur Gear` `5925d773`, Delete Face `686e16d3` (`Spur Gear21.ipt`) | 1 | none; none; yes | Delete Face1 opened a closed body |
| Fillet `dc15f7f1` | 11 / 3 / 17 | yes | mould parts: removed volume from a closed body that is not a part solid (10); `Spur Gear21.ipt`: the part solid lost or gained volume (7) |
| Chamfer `3f7100f9` (`Spur Gear21.ipt`) | 1 / 1 / 5 | yes | the part solid lost or gained volume |
| Extrusion `3111a90c` (cut, join) | 11 / 3 / 12 | yes | the part solid lost volume (`VE-150 TopDishedEnd.ipt`, 5 parts) or gained it (`elevador_caixa_com_estabi_v2 (2).ipt`); `VE-151 TopDishedEnd.ipt` (5 parts) not measured, SolidCraft gives no volume for the body before the step |

By part (`Driven Length` counted as touching nothing): in 292 of the 324 no lost entry
touched a part solid, in 20 more the only thing done to it was dividing faces, and in 12 (4 file
names: `Spur Gear21.ipt`, `VE-150 TopDishedEnd.ipt`, `VE-151 TopDishedEnd.ipt`,
`elevador_caixa_com_estabi_v2 (2).ipt`) a lost feature changed material of the part solid
and the rebuilt history still equals the stored solid.

**What a step's own records say** (2026-11-21, the 268 parts of run 24 with a lost feature
and an equal rebuild; 108 file names, 1364 steps). Used by `brep::effects_on_solids`
(MAPPING.md "A lost feature that left the solid as it was").

- The first field of every record is the attribute it carries. A step that only hangs a
  name or a link on a face changes the `face` record in that field alone: its copy from
  before equals it byte for byte from the second field on. For every step of this kind
  that a lost entry answers for (988 entries), reading the bodies before and after it gives
  the same points, curves, edges, surfaces and faces. 750 of the 1364 steps make no name
  and change no solid of the part (sketches that project edges, the `TaggingFeature`).
- A feature is named as a maker (at any place of a name's list) for the first time in its
  own step. Of the steps that make names, 609 are some feature's first and 3 are not (a
  later step of a feature that already has one; they changed the solid).
- A record of a body is reached from its `body` record through references other than first
  fields. A step that works on another body (a surface, a mould insert) makes and changes
  no record that a solid of the part reaches after it.
- A split that divides faces (`Split` with a face collection, 4 file names) removes no
  `face` and no `point` record. The pieces of a divided face lie on surface records with
  the same values (a plane: the same normal and distance), and the pieces of a divided edge
  on curve records that are the same line or circle, so the outline of each surface is the
  same before and after the step. The 333 own steps of features that shaped a solid of the
  part in these files made the solid or left it with other outlines; none passes as a
  division.

### Vertices of all states (older, weaker check)

Searching the whole node for the bytes `0D 05` `point` finds the `point` records of the current
model **and** of the earlier states kept after the history marker. Each has the three common
fields (`0C` + 4 bytes, `04` + 4 bytes, `0C` + 4 bytes) and then the position with tag `13`.
The bounding box of all of them is what `oracle.rs` compares a rebuild with until the check
uses the solid itself; it can be larger than the final body.

## 7. File properties (iProperties)

Found 2026-11-22 on the project's fixtures and counted over the 10711 corpus parts (2007 to
2027: 5204 of 2018 or older, 2681 of 2019 to 2021, 2826 of 2022 or newer). The layout is the
same in every release; only which ids are filled changes.

**Where.** Streams in the root storage of the compound file whose names start with the
character 0x05, one property set each (the other 25 characters encode the set's FMTID; read
the FMTID from the stream, not from the name). Every part has 6 to 12 of them. Four hold the
iProperties; their FMTIDs and the name stored in each (property 255):

| FMTID | Name stored in the set | Parts | Holds |
|---|---|---|---|
| `3d38de39-0588-4c14-bb37-18f4d5dd31c7` | Inventor Summary Information | 10711 | title, author, ..., the thumbnail |
| `8cf58000-da66-4ae6-8ff0-7b58406fb049` | Inventor Document Summary Information | 10711 | category, manager, company |
| `32853f0f-3444-11d1-9e93-0060b03c1ca6` | Design Tracking Properties | 10711 | part number, project, material, ... |
| `9929adb8-6407-413e-b3dc-cb9ad2f564b7` | Inventor User Defined Properties | 10711 | the custom properties, named in the dictionary |

5 parts store no name and no dictionary in these four (the FMTID is there). The other sets
are data of Inventor and its add-ins, not iProperties: `bb586990` "_Private Model
Information" (all parts; the active appearance as XML, "The part's appearance and material"
below; counters), `d861fb30` "Design Tracking Control"
(all parts; save times, ids, build number), `02657684`/`c80cd01b` date migration marks,
`b9600981` "Content Library Component Properties" (1663), `0885ca11` "Model Information"
(880), Content Center, iLogic, frame and piping sets (under 200 parts each). The standard
Windows sets `f29f85e0` (SummaryInformation, 269 parts) and `d5cdd502`/`d5cdd505`
(DocumentSummaryInformation with a second section, 264) are there but empty: codepage and
locale only (one holds a note that points to iProperties as its name).

**Stream layout** (little-endian; the public property-set layout, checked on the bytes):

- Header, 28 bytes: u16 `FE FF`, u16 version (0; 1 in 10 streams), u32 system id, a CLSID
  (`b6b5dc40-96e3-11d2-b774-0060b0f159ef` in nearly all), u32 number of sections (1; 2 only
  in DocumentSummaryInformation). Then per section 20 bytes: FMTID, u32 offset of the
  section from the start of the stream.
- Section: u32 byte size, u32 count n, n × (u32 property id, u32 offset from the section
  start); the table is not sorted by id. Each value at its offset: u16 type, u16 0, data.
  In one part the size of three sections counts 2 bytes more than the stream holds (the
  padding after the last value); every value lies inside the stream.
- Id 1: the codepage, type 2 (s16): 1200 (UTF-16LE) in all four iProperty sets of every
  part (65001 and 1252 occur only in other sets). Id 0x80000000: type 19, the Windows
  locale id of the saving machine. Id 255: type 31, the set's name. Id 0: the dictionary (no
  type field): u32 count, then per entry u32 id, u32 length in characters with the closing
  0, the UTF-16LE characters, zero bytes up to a multiple of 4. The fixed sets name only 255
  ("Property Set Name") in it; the custom set also names every custom property.
- Types met in the four sets: 31 text (u32 character count with the closing 0, UTF-16LE,
  padded to 4 bytes), 3 s32, 5 f64, 6 currency (s64, value × 10000), 11 boolean (u16,
  65535 true), 19 u32, 64 FILETIME (u64, 100 ns since 1601-01-01 UTC), 71 clipboard data
  (u32 size, then a picture), 72 CLSID (16 bytes). Other sets also use 4 (f32), 8 and
  0x1004 (a vector of f32); 30 (8-bit text in the codepage) is not met.

**Ids.** Named where the values in the corpus fit one meaning only (kinds and counts, as
evidence); every other id is not identified and keeps its number.

Inventor Summary Information: 2 Title (1675 parts; 45 hold a template placeholder that
names the field), 3 Subject (257), 4 Author (10376; login and person names; equals Design
Tracking 41 in 94 % of the parts that have both), 5 Keywords (26), 6 Comments (166; free
text, some of several lines), 9 Revision Number (1452; short codes), 17 the thumbnail
(type 71, 10489 parts, up to tens of KB).

Inventor Document Summary Information: 2 Category (257; 45 hold a placeholder that names
the field), 14 Manager (284; people and companies), 15 Company (3310; company names).

Design Tracking Properties (all values seen as text unless said):

| Id | Name | Parts | Evidence |
|---|---|---|---|
| 4 | Creation Date | 10674 | FILETIME at a whole day; not later than the last save (Design Tracking Control 17) in 25327 of 25331 files |
| 5 | Part Number | 10286 | equal to the file name without extension in 67 % of the files |
| 7 | Project | 669 | project names, among them Inventor's sample project |
| 20 | Material | 10598 | material names; Design Tracking 61 is the density that goes with them |
| 23 | Web Link | 763 | web addresses |
| 29 | Description | 3526 | free text describing the part (screw kinds, profile names) |
| 30 | Vendor | 680 | supplier and manufacturer names |
| 32 | File subtype | 10711 | the modelling environment (solid, sheet metal, catalog part, in the saving language) |
| 36 | Estimated Cost | 64 | the only currency value |
| 41 | Designer | 9965 | login and person names, equal to the author in 94 % |
| 61 | Density | 10666 | f64 in g/cm³: 7.85 for the steels, 2.71 or 2.7 for the aluminium alloys, 1.0 for the default material |
| 67 | Saved with | 10691 | the Inventor release and build; its year is the file's release year in every file |
| 72 | Appearance | 10491 | appearance (colour style) names |

Not identified (kind and count): 9, 10, 12, 34, 42, 43 names of people or companies
(83, 312, 282, 241, 1281, 288; 42 equals the author in 83 %); 11, 13, 35 FILETIME (27,
26, 25), each set together with 10, 12 and 34, so three "by" and "date" pairs of the
status kind, but which is checked, engineering or manufacturing approval is not shown by
the values; 33 FILETIME (1546), nearly all at 1899-12-30 local time (the zero of an OLE
date, i.e. no date); 17 a status text (131); 40 s32 1 or 3 (10340); 21, 31, 46 CLSIDs
(all), 45 a CLSID or one as text, 44 boolean; 28 a second picture (type 71, 251 parts);
37, 47, 48, 49, 50, 52, 55, 56 texts of Content Center and frame parts (standards, their
revisions, organisations, a language tag, member names, stock-like sizes, an XML member
description of up to 20 KB); 58, 59, 60, 63, 64, 65 f64 (6278 / 154 parts; mass-property
kind of numbers); 62 s32 (17, 19 or 31); 66 a sheet-metal style name; 68, 69, 70 two
lengths and an area as text with unit, only in sheet-metal parts (232 of 242); 71 the
path of the material library.

Inventor User Defined Properties (custom): ids from 2 up, each named in the dictionary; 2095
of the parts have at least one (up to 30). Text (14371 values), f64 (226), s32 (202) and
FILETIME (113); 2 values have no name in the dictionary. In 50 parts the dictionary names
ids that have no value (custom properties that were deleted, by the look of it); 2045 parts
have at least one custom value.

### The part's appearance and material (`PmAppSegment`)

A part holds the definition of the appearance and of the material it uses, colour included:
the name alone is not all the file has. Surveyed on all 17 716 parts of the corpus
(2026-12-03): 28 are no readable compound file, 10 (all of release 2007) have no
`PmAppSegment`; in each of the other 17 678 the part's appearance is found with its colour
(2008 to 2010: 29, 2011 to 2027: 17 649, every part of every release).

**Which appearance is the part's.** Two places say it:

- The property set `bb586990-af3e-11d3-95a9-00a0c9b6e37a` ("_Private Model Information"),
  property 16, UTF-16 text (type 31), an XML fragment:
  `<PartActiveColorStyle><Category>Default</Category><StyleName>Copper - Polished</StyleName><Protein><MaterialId>Metal-021</MaterialId><Scale>1.000000</Scale><Rotation>0.000000</Rotation></Protein></PartActiveColorStyle>`.
  In every part of 2011 to 2027 (17 652), in none of 2008 to 2010. `StyleName` is the name
  Inventor shows, in the language of the installation that saved it (`Default`, `Vorgabe`,
  `Padrão`, `Semipolido`); `MaterialId` the id of the appearance in Inventor's library
  (`InvGen-071`, `Metal-045`, or four groups of hex digits for a user's own); `Category` a library category (`Miscellaneous`
  7753, `Default` 5450, `Metal/Steel` 1586, empty 862); `Scale` and `Rotation` of its image,
  written with the decimal sign of the saving system (a comma in 3282 parts). Design
  Tracking 72 holds the same name (section 7 above).
- The first node of `PmAppSegment` refers to a style node (below). It is the same
  appearance in 17 617 of the 17 649 parts that have both. In 14 the property set gives the
  name in another language than the style node has (`Semipolido` / `Semi-Polished`,
  `Vorgabe` / `Default`) and the library ids agree. In 17 the two differ and the file holds
  a style of the name the property set gives (`Turquoise`, `Red`, `Clear - Green 1` against
  `Default`); the thumbnails of three of them (`Base1.ipt`, `TapaE.ipt` of
  `ShoDavid__Dispensador_Alcohol_Gel_CAD`, `472-3952-Inside Rear Panel Pattern.ipt`) show the
  property set's appearance. So the property set says what the part looks like; what the
  reference then means (the material's own appearance, by the look of it) is not shown.
  In 2008 to 2010 the reference is all there is, and the thumbnails of three parts
  (`472-7359.ipt` blue, `conrod-bush.ipt` gold, `crank.ipt` steel) show its colour.

**The segment's first node `11fbeccd`** (55 bytes; 47 in 2012 to 2015, 51 in 2011): u32 0,
u16 1, (2008 to 2010: u32 6), then references, each with the top bit set: the part's
material (a node `6759d86e`), the style (`6759d86f`), then nodes of other settings
(`2ae52c91`, `6b4c0c42`, `ba93bb36`: lengths and angles as text, `6.35 mm`, `5 deg`;
`3235a9b8`; `e454fa4d`: line styles, `Visible Edges:ISO`; `37186901`: text styles with font
names; `42a65daa`; `d4227e2d`), not decoded.

**A style node `6759d86f`** (an appearance; from 1 to about 200 in a part: the ones it uses, or a whole
library copied in by its template; 617 different names are active in the corpus). All
nodes of the segment have 4 more bytes after their first 6 in 2008 to 2010, and 2 more from
2020, so the name starts at byte 29 (2008 to 2010), 25 (2011 to 2019), 27 (2020 to 2027);
the u32 before it has the top bit set (`16 00 00 80`, `17 00 00 80`). From there:

1. text16 name (`Copper - Polished`); text16 what kind of material it is, in words (`Metal.`,
   `Generic material.`, empty before 2013); u16 0; text16 its key in the style library,
   `1:` + the library's name + a line feed (`1:Copper (New/Polished)\n`: the old name where
   Inventor renamed a style).
2. From 2013: text16 (empty, or a GUID as text); text16 the library id (`Metal-021`: the
   `MaterialId` of the property set; empty in some); text16 a GUID as text
   (`AFEFC330-5E61-4E24-814F-AE810148B79D` in nearly all); u16; u16 (2); 16 bytes.
   2008 to 2010 instead: one u32 (0x41, 0x4d, 0x5d, 0x75 seen). 2011, 2012: nothing.
3. Four colours, each four f32 red, green, blue, alpha from 0 to 1: ambient, **diffuse**,
   specular, emissive; then f32 shininess (0 to 100). In 2008 to 2010 a u32 (0x10) follows
   each colour and a u32 (0x54) the shininess. The diffuse colour is the one the part is
   shown in (the thumbnails above; `Copper`: ambient 0.561 0.333 0.220, diffuse 0.659 0.349
   0.126, specular 0.718 0.440 0.260, emissive 0.098 three times, shininess 60) and its
   alpha the opacity (`Glass` 0.15, `Blue (Clear)` 0.5, `Lexan (Smoked)` 0.2; under 1 in
   313 active appearances).
4. text16 the image laid over the colour, empty in most (`surfaces\Cork.bmp`,
   `Woods & Plastics.Finish Carpentry.Wood.Cherry.png`): named by 433 active appearances,
   the diffuse colour is white in 259 of them. The image itself is not in the file.
5. Not decoded: f32 1.0, f32 100.0, f32 1.0, more numbers, f64s, and in 509 more active
   appearances a second image name further on (`Metals.Ornamental Metals.Aluminum.Brushed.Random.png`
   in a dark grey paint: a relief pattern, by the look of it), a text `Default` or a
   category (`Metals`, `Miscellaneous`), and from 2017 a block with the diffuse colour once
   more among f32 −1.0.

The names of a part's style nodes differ in all but 9 parts. A node `fda6d020` lists the
names of the styles of one kind with a number each (text8 `Colors`, `Materials`, `Lighting`,
`Dimension`, ...); `6759d870` lists those kinds.

**A material node `6759d86e`**: the same header and texts as a style (name `PVC-Piping`,
description `Polyvinyl chloride`, library key, from 2013 the library id `MaterialInv_056`),
then from 2013 f64s that start with the density in g/cm³ (1.4; `Steel`: 7.85, then 210 and
0.3, Young's modulus in GPa and Poisson's ratio by their values); the rest and the layout
before 2013 are not decoded. Its name is the material of Design Tracking 20 in the parts
looked at (`Generic` 8842, `Steel, Mild` 610, `Steel` 587); the two were not compared on
the corpus.

**One value from Inventor's API**, for `MIDWAY JOB LABEL.ipt` (2016, not in the corpus;
appearance `Copper - Polished`): colour 80, 80, 80, opacity 1. The file's diffuse colour is
0.737, 0.314, 0.184 (188, 80, 47), and the part's thumbnail is copper orange: the green
channel agrees, the other two of the API value do not match what the part looks like.

**Appearances of single faces and bodies** (noted, not decoded further): in the stored
solid, an attribute `NMx_FFColor_Entity-NamingMatching-attrib` (to 2022) or
`ATTRIB_CUSTOM-attrib` with the text `INV_NMX_FACE_COLOR_ATTRIB` (from 2024) on a face,
after the five common fields: s32 version, s32 2, s32 0, then a text, the name of a style
(`Anodized - Black`, `120,120,128`, also `Default`), s32s. 52 of 274 parts sampled hold such
attributes; whether the style of that name in `PmAppSegment` gives the face's colour, and
which of them differ from the part's appearance, is not checked. Solids brought in from
other formats carry `rgb_color-st-attrib` on bodies, lumps or faces: three f64 from 0 to 1
(6 of the 274).

**In an assembly**: `AmAppSegment` starts with a node `c5966b59` (10 bytes) and holds
style nodes `6759d86f` in 138 of 150 assemblies sampled, often one (`Default`, or one no part
of the assembly has, `Red (Chilli)`: an appearance given in the assembly, by the look of
it). The document nodes of `AmRxSegment` (section 8 "Occurrences") hold the appearance name
of each referenced part as the assembly last saw it. Where an occurrence is given another
appearance than its part's is not found yet.

## 8. Assemblies (`.iam`)

Found 2026-11-22 on the 5385 `.iam` files under `corpus/inventor/files` (releases 2001 to 2027: 1079
up to 2014, 1863 of 2015 to 2018, 1083 of 2019 to 2021, 1348 of 2022 and later; 4 are not
OLE2 files, 4 have no `UFRxDoc`). Nothing of this section is implemented. What is verified
and what is only seen is said with each item. The scratch programs that read it are in
`out/scratch/assemblies/py/` (not committed).

### The container

The same OLE2 container, `RSeDb`, release byte, compression and segment streams as a part
(sections 1 and 2). The segments of an assembly:

| Segment | In | Content |
|---|---|---|
| `AmDcSegment` | all | parameters, work geometry, the occurrences, patterns of occurrences, constraints (section "Occurrences" and after) |
| `AmRxSegment` | all | per occurrence the placement, the box, mass properties, the appearance; the bill of materials |
| `AmBrowserSegment` | all | the browser tree: one entry per occurrence, constraint, folder, with a class name as text |
| `AmBREPSegment` | all | an ASM binary stream like a part's (`f645595c`): under 1 KB and without a body in 5224 of 5375 assemblies; 151 hold bodies (all 104 assemblies with features of their own, and 33 more) |
| `AmGraphicsSegment`, `AmAppSegment`, `NBNotebookSegment` | all | graphics, styles and settings, notebook |
| `DesignViewSegment` | 5325 | view representations |
| `FBAttributeSegment` | 1129 | not looked at |

The M and B streams, the block list, the type list and the nodes read as in a part; header A
and the label `2b48a42b` are the part's. Releases up to 2014 have no tail after a node (the
rule of section 2, here confirmed: `AmDcSegment`, `AmRxSegment` and `AmBREPSegment` of all
1081 assemblies up to 2014 read to their end without tails, and all 4294 later ones with).

The assembly's own mass properties are stored too: node `e5dde747`, not decoded yet. They are
evidence that does not come from the matrix, beside the centre of each occurrence's box stored
beside the matrix and the box `cb072b3b` of the referenced part as the assembly last saw it.

### `UFRxDoc`: the document, the files it refers to

One stream at the top of the container, not compressed. A part has it too (with an empty
list). Read in 5377 files; the list of references is read in all of them by the rules of
"Reading it" below (4880 lists with entries, 497 empty).

From the start:

- 30 × u16 (not decoded).
- Version stamps of 14 bytes: u16 `0x4000 + N` (N is the release number, year = N + 1996),
  u16, u16, an 8-byte FILETIME. Two of them with a u16 between, then the **creation
  message** as text16: "Document PATH was created using in-development software (11.0
  Internal) and cannot be opened ...", with schema numbers and a date. PATH is the file the
  document descends from, in nearly all files the **template**: `Standard (in).iam` (908 of
  1793 files sampled), `Standard (mm).iam` (289), the Design Accelerator's calculation
  templates (157), `Weldment (ANSI).iam`, `harness.iam`; in 98 it is the file's own name
  (Autodesk's own samples). 142 files have no message. This is the only place the template
  is named: it is never in the list of references.
- More stamps (older releases the document went through), then **the document's own
  record**: guid A, u32, guid B, text16 **stored path**: the absolute path the file had on
  the machine that saved it last. The file name in it is not always the file's name on disk
  (a copy made outside Inventor, the files in `OldVersions` folders: `NAME.0013.iam` holds
  `NAME.iam`).
  - guid B is the document's **internal name**: it is what a referring file stores (below)
    and it stays when the file is saved again.
  - guid A is the **revision**: it changes with a save (below).
- Names of representations (text16 `Default`, `DesignView`, `Master` or `[Primary]`, in the
  language of the program), stamps again, and then the list. What lies between the own record
  and the list (representations, levels of detail, their tables) is not decoded field by
  field; "Reading it" says how the list is found. From 2022 a u16 stands directly before the
  count (0x20 in 2022, 0x22 2023, 0x24 2024, 0x25 2025, 0x26 2026, 0x27 2027); before that the
  same kind of number (0x14 in 2011, 0x17 2014, 0x18 2016, 0x1d 2019, 0x1f 2021) stands
  further up.

**Reading it** (worked out 2026-11-22 on the 5377 files with a `UFRxDoc`; every list read,
37498 entries, the same entries as the investigation's reader where it read one):

- A **stamp** is 14 bytes: u16 `0x4000 + N`, u16, u16,
  u64 FILETIME (`0x8000 + N` in the files of 2007 to 2011, `0x4000 + N` from 2012). N is 1
  (a stamp of schema 1: `0x4001`, `0x2328`, `0x0064`, time 0) or a release number not above
  the file's own (the release byte of `RSeDb`); the time is 0 or has 0x01 as its top byte.
  Both checks are needed: in a few files the first bytes of the guid after the last stamp
  read as a stamp (N 0x32, 0x08, 1) when only the u16 is checked.
- **Head**: the first stamp lies at an even offset from 0x20 to 0x7F and a second one
  follows 16 bytes after it (u16 between): at 0x2C in 2007, 0x2E 2009, 0x30 2011, 0x34 2012
  to 2014, 0x36 2015 to 2021, 0x3C from 2022. After the second stamp a text16, the
  **message** (the creation message, a "Database schema is ..." message, or empty: 248 files
  have an empty text16 here), then pairs of u16 and stamp as long as a stamp follows the u16.
- **Own record**: guid A (revision), u32, guid B (internal name), text16 stored path. Up to
  release 2007 the number between the guids is a u16 (2 files of 2007; 2009 has the u32).
- **The list**: from the end of the own record, the first offset `o` where either
  - u32 `count` ≥ 1, text16 `name`, u32 0 and `count` entries that read as the table below
    says (text16 path not empty, the zero fields zero, a text16 after each member); or
  - u32 `count` = 0, text16 `name`, u32 0, at one of the places an empty list stands:
    - from 2022: a u16 at `o` − 2 that is not 0, a stamp at `o` − 16;
    - 2015 to 2021: a u16 from 0x10 to 0x2F at `o` − 54, a u16 0 at `o` − 38, a u32 0 at
      `o` − 4 (between them two 16-byte ids, the first `e1 81 0f e6 d0 11 b3 49 07 7e c3 93
      00 00 00 06` in all 30 empty lists of these releases);
    - up to 2014: a u32 0 at `o` − 18, a u16 1 at `o` − 14, a u16 0 at `o` − 6, a u32 0 at
      `o` − 4 (the u16 at `o` − 22 is the release number of the table, 0x0C to 0x17).
  An empty list is accepted only there: a count of 0 with an empty text16 after it is common
  elsewhere. All 497 empty lists stand at such a place (242 of them from 2015), and none of
  these files holds the text `.ipt` or `.iam` after the list. Of the 4880 lists with
  entries, 4688 stand at such a place too and 192 do not (other tables between: positional
  representations, levels of detail); none was found before the place where the
  investigation's reader found it.
  The 27 lists that the investigation reported as "not parsed" are among the 497 empty ones.
- From 2015 the list ends before the occurrence blocks (below); nothing is read after it.

**The list of references:**

- u32 `count`
- text16 `name`: empty in most files. Where it is set (610 files) it is a name the document
  had before: the file was saved or copied under another name (`Layer_Template` in
  `Layer_Template1.iam`; in 344 the file name starts with it, in 98 it is the file name).
  Never a reference.
- u32 0
- `count` entries:

| Field | Content |
|---|---|
| text16 `path` | the stored path of the referenced file: absolute in 37249 of 37498 entries, a UNC path in 240, relative in 9 |
| u32 `flags` | not decoded (bit 0 set in 58 %); `0xFFFFFFFF` in 2071 entries, of which 1911 are found on disk, so it does not mean "missing" |
| text16 `location` | the name of the project location the path lies in: `Workspace` (18060; the program's language: `Arbeitsbereich`, `Espace de travail`, `Obszar roboczy`, ...), `Content Center Files` (1968), a library name (`My Hardware`, 25), or empty (16888) |
| u16 `location kind` | 0 none, 1 workspace, 3 library (Content Center and named libraries), 4 (40 entries, location empty; not understood) |
| text16 `display name` | set in 2505 entries: the name the referenced document shows when it is not its file name (a member of a part family, a file saved under another name) |
| u32 0, u16 `z`, u16 0 | `z` = 0x2000 in 536 entries, all of them the factory behind a family member (below) |
| guid | the referenced document's internal name (its guid B) |
| guid | the referenced document's revision (its guid A) when this file was saved |
| u32 `id` | the number by which the occurrences name this reference (rising, with gaps) |
| u32 `uses` | the number of occurrences of that document (equal to the occurrences linked to it in 2158 of 2176 entries checked; entries with bit 0x10 in `kind flags` have no occurrence) |
| u32 | not decoded |
| u32 `kind flags` | 1 in 36277 entries; bit 0x20 (467): a **member** of an iPart or iAssembly family; 0x10 (373): referenced without an occurrence of its own; 0x80 (381) not understood |

After an entry with bit 0x20: text16 (the member's name, the row of the family table) and a
u32. The entry after it is the **factory** (the family's file, `z` = 0x2000); it counts in
`count`. A factory that cannot be found does not stop the member from being placed: the
member is a file of its own.

Every entry seen ends in `.ipt` (31434) or `.iam` (6064): the kind of a reference is its
extension. Spreadsheets, images and other linked files are not in this list.

Nine entries (in 9 assemblies of 2017 to 2026) have no file path but the form
`**CONTAINER*LocalDocs*KEY*NAME.ipt` (or `.iam`): CONTAINER is the assembly's own stored
path in all nine, and the assembly holds a storage `LocalDocs/KEY/` (45 or 46 streams): a
document **kept inside the assembly**, not a file beside it. Location kind 0, `kind flags`
1, one occurrence or three. Its content was not looked at.

The layout of an entry is the same from release 2007 to 2027.

**Which file is meant** (measured on the corpus, "Survey: do the assemblies find their files?" below):

- The file names on disk are those of the stored paths; the folders are those of another
  machine. Take the referenced path relative to the folder of the document's own stored
  path and apply it to the folder the assembly is in now: that finds the file for 33055 of
  36134 references (91 %), and the file found has the stored internal name in 99.76 % of
  them (and the stored revision in 93.2 %: the others were saved again after the assembly).
- Otherwise look for a file of that name below the assembly's folder, then in the folders
  above it. When several files have the name, the internal name (guid B, read from each
  candidate's own `UFRxDoc`) says which one; it does not tell copies of one file apart
  (332 of 420 such cases: the candidates are the same document).

**After the list** (decoded 2026-11-22 on every `.iam` under `corpus/inventor/files` outside
`OldVersions` with a `UFRxDoc`: all 4712 lists with entries of releases 2009 to 2027 read to
the end of the blocks field by field, nothing searched; the 2 files of release 2007 do not,
below):

1. From 2015: u8 0.
2. **Other files**: u32 `count`, then `count` entries (75 assemblies have any, 1180 entries):
   images of a decal or weld symbol, an imported STEP file, a spreadsheet, the results of a
   simulation, `Embedding 1\` for an embedded object. Never a part or an assembly that an
   occurrence places.

   | Field | Content |
   |---|---|
   | u32 `id` | a running number |
   | u64 | a FILETIME or 0 |
   | u32 1, u32 0 | in three entries of 2025 the two are the other way round |
   | u32 | from 2016 only (0, 0x11, 0x19, 0x59) |
   | text16 `path` | |
   | u32 | not decoded (0xFFFFFFFF or a small number) |
   | text16 `location`, u16 `location kind` | as in a reference |
   | text16 `display name`, u32 0, u16 0, u16 0 | as in a reference |

3. From 2015: u8 0.
4. u32 `blocks`, then that many **blocks**.

**A block** ties one occurrence to its document:

| Field | Content |
|---|---|
| u32 `kind` | 0: an occurrence (66950 of 67162 blocks). 1: not an occurrence (211 blocks, the last of the list in all but 11): 176 with a `reference id` (seen where the document is a member of a family and the reference its factory), 35 of 2022 and later with `reference id` 0 and `k` = 2 (not understood). 2: seen once (an occurrence with a placement) |
| 16 bytes, u32 0 | only in the block that follows a block of kind 1 with `reference id` 0 (11 blocks of 2024 and 2025) |
| u32 `reference id` | the `id` of an entry of the list of references; 0: the occurrence has **no document** (a weld bead, a wire or cable of a harness, a virtual component; 753 of 66926 occurrences) |
| u32 `occurrence id` | the number of section "Occurrences" |
| u32 | a running number |
| u32 `instance` | the number after the colon in the default name |
| text16 `name` | the occurrence's name where one is stored (19124 blocks); empty in 71 % |
| header tail | by release, below |
| sections A and B | property tables; present when `reference id` is not 0 (up to 2021) or when `has` is 1 (from 2022) |
| trailer | by release, below |

Header tail:

| Releases | Bytes |
|---|---|
| 2009 to 2014 | u32 0, u8 1 |
| 2015, 2016 | u32 0, u8 1, u8 `f` |
| 2017 to 2021 | u32 0, u8 1, u8 `f`, u8 0 |
| from 2022 | u32 0, u32 `flags`, u32 `k`, u8 `has`, 7 × 0 |

`f` is 0 or 1 (1 in 97 of 31725 blocks; not understood). `flags` is 0x20800000, with
0x40000000 added where the older releases have `f` = 1 (28 of 17744 blocks) and 0x00080000
in one block. `k` is 0, or 2
in the blocks of kind 1 without a reference.

A **section**: u32 `n`, u32 `n` again, then `n` entries: u8 (0 or 1), u8 `key`, u32 `m`,
`m` × (u8 `key` again, value), u32 0. `m` is 1 in every block. The value's size follows from
the key:

| Keys | Value |
|---|---|
| 0x07, 0x0D, 0x0F, 0x10, 0x1D | u8 |
| 0x19 | u32 |
| 0x05, 0x1E | text16 (0x05: the document's display name; 0x1E: its part number) |
| every other key (0x02 to 0x2E seen; 0x11, 0x24, 0x25 from 2014, 0x2A, 0x2B from 2017, 0x2C, 0x2D from 2022, 0x2E from 2024) | 16 bytes (internal names and revisions of the document, of its representations) |

Section A has 11 to 20 entries in a block of kind 0 (first byte 1 on 87 % of them), 0 to 7
in a block of kind 1; section B has 7, 13, 14 or 15 (first byte always 0). The reader uses
no value; it needs the sizes to step over them.

Trailer:

| Releases | Bytes |
|---|---|
| 2009 to 2014 | links, u32 0, u32 `member`, 2 × 0 |
| 2015 to 2021 | links, u32 0, u32 `member`, 3 × 0 |
| from 2022 | when the block has sections: links, u32 0; always: u32 `member`, u16 0, u32 (0xFFFFFFFF; 1 in one block), text16 (empty; a number as text, `0` to `182`, on the wires of a harness), u8 0 |

`links`: u32 `count`, then `count` × (text16 name, 16 bytes, u32 length and that many ASCII
bytes: `Export`): parameters the occurrence's document exports to this one (14 blocks have
any). `member`: in the block of a **factory** that stands behind a member occurrence (list
entry with bit 0x10: no placement of its own; 12 blocks) the `occurrence id` of that member;
else 0.

Checked against the segments: every placement node `232792bc` of the 4712 assemblies (66926)
has exactly one block of kind 0 (one of kind 2) with its `occurrence id`, never two, and the
block's `reference id` is an entry of the list or 0. Blocks of kind 0 without a placement: the
12 factory blocks and 13 others (not looked at).

**Release 2007** (2 assemblies, 19 blocks): the entries of a section follow the header
without the two counts. Not decoded; the reader says so and places nothing. Release 2009 (2
assemblies) reads here, but its segments do not ("Occurrences").

### Occurrences

An occurrence (a placed instance of a referenced document) is in five places, joined by two
numbers: its `index` (header A of its node in `AmDcSegment`) and its `occurrence id`.

| Where | What | Joined by |
|---|---|---|
| `AmDcSegment` `90874d61` | the occurrence: name (its label), flags, order | `index` |
| `AmDcSegment` `90874d60` (`06dcefa9` for one of them; `33f69125` for a weldment's bead occurrence, "Features of the assembly") | its component record: `occurrence id`, the box | names the `90874d61` node |
| `AmRxSegment` `232792bc` | placement | `index` and `occurrence id` at its end |
| `UFRxDoc`, block after the list | which document, the instance number, a stored name | `occurrence id` |
| `AmBrowserSegment` `767a2031` | the name the browser shows | `occurrence id` |

Joined on 379 assemblies of 2015 and later: 5067 occurrences in `AmDcSegment`, 5067 in
`AmRxSegment`, every one paired by `index`; with the blocks of `UFRxDoc` decoded every
placement of the corpus has its block (above).

Up to release 2014 the placement node does not hold the `index`: there the placement's
`occurrence id` leads to the component record `90874d60` with that id and from it to the
occurrence. **Releases before 2011** (4 assemblies: 2007 and 2009) have other node layouts
(a `90874d61` of 46 bytes, a `90874d60` of 112) and are not decoded. The corpus
has 67135 occurrences in 4921 assemblies (288 have none); 3609 assemblies have 1 to 10,
1090 have 11 to 50, 189 have 51 to 200, 28 have 201 to 500, 5 more (at most 942). These
are the occurrences of the file itself, not those inside its sub-assemblies.

**`90874d61` occurrence** (`AmDcSegment`): header B (header A, then `H` bytes of 0xFF), u32 a
running number, reference to its `90874d60`.

- `first_attribute` is a label `2b48a42b`. Its name is set in 17306 of 66173 occurrences
  with a document, empty in the others.
- **The name.** Four sources, compared on every occurrence with a document:
  1. the browser's entry (below): every one of them has one, and it is the name as the
     browser showed it when the file was saved;
  2. the block's `name` in `UFRxDoc` (11430 where the label is empty): equal to the browser's
     name in all of them;
  3. the label: equal to the browser's name in 16827 of 17306; in the other 479 the browser
     shows another name (the label holds a name made from the part number where the browser
     shows the file's; which one Inventor shows today is not known);
  4. neither stored (37428): the default name, the referenced document's display name (of
     the list entry; else its file name without extension), `:`, the block's `instance`.
     Equal to the browser's name in 34761; in 2472 only the part before the colon differs
     (the browser shows the display name the referenced file itself carries, a Content
     Center part's designation for one), in 93 only the number, in 102 both.
  An occurrence without a document has no browser entry of these classes; its name is the
  label or the block's `name` where one is set (weld beads have none).
- `parent` is the document node `90874d63` in all 8847 looked at: the occurrences of one
  file are a flat list. The tree of a product comes from sub-assemblies being files with
  their own lists.
- `flags`: 0x200 is always set. Other bits:

| Bit | Meaning | Evidence |
|---|---|---|
| 0x00000100 | suppressed | seen in 11 of 8847; in a family assembly whose table switches between parts, exactly the parts of the rows that are not active carry it |
| 0x02000000 | grounded (presumed) | 1213 of 8847; in 445 of 664 assemblies the first occurrence has it, and most assemblies have exactly one; not checked against a file whose state is known |
| 0x04000000 | element of a component pattern | 512 of 512 occurrences named by a pattern element have it, 0 of 5509 others |
| 0x01000000, 0x40000000 | not understood | 119 and 45 of 8847; the second only on occurrences for which no document was found |

Visibility is not in these flags (view representations hold it; not looked at). Flexible
sub-assemblies and positional overrides inside a sub-assembly were not identified.

**`90874d60` component record:** header B; a list (empty); u32; a list (kind 2) of one
reference: the occurrence; reference to a box `cb072b3b`; u16; u32 `occurrence id`; text16
`DCx`; u16. Read from the end (the same in every release from 2011): reference to the
occurrence at −26, to the box at −22, `occurrence id` at −16.

**`cb072b3b` box:** 14 + `C` bytes; a list (kind 2) of references; 44 bytes of 0; u8 `set`;
6 × f64: the corners (min x, y, z, max x, y, z) of the referenced document's bodies in
**its own** coordinates, cm; then nothing (up to 2014), 64 bytes (2015 to 2021), 65 (2022,
2023), 97 (2024 to 2026) or 113 (2027): read it from the front. `set` 0: no box (the six
numbers are 0, or +max three times and −max three times: an empty box).

**`232792bc` placement** (`AmRxSegment`):

   Read from the end, as the reader does: the `occurrence id` at −12 and the `index` at −4
   (from 2015), the `occurrence id` at −8 (up to 2014).
1. u32 0; u16 a number; reference to the occurrence's document node (`fdcd32fe`, or
   `3b7812b7`: text16 `AmRx`, guids that the referenced file's own `UFRxDoc` also holds,
   the same box as `cb072b3b`, the appearance name).
2. One node per file (the first of the segment in every file looked at) has 4 more bytes
   here: `03 02 00 00`.
3. u16 `ones`, u16 `zeros`: two masks over the 16 cells of a 4 × 4 matrix in row-major order
   (bit i is cell i; cell 3, 7, 11 are the translation, cells 12 to 15 the last row).
   A cell with its bit in `zeros` only is 0, in `ones` only is 1, in both is −1; every other
   cell follows as f64, in cell order. (An occurrence at the origin: `ones` 0x8421,
   `zeros` 0x7BDE, no f64. A general one: 0x8000, 0x7000, twelve f64.)
4. 124 bytes (117 up to release 2014). In them, in most nodes, three vectors: (0, 0, 1), a
   direction, and the centre of the box in assembly coordinates (matrix × box centre: equal
   to 1e-6 in 3135 of 5397 occurrences with a box; in the others these bytes hold other
   values; not decoded). The last 12 bytes are u32 `occurrence id`, u32 0, u32 `index`; up to
   2014 the last 8 are u32 `occurrence id`, u32 0 (the `index` is not there).

The matrix takes a point of the referenced document to the assembly: p′ = R·p + t, lengths
in cm.

- **Verified on geometry:** an assembly of a flywheel and four pins in its four holes
  (`Flywheel.iam`, 2022): the flywheel has the identity; each pin's axis, taken from the
  pin's stored solid and moved by its matrix, lies on the axis of one of the four holes of
  the flywheel's stored solid within 0.001 mm, each pin on another hole.
- **Verified on the numbers:** the 3 × 3 part is orthonormal (rows of unit length and square
  to each other within 1e-6) with determinant +1 in every placement of the corpus (67126 in
  5211 assemblies, 17796 of them from releases up to 2014). No occurrence is mirrored: a
  mirrored component is a file of its own.
- **Verified through sub-assemblies** (`tools/assembly_occ.py`, 2026-11-22): the box an
  assembly stores for an occurrence of a sub-assembly (in the sub-assembly's coordinates)
  equals within 0.01 mm the box of the sub-assembly's own occurrences, each part's stored
  solid moved by its matrix (by the product of the matrices through further levels),
  suppressed occurrences left out: in 3730 of 5581 compared; in 1505 of them a placement on
  the way turns its part (111 through two or more levels). In 1433 more the stored box lies
  within what the faces of the solids can reach; 418 differ (below). So a sub-assembly's
  occurrence places the whole of it by the same rule, and matrices compose as
  outer · inner.
- **Presumed:** that nothing but this matrix moves an occurrence (positional
  representations, flexible sub-assemblies).

**The stored box against the document** (`autodesk2sc X.iam --occurrences --check`; all `.iam` of
the corpus, the occurrences of each file itself). For an occurrence of a part whose file is
found and whose stored solid reads, the box `cb072b3b` is compared with the solid's vertices
and three points inside every edge:

| Releases | compared | equal within 0.01 mm | within what the faces can reach | differs |
|---|---|---|---|---|
| up to 2014 | 12438 | 9938 (79.9 %) | 2291 | 209 |
| 2015 to 2021 | 20887 | 16747 (80.2 %) | 3391 | 749 |
| 2022 and later | 13859 | 10234 (73.8 %) | 2990 | 635 |

"Within what the faces can reach": the stored box is larger than the points on the edges
and no larger than a bound from outside (the box of the whole circle of a round edge, of the
whole sphere or torus, of the control net of a spline face); the true box of such a solid is
not computed, so these neither confirm nor contradict. Of the 1593 that differ, in 1449 the
stored box holds the solid and reaches further (417 of those parts hold other bodies than
their solids, surfaces for one, which the box seems to include; for the others the cause is
not known: the gap is below 1 % of the part's size in a fifth of a sample, above its size
in a seventh), in 96 it is smaller than the solid, in 48 the two cross. In a sample of 1668
differing occurrences the stored box equalled the solid of another part of the same assembly
in 2, and every other occurrence of the same part differed too (all but 1): the difference
belongs to the part's file (saved again after the assembly, or a box that is not the
solid's), not to the link between occurrence and document.

**`767a2031` browser entry of an occurrence** (`AmBrowserSegment`): ends with u32
`occurrence id`, text16 `BRx`, u16 1 (the id at −16), as a component record does. Before
them, 7 or 11 bytes back, the entry's class as text16 (`AmPartInstEntry` for a part,
`AmAssmInstEntry` for a sub-assembly), and directly before the class the **name** as text16
(`Flywheel Pivot Pin:1`). The length of a text16 that ends at a known place is found from
the end: it is the only length L whose u32 stands 4 + 2 L bytes before that place (a name
holds no character 0).

**Patterns of occurrences.** A pattern node (`d739edbb`: around an axis, seen with a count
and an axis; `34aacb53`, presumably along directions; 277 and 682 in the corpus, in 352
assemblies) owns elements `889e21c1`: u32 0, u16, u32 the element's number from 1, u32 0, a
list (kind 2) of references to the occurrences of that element, reference to the pattern.
Every element's occurrences are ordinary occurrences with their own matrix (6018 elements),
so placing needs nothing from the pattern; rebuilding it as a pattern does.

Instances of one part are told apart by `occurrence id` (unique in a file in all 369 files
checked) and by their instance number.

### Constraints and joints

Counted from the class names in `AmBrowserSegment` (text in each browser entry) over the
5209 assemblies outside `OldVersions`:

| Kind | Browser class | Entries | Assemblies |
|---|---|---|---|
| Mate | `AmMateEntry` | 42342 | 2168 |
| Flush | `AmFlushEntry` | 12550 | 1631 |
| Insert | `AmInsertEntry` | 10073 | 1091 |
| Angle | `AmAngleEntry` | 3078 | 940 |
| Tangent | `AmTangentEntry` | 943 | 207 |
| Symmetry | `AmSymmetryEntry` | 78 | 57 |
| Motion: rotation | `AmRelateRotationEntry` | 360 | 147 |
| Motion: rotation and translation | `AmRelateRotateTranslateEntry` | 11 | 8 |
| Transitional | `AmTransitionalEntry` | 2 | 2 |
| Joint: rotational | `AmRevoluteJointEntry` | 283 | 71 |
| Joint: cylindrical | `AmCylindricalJointEntry` | 54 | 27 |
| Joint: slider | `AmTranslationJointEntry` | 23 | 16 |
| Joint: planar | `AmPlanarJointEntry` | 2 | 1 |
| Joint: ball | `AmBallJointEntry` | 1 | 1 |
| Joint: rigid | `AmWeldJointEntry` | 577 | 133 |

The rigid joint's entry class is `AmWeldJointEntry` (its browser name is `Rigid:1`; first read as
a weld entry, corrected 2026-11-24). Interface (iMate) entries: 1837 results in about 110 assemblies. 2773
assemblies hold at least one constraint node; 2148 have occurrences and no constraint at all
(placed and left, or grounded).

#### The constraint node

All in `AmDcSegment`. One layout for every type and every release 2011 to 2027 (all 79260
nodes of the 2773 assemblies read with it):

| Field | |
|---|---|
| header A | flags below; `index`; first attribute = the label `2b48a42b` |
| u32 | `FFFFFFFF` (0 on 909 nodes); always 4 bytes, in every release |
| reference | the group `572dbc7c` that lists the assembly's constraints |
| u8 | **kind** |
| list (kind 2) | the **sides**: 2 references, 3 for symmetry and for an angle with a reference vector |
| list (kind 2) | the **parameter holders** `258ec6e1` (none, 1, or 3 with limits; more for joints) |
| u8 | 0; 4 on 853 flushes, 1, 3, 5 on a few hundred nodes; not understood. On joints a **status**: 0 on 1086 of 1122 placed joints, of which 1077 hold on their frames; 1, 3 or 4 on 36, of which 20 do not hold ("Joints" below) |
| u32 | the **number** of the default name |
| u32 | bits: `0x2` and `0x4` limits in use (with both, lower < upper in 134 of 144; which bit is which limit is not known), `0x1` unknown, `0x2000` on 771 inserts (presumed: rotation locked); joints use other bits ("Joints" below) |
| u8 | 3; from release 2013 (absent up to 2012) |

The type says which kinds a node may hold, the kind byte says what it is:

| Type | Kinds | Nodes |
|---|---|---|
| `4e86f047` | any | 59318 |
| `4e86f048` | 1 | 7383 |
| `4e86f04a` | 2 | 2601 |
| `4e86f04b` | 3 | 1160 |
| `b2d4290f` | 5 | 3756 |
| `5b10bf5b` | 4 | 67 |
| `668bf010` | 6 | 19 |
| `668bf011` | 7 | 1 |
| `49164ea0` | 9 | 1 |
| `1e9612ba` | 11 | 590 |
| `fa0306f9` | 12 (more fields follow, with a text) | 4364 |

`723ba8b3`, counted as a constraint in the first survey, is a proxy (below).

| Kind | | Nodes | Sides |
|---|---|---|---|
| 1 | mate | 42977 | any two of plane, line, point |
| 2 | flush | 12567 | two planes |
| 3 | angle | 3163 | two directions or planes or lines; a third direction when explicit |
| 4 | tangent | 943 | cylinder, cone, sphere, torus, plane, line |
| 5 | insert | 11168 | two circles |
| 6 | motion: rotation | 360 | two directions; parameter role 5 = ratio |
| 7 | motion: rotation and translation | 11 | |
| 9 | transitional | 2 | |
| 11 | projected reference: geometry of one part projected into a sketch of another, the link of an adaptive part (no parameter, no browser entry among the constraints; "Kind 11" below) | 2687 | side 1 the source's curves (`76cf355f`, `f076940b`, `ead04921`, `82ac86ae`), side 2 the sketch's (`f076940a`) |
| 12 | an add-in's association (`fa0306f9` only; the node ends with the owner's text; no parameter, no browser entry; "Kind 12" below) | 4364 | work points and planes, faces, edges |
| 14, 15, 16, 17, 18, 19 | joint: rotational, slider, rigid, ball, cylindrical, planar | 283, 23, 577, 1, 54, 2 | two sides `b91fce52`, each a frame `55ce9b23` ("Joints" below) |
| 20 | symmetry | 78 | three planes |

With the types added in this table the counts per kind equal the browser's (tangent 943,
motion 360 and 11, transitional 2, joints). The names of kinds 14 to 19 follow from equal
counts with the browser classes (16: 577 nodes, 577 entries `AmWeldJointEntry` named `Rigid:N`)
and from what each kind holds fixed between its two frames ("Joints" below).

**Name.** The browser shows `Kind:number` (`Mate:1`, `Flush:12`, `Insert:3`, `Angle:2`,
`Tangent:1`; joints `Rotational:1`, `Rigid:1`, `Cylindrical:1`, `Slider:1`, `Planar:1`,
`Ball:1`; the word is in the language of the program that saved the file: `Obrotowe`,
`Rotativa`, `Drehbar`, `Sztywne`, `Starr`, `Corredera`, ... were seen)
with the node's number, unless the label holds a name (the user renamed it).
No reference from a browser entry to its constraint node was found; the entries stand in the
order of the labels' positions.

**Flags of header A** (`0x200` is always set):

| Bit | |
|---|---|
| `0x100` | suppressed (equals the browser entry's suppressed field where compared) |
| `0x400000` | side 1 is turned: its normal or direction is taken reversed |
| `0x800000` | side 2 is turned |
| `0x1000000` | insert: opposed (without: aligned); angle: undirected |
| `0x2000000` | angle: explicit reference vector (the third side) |
| `0x100000` | made from iMates: its sides are `1caefc09` (1832 nodes, exactly those) |
| `0x200000`, `0x2`, `0x4`, `0x8` | not known (the last three were seen with constraints that do not hold and with missing occurrences) |

**Side** `b91fce52`: 6 bytes, reference to the occurrence `90874d61` of the assembly (0: the
geometry belongs to the assembly itself, or the side is found by its path alone), reference
to the geometry copy, u32 0. `1caefc09`: the same and a 16-byte id (iMate). `f2c761b8`: the
same and one more reference (to a `262b3a9f`; not decoded): the sides of tangent and
transitional constraints in every release. A joint's sides are plain `b91fce52` whose
geometry copy is a frame `55ce9b23` with a proxy `c9a8bc23` ("Joints" below); the sides of
kind 11 are plain too, with copies `76cf355f`, `f076940a`,
`f076940b`, `ead04921` (lists of curves: "Kind 11" below).

**Parameter holder** `258ec6e1`: 6 bytes, u16 role, reference to the parameter `90874d26`,
u32 0. Low byte of the role: 3 length, 4 angle, 5 ratio. High byte: 0 the value, 1 the lower
and 2 the upper limit (the three stand together on 221 mates, 70 flushes, 218 inserts and
18 angles); joints use the high byte 3 to 12 for their own values and limits ("Joints"
below).

**Parameter** `90874d26` of an assembly: header B, text16 name (`d5`), 4 bytes, reference
unit, reference formula, f64 nominal, f64 **value** (cm or radians).

#### The geometry a side refers to

A side's geometry node is a **copy** of the piece of geometry, kept in the assembly, **in the
coordinates of the document that owns it** (the part, also through sub-assemblies), cm:

| Type | | Where |
|---|---|---|
| `ce52df42` | plane: origin, u, v (normal = u × v) | 9 f64, 72 bytes before the end |
| `8ef06c89` | line: point, direction | 6 f64, 49 before the end |
| `ce52df40` | direction | 3 f64, 24 before the end |
| `ce52df3e` | point | after the context: 4 bytes (8 from release 2018), 3 f64 |
| `9e43716a` | circle: centre, normal, major direction, radius | 10 f64, 100 before the end |
| `4116da9e` | cylinder: radius, point on the axis, axis | 7 f64, 128 before the end |
| `e70647c2`, `e70647c3`, `e70647c4` | cone, sphere, torus | not decoded |
| `55ce9b23` | joint frame: a matrix (origin and the three axes) | after the context: 4 bytes (8 from release 2018), then two masks and the open cells as in a placement ("Joints" below) |

Each starts: header B, u32, reference to its **context** `375eaee5` (0: geometry of the
assembly itself, such as its origin planes), and from release 2018 one more u32.

**Context** `375eaee5`: at 20 + C a text16 `DCx`, then a text16 with the **path**: the
occurrence ids from the opened assembly down to the document that owns the geometry, joined
by `:` (`2`, `16:10`, `5:2:2`). u16 1, u32, reference, u32 0, a list with one matrix per
level below the first (masks as in a placement), u8. The path composes with the placements:
placing the copy by outer · inner along the path gives its place in the assembly (checked on
every constraint below, through up to three levels).

**Proxy.** Every copy has a proxy node that says which entity of the owner it copies. Header
A, u32 `FFFFFFFF`, then

| | |
|---|---|
| u16 | `0x0500` |
| u32 | 0 |
| text16 | `PmDCSegment::A:B:N` (or `AmDcSegment::...` for geometry of a sub-assembly, or a short number text) |
| text16 | the path (as in the context) |
| u16, u32 | 1, the index of the body (2: the solid of a part with one solid) |
| u32 | 0; from release 2018 |
| u32 | the index again |
| two lists (kind 8), u8 0 | |
| tail | by type, below |

| Proxy type | Copy | Tail |
|---|---|---|
| `90874d56` | plane of a planar face | u8 1, ref copy, u32 0, ref name table, u32 key |
| `1dee2cf3` | line: the axis of a round face | ref copy, ref table, u32 key |
| `723ba8b3`, `edaeac7b`, `38f3caaa`, `36286857` | cylinder, cone, sphere, torus face | u8 1, ref copy, ref table, u32 key |
| `b10d8b80` | direction of a face | ref copy, u32 0, ref table, u32 key |
| `6ca92d02` | circle of an edge | ref copy, ref table, u32 key, u8 1 |
| `88fa65ca`, `b884a1e1` | line of an edge | ref copy, ref table, u32 key |
| `28b21fd5` | direction of an edge | ref copy, ref to a boolean `90874d28`, ref table, u32 key |
| `e2ccc3b7` | point on an edge | ref copy, ref table, u32 key, f64: 0 the centre of a circular edge, 0.5 the middle, 1 an end |
| `0c48b861`, `a76b22a0`, `0c48b860`, `0830c1b0`, `5d807360`, `618c9e00` | work plane, work axis, work point, direction of a work plane or axis (origin geometry too) | no name: `FFFFFFFF`, ref copy, then either `0x0500`, u32 0, text16 key ending in the feature's `index`, text16 path, u16 1, u32 index (work geometry of the part or sub-assembly), or `0x0501`, a reference to the assembly's own geometry node and its index (work or origin geometry of this assembly: the side has no occurrence and the copy no context) |
| `8f02799b` | what an iMate of the owner defines | no name: `FFFFFFFF`, u32 (7, 8, 9, 13, 20 seen), ref copy, 16-byte id of the iMate, reference, u32, text16 the iMate's name. Which face or edge the iMate stands on is in the owner's file; not followed |
| `ca674c90`, `b045e1cc`, `0f1b01f0` | a point that several entities name together (the origin of a joint's frame: 591 of 2328) | ref copy, ref table, u32 key, then more (table, key) pairs; which point of the entities is not decoded |
| `c9a8bc23` | the frame of a joint's side | no name: "Joints" below |
| `8eb19f04`, `d80ce357`, `27e9a56f`, `748fbd64` | several keys | not decoded |

The name table is a `cce92042` of the assembly's own `AmDcSegment` (6 bytes, reference,
u32, u32 count, count × (u32 key, reference to the entry)): the assembly keeps a **copy of
the part's name entries** (section 5) for the entities it uses. An entry starts with 6
bytes, u32, a list of references and 7 × s32; then:

| Entry | Rest | Entity of the part's stored solid |
|---|---|---|
| `56a95f20`, `0645c2a5` | list of makers (pairs feature `index`, copy), u32 s, s × 8 bytes, u32 second, u32 entity, u32 kind | the face whose name `NMx_Generated_Brep_tag` / `NMx_Sweep_Generated_Brep_tag` ("Names on faces") has the same makers and, after them, the numbers entity, second, kind. `second` is 0 on most faces and 1 to 18 on others (a face cut into several, presumably); a name is only found with it |
| `31d7a200` | makers, u32 0, u32 key, f64 thickness (cm), u8, u32 | the face named `NMx_shell_face_tag` with the makers and the whole numbers key, u8, u32 (several faces may carry it) |
| `6f891b34` | makers, 6 zero bytes, u8 a, u32 b, u32 0, u32 c, u32 flags | the face named `NMx_flange_tag` with the makers and the numbers 0, 0, a, b, c, 0, flags (sheet metal) |
| `47bdd5fd` | makers, u32 0, then u32 numbers to the end | the face named `NMx_Import_Brep_tag` (`INV_NMX_IMPORT_TAG`) with the makers and exactly those numbers (a face of an imported solid) |
| `ae0e267a` | makers, u32 0, u32 a, u16 b | the face named `NMx_Hole_Brep_tag` (`INV_NMX_HOLE_TAG` from 2024) with the makers and the numbers a, b |
| `0bdc96e0`, `8e5d4198` | makers, ..., key(s) | the face named `NMx_edge_blend_tag` / `NMx_blend_tag` with that key |
| `bf32e0a6` | two (ref, key), u8, makers, u32 m × (ref, key, u8), u32 n × (ref table, key) | the edge shared by the n faces listed (their entries are resolved as above) |
| `9bb4281c`, `f4360d18`, `af5ef9d0` | two (ref, key), u8, makers, u32 n × (ref table, key, u8 role), a list of pairs, (ref table, key), u32, u32 entity, u32 kind | the edge shared by the n faces listed (roles 1 and 2: the two faces swept by the sketch entities that meet in sketch point `entity`, kind 18; 3: a cap; 4, 5: the face swept by sketch entity `entity`). With one face listed: the edge between that face and the cap of the same makers (kind 10 → cap kind 12, 2 → 4, 4106 → 4108); with none: the face of the (ref table, key) after the pairs, else between the face swept by `entity` (kind 20) and that cap. When the cap is not in the solid (the swept face starts on a face of another feature) or the kind is another one (20 in `af5ef9d0`), the name says only "an edge of this face": the copy tells which |
| `ff46726c` | as `f4360d18` up to the (ref table, key), where the makers stand in the list of pairs; then u32, u16 | an edge of the face of that (ref table, key), a hole's wall; which edge is not told by a name |
| `b1ed010f` (no makers; the faces carry a `Dup_Attrib` with four numbers), `2169ed74`, `537799e0`, `357d669c`, `167018b8`, edges `22178c64`, `40236c89` and rarer ones | | not decoded |

A part derived from another writes the maker (−256, −1) first in its entries; the names in
its stored solid do not have it.

Checked by reading the part's stored solid, finding the entity by its name and comparing it
with the copy, on every constraint of the corpus whose sides are faces or edges of parts that
are found and whose solid reads: both sides are found and equal their copies (1e-4 mm,
1e-6 rad) in 96 % of the mates, flushes, inserts and angles of every release group; in a
sixth of those a name fits several entities (a face cut in pieces, the two ends of a hole)
and the copy tells which. The numbers per kind and release are in "Survey: the constraints as the reader gives them".

#### What the kinds mean on the geometry

Measured on the copies placed along their paths, over all assemblies (value = the parameter,
0 without one; n1, n2 the normals or directions after the turn bits; p1, p2 points of the
sides):

| Kind, sides | Rule |
|---|---|
| mate, plane and plane | n1 · n2 = −1; (p2 − p1) · n1 = value |
| flush | n1 · n2 = +1; (p2 − p1) · n1 = value |
| mate, line and line | collinear, at distance |value| when not 0; without `0x400000` the directions may be either way, with it they agree, and oppose when `0x800000` is set too |
| mate with a point, line and plane | distance = value (signed along the plane's normal) |
| insert | axes collinear; n1 · n2 = −1 when opposed, +1 when aligned; (p2 − p1) · n1 = value |
| angle, undirected | the angle between the two = |value| folded into 0 to π; π − that when one side is turned |
| angle, explicit | the signed angle about the third side's direction = value |
| angle, directed (no bit) | the angle between the two directions as stored = |value| folded into 0 to π (no turn bit seen on one); the sense of the turn from side 1 to side 2 is not told by any field looked at (below) |
| tangent, plane and cylinder (either order) | the axis lies value + radius from the plane, on the normal's side with `0x400000` (outside), on the other without (inside) |
| tangent, cylinder and cylinder | axes parallel at r1 + r2 + value with `0x400000` (outside), at |r1 − r2| ± value without (inside) |
| joints | "Joints" below |
| symmetry, motion, transitional | read, not checked |

**Angles and tangents, measured** (2026-11-23, task b4 angle and tangent: every assembly with one, 1400 files,
on the copies placed along their paths; "face or edge": both sides a face or an edge of a part;
proof counts hold / read, with the number of file sets and how many of those that hold have a
value other than 0 or 180°):

| | All | Face or edge |
|---|---|---|
| angle, undirected (2913 read) | 2799 / 2876, 78 sets, 497 | 1646 / 1696, 64 sets, 181 |
| angle, directed (770) | 572 / 737, 47 sets, 129 | 172 / 200, 26 sets, 19 (155°, 90°, 45°, 270° → 90°, −10.759° → 10.759°) |
| angle, explicit (689) | 642 / 684, 37 sets, 139 | 140 / 178, 16 sets, 11 |
| tangent, plane and cylinder (890) | | about 844 hold, 3 do not |
| tangent, cylinder and cylinder (120) | | about 110 hold, 10 do not |

- An angle's sides are always direction copies `ce52df40`: of a face (4384: a planar face's
  normal or a round face's axis), of a work plane (3469), of an edge (578: a straight edge's
  direction or a circle's normal), of a work axis (188), of an iMate (106); the third side of an
  explicit angle likewise.
- The directed angles that do not hold on faces or edges (24 of 200) are all at exactly the
  opposite: value 0 with the directions opposed, or 180° with them alike (the same sample model in
  five releases among them); all 64 directed angles made from iMates are so too. Nothing in the
  node tells them apart from the 172 that hold (flags `0x200`, the byte and bits after the lists,
  node type, side type): whether Inventor finds them solved is not known. The explicit angles
  that do not hold (42 of 684) are no sign error either (the signed angle is neither value nor
  −value).
- Tangent sides: cylinder 1212, plane 897 (and 46 work planes), cone 77, torus 51, line of an edge
  64, sphere 19, undecoded 11. Inside or outside is `0x400000` (side 1 turned); `0x800000` was
  not seen on a tangent. The value is the gap (mm, 0 on most).

#### Kind 11: a projected reference

Worked out 2026-11-25 on every assembly under `corpus/inventor/files` that holds one (273 files of 16
sets, releases 2012 to 2026, 3101 nodes; node types `4e86f047` 2508 and `1e9612ba` 593).

A part edited inside its assembly can project geometry of **another part** into one of its
sketches (the part is then adaptive: its browser shows the sketch's child `Reference1` with
the source occurrence's name below it). The assembly keeps one node of kind 11 for each such
reference: side 1 is what was projected (the source), side 2 the projected curves in the
sketch of the other part. It has no parameter, no turn bits, and no entry among the
browser's constraints. Both sides are plain `b91fce52` with an occurrence each.

**The copies.** Header B, u32 0, reference to the context `375eaee5` (the occurrence path),
from release 2018 one more u32, u32 0, a **16-byte id**, a list (kind 2) of references to
**curve nodes** `8b253ef4`; a side 2 copy then holds a u32 and 8 bytes more for some of its
curves (not decoded).

| Copy | Side | Curves | Its proxy | Nodes |
|---|---|---|---|---|
| `f076940a` | 2 | the projected curves, in the **sketch's own coordinates** (every point, segment and circle lies in z = 0, every circle's normal is +z; 9693 curves) | `f0769409`: the usual head (`0x0500`, u32 0, text16 key, text16 path, u16 1), u32 the header `index` of the reference node in the part (below; equal in 1182 of 1182 compared), from 2018 a u32 0, reference to the copy, u8 | 3101 |
| `76cf355f` | 1 | one curve: an edge of the source part's solid, in the part's coordinates | `76cf355e`: the usual head with the body's index and two lists, then a reference (`51c2ddf1`), reference to the name table, u32 key (the edge's name entry, as for a constraint's edge), reference to the copy, u32 1, u8 | 2537 |
| `f076940b` | 1 | several curves (the edges of a face, presumably) | `f0769408`: the head, then for each curve u32 number, reference to the name table, u32 key | 541 |
| `ead04921` | 1 | a point, a circle or a line that is no edge (work or sketch geometry of the source) | `9f0939ba`: key, path, u16 1, u32 index, a list, reference to the copy | 22 |
| `82ac86ae` | 1 | 8 curves | `74c04fe7` | 1 |

**Curve node `8b253ef4`.** Header B, u32 code, the numbers (cm), then u32, u32, u32, u8:

| Code | | Numbers (f64) |
|---|---|---|
| 5 | point | x, y, z |
| `0x17` | straight segment | start, then the **vector** to its end (not a unit direction) |
| `0x0b` | circle or arc | centre, normal, reference direction, radius, start and end angle (0 and 2π, or −π and π: whole) |
| `0x11` | ellipse or its arc | centre, normal, major direction, four numbers (not decoded one by one) |
| `0x2a` | spline | orders, knots, points (not decoded) |

**In the part that holds the sketch** (`PmDCSegment`): a node `ffd270b8` (header A, u32
`FFFFFFFF`, the same 16-byte id) is the reference; nodes `025c7cd8` (14 bytes, reference to a
sketch entity, two references, the id, three s32) say which entities of the sketch belong to
it (points, lines, circles with entity flag `0x40`, reference geometry). The sketch
(`90874d11`) that lists those entities gives the plane through its transform `90874d18`.

**What it asks, measured.** Side 1's curves placed by the occurrences of its path; side 2's
by its sketch's transform and then its occurrences; n the sketch's normal. Each curve of
side 2 must be a curve of side 1 **projected along n** (1e-4 mm, 1e-6 rad): a circle from a
circle with its normal along n (same radius, centres apart along n only), a segment on the
projected line of a segment, a segment from a circle seen edge-on (both ends in the circle's
plane), a point from a point. With several curves on a side they pair up by their place in
the lists or, where the lists differ, a curve of side 2 with any of side 1. Ellipses and
splines were not measured.

| Side 1 | Read | Measured | Holds | Does not hold |
|---|---|---|---|---|
| an edge (`76cf355f`) | 2537 | 2258 | 2137 (94.6 %) | 121 |
| several edges (`f076940b`) | 541 | 493 | 454 (92.1 %) | 39 |
| other geometry (`ead04921`) | 22 | 19 | 14 | 5 |
| `82ac86ae` | 1 | 1 | 1 | 0 |
| all | 3101 | 2771 | 2606 (94.0 %) | 165 |

72 of those that hold have a curve without a rule beside the ones measured. Not measured
(330): the part of side 2 not found 218, an occurrence of the path not in the list or its
sub-assembly not read 28, the part holds no reference with the id 49, no sketch entity names
it 35. Those that do not hold are the file's own state: a reference is brought up to date
only while its part is adaptive, and the same models fail alike in every release of a
sample set (a circle 3.29 mm smaller than its edge in `Blower.iam` of five releases). The
node's byte after the lists is 0 on 2999; of the measured ones with 1 half do not hold (12 of
26), with 3 or 7 a tenth (6 of 64), with 0 5.5 % (147 of 2681): a status, as on joints
(header flag `0x2` on 27 nodes, status 1 on 28).

#### Kind 12: an add-in's association

Worked out 2026-11-25 on every assembly that holds one (298 files of 14 sets, releases 2013
to 2027, 4431 nodes, all of type `fa0306f9`).

After the fields every constraint node has, the node ends with a **text16: its owner**:

| Owner text | Nodes | Seen in |
|---|---|---|
| `{C6107C9D-C53F-4323-8768-F65F857F9F5A}` | 2435 | harness parts and their connectors (`... Harness`, `Ribbon Cable`, wiring of electronics, a car seat, a printer) |
| `{BB8FE430-83BF-418D-8DF9-9B323D3DB9B9}` | 908 | generated sub-assemblies of machine elements (`Bolted Connection`, `V-Belt transmission`, `Key Connection`, `Spur Gears`, shafts) |
| `TPFITCONSTR` | 540 | fittings of tube and pipe runs |
| `{4D39D5F1-0985-4783-AA5A-FC16C288418C}` | 490 | tube and pipe runs and hoses |
| `com.autodesk.FG.FrameGenerator` | 56 | a frame's skeleton part and the part it follows |
| empty | 2 | |

So the node is kept for an add-in of the program (the text is its id), not made by the
user: no parameter, no turn bits, no browser entry, never suppressed. Its two sides are plain
`b91fce52` with ordinary copies and proxies: a work plane and a work point 2191, a work
point and a work point 891, a work point and a face 852 (planar 670, cylindrical 182), two
work planes 422, a work point and an edge 50, others 25; the first side is very often the centre
point of the generated component or an origin plane of the assembly.

**It is no placement rule.** Measured as the simplest relation its sides allow (point on
point, on the plane, on the axis; planes coplanar), on the 2978 whose two sides are placed
(1453 are not: 1444 name an occurrence that is not in the assembly's list, the rest a
sub-assembly not read): it holds in 1349 (45 %). By owner: the tube and pipe id 485 of 490,
`TPFITCONSTR` 415 of 530, the frame generator 26 of 56, the machine elements 408 of 902, the
harness id 15 of 998 (a pin's work point against the assembly's origin plane 377 mm away;
the YZ plane of a fan against the XZ plane of its harness part). What the add-in computes
from the two sides is its own; the file states only that they belong together. The byte
after the lists is 0 on 2892 and 3 on 1539 (1444 of those not placed).

#### Joints

Worked out 2026-11-24 on every assembly under `corpus/inventor/files` that holds a joint (227 files of
releases 2015 to 2027; folders named `OldVersions` are not looked at: 1164 joints, 378 rotational, 664 rigid,
84 cylindrical, 35 slider, 2 planar, 1 ball), with `autodesk2sc X.iam --constraints --check`.

A joint is a constraint node (kinds 14 to 19, node type `4e86f047`) with two sides
`b91fce52`; each side's geometry copy is a **frame**.

**Frame `55ce9b23`** (46 bytes and more): header B, u32, reference to its context
`375eaee5` (the occurrence path, as for every copy), from release 2018 one more u32, u32 0,
then a matrix written as a placement's is ("`232792bc` placement"): u16 `ones`, u16 `zeros`
over the 16 cells in row-major order, and one f64 for every cell in neither. The matrix takes
the frame's own coordinates to those of the document that owns the geometry: cells 3, 7, 11
are the **origin** (cm), the columns of the 3 × 3 part the frame's **x, y and z**. Every
frame of the corpus (2328 read) is orthonormal and right-handed within 1e-6.

**Proxy `c9a8bc23`** (63 bytes, 67 from release 2024; no extra u32 from 2018): header A, u32
`FFFFFFFF`, u8 0, u32 `made`, three references, 8 bytes of 0, two references (0 in all but
12 nodes), reference to the frame. The three references are the copies the frame is **made
from**, each with a proxy of its own (the part's face or edge by name, or work geometry):

| | Copy | Its proxies seen |
|---|---|---|
| 1 | the origin: a point `ce52df3e` | a point on an edge `e2ccc3b7` (1716 of the 2328 origins: 1296 at share 0, the centre of a circular edge or an end; 294 in the middle, 0.5; 126 at an end, 1); a point named by several entities `b045e1cc`, `ca674c90`, `0f1b01f0` (591); a work point `0830c1b0` (5); an edge entry or proxy not decoded (16: `22178c64`, `1638e00d`) |
| 2 | what gives x: a direction `ce52df40` (of a face `b10d8b80`), a line `8ef06c89`, or a second point; 0 where `made` has `0x8000` (635 of the 2328 proxies: x is then chosen by the program) | |
| 3 | what gives z: a line `8ef06c89` (the line of an edge `b884a1e1`, `88fa65ca`, the axis of a round face `1dee2cf3`) or a direction `ce52df40` (of a face `b10d8b80`) | |

Checked on the 1693 proxies with all three copies: the frame's origin is copy 1's point (all
but 12), its z is copy 3's direction (1616; its reverse in 69, another in 8), its x is copy
2's direction (towards copy 2's point) laid square to z (1568; its reverse in 125, exactly the
proxies whose header flags hold `0x4000000`). `made` is `0x1000` or `0x2000` (plus `0x8000`
without copy 2; `0x4000`, `0x10000`, `0x20000`, `0x1000000` on a few), mirrored in the
header's flags shifted by 8 bits; what tells a reversed z is not found. The reader takes the
frame from its matrix and names what the origin is taken from; it does not rebuild the frame
from its sources.

**What a joint asks of its frames.** With each frame placed by the occurrences of its path,
F1 of side 1 and F2 of side 2: `at` = F1's origin in F2's axes, `turn` = the angle from F2's
x to F1's x about F2's z. The u32 after the node's lists has bit `0x200` when the frames are
**flipped** (z against z); without it they are aligned (z alike). Measured on the 1122
joints whose two sides are placed (1e-4 mm, 1e-6 rad):

| Kind | Held fixed | Free | Placed | Holds | Does not hold |
|---|---|---|---|---|---|
| 16 rigid | z alike or against by the bit; `at` = (0, 0, gap); `turn` = 0 | none | 645 | 634 (98.3 %) | 11 (8 with a status not 0) |
| 14 rotational | z by the bit; `at` = (0, 0, gap) | `turn` | 355 | 340 (95.8 %) | 15 (10 with a status not 0) |
| 18 cylindrical | z by the bit; `at` x and y = 0 | `turn`, `at` z | 84 | 84 | 0 |
| 15 slider | z by the bit; `turn` = 0; `at` y = 0, `at` z = gap | `at` x: it slides along the frames' **x** | 35 | 32 (91.4 %) | 3 (2 with status 4; one 0.66 mm off) |
| 19 planar | z by the bit; `at` z = gap | `at` x and y, `turn` | 2 | 2 | 0 |
| 17 ball | `at` = (0, 0, 0) | every turn | 1 | 1 | 0 |

The bit splits them exactly: of the 355 placed rotational joints 162 stand with z alike, all
without the bit, and 191 with z against z, all with it (2 stand neither way and do not hold);
of the 84 cylindrical 59 and 25.
Of the 1086 joints with status 0, 1077 hold (99.2 %); of the 36 with status 1 (header flag
`0x2`), 3 (header flag `0x4`) or 4, 16 hold: the status marks a joint the program could not
solve (presumed; not checked against a file whose state is known). 42 joints are not placed
(a sub-assembly on the path was not found, 39; an occurrence id not in the list, 3).

**Parameters** (roles of the holders `258ec6e1`; the low byte is the unit as for every
constraint):

| Role | | On |
|---|---|---|
| `0x0003` | the **gap** along z (`at` z of every kind but cylindrical and ball) | every joint but 81 cylindrical and the ball |
| `0x0304` | the **angle**: `turn` | rotational, cylindrical, 16 rigid (left over: 6 of them hold at `turn` 0 with a value that is not 0) |
| `0x0603` | the **slide**: `at` z of a cylindrical joint, `at` x of a slider | cylindrical, slider |
| `0x0404`, `0x0504` | start and end of the angle's limits | 13 rotational, 1 cylindrical |
| `0x0703`, `0x0803` | start and end of the slide's limits | 17 slider, 32 cylindrical |
| `0x0903`, `0x0a03`, `0x0b03`, `0x0c03` | not known | 7 and 5 rigid |

The free values are stored as they were when the file was saved: of the joints that hold,
the angle equals `turn` in 328 of 340 rotational and 68 of 84 cylindrical, the slide in all
32 sliders and 70 of 84 cylindrical; the others stand elsewhere than their parameter says
(the parameter is not what places the part). Start and end are in no order (start 38.1, end
−38.1).

**Bits of the u32 after the lists** (joints):

| Bit | |
|---|---|
| `0x200` | flipped (above) |
| `0x10`, `0x20` | the angle's limits in use: both set on the 13 rotational joints with the two angle limit parameters and on no other joint (the one cylindrical joint with them has neither); `0x10` the start, `0x20` the end (presumed, as for the slide) |
| `0x80`, `0x100` | the slide's limits in use: at least one on each of the 49 joints with slide limit parameters, on no other; `0x80` the start and `0x100` the end (one joint with `0x80` alone stands 0.075 mm beyond its end and inside its start; 4 others with one bit stand inside both) |
| `0x8`, `0x40` | not known (`0x8` on 36 rotational, none with limit parameters; `0x40` on 6 sliders without limit parameters and on the cylindrical joint whose angle limits are not in use) |
| `0x800`, `0x1000` | not known (1 rigid; 145 joints of every kind but ball) |

**One limit in use** (2026-11-25): 5 joints of the corpus (two file sets; all limits of a
slide, all stored with start < end) have one of the two bits. The end that is in use bounds
the joint on the side of the other stored end: with the start alone (`0x80`, 3 joints) the
joint stands at or above it in all 3 (272.9 above −15.55; 336.0 above −3; 25.075 above 0.5
and 0.075 mm beyond the end 25 that is not in use), with the end alone (`0x100`, 2 joints) at
or below it in both (134.6 and 281.0 below 285). The other number stays stored and is not a
limit. No joint with one angle limit, and none with start > end and one bit, was seen.

With both bits the joint stands between its two limits in 55 of 57 (one of the others has
equal limits and status 4, one stands at 0° with limits 178.5° to 360°: an angle counts
modulo a full turn).

### Features of the assembly

Found on the 8304 assemblies of the corpus (2026-11-24): 8246 read (39 containers do not
open, 19 are of releases before 2011, whose nodes are not decoded). 194 assemblies have
features of their own, 409 are weldments, 160 store a changed solid for at least one
occurrence. The counts by kind are in "Survey: features of the assembly, what the files hold".

**The browser's order is the label tree of `AmDcSegment`.** The root (node 1, `90874d46`)
has a label `2b48a42b` as a part's nodes have ("Labels"); the label's list of children is
what the browser shows, in its order: the origin (three planes `ce52df42`, three axes
`8ef06c89`, one point `ce52df3e`, always first), the occurrences `90874d61`, the
constraints, the work planes, axes and points of the user (the same three types, after the
origin's), and then:

| Type | What | In the corpus |
|---|---|---|
| `6b19c0d9` | a **feature** of the assembly (extrusion, revolution, hole, fillet, chamfer) | 357 in 160 assemblies |
| `2ebc1160` | a **weld bead** (in the welds folder only) | 432 in 52 |
| `b8e70bb5` | a **pattern or mirror** of features | 6 in 6 |
| `32c3dc38` | a **sketch**: below the root when no feature uses it, below a feature when one does | 430 in 212 |
| `26445303` | a weldment's folder: three in every weldment, told apart by the header flags: `0x00800000` preparations, `0x01000000` welds, `0x02000000` machining. Its label's children are features, weld beads, sketches and welding symbols | 3 × 409 |
| `d1de893f` | a welding symbol (in the welds folder) | 125 in 15 |
| `4aca204d` | a UCS (children: three planes, three axes, a point) | 30 in 16 |
| `39ddc933`, `cba26fc8` | the folder "Finishes" and a finish in it | 11; 84 |
| `ae1c96c9` | the end marker (label position `0xFFFFFFFF`) | one per file |
| `34aacb53`, `d739edbb` | patterns of occurrences ("Occurrences") | 684 in 197; 303 in 177 |
| `274e16cd`, `fa0306f9`, `26287e96`, `5b10bf5b`, `668bf010`, `668bf011`, `d035d8a8`, `b8cb3560`, `49164ea0` | representations, folders, annotations and entries not decoded; none of them owns a feature node | |

**A feature item** (`6b19c0d9`, `2ebc1160`, `b8e70bb5`): header A (its first attribute is its
label); u32 `0xFFFFFFFF`; reference to the list node `572dbc7c`; reference to its **holder**
`90874d63`; u32 **number**; a list (kind 2) of its participants `7f614712` (a weld bead: one
reference, then one more reference and, from 2019, a u32 0; a pattern: a second list).

- **Name.** The label's name is empty unless the user renamed the feature (36 of 795). The
  browser then shows the kind's word in the language of the program and the number
  (`Hole 3`): the numbers count per kind, and the names that welding symbols store for their
  welds (`Fillet Weld 11`, `Cosmetic Weld 1`) are exactly kind and number of a weld item of
  the same file.
- **Flags** (header): `0x504200` and `0x104200` on nearly all; `0x1000000` in addition on
  142 weld beads (those with a welding symbol, by the browser's flag `0x40`); `0x2` on 4 and
  `0x400` on 7 features. **Neither is the suppression of a part's feature** (studied
  2026-11-26 on all 194 assemblies with features): each item's bit is the same bit of the
  header flags of its feature nodes `90874d91` (offset 10: `0x6202` under the 4 items with
  `0x2`, `0x6600` under the 7 with `0x400`, `0x6200` under the 1118 others), and no feature
  node of an assembly has bit `0x4`, which marks a part's suppressed feature (*Features that
  are not in the body*). The 4 items with `0x2` are one feature of one sample weldment
  (`Carriage`, releases 2016 to 2019): the preparation `Extrusion 2` on one angle of a frame,
  whose twin `Extrusion 3` (flags `0x504200`) prepares the other angle. The two angles are
  parts of equal volume and area, and the solids the weldment stores for them are changed
  alike (each 6762.35 mm³ and 572.28 mm² less, the same six faces more, the centre of mass
  moved 1.28 mm along the angle, the one up and the other down: material taken at opposite ends): `Extrusion 2` cut as its twin did, so `0x2`
  does not mean suppressed. The 7 items with `0x400` are of one file of 2026 (extrusions and a
  chamfer on one occurrence, 13 features in all) whose part is a file wiped by its download:
  their effect cannot be told from the one changed solid. Both stay counted as features that
  change their occurrences.

**The holder** `90874d63` is a small document for one feature: it is the parent (header A)
of the feature's nodes. It owns **one feature node `90874d91` per occurrence the feature is
applied to** (the same feature node as a part's, "Features"; its first attribute is a
`f0b5f252`, on 10 holes a `828e73a6`, never a label), and per occurrence

- an application `a0564e4f`: header A, u32 `0xFFFFFFFF`, a list of kind 8 with one entry of
  three references (a `1f213de0`, the feature node, a `d5daaa83`), from 2013 a u32 0;
- `1f213de0` (no header A): 6 bytes, u32 0, reference to the holder, reference to the
  **context** `375eaee5` of the occurrence (its path as text, "Constraints and joints"),
  u32 0;
- `d5daaa83`: a list of the one body node `90874d47` the feature works on.

A weld bead's holder owns one feature node and no application. A pattern's holder owns one
`20673244` (rectangular; 7 nodes in 3 files), `06977131` (circular; 1) or `fad9a9b5`
(mirror; 4 in 2 files) per occurrence, whose first property is a feature node.

**The kind** follows from the feature node's properties (list after header AS and a u32, as
in a part) and agrees with the kind code of the browser's entry (below) in every assembly
but one:

| Kind | Properties | Code | Feature nodes; items |
|---|---|---|---|
| extrusion | [0] `729abe28`, [2] `ce52df40` | 4 | 335; 198 |
| revolution | [0] `729abe28`, [2] `8ef06c89` | 9 | 134; 19 |
| hole | [0] `43cd7c11` | 3 | 207; 121 |
| fillet | [0] `1b48e9da` | 8 | 6; 5 |
| chamfer | [0] `90874d51`, [4] `7daa0032` | 5 | 12; 11 |
| fillet weld | [0] and [2] `24bcb2f1` (37 properties) | 6 | 327; 327 |
| groove weld | [0] and [1] `24bcb2f1`, [2] `90874d47` (12) | 15 | 75; 75 |
| cosmetic weld | [0] `90874d51` (30) | 7 | 30; 30 |
| not known | [0] `24bcb2f1`, [1] `ef8279fb`, [2] `ce52df40` (13) | 11 | 3; 3 (one file of 2026) |

Kind code 11 (`Feature 2` to `Feature 4` of that file of 2026, no name of their own, numbered
in a count of their own): each one feature node with 11 properties, [0] a face collection
`24bcb2f1` with one face item (`d656b956`, not the `509fb5cc` of a chamfer or shell), [1] an
`ef8279fb` (38 bytes, not decoded), [2] a direction `ce52df40` that is a unit vector along z
((0, 0, 1) once, (0, 0, −1) twice), a `90874d26`, two parameters `90874d28`, a `d83ef271`,
the body `0e6870ae` and a `90874d18`. A face, a direction and parameters: by the look of it a
face moved along a direction (not proved; the file's part is wiped, so its effect cannot be
measured). Counted as a feature that changes its occurrence.

Which operation an extrusion or revolution of an assembly has was not read: every solid
stored for a changed occurrence that was measured has less material than its part or the
same (below), none has more.

**In `AmBrowserSegment`** a feature's entry is a `5913ebd7` with the class text
`AmAssemblyFeature` (793 in 195 assemblies; its name text is empty unless renamed); after
the class text: u8 0, u32 number, u32 **kind code** (table above), u32 flags (`0x40` a weld
with a welding symbol; 1, 8 and 15 not known). A sketch's entry is a `7427f757` with the
same class text (430 in 212: u8 0, u32 number, u32 `0x20` or `0x28`). Others:
`41289eff` `AmAssemblyFeatureParticipant` (449 in 160; its name is the occurrence's),
`58732973` and `2c57678c` `AmAssemblyFeaturesFolder`, `dab388b1` `AmWeldsFolder`,
`ca0059c5` `AmWeldingSymbol` and `2afabc56` `AmWeldSymMember`, `6cde7496` and `2178c7da`
(a pattern of features and its occurrences), `83fb036d` `AmComponentPatternEntry` (987 in
367) and `e50694d7` `AmPatternElementEntry` (6310), `9180ff9f` with the class
`AssemblyWorkFeatureEntry` (1227 in 473; `OriginWorkFeatureEntry` for the origin's seven),
`e4df20bb` `AmUCSEntry`, `0c98a3d0` a finish. (`AmWeldJointEntry` is the entry of a rigid
joint, not of a weld: "Constraints and joints".)

**Occurrences that features changed.** A participant `7f614712` (labelled without a name,
flags `0x240`) stands for one occurrence and is shared by all the features that change it.
For each there is one **participant body `659be14e`**: header A; u32 `0xFFFFFFFF`;
reference to `572dbc7c`; u32 0; u32 1; a list (kind 2) of one reference, the participant;
the reference to the occurrence's **context** `375eaee5`; a list of kind 6 with one entry:
u32 2 and the reference to a **body node `90874d47`**. The path of the context (`2`,
`16:10`: occurrence ids from this assembly down) names the occurrence; 200 of the 449
participant bodies name an occurrence inside a sub-assembly (depth 2: 167, 3: 9, 5: 24), and
no two of a file name the same path. The `index` of the body node (header A) is the u32 at
6 of one body descriptor `cc0f7521` of `AmBREPSegment`, which names the body in the stream
by its id ("Which bodies are the part").

In a weldment the weld beads are an occurrence of their own without a document
(`_Weldbead:1`); a machining feature that also cuts the beads is applied to it, and that
occurrence has no participant body (18 assemblies). **Every weldment file has exactly one
occurrence without a document** (409 of 409; no other occurrence of a weldment lacks one),
and it is **placed at the weldment's origin** in every one (rotation the identity, no
translation, 417 of 417 such occurrences of weldment files and their sub-assemblies). Its
name is empty in 364, `_Weldbead:1` in most others, the program's word in its language
(`_Cordón de soldadura:1`), and in a few files a name that looks like another occurrence's
(`BF - 002:1`, `Exhaust Mount:1`); its flags `0x42000200` (278) or none (139), the same
presumed grounded flag as a grounded part's.

**The bead occurrence's record** (found 2026-11-25 on every `.iam` of the corpus, the
occurrences of each file itself joined with `AmDcSegment`): where an occurrence's node
`90874d61` refers (its last reference) to its component record `90874d60`, the bead
occurrence's refers to a record **`33f69125`** instead (76 bytes in 331, 80 in 78): the same
layout up to its end, without the text `DCx`; read from the end: reference to the
occurrence at −18, to a box `cb072b3b` at −14, u16 `0x0202`, the `occurrence id` at −8 (it
joins with the block's id in 409 of 409), and at −4 a reference to a node **`58d705d0`**
(152 or 156 bytes: a guid and the text16 `Weldment Assembly`, in that wording in every file,
whatever the language of the program; not decoded further).

- Every one of the 409 weldments has **exactly one** `33f69125` record, and it is the record of
  its occurrence without a document (409 of 409; 331 of release 2011 to 2014 and 78 later).
  Eight more files with the three weldment folders and one `33f69125` are of releases 2008
  and 2010, whose occurrence nodes are not decoded. **No other file of the corpus has a
  `33f69125` record.**
- The occurrences without a document of the other assemblies (690 in 56 files: harness wires
  and cables, virtual components) never have one: 15 refer to a record `86cf7d57` whose last
  reference is a `1f535f68` holding the virtual component's name (`Windows XP Professional,
  SP2`), the others to component records `90874d60` (their files hold no other record kind,
  one file aside whose four are `86cf7d57` and `317cdb03`). So the record tells the bead
  occurrence from an occurrence whose document is missing, in every file, beside the three
  facts above (a weldment's only such occurrence, at the origin).
- **What the weldments hold for their beads:** 47 have fillet or groove welds (the bead solid
  is stored in all 47; it reads in 43, the 4 of `Exhaust Mount` do not). 362 have neither:
  356 no feature of the assembly at all, 5 cosmetic welds only (no solid: index 2 above),
  and 1 no feature but a descriptor of index 1 whose body is not in the stream (no solid). No
  weldment has fillet or groove welds without a stored bead solid, and none stores a bead
  solid without them.

**`AmBREPSegment` has the layout of a part's `PmBRepSegment`**: the node `f645595c` with the
tagged stream, the body descriptors `cc0f7521`, the steps `09780457`, `f78b08d5`,
`766ea5e5`, `ea7da988`. The reader of a part's stored solid reads it unchanged.

- 8067 assemblies have no descriptor: the stream is the empty one (385 to 452 bytes, no
  body). An assembly without features of its own stores no solid: its picture comes from
  the parts' files.
- 196 assemblies have descriptors, 516 in all. **One per changed occurrence**: every one of
  the 449 participant bodies has a descriptor of kind 0 with a body id. The body is the
  occurrence's solid after all the features of this assembly, **in the coordinates of the
  occurrence's part**, not of the assembly (docs/inventor/MAPPING.md "Assemblies: features of the
  assembly" has the proof on geometry).
- In a weldment the body node with index 1 is the **weld beads as one body** (48 descriptors
  of kind 0: all fillet and groove welds of the weldment together; every weldment with such
  welds has it), **in the weldment's own coordinates** (the coordinates of the weldment file
  that owns the welds, which its bead occurrence above places at the origin). Proved with
  SolidCraft on geometry, 2026-11-24: the solid is read (43 of 48; 4 do not read, "malformed
  tvertex-vertex", one has no body in the stream) and placed at the identity in the
  weldment's component, in the design of the weldment itself and of 39 assemblies that place
  weldments as sub-assemblies (turned and moved): of its 830 bodies there
  (one per lump of the solid) **828 touch two parts at a distance of 0** (`inspect.clearance`
  to the nearest two), 2 touch one (the other part they weld is a file that is not found);
  none lies apart. In the weldments' own designs 401 of the 414 overlap no part by more than
  0.01 mm³, 13 (in 7 weldments) by at most 9.5 % of their volume (not looked into: a groove
  weld's gap that a part fills as its file holds it, or a preparation the design does not
  cut, would look so); in the outer assemblies the beads also lie inside bodies that enclose
  the weldment (a skeleton, a flesh model). 819 lie within the box of the parts, 11 reach
  past it by at most 0.235 mm (a fillet's convex face at a plate's edge). Control: in the 48
  weldments' designs 398 of 412 bodies touch two parts and overlap none (more than
  0.01 mm³) as placed; the same beads moved by 2 mm along x, y and z do so in 4 of 412 (they
  overlap the parts by 36 % of their volume, median, or stand apart).
  Each lump of the solid comes into SolidCraft as a closed body of its own (1 to 33 per
  weldment). Index 2 is the cosmetic welds (10 descriptors of kind 4; no solid: "shell
  without face"; the stored solid reader also says "wire": the welded edges as wire
  geometry, nothing SolidCraft could import as a body; the cosmetic welds stay info items
  `assembly-feature-not-imported`). Every weldment has these two body nodes, with or without descriptors.
- 9 descriptors of kind 0 in 9 assemblies that are not weldments belong to a body node that
  no participant names (not known what they are; looked at again 2026-11-26): 7 are in the
  ground-strap assemblies of one crash-test dummy set (`472-8700` to `472-8705` and a copy),
  each with one feature changing its wire and this one more solid of 3 faces beside the
  wire's changed solid; 2 are in two copies of one drone assembly (a solid of 62 faces, 4
  features, 3 changed occurrences). The importer reads only the bodies a participant or a
  weldment's bead node names, so these are not in the design; no loss item names them, as
  nothing tells that they are part of what the assembly shows (a cut's tool body would look
  so too).
- The 46 changed solids of releases 2011 to 2013 are not read: the stream of those releases
  is not decoded for parts either ("malformed stream"). Of the 403 others every one reads;
  of the 57 bodies without an occurrence 51 read.
- `AmDcSegment` holds a `f645595c` node too (407 bytes, the empty stream).

**Not known:** what the flags `0x2` and `0x400` of an item mean (not suppression, above) and
the browser's flags 1, 8 and 15; what kind code 11 does (a face, a direction, parameters); four nodes of one file of 2010 (first attribute `040d7fb2`, codes 1 and 2);
the 9 bodies without
a participant; whether a suppressed feature is told from an active one.

**The assembly's own work planes, axes and points** (2026-11-25, every `.iam` of the corpus
with work geometry beyond the origin: 473 assemblies, 79 sets, releases 2012 to 2026). The
`ce52df42`, `8ef06c89` and `ce52df3e` children of the root's label (and the three planes,
three axes and the point of each UCS `4aca204d`, children of its label) have **the layout of
a constraint side's geometry copy** ("The geometry a side refers to"): header B, u32, the
reference to the context, which is 0 (geometry of the assembly itself), from release 2018 one
more u32; then, in the assembly's own coordinates (cm):

| Type | Geometry | Where |
|---|---|---|
| `ce52df42` | plane: origin, u, v (normal = u × v; u and v unit and square to each other in every node seen) | 9 f64, 72 bytes before the end |
| `8ef06c89` | axis: a point on it and its direction (the origin's axes: point at −1 on the axis, direction of length 2) | 6 f64, 49 before the end |
| `ce52df3e` | point | after the context: 4 bytes (8 from release 2018), 3 f64 |

- The label holds the browser's name (`Work Plane1`, or the user's); every one of the 1227
  work planes, axes and points after the origin has a name. Header A's `index` is the number a
  constraint's proxy of form `0x0501` gives ("Proxy"): it names this node.
- **The origin is the identity**: the first three planes, three axes and the point are the
  YZ, XZ and XY planes (origin 0, normals +x, +y, +z, from u × v), the X, Y and Z axes
  (through 0, along +x, +y, +z) and the point 0, in 473 of 473 assemblies. Their names can
  be changed by the user (`XY Plane (Top)`, `First Post Location`).
- **Proved on geometry** (`--constraints --check` beside the nodes, 2026-11-25): wherever a
  constraint side names the assembly's own geometry, its copy holds the numbers of the node
  (1947 planes, 615 axes, 151 points; none differs by more than 1e-6 mm and 1e-7 rad). Against
  the other side placed where the file places it (a part's face, edge, axis or work feature,
  through the occurrence placements down its path): of 1654 mates and flushes, 1642 hold
  (distance less the offset under 0.001 mm, angle under 1e-4 rad) and 12 do not, each of them
  a constraint whose own copies do not hold either (the constraint does not hold as the file
  was saved); add-in associations (kind 12, no placement rule) hold in 3 of 33. Distinct
  nodes proved so: **489 of the 857 work planes, 234 of the 298 axes (168 on the axis of a
  round face) and 50 of the 72 points, in 369 assemblies of 70 sets**, every release from
  2012 to 2026 among them. The others are not used by a constraint whose other side is placed.
- **Flag `0x4000`** of header A: 846 of the 857 work planes, all 298 axes and 72 points after
  the origin have it, the origin's nodes do not (3250 of 3311; 61 have it). An item without
  it is not drawn; an item with it is drawn unless the active design view hides it ("What a
  design view hides" below). The flag alone does not say "shown": in the owner's pair the
  plane switched off in the browser has the flag like the three shown items.
- **A later u32 of the same node** (after the node's number and, from 2018 on, two more u32;
  `4-VacuumDust7-Disk38.iam` 2022, `472-4627.iam`, `Balustrade_Assembly.iam`): byte 1 is the
  kind (`0x80` plane, `0x40` axis, `0x20` point), the upper half `0x0042` or `0x0002` on the
  origin's items, `0x0080` on every user item with flag `0x4000`, `0x0010` on the two user
  planes without it (`Work Plane1`, `2` of the first file), and the whole u32 is 0 on a
  constraint side's copy. It follows the flag where it was looked at; what else it says is
  open.
- Seen while looking for the visibility: `AmGraphicsSegment` has one `14533d82` node per
  origin and user plane, hidden ones too (the plane node's number, two corner points, a packed
  transform, a tail `01 01 00` for an origin plane and `01 00 00` for a user plane, shown or
  hidden); the rectangles are `a79eacd2` nodes (four f32 corners). The tail does not follow
  the flag. `AmAppSegment` `d0a64abc` and `d0a64abd` are runs of 0 and 1 bytes, the same in
  454 of about 530 files, among the dimension and hole-note style records (`d0a64abb`,
  `2433abad`, `efb5be1a`): style settings.
- What the node does not hold: how the plane, axis or point was defined (on a face, an edge, an
  offset from another plane). That definition was not looked for; the node holds the result.

**What a design view hides** (2026-12-04; the owner's pair `visible.iam` / `hidden.iam`, not
kept: one assembly of release 2024 with two work planes, an axis and a point, the first plane
switched off in the browser, saved once as it was and once with View > Object Visibility >
"All Workfeatures" off; then the 8048 `.iam` of the corpus under 3 MB, 7978 of them with a
`DesignViewSegment`, releases 2012 to 2027.)

The pair differs in the thumbnail, the save times and metadata streams, a camera node and
`DesignViewSegment`. `AmDcSegment` is the same but for the node of the save time: all four
work nodes have flags `0x24200` in both files, the origin's `0x20200`. What is shown is in
the view segment:

| Node | Holds |
|---|---|
| root `328fc2ea` | at 6 a list (kind 2) of the views, then a text16: the name of the **active** view |
| view `9dc2a241` | at 6 a text16 (its name), a list of its member nodes, a tail (first byte `0x35`, `0x31`, `0x15`, `0x11` or `0x01`, not decoded) |
| kind `8902b593` | 10 bytes: 4 zero, u16 the node's index, at 6 a u32 with one bit: **a kind of object the view hides** |
| entry `d9980532` | header (6 bytes), a reference (4 bytes; 8 from release 2024, `content_pad`), a zero byte, at 11 (+ pad) the u16 form, a u32 (1 to 33 seen, open), then by form: `0x0501` the u32 header `index` of a node of `AmDcSegment` (and a u32 0 from release 2018): **that node is hidden in the view**; other forms a text `PmDCSegment::<id>:<id>:<node>` for something inside a part, or an occurrence `90874d61` |
| others | camera `08823621`, value nodes `71c22321` and `47c98a81` (one byte, 0 or 1), `9b043321` (an appearance name), `d4dde1f5` (a view's name): overrides of occurrences |

- **An item switched off** is an entry of form `0x0501` with its index, in each view that
  hides it. Both files of the pair have one such entry in their one view, naming the first
  plane; its flag `0x4000` stays. The thumbnail of `visible.iam` draws the second plane, the
  axis and the point and not the first plane, as Inventor's browser had them.
- **The document's Object Visibility** is the kind nodes of the active view: one node per
  kind that is off, none for a kind that is on. There is no flag for "all work features":
  `hidden.iam` has ten kind nodes that `visible.iam` has not (`0x1`, `0x2`, `0x4`, `0x8`,
  `0x10`, `0x20`, `0x200`, `0x400`, `0x800`, `0x1000`), and its thumbnail draws no work
  geometry. Nothing else of the segment differs. By the nodes' indices they were made in the
  order `0x8`, `0x1`, `0x1000`, `0x200`, `0x10`, `0x2`, `0x400`, `0x20`, `0x4`, `0x800`:
  planes, then axes, then points.
- **Which bit is which kind** (presumed from that order and the counts, three bits
  supported): `0x1`, `0x2`, `0x4` the origin's planes, axes and points; **`0x8`, `0x10`,
  `0x20` the user's work planes, axes and points**; `0x200`, `0x400`, `0x800` the planes,
  axes and points of a UCS, `0x1000` its triad. `0x40`, `0x80`, `0x100`, `0x2000` and
  `0x4000` occur in the corpus and are other kinds (sketches and 3D sketches are among
  Inventor's list; not assigned). Support: `Elbow.iam` (4ndreas BetaBots) has `0x8` and not
  `0x10`, and its thumbnail draws its work axes and no plane; where a file has a single kind
  node it is `0x8` (8 files), `0x20` (7) or `0x10` (4), and `0x8` with `0x10` in 11, the
  kinds a user switches off first; `0x8`, `0x10` and `0x20` come together in 71 of the 88
  assemblies that hide a user kind.
- **Corpus.** `8902b593` is always 10 bytes with one bit, only in `DesignViewSegment`, in
  releases 2013 to 2027 (none in the 99 files of 2012). The root lists every view in 7978 of
  7978 files; its name is the name of one of its views in 7479 (the first, or another such
  as `Close-Up`: the active one), 311 files have no view and in about 188 the name (`Master`)
  is no view's: there nothing but the flag is known. Every entry of form `0x0501` that names
  a work node names one with flag `0x4000` (806 named; 353 flagged ones are not named, no
  node without the flag is named), and each entry belongs to one view. With the importer's
  reader over the 418 assemblies of that scan with user work geometry: 203 planes, axes and
  points shown, 673 switched off one by one (entry or no flag), 123 hidden by their kind.
  A count of the work node types by their parent gives more in 16 of them: the three
  planes, three axes and point of each UCS share the root's label as parent and none has
  flag `0x4000` (`Chwytak.iam`: 2 UCS, 14 nodes; `CE-7.1.1_CE-2.1.4_LY.iam`: 4 UCS, 28);
  the reader names the UCS and leaves them out.
- **The thumbnails that the flag could not explain** fit: `Balustrade_Assembly.iam` has an
  entry for each of its six flagged planes (none drawn); `Blower.iam` of the 2016 to 2018
  sample sets has entries for its three planes (not drawn), of 2019 and 2022 none (drawn);
  `4-VacuumDust7-Disk38.iam` draws its one plane with the flag and without an entry.
- **Open.** The exact kind of each bit beyond the three supported ones; the entry's small
  u32 and the view's tail; which view of a sub-assembly its parent shows (an occurrence
  names a view of its file; not decoded: the reader takes each file's own active view);
  the files whose root names no view. In parts the segment exists, but its root has the
  model state's name (`Master`, `[Primary]`) and its views are `Isometric`, `Front`, `Top`,
  `Right` or none; kind nodes in 1 of 2595 parts looked at. A part's active view was not
  found that way.

### Surveys of the corpus

What the assembly readers give over every `.iam` of the corpus, counted when each reader was
written (November 2026; the corpus has grown since, so the totals are those of that day).

### Survey: do the assemblies find their files?

Measured with the importer's own reader and finder (tasks a1, a2; `python3
tools/assembly_refs.py corpus/inventor/files --jobs 8`, 3 s), which reproduce the investigation's
pattern-based survey. Every `.iam` under `corpus/inventor/files` outside `OldVersions` folders: 5219
(8 cannot be read: 4 are not OLE2 files, 4 have no `UFRxDoc`; the investigation left them
out, so its 5211). A reference is an entry of the assembly's list of referenced files (`.ipt`
or `.iam`; the template and old names are not in that list). "By stored path" means: the
referenced file's stored path, taken relative to the assembly's own stored path, exists from
the folder the assembly is in now. A file is looked for by name only when that fails. The
root of the search is the set (`--root`): an Autodesk archive, a GitHub repository.

**The reader** returns the list of every assembly that has a `UFRxDoc`:

| Releases | Assemblies | list with entries | empty list | not read |
|---|---|---|---|---|
| up to 2014 | 1068 | 813 | 255 | 0 |
| 2015 to 2018 | 1859 | 1857 | 2 | 0 |
| 2019 to 2021 | 986 | 958 | 28 | 0 |
| 2022 and later | 1298 | 1086 | 212 | 0 |
| no release (not read) | 8 | | | 8: 4 "no compound file signature", 4 "no document stream (UFRxDoc)" |

With the 166 files in `OldVersions`: 5377 lists, 37498 entries, the investigation's count.
The 27 lists the investigation "did not parse" are empty lists (FORMAT.md "Reading it").

| Set | Assemblies | with no reference | References | found beside or below | found elsewhere in the set | (of both, by stored path) | several of that name | ambiguous | not found | assemblies with a file missing |
|---|---|---|---|---|---|---|---|---|---|---|
| Autodesk brewmain | 10 | 0 | 50 | 50 | 0 | 50 | 0 | 0 | 0 | 0 |
| Autodesk car seat | 32 | 0 | 215 | 215 | 0 | 215 | 0 | 0 | 0 | 0 |
| Autodesk cert prep 2025 | 117 | 72 | 241 | 206 | 35 | 171 | 1 | 0 | 0 | 0 |
| Autodesk fishing rod | 24 | 5 | 92 | 88 | 4 | 92 | 0 | 0 | 0 | 0 |
| Autodesk ilogic wheel | 2 | 0 | 8 | 8 | 0 | 8 | 0 | 0 | 0 | 0 |
| Autodesk informed design | 26 | 0 | 124 | 114 | 10 | 124 | 0 | 0 | 0 | 0 |
| Autodesk inkjet printer | 11 | 0 | 108 | 100 | 8 | 108 | 0 | 0 | 0 | 0 |
| Autodesk jet engine | 15 | 0 | 97 | 72 | 25 | 94 | 0 | 0 | 0 | 0 |
| Autodesk rubikcube | 2 | 1 | 27 | 27 | 0 | 27 | 0 | 0 | 0 | 0 |
| Autodesk samples 2016 | 249 | 0 | 1786 | 1117 | 668 | 1729 | 0 | 0 | 1 | 1 |
| Autodesk samples 2017 | 249 | 0 | 1786 | 1117 | 668 | 1729 | 0 | 0 | 1 | 1 |
| Autodesk samples 2018 | 249 | 0 | 1786 | 1117 | 668 | 1729 | 0 | 0 | 1 | 1 |
| Autodesk samples 2019 | 249 | 0 | 1786 | 1117 | 668 | 1730 | 0 | 0 | 1 | 1 |
| Autodesk samples 2022 | 249 | 0 | 1786 | 1117 | 668 | 1735 | 0 | 0 | 1 | 1 |
| PapaCAD | 81 | 0 | 486 | 335 | 149 | 483 | 0 | 0 | 2 | 2 |
| GitHub projects | 3654 | 427 | 25756 | 20985 | 3755 | 23031 | 419 | 13 | 1016 | 270 |
| **All** | **5219** | **505** | **36134** | **27785** | **7326** | **33055** | **420** | **13** | **1023** | **277** |

- **97.2 % of the references are found** (35111 of 36134); 4437 of the 4714 assemblies with
  references find every file of their own (94.1 %), 277 miss at least one.
- Against the investigation (35102 found, 1032 not, 282 assemblies): the 9 references to
  documents kept inside the assembly (`LocalDocs`, FORMAT.md section 8) are now found inside
  the file; every other number is the same.
- "With no reference" (505): 497 empty lists and the 8 files that cannot be read.
- "Elsewhere in the set" is nearly always a sibling folder reached by the stored relative path
  (`..\Components\...`, the Content Center folder a project carries with it).
- **Several files of one name** (420 references, all but one on GitHub; only where the stored
  path did not decide): the stored internal name picks exactly one candidate in 75; several
  candidates carry it in 332 (copies of one document in several folders: the nearest is
  taken, any is right); none carries it in 13 (**ambiguous**: the nearest is taken and named
  in a `part-ambiguous` loss item). Where the stored path finds a file, that file has the stored
  internal name in 99.76 % (investigation).
- **A project file does not bound the search**: when `--root` is given it is the root, an
  `.ipj` below it is not. Taking the nearest `.ipj` folder as the root found 102 references
  fewer (96.9 %: in each Autodesk sample set 12 parts of a library folder beside the project
  folder, and 42 on GitHub).
- **Not found** (1023 = the investigation's 1032 less the 9 kept inside; the investigation's
  split of the 1032):

  | Kind | References | Sets |
  |---|---|---|
  | Content Center and library parts (location kind 3, or a Content Center or Libraries folder in the stored path) | 216 | GitHub, 29 projects |
  | another project's or folder's file: the stored path lies outside the folder that is the project now (another drive, a folder above the repository) | 161 | GitHub 156 (28 projects), one per Autodesk sample set (a tube fitting referenced without an occurrence) |
  | not in the source at all: the stored path lies inside the project, the file is not there | 655 | GitHub 653 (36 projects), PapaCAD 2 |

  Content Center parts are found far more often than not: 1637 of 1853 references to them
  resolve, because most projects carry their Content Center folder.
- **Are files missing on disk that exist at a source? No** (investigation): none of the
  missing names is in its project's list at the pinned commit, and the Autodesk and PapaCAD
  archives do not hold their 7 missing files. Nothing has to be fetched.
- `OldVersions` folders (166 assemblies, 1364 references, skipped by the survey): an old
  version stores the path of the current file, so it resolves like the current assembly would
  from the folder above.

### Survey: the occurrences as the reader gives them

`python3 tools/assembly_occ.py corpus/inventor/files --jobs 4` (about ten minutes with the check): every
`.iam` outside `OldVersions`, the occurrences of each file itself.

| Releases | Assemblies | occurrences not read | Occurrences | no document (the file says so) | with a document | of those with a placement | document on disk | suppressed | pattern elements | mirrored |
|---|---|---|---|---|---|---|---|---|---|---|
| up to 2014 | 1068 | 4 | 17796 | 144 | 17652 | 17652 (100.0 %) | 17182 | 0 | 3198 | 0 |
| 2015 to 2021 | 2845 | 0 | 31679 | 505 | 31174 | 31170 (100.0 %) | 29917 | 59 | 3949 | 0 |
| 2022 and later | 1298 | 0 | 17664 | 313 | 17351 | 17342 (99.9 %) | 16477 | 87 | 1222 | 0 |
| not an assembly that reads | 8 | 8 | - | - | - | - | - | - | - | - |

Document and placement come from the decoded structure only (nothing is searched or
guessed). The rest, by kind:

- 4 assemblies up to 2014 are not read: release 2007 (2; the blocks are not decoded) and
  2009 (2; the occurrence nodes are not decoded). 8 files are no assembly that reads (4
  without a document stream, 4 no compound file), as in the survey of the references.
- 13 occurrences with a document have no placement node in the file (4 of 2015 to 2021, 9
  of 2022 and later; not looked at further). They are listed without a placement.
- 962 occurrences have no document: the file says so (weld beads, wires and cables of a
  harness, virtual components). They have a placement; the 144 of releases up to 2014 have
  no flags (no node of the design segment is joined to them).

The stored box of each occurrence against its document (`--check`):

| Releases | part: compared | equal within 0.01 mm | within what the faces can reach | differs | sub-assembly: compared | equal | within reach | differs |
|---|---|---|---|---|---|---|---|---|
| up to 2014 | 12438 | 9938 (79.9 %) | 2291 | 209 (1.7 %) | 601 | 175 (29.1 %) | 357 | 69 |
| 2015 to 2021 | 20887 | 16747 (80.2 %) | 3391 | 749 (3.6 %) | 4105 | 3109 (75.7 %) | 737 | 259 |
| 2022 and later | 13859 | 10234 (73.8 %) | 2990 | 635 (4.6 %) | 875 | 446 (51.0 %) | 339 | 90 |

- Not compared (parts): the file is not found (2472), the part's stored solid does not read
  (409; and 3561 more where its vertices do not span the box, mostly up to 2014), the part
  has no solid body (3286), the assembly stores no box (149).
- "Within what the faces can reach" neither confirms nor contradicts: the solid has a
  sphere, torus, spline or round face whose true extent is not computed.
- Differs (1593 parts): the stored box holds the solid and reaches further in 1449 (417 of
  those parts hold other bodies than their solids), is smaller in 96, crosses it in 48. In
  a sample the differing box was never another part's (2 of 1668) and the same part
  differs wherever it occurs: a property of the part's file, not of the link.
- Sub-assemblies check the placements and their composition: 1505 of the equal ones go
  through a placement that turns its part, 111 through two or more levels.

Names: all but 13 occurrences with a document have a browser entry, which the reader takes;
a second source in the file agrees with it in 63018 and differs in 3146 (MAPPING.md).

**Open after a3 and a4:** the grounded flag stays presumed and visibility is not found
(a7); the 1449 larger boxes without a known cause; releases 2007 and 2009 (4 files).

### Survey: the constraints as the reader gives them

`inventor_core::constraints`, `autodesk2sc X.iam --constraints [--check]`, `tools/assembly_constraints.py`
(FORMAT.md "Constraints and joints", MAPPING.md "Assemblies: constraints"). A reader:
nothing is written into the design yet.

Read: every constraint node of the corpus (5219 assemblies outside `OldVersions`, 5209
read, 2888 with constraints, no node unread in any release from 2011 on): kind, browser
name, value with its parameter, limits, suppressed, the turned and opposed flags, and per
side the occurrence path, the copy of the geometry and the entity it names.

Proved on geometry: each side's face or edge is looked up by its name in the stored solid
of its part, placed by the occurrences of its path, and the constraint measured (1e-4 mm,
1e-6 rad). "Checkable" = every side is a face or edge of a part that was found and whose
stored solid reads.

| Kind | Release | Read | Checkable | Holds | % | Does not hold | Side not found | Not checkable |
|---|---|---|---|---|---|---|---|---|
| mate | up to 2014 | 18593 | 10910 | 10485 | 96.1 | 265 | 160 | 7683 |
| mate | 2015 to 2021 | 16243 | 10789 | 10260 | 95.1 | 175 | 354 | 5454 |
| mate | from 2022 | 8141 | 5014 | 4868 | 97.1 | 29 | 117 | 3127 |
| flush | up to 2014 | 3211 | 1292 | 1214 | 94.0 | 42 | 36 | 1919 |
| flush | 2015 to 2021 | 6221 | 3054 | 2957 | 96.8 | 32 | 65 | 3167 |
| flush | from 2022 | 3135 | 1187 | 1159 | 97.6 | 7 | 21 | 1948 |
| insert | up to 2014 | 3208 | 1791 | 1764 | 98.5 | 4 | 23 | 1417 |
| insert | 2015 to 2021 | 4981 | 4341 | 4263 | 98.2 | 17 | 61 | 640 |
| insert | from 2022 | 2979 | 2217 | 2151 | 97.0 | 11 | 55 | 762 |
| angle | up to 2014 | 925 | 242 | 217 | 89.7 | 17 | 8 | 683 |
| angle | 2015 to 2021 | 1541 | 654 | 609 | 93.1 | 32 | 13 | 887 |
| angle | from 2022 | 697 | 210 | 187 | 89.0 | 15 | 8 | 487 |
| the four | up to 2014 | 25937 | 14235 | 13680 | 96.1 | 328 | 227 | 11702 |
| the four | 2015 to 2021 | 28986 | 18838 | 18089 | 96.0 | 256 | 493 | 10148 |
| the four | from 2022 | 14952 | 8628 | 8365 | 97.0 | 62 | 201 | 6324 |
| tangent | up to 2014 | 722 | 118 | 77 | 65.3 | 3 | 29 (+9 no rule) | 604 |
| tangent | 2015 to 2021 | 148 | 124 | 95 | 76.6 | 0 | 13 (+16 no rule) | 24 |
| tangent | from 2022 | 73 | 60 | 37 | 61.7 | 6 | 13 (+4 no rule) | 13 |

- **Does not hold** is the file's own state in every case: the constraint does not hold on
  the assembly's own copies of the geometry either (602), or it is suppressed (44). None
  holds on the copies and fails on the entities found by name.
- About a sixth of the holds (5116 of 30134) have a side whose name fits several entities
  of the solid (a face in pieces, an edge named through its face only); the one equal to
  the copy is taken.
- **Side not found** (921 of the four kinds): no face of that name in the solid 418, the
  named entity differs from the copy 194, proxies with several keys not decoded 138, rare
  entry types (`b1ed010f`, `2169ed74`, `167018b8`, `537799e0`, `357d669c`, `9c3d6a2f`,
  `dd64ff02`, edge entries `22178c64`, `40236c89`) the rest.
- **Not checkable** (28174): work or origin geometry 8134 (recognised with the feature's
  index, not followed into the part), the stored solid does not read 7281 (7166 of them up
  to release 2014: stage 6), part not found 5800, geometry of the assembly itself 4324,
  defined by an iMate 1571, path not followed 1064.
- Angles: the undirected and the explicit-reference way are understood; the directed way
  has no bit found for its sense and is most of the angles that do not hold.
- Tangents hold for plane on cylinder and cylinder on cylinder; cone, sphere and torus
  sides are read as faces without a rule, cylinder on line has none.
- Recognised and named, sides read, no rule: symmetry (78), motion rotation (360) and
  rotation-translation (11), transitional (2). Joints (940: rotational 283, rigid (presumed)
  577, cylindrical 54, slider 23, planar 2, ball 1): kind, name, parameters by role and the
  two occurrences are read; each side's geometry is a frame node that is not decoded.
  Kinds 11 and 12 are named since 2026-11-25 (FORMAT.md "Kind 11: a projected reference",
  "Kind 12: an add-in's association"): 11 (3101 nodes in 273 files) is geometry of one part
  projected into a sketch of another, an adaptive part (the projection holds where the
  parts stand in 2606 of 2771 measured, 94 %); 12 (4431 nodes in 298 files) is a pair of
  pieces of geometry kept by an add-in, whose name ends the node (coincident in 1349 of 2978
  placed, 45 %: no placement rule). Neither places a part; both are named losses
  (`assembly-constraint-not-imported` with the kind's name), none is written.

### Survey: the assembly's own work geometry

**The bytes** (FORMAT.md "The assembly's own work planes, axes and points"): the work planes,
axes and points below the root's label have the layout of a constraint side's geometry copy
with context 0, in the assembly's own coordinates (plane origin, u, v; axis point and
direction; point). The origin's three planes, three axes and point are the identity in 473 of
473 assemblies with work geometry, so they are not written (each SolidCraft component has its
own origin). Proved where the file places the parts (`--constraints --check` beside the
nodes): every copy a constraint side keeps of them holds the node's numbers (1947 planes, 615
axes, 151 points); of 1654 mates and flushes against a placed part side 1642 hold, the 12 that
do not are constraints whose own copies do not hold either. **489 of 857 work planes, 234 of
298 axes (168 on a round face's axis) and 50 of 72 points proved so, in 369 assemblies of 70
sets**, releases 2012 to 2026. Header flag `0x4000` is presumed "shown" (on 846 of 857 user
planes and every user axis and point, on 61 of 3311 origin items).

**What is written** (both routes, `assembly_design::write`): per work plane, axis and point a
`construction_plane` (custom plane), `construction_axis` (two fixed points) or
`construction_point` (a fixed point) in the component of the file that owns it, after every
other feature and after the rigid group's id (the joints follow); names unique over the
design by SolidCraft's copy rule (`NAME (2)`), the origin's names counted as taken; hidden
in `visibility.hidden_origin` when the file hides it. Items: `assembly-work-geometry`
(info; counts, names, "fixed where the file has them: they do not follow ... they were
defined on in Inventor", hidden ones, renames) and `assembly-reference-geometry` for the rest
(UCS: "a coordinate system of its own ... which SolidCraft does not have"; sketches,
welding symbols, finishes; work geometry that does not read, with why: none in the corpus).
`totals.assembly_features.work_geometry` counts the features. The plugin writes the same
document (no budget change: a few hundred bytes per assembly; `plugin.json` unchanged).

**Controls** (2026-11-25, beside the full run): 60 assemblies without work geometry of their
own: documents byte-identical on both routes in 59; the 60th (`Car Seats.iam`) places a
sub-assembly with work geometry and differs only by its 10 construction features. 20 with
work geometry: the documents differ only by the construction features (70) and the
visibility, both routes. The 15 fixture parts byte-identical (document and script). **80
assemblies with work geometry** (one per set first, smallest first; `tools/check.py`'s
assembly check, importer before and after): 44 EXACT, 29 INCOMPLETE, 5 NO REFERENCE, 2
TIMEOUT before; 44 EXACT, 31 INCOMPLETE, 5 NO REFERENCE after: no verdict and no difference
changed, none DIFFERS; the two TIMEOUT rows (under the full run's load, their parts measured
the first time) finish as INCOMPLETE with their parts' measures kept. The check takes the
bodies' names from the import features only and SolidCraft's measure of the bodies; a
construction feature has neither. Each of the 80 designs opened in SolidCraft (one with a
part SolidCraft refuses opened with `--allow-errors`): 202 construction features, every one
found by `browser.find` and standing where the file has it moved by its component's
placement (`selection.get`), none failed, the 3 hidden ones reported hidden.

**Expected on a full run**: the documents of the 470 assemblies with work geometry of their
own and of those placing them change (at most 377 more rows have reference geometry through
sub-assemblies): those designs are asked again (opening only; the parts' STEP measures are
kept). No verdict changes; the item `assembly-work-geometry` in about 500 rows,
`assembly-reference-geometry` stays where UCS, sketches, symbols or finishes are.

### Survey: features of the assembly, what the files hold

All 8304 assemblies of the corpus (`autodesk2sc X.iam --features` on each; 8246 read, 39 containers
do not open, 19 are of releases before 2011). The bytes are in FORMAT.md "Features of the
assembly", the rule and the proof in MAPPING.md "Assemblies: features of the assembly".

| Kind | Features | Assemblies | Sets | Releases | What it does |
|---|---|---|---|---|---|
| Extrusion (a cut in every solid measured; the operation is not read) | 198 | 115 | 20 | 2012 to 2026 | **changes bodies**: takes material from the occurrences it names |
| Hole | 121 | 46 | 13 | 2011 to 2025 | changes bodies |
| Revolution | 19 | 15 | 7 | 2012 to 2022 | changes bodies |
| Chamfer | 11 | 10 | 4 | 2012 to 2026 | changes bodies |
| Fillet | 5 | 3 | 3 | 2012 to 2024 | changes bodies |
| Pattern or mirror of features (rectangular 3, circular 1, mirror 2) | 6 | 6 | 3 | 2014 to 2017 | changes bodies |
| Not known (kind code 11) | 3 | 1 | 1 | 2026 | not known (counted as changing) |
| Fillet weld | 327 | 47 | 13 | 2014 to 2026 | **adds a body**: the weld beads, one body per weldment |
| Groove weld | 75 | 24 | 10 | 2014 to 2026 | adds a body (the same one) |
| Cosmetic weld | 30 | 10 | 5 | 2016 to 2022 | no body: edges marked as welded |
| **All features** | **795** | **194** | **32** | 2011 to 2026 | 363 change bodies (160 assemblies, 26 sets), 402 add the weld body (47; 13), 30 neither |
| Work plane (beyond the origin's) | 857 | 413 | 75 | 2012 to 2026 | reference geometry |
| Work axis | 298 | 156 | 29 | 2012 to 2026 | reference geometry |
| Work point | 72 | 50 | 18 | 2012 to 2026 | reference geometry |
| UCS | 30 | 16 | 10 | 2016 to 2026 | reference geometry |
| Sketch (271 used by a feature, 159 not) | 430 | 212 | 44 | 2011 to 2026 | reference geometry |
| Welding symbol | 125 | 15 | 5 | 2016 to 2022 | annotation |
| Finish | 84 | 11 | 7 | 2024 to 2027 | appearance |
| **Any reference geometry** | 1896 | 629 | 93 | | 676 assemblies have a feature or reference geometry |
| Pattern of occurrences | 987 | 367 | | | **places components**: its elements are ordinary occurrences |

- Where they stand: 317 features directly in an assembly (142 assemblies), 38 in a weldment's
  machining and 8 in its preparations (18 and 4), 432 welds (52). 409 assemblies are weldments,
  357 of them without a single feature or weld.
- By release (assemblies read; with features; of them changing bodies; with welds): 2011: 51;
  6; 6; 0. 2012: 99; 8; 8; 0. 2013: 221; 3; 3; 0. 2014: 740; 6; 3; 3. 2015: 221; 37; 36; 1.
  2016: 919; 29; 20; 11. 2017: 753; 24; 18; 8. 2018: 425; 10; 7; 6. 2019: 927; 39; 32; 11.
  2020: 312; 1; 1; 0. 2021: 215; 4; 3; 1. 2022: 456; 8; 5; 5. 2023: 1923; 0. 2024: 296; 7; 7;
  0. 2025: 405; 8; 8; 0. 2026: 267; 4; 3; 1. 2027: 16; 0.
- **Patterns and mirrors of components are read already.** In the 367 assemblies with a
  pattern the reader lists 15875 occurrences; the browser's tree has 15865 occurrence nodes
  (the elements stand in it as ordinary occurrences beside the pattern's item), every one
  of them listed: none is missing. 8695 carry the pattern flag. A mirrored component is a
  file and an occurrence of its own. What is not carried over is the pattern as such
  (`occurrence-pattern`, info).

**What `AmBREPSegment` holds.** The layout of a part's `PmBRepSegment`, read by the same
reader. 8067 assemblies store no body (the empty stream): an assembly without features of
its own stores no solid. 196 store bodies: **one solid per occurrence that its features
changed** (449 in 160 assemblies; 200 of them occurrences inside sub-assemblies), tied to
the occurrence by the participant body's context path and to the stream by the body node's
index; in a weldment also **the weld beads as one body** (48) and a descriptor for the
cosmetic welds (10, no solid). Unchanged occurrences have nothing. The changed solid is in
the coordinates of the occurrence's **part**. Proved with SolidCraft on all 160 assemblies
(476 solids with those of sub-assemblies): of 355 measured pairs 349 have less material than
their part with a box inside the part's box, 6 are equal, none has more; of 39 intersections
SolidCraft computed, 38 are the changed solid itself (it lies wholly inside its part). Not
measured: 58 of releases 2011 to 2013, 54 whose part is not placed, 9 without a volume.
**Open:** one changed solid that is of another state
of its part than the part's file (`Motor_Bracket.iam`); 9 bodies no participant names;
which features are suppressed.

**What the importer says now.** Every feature is a loss item with its kind and name
(`assembly-feature-not-imported`: dropped for a cut, hole, fillet, chamfer or weld bead, with
the occurrences it changes; info for a cosmetic weld), the reference geometry one info item
per assembly file (`assembly-reference-geometry`), for the opened assembly and each
sub-assembly placed. The general `assembly-features` item that every assembly had is gone;
it now means "the features of this file do not read" (19 assemblies of releases before
2011). 344 assemblies of the corpus get a feature item, 284 place a changed occurrence. The
documents do not change: 60 assemblies without features and 20 with, on both routes, and
the 15 fixture parts are byte-identical before and after.

**What the check says now.** A placed part that the assembly stores changed is counted apart
("differs from its part by an assembly feature") and the assembly is ASSEMBLY INCOMPLETE,
never EXACT. Measured on the 150 smallest assemblies with changed occurrences (corpus root,
SolidCraft's answers of the last full run kept): **56 of their 57 ASSEMBLY EXACT rows become
INCOMPLETE** (53 with bodies that differ, 3 whose changed solid cannot be compared; the
one that stays has changed solids equal to the parts), 57 INCOMPLETE and 36 NO REFERENCE
stay; 282 placed bodies differ in 98 assemblies, 7 changed placements are equal, 11 not
compared. The 12 other EXACT assemblies that place a changed sub-assembly all become
INCOMPLETE too. **Expected on a full run: 68 of the 5144 ASSEMBLY EXACT rows become
INCOMPLETE** (5076), nothing else moves. Asked again: nothing of what is kept (the designs
are the same documents, the parts the same STEP texts); new are the measures of the changed
solids alone, about 400 STEP texts (166 measures took 87 s here), and the importer writes every
design again as after any change to it.

## 9. Open questions and leads

Questions and leads that have no section of their own above. Counts are of the corpus run
named; where a section above has newer numbers, those hold. The open points of the importer
as it stands are in `docs/STATUS.md`.

### Parts: features and sketches

- **Feature kinds not carried over, by the parts they keep from being exact** (run 30, 2981
  DIFFERS parts; "alone" = parts whose only feature-level root loss is this one, with the
  number of distinct names; "any" = parts that have it at all): sheet metal (plate, bend,
  corner, flange, "Definition") 241 (135) / 464 (the counts are of run 30, before Face, Plate, Flange and Contour Flange were named as lost features; not redone); surface features (sculpt, surface, boundary
  patch, stitch, surface extrude, delete face) 221 (65) / 371; chamfer with two distances or an
  angle 78 (71) / 108; fillet refused 72 (53) + 44 (13) / 223 + 153; loft 62 (48) / 138;
  `Spur Gear` (a named client feature) 49 (29) / 55; extrude whose profile uses a sketch curve
  of type `f9372fd4` or one more 46 (34) + 10 (10) / 80 + 52; emboss 40 (16) / 92; sweep kinds
  not carried over 36 (11) / 64; named iFeature `IPS40SeriesCutout` 35 (7) / 35; coil 33 (19) /
  62; extrude: the plane or face it ends at could not be read 30 (14) / 51; revolve or extrude
  profile from a projected curve that is not carried over 27 (7) + 12 (8) / 44 + 31; face
  draft 25 (8) / 70; rib 16 (8) / 79; hole whose start is extended back through the material in
  front of it 24 (24) / 49; extrude profile empty or not found 17 (12) + 13 (5) / 52 + 27;
  chamfer refused 17 (9) / 52; shell with a thickness per face 10 (2) / 16. 263 DIFFERS parts
  had no feature-level loss at all.
- **Text in a sketch** (`MIDWAY JOB LABEL.ipt`, issue 2: `Extrusion2` cuts three texts 0.5 mm
  into a plate; its profile comes out empty and the stored solid has 3451 faces). Each text
  is a sketch entity `1fbb3c01`: header A, 2 × f64 where it stands (cm; the export's
  `origin`), numbers, then a text16 of the words with marks of their font
  (`\F29;JOB# F-6802 ...`), the texts of the parameters it names already put in. Beside
  each stand a `7a98ad0e` (two empty kind-6 lists, a u32, then 8 references: the four lines
  and four points of the text's frame; an f64 1.0) and a `2510347f` (two references: a
  point and the text). The
  outlines of the letters are not sketch curves: the profile would have to be made from the
  words and the font (SolidCraft has `sketch.text`, with `text_expression` over text
  parameters). Not decoded: which parameters a text names, font, height, alignment.
- **Bodies** (run 31, the body list `0e6870ae` read after header B): a named body that a cut
  left in pieces loses its name (asked of the stored history only for the last step on it); a
  mirrored new-body step keeps its copy apart; profile regions that meet at one point are
  bodies of their own. 487 parts named more than one body then (223 with header A only).

- **Visibility in parts.** A sketch's shown bit is read ("Sketch", "Shown or hidden"). Open:
  a part's own work planes, axes and points (same nodes and bit as the assembly's, geometry
  layout in a part not verified, nothing written yet); the 70 2D sketches that a feature
  uses and that are shown without being shared; whether a design view of a part overrides a
  sketch's bit.

### The stored solid

- **Why the stored solid was not carried over** (run 30, 703 parts; a part can have several
  reasons, and one reason can hide another): malformed stream of releases 2008 to 2013 215
  (since decoded); elliptical cone 70 (since written as a net); solid body not in the stream 57; face without edge loop
  46; `VBL_SURF` 16; edge off a spline surface 11; lump with several shells 10; malformed
  tvertex 9; transform not identity 9; **unknown tag 09** 5; SolidCraft cannot measure the
  STEP 10 (`Tuned Pipe.ipt`, `Shock Bushing.ipt`). The 374 files with no solid body are
  NO SOLID.
- **Tag byte `09`** is a text with a u32 byte count in front, as `12` is: the text of the
  T-spline a `t_spl_sur` face was made from, in a `t_spl_subtrans_object` record (found on
  Fusion's blobs, `docs/fusion/FORMAT.md` "The tag `09`"). The stored solid's reader takes
  it and skips the text. The five parts that hold it (2019: four freeform parts of
  `autodesk-car-seat`, `test.ipt` of `vas0x59__copter_inventor_model`): four now give a
  reference SolidCraft reads whole, the fifth has no solid body in the stream. The sketch
  curve store of 2019 with the tag (`Lower Seat Cushion.ipt`, section 4 "Sketch") is a
  different reader and still not read.

- **Volumes calculated by hand**, to validate a reader of the stored solid without any CAD
  program: `seitenteil.ipt` 257026.85 mm³ and `verbinder.ipt` 312000 mm³ (both in
  `tests/fixtures/`), `Heat Ring.ipt` 161006.6 mm³ (a corpus part). Beyond them the reader is validated on parts whose rebuilt
  history has no losses: the two must agree.

### Assemblies

- **Placed occurrences whose part holds no solid body** (30 assemblies measured, old stage 2a):
  12 occurrences of parts with no solid body: Tube & Pipe routes, frame reference models,
  dummies; one part whose solid "is not in the stream". 3 occurrences without a placement in
  the file.
- **Assemblies without occurrences** (a sample of 300 assemblies): 22 have no occurrence at
  all (templates, empty Design Accelerator files); 38 had every occurrence left out.
- **The assembly's features as features** (before decoding them): of 355 compared changed
  occurrences, 156 have a part placed more than once. The sketches of an assembly (430 in 212)
  are to be read with the part's sketch reader on `AmDcSegment`, in assembly coordinates. The
  feature nodes' extents and operations are not read (121 holes, 198 extrusions, 19
  revolutions, 11 chamfers, 5 fillets, 6 patterns and mirrors).
- **Mass properties** of the assembly itself (`e5dde747`, section 8 "The container"): not
  decoded; a check that does not come from the matrix.
- **The two fishing rod assemblies** (`Autodesk fishing rod` set): in run 46 their centre of
  mass was off by 40 mm, not looked at; not known whether that has since been resolved.

### Appearances

- **Faces and bodies with an appearance of their own** ("The part's appearance and
  material"): the attributes are found, their link to a colour is not checked. A part whose
  faces all name `Default` may show no override at all: compare with the thumbnail.
- **An occurrence's appearance in an assembly**: not found. Leads: the style nodes of
  `AmAppSegment`, the occurrence nodes of `AmRxSegment` beside the placement.
- **The reference of the app segment's first node to a style** where it differs from the
  active appearance (17 parts): the material's appearance?
- **The second image of a style** and the numbers after the colours (roughness, reflection,
  the image's scale) are not decoded; SolidCraft's appearance takes PBR values they might
  give.
- **Parts of release 2007 and older** have no `PmAppSegment` (10 parts): where their style
  is kept is not looked at.

### Releases

- The files of releases 2001 and 2002 without `UFRxDoc` (section 1): where they keep their
  references is not studied.

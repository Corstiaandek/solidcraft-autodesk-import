# From Inventor nodes to SolidCraft commands

How the importer turns what `docs/inventor/FORMAT.md` describes into a SolidCraft command script.
Inventor stores cm and radians; SolidCraft takes mm and degrees. Multiply lengths by 10.
Round emitted numbers to 9 decimals.

## Output

A script is a JSON list of `{"command": id, "params": {...}}`, replayed with
`solidcraft-cli run script.json --save out.sc --quiet`; `solidcraft-cli eval out.sc` prints JSON
with `bodies[].bbox.min/max` and `bodies[].volume_mm3`.

**The part is one component** (decided 2026-11-22), as SolidCraft's own STEP import makes a
one-part file: a component named after the part (its file name without `.ipt`) holds every
feature and sketch, placed once at the identity, grounded (`NAME:1`); the parameters and the
design's metadata stay the design's. A document writes it as `components: [{id, name, parent:
0, metadata, properties}]` (the part's own fields in `metadata`, its free properties in
`properties`, both left out when empty), `occurrences: [{id, component, parent: 0, name:
"NAME:1", transform, grounded: true}]` and `component: id` on every feature; the component and
the occurrence take the two ids after the features' (features, components and occurrences
share one id space), and the exact body (`with_exact_body`) the next one, in the component. A
script makes it with `component.create {name}` after the parameters (it becomes the active
component, so everything after goes into it), then `component.metadata.set` with its
properties; a body brought in whole is moved into it (`component.move_features`). NAME is
the name as SolidCraft holds it (`document::component_name`, both writers): the file name
without the white space at its ends (Unicode's, as SolidCraft trims it); everything else
is kept; a name of white space only becomes `Component1` (SolidCraft's own name) with an
`info` loss item `component-name`. The script names the part's component by its id, 1
(`component.create` is the first command that takes an id), never by its name: the
component commands read a name of digits as the id of an existing component first (a part
`3`). An import is brought in under `NAME (import)` (one more ` (import)` while that is
another feature's or the part's name) when its own name is the part's, has white space at
its ends, is empty or is all digits; it is moved by that name, its component deleted by it,
and the feature renamed back last (`timeline.rename`): two components of one name are
ambiguous, `file.insert_step` trims names and names an unnamed one after the file. Every
route the plugin can give (history, exact body, import only, sketches only) has this
structure; the measured bodies are the same as at the root (WORKING-NOTES).

Everything that is not carried over exactly is a **loss item**
`{"severity": "degraded" | "dropped", "subject": name, "message": text, "code": slug}`.
Nothing may be skipped silently. A feature or sketch that raises while being converted is rolled
back (its commands removed) and reported as one loss item (`feature-error`, `sketch-error`);
the rest of the part is still converted.

## Parameters

One `parameters.add {name, expression}` per parameter node with a name.

- Unit: degrees if the parameter drives an angle dimension or is an extrude's taper (property 5);
  else what its unit node says (FORMAT.md): length → mm, angle → degrees, plain number → the bare
  value with `unit: ""`; else mm.
- A name SolidCraft refuses (anything but letters, digits and `_`, starting with a letter; or
  one of the names its expressions keep, case-sensitive, from `parameters.complete` of 0.45.0
  and tried one by one: the constants `pi` and `PI`, the functions `abs acos acosh asin asinh
  atan atan2 atanh ceil cos cosh exp floor hypot ln log log10 max min mod pow round sign sin
  sinh sqrt tan tanh trunc`, the units `cm deg ft in inch km m mil mm nm rad um yd`) is
  rewritten (other characters → `_`, `p_` in front if needed or if the name is a kept one, so
  `pi` → `p_pi`, `_2`, `_3` to stay unique): loss `param-name` (degraded). Every reference to
  it (formulas, dimensions, feature fields) uses the new name. A file's `pi` is renamed even
  when it holds π: simple and always right.
- Formula is a reference to another named parameter → the expression is that name. Emit a
  parameter after the one it refers to, whatever their order in the file.
- Formula is a number → `"<value> mm"` or `"<value> deg"` from the parameter's evaluated value.
- Formula is a tree of sums, differences, products, quotients, minus signs and brackets over
  numbers and named parameters (FORMAT.md "Formulas") → that formula in SolidCraft's words
  (`tag_width / 2`, `350 mm - 20 mm`, `-(a + b) * 1.5`), **when SolidCraft comes to the value
  the file has**. The importer works the formula out as SolidCraft will, from what it writes:
  - a number is written by its own unit: a length `<cm × 10> mm`, an angle `<degrees> deg`,
    a plain number or one with the unit `ul` bare (Inventor's `2 ul` is `2`); with nine
    decimals when that is the same number, else with every digit. A number of another unit
    cannot be said;
  - a parameter is its emitted name, with the value and the kind (length, angle, plain) it
    is emitted with; it is emitted first. A parameter that is not named, is the parameter
    itself or one being emitted on its behalf cannot be said;
  - a sum or difference needs both sides of one kind; a product adds the powers of length and
    of angle, a quotient subtracts them (SolidCraft's expressions keep units the same way:
    WORKING-NOTES); nothing divides by zero;
  - the result must be of the parameter's kind and within 1e-9 (of the value, or of 1 when
    the value is smaller) of the parameter's value in mm or degrees.
  Brackets are written wherever the file's order of operations would otherwise change (the
  right side of a difference or a quotient, a sum inside a product, a negative number on the
  right). A formula that comes to a plain number is added with `unit: ""` in a script: a
  bare number without it would be a length there.
- Any other formula (a function, a power, a number of another unit, a result SolidCraft would
  not come to) → the same number, plus loss `param-formula` (degraded).

**Text parameters** (FORMAT.md "Text parameters"): one `parameters.add {name, expression,
unit: "text"}` each after the numbers, in the file's order; in a document the list
`text_params` of `{name, text}`. The text is the one the file holds. Names follow the rule
above (one set of names with the numbers; loss `param-name` when renamed) and get the part's
prefix inside an assembly. In a script the text stands between double quotes, or between
single quotes when it holds a double one: SolidCraft takes one pair of quotes off and keeps
the rest as it is, spaces at the ends too. Loss `param-text` (dropped), with the name and the
text: a text that holds both kinds of quotes, a parameter without a name, a node that does
not read. Nothing in the design uses a text parameter yet (sketch texts are not carried
over).

## Sketches

A sketch's name is its label. Its frame comes from its transform: origin (× 10), x, y, normal.

`sketch.create {plane, name}`:

- frame equals an origin plane → `"XY"` (x = X, y = Y), `"XZ"` (x = X, y = −Z), `"YZ"` (x = Y, y = Z)
- the sketch has a face placement → `{"face": [x, y, z]}` with a point inside that face, plus
  `"project_edges": false`. The point is known only when the sketch plane coincides with a cap
  of an earlier *new* or *join* extrude with the same normal: take a point inside that extrude's
  profile, on the cap. Otherwise fall back to the next rule and report loss `sketch-face` (degraded).
  A pick is used only when all of this holds:
  - the cap's outward normal is a world axis. SolidCraft then puts the sketch origin where the
    world origin drops onto the face, with axes (x, y): +Z (X, Y), −Z (X, −Y), +X (Y, Z),
    −X (−Y, Z), +Y (−X, Z), −Y (X, Z). All sketch coordinates are converted into that frame; when
    its normal opposes the stored one, extrude directions flip; horizontal and vertical swap when
    the stored x runs along its y.
  - no earlier feature was lost (the body is the one the file had);
  - it is not the cap where a *join* starts (that one usually lies on the body);
  - the point is outside the box swept by every later extrude, and keeps more than 0.3 % of the
    body's diagonal from the profile's outline and holes (SolidCraft calls a pick within 0.1 % of
    another face ambiguous). Of the candidates, take the one with the most clearance;
  - the point is not where a fillet carried over before has rounded the face away: for every
    face of the final body that such a fillet left (FORMAT.md "Names on faces"), the point
    keeps more than 1.5 radii from where the ball's centre ran (the axis of a cylinder, the
    centre line of a torus' tube, the centre of a sphere; for a round on a spline surface,
    the box around its edges widened by a third of its diagonal). SolidCraft refuses a pick
    there ("the selected planar face no longer exists", `WallMount.ipt`).
  - the cap is not one that a shell carried over before has removed (a point that picks a
    removed face lies in the cap's plane inside its outline): only the rim of the wall is
    left of it.
- otherwise `{"origin", "x_dir", "y_dir"}`

The two writers do not say the same thing for a sketch on a face. The document has the pick
and the sketch's frame beside it (`{"type": "face", "plane": frame, "at": point}`), and
SolidCraft opens the sketch on that frame, with no error and no warning, when the point finds
no flat face. `sketch.create` takes the point alone and refuses it. The rules above do not
rule that out: the point can lie where a later hole or cut of another feature kind has taken
the face away (`RS - 01.00.10.ipt`: the second and third sketch on the cap an earlier hole
went through; holes, revolved cuts and sweeps are not among "the box swept by every later
extrude"), where two faces meet ("face point is ambiguous") or on a round face. The
`autodesk2sc` program therefore puts such a sketch on its frame when SolidCraft refuses the pick
(*What SolidCraft refuses*), which is what the document gives. Open: a point that a later
hole cannot take away, so that the sketch keeps its face in both.

Then, in this order (ids are assigned by SolidCraft in creation order):

0. **Projected arcs.** A reference arc (flag 0x40 or having a projection link, `closed` = 0)
   whose place exactly one drawn arc of another sketch takes (same centre, radius and end points,
   on a parallel plane): that sketch is emitted first, and the arc becomes
   `sketch.project {refs: [{sketch: name, curve: id}]}`. Otherwise, when its source edge is found
   (see *Projected curves* below): `sketch.project {refs: [{edge: [x, y, z]}]}`. Either takes the
   next arc id; its points are `p<n>`, `p<n+1>`, `p<n+2>` (centre, start, end counter-clockwise
   in the SolidCraft sketch). SolidCraft numbers projected points `p1`, `p2`, ... through the
   sketch in the order they are made: three for an arc, two for a line, one (the centre) for a
   circle. It is construction geometry unless a profile uses it. Neither found: it is drawn
   (step 4) as a stand-in.
1. **Lines** → `sketch.line {points: [a, b], construction?: true}`; ids `l1`, `l2`, ...; end points
   are `l1.start`, `l1.end`. A point is given as `[x, y]` the first time and by the id it received
   when another line already created it (this is how shared corners stay shared).
   A line of length zero: loss `sketch-entity`.
   A reference line (flag 0x40 or having a projection link) → `sketch.project {refs: [{edge: [x, y, z]}]}`
   with a point on the source edge (see *Projected curves*); it takes the next line id. If the
   edge is not found, the line is drawn as a stand-in.
   A reference line without a link that lies where an origin axis projects into the sketch →
   `sketch.project {refs: [{axis: "X"|"Y"|"Z"}]}`, once per axis and sketch (further pieces share the id).
   Such an axis is always construction geometry. When a profile runs along the line, it is not
   projected as the axis but drawn as a stand-in with its own ends (loss `projection`):
   SolidCraft's projected axis is a line of fixed length about the origin (−100 to 100 mm on
   0.44.1), which does not close a region the way the stored line does (`Datachable Deck1.ipt`,
   `StairKickPlate.ipt`).
   A projection gets `construction: true` unless a profile uses it (it would cut regions otherwise).
2. **Free points** that a constraint or dimension uses → `sketch.point {point, id: "q<node number>"}`.
   A reference point at (0, 0) is the id `origin` (not in a sketch on a face). Circle centres are not emitted here.
3. **Circles** (`closed` = 1) → `sketch.circle.center {center, radius, construction?}`; ids `c1`, ...; the centre is
   `c1.center`. A reference circle whose source edge is found →
   `sketch.project {refs: [{edge: [x, y, z]}]}`: it takes the next circle id and its centre the
   next `p<n>`; otherwise it is drawn as a stand-in.
4. **Arcs** (`closed` = 0) → `sketch.arc.center_point {center, start, end, construction?}` with the
   first end point as `start`; ids `a1`, ...; points `a1.center`, `a1.start`, `a1.end`. Add
   `clockwise: true` when the sketch landed on a face whose frame is mirrored against the stored
   one. An arc without two distinct end points on its circle: loss `sketch-entity`.
   **Ellipses and splines** (FORMAT.md "Ellipses and splines"), after the arcs,
   in the file's order. A curve is drawn only when SolidCraft gets the very curve the file
   holds; nothing is fitted or approximated:
   - a whole ellipse → `sketch.ellipse {center: [x, y], major: [x, y], minor_radius, axes:
     false, construction?}` (`major`: the end of the longer half-axis, whichever of the two
     stored ones it is); ids `e1`, ...; SolidCraft makes two points for it, the centre
     `p<n>` and the axis end `p<n+1>`, in the counter the projections' points use. Document:
     `{"type": "ellipse", "c", "m", "r", "id", "construction"}`.
   - a piece of an ellipse → the same curve as a spline of degree 2 with weights, one span
     for each started quarter turn (a conic is exactly that; SolidCraft has no ellipse with
     ends, and trimming one gives it conics too). Loss `sketch-entity` (degraded): its centre
     and axes are not kept.
   - a spline → `sketch.spline.control_knots {points, degree, knots, weights?,
     construction?}` with the stored knots (every digit), weights and control points; ids
     `s1`, ...; document: `{"type": "spline", "control": true, "degree", "nurbs": {"knots",
     "weights"?}, "pts", "id", "construction"}`. A control point where one of the curve's own
     sketch points lies (its ends, a control point the user placed) is that point: it is
     given by its id when an earlier curve made it, otherwise by its coordinates, and the
     point then is `p<n>` (every point given by coordinates takes the next `p<n>`). For a
     spline through fit points: loss `sketch-entity` (degraded), since its fit points and
     their handles are not kept, only the curve (SolidCraft's fit-point spline would be
     another curve between the points).
   - a curve of the store of sketch curves (a curve from a formula, a projected edge): the
     store's spline, seen along the sketch's normal (its points are in the part's space),
     under the same rules, when the store says it is the curve itself (tolerance 0) and it
     ends at the node's two end points.
   - one that is reference geometry or has a projection link is drawn as a **stand-in**
     (below): fixed, construction unless a profile uses it, loss `projection` (degraded).
     SolidCraft is not asked to project the edge.
   Not drawn, loss `sketch-entity` (dropped) with the reason: more than 500 control points;
   degree above 9; weights with a degree other than 2; knots that do not start and end with
   degree + 1 equal ones; only a piece of the stored spline is the curve; the store keeps
   only a spline near the true curve (its tolerance is named); the store cannot be read or its record is of a
   kind that is not read (the reader's reason is named), or a drawn curve does not lie in
   the sketch's plane there; an
   ellipse whose centre, axes or end points cannot be read. A profile or path that uses such
   a curve is lost (`feature-error`).
   Constraints and dimensions on these curves: the kinds that take any curve's point or id
   work through the ids above; the others are `constraint-kind` / `constraint-ref`.
   Any other geometry type: loss `sketch-entity` (dropped).
5. **Constraints**, each only if all its entities received an id, else loss `constraint-ref`; only
   between the kinds of entity it is known for, else loss `constraint-kind`; and only if the stored
   geometry satisfies it (a dimension: measures its parameter's value), else loss
   `constraint-mismatch` (dropped): such a constraint was misread or means something else, and
   would fight the others. Every `sketch.dimension` carries `if_redundant: "driven"`.
   - coincident → `sketch.constraint.coincident {a, b}`; skip it silently when it joins a line to
     one of its own points or an arc to one of its own end points; a point "on" a circle that sits at its centre → coincident with the
     circle's centre
   - horizontal / vertical → `sketch.constraint.horizontal_vertical {line, mode}`
   - parallel / perpendicular / equal → `sketch.constraint.parallel|perpendicular|equal {a, b}`
   - midpoint → `sketch.constraint.midpoint {point, line}`. When the line is a piece of an
     origin axis that is projected as the axis (step 1) and the point is not at the origin's
     foot in the sketch: `sketch.constraint.coincident {a: point, b: axis}` (document
     `point_on_curve`) and loss `constraint-kind` (degraded). The file's piece is a reference
     line with ends of its own (`Deck-Main.ipt` `Sketch1`: −13 to 1687 on the X axis, the point
     at 837; points at 3637 and -3555 are "the midpoint" of other pieces), but every piece
     becomes the one projected axis, whose middle is the origin's foot. Written as a midpoint,
     SolidCraft moves the point to the origin and the profile is lost (42 corpus files have
     such a constraint: `Deck-Main.ipt`, `ChannelInsert.ipt`, `bumper_final_1.ipt`, ...).
   - circle-to-centre tie: nothing to emit when the point is that circle's own centre; another
     point → coincident between the two centre points; a second circle or arc →
     `sketch.constraint.concentric {a, b}`. Only when the two centres are stored in the same place.
   - tangent (line and circle/arc, or two circles/arcs) → `sketch.constraint.tangent {a, b}`
   - symmetric → `sketch.constraint.symmetry {a, b, line}` with the two points, lines, circles or
     arcs as they are (SolidCraft mirrors a line's ends and a circle's centre, and takes the
     second pair of ends even when the first already determines it), plus
     `sketch.constraint.equal` for two circles or arcs. The pairs of points that mirror onto each
     other (which end onto which is read from the stored geometry) must hold in the stored
     geometry, else loss `constraint-mismatch`; the design document lists one `symmetric`
     constraint per pair. The file can hold the same symmetry twice: it is emitted once
   - two points with equal x / equal y → `sketch.constraint.horizontal_vertical {points: [a, b],
     mode: "vertical" | "horizontal"}` (swapped when the sketch landed on a face with its axes
     swapped; loss `constraint-kind` when its axes are along neither)
   - the dimension between two points (`00acc000`) → as a distance between two points
   - a dimension whose `parameter` field has its top bit clear has no parameter: loss
     `constraint-ref`
   - distance → `sketch.dimension {entities: [a, b], value: parameter name}`; between two points add
     `type`: `distance`, `horizontal` or `vertical`, whichever matches the parameter's value for
     the stored positions; between two lines give the first drawn line's start point and the other
     line (SolidCraft reads two lines that are not exactly parallel as an angle)
   - angle → `sketch.dimension {entities, type: "angle", value}`
   - diameter / radius → `sketch.dimension {entities: [circle], type, value}`
   - offset (after all others): each source/copy pair gets a parallel constraint; if one pair has
     a distance dimension, the other pairs get a dimension with the same parameter
   - anything else: loss `constraint-kind` (dropped)
6. `sketch.finish {}`

A sketch is emitted just before the first feature that uses it. Sketches no feature uses are
emitted at the end.

**Projected curves** (reference lines, arcs and circles). SolidCraft's `{edge: [x, y, z]}` takes
the edge of the body nearest to the point, however far away, and projects the whole edge.
Checked on 0.44.1: a point 5 mm off still takes the edge; an arc comes out counter-clockwise in
the sketch it lands in, also in a sketch seen from the other side; a circular edge seen from its
side comes out as a line; an edge along the sketch normal is refused ("projects to nothing"),
and so is a second edge whose projection is a curve the sketch already has ("already
projected", e.g. the top and the bottom edge of a plate). A wrong point therefore gives a wrong
curve without any error, so a point is only given when the edge it lies on is known to project
onto the curve exactly as the sketch stores it:

1. No projection link: the curve does not come from the body (FORMAT.md). A line on an origin
   axis and an arc of another sketch are handled as above; everything else is a stand-in.
2. An earlier feature was lost (not carried over, or of a kind that is not): the body is not
   the one the file had, and the nearest edge can be any edge. Stand-in.
3. **By the edge itself, at the sketch's place.** The stored solid carries the edge id of the
   link on the edge it stands for, and keeps its history (FORMAT.md "Edges that a sketch
   projects"; `brep::read_edges_before`). A sketch is written just before the first feature that
   uses it, so the body SolidCraft has then is the file's body just before that feature's step:
   the model is put back to before the oldest step in which a face gets a name with that
   feature as its only maker. A sketch no feature uses is written at the end and is looked up
   in the final model.
   - Every edge of that model whose attribute has the id and the id's key is tried: it must
     project onto the stored curve exactly (the tests of rule 5; 1e-5 of the curve's size, at
     least 1e-5 mm). The point is the middle of a straight edge or an arc and the pick point
     of a whole circle (rule 6). An id on several edges (the edge was cut into pieces) gives
     the piece that is the stored curve.
   - When rule 4 gives a point on the same edge (the same middle within 1e-6 mm, or a point on
     the same whole circle), that point is given.
   - **The edge is there and projects onto another curve**: SolidCraft would draw that other
     curve, so nothing is projected, unless rule 4 gives a point. Stand-in, "the edge its id
     stands on in the file's body at the sketch's place does not project onto it". This is the
     answer for an edge that was cut between the sketch and its feature, and for an arc seen
     from its side (the file stores its whole shadow; what SolidCraft makes of such an arc
     was not tested). Rule 5 is not tried: another edge that happens to project there is not
     the edge the file means.
   - **A round edge needs a second witness.** SolidCraft divides a round edge where its own
     faces have their seams, the file where its faces have theirs, so the edge SolidCraft has
     at the point can be shorter or longer than the file's; the projection then has other
     ends, or is an arc where a circle was meant, without an error, and a profile along it
     loses its region. `E-Clip.ipt` `Sketch4`: the rim of a bore that a later cut opened is
     one arc in the file and two in SolidCraft, divided at angle 0 of the circle that was
     extruded. `Kickplate-WallSide.ipt` `Sketch3`: the file ends two arcs of an 845 mm circle
     at its ±x points, SolidCraft does not. `bpSupArc.ipt` `Sketch11`: the end rim of a swept
     tube, seen from its side, comes out as another line than the one across the whole
     circle. `AC02.ipt` `Sketch56`: of two rims that project onto the same circle SolidCraft
     has the one at the other height as a whole circle and not the one the id stands on. So
     for an edge of this rule that is not straight (an arc, a whole circle, a circle seen
     from its side) rule 4's point is given when it has one, else rule 5's point when the
     final body has an edge for the curve (also when that is another edge than the one the
     id stands on: what SolidCraft makes of that pick is known from the parts measured with
     it), else stand-in, "the edge its id stands on is a round one that neither its name nor
     the final body confirms, and SolidCraft can divide a round edge at another place than
     the file". A straight edge has no seam. Projecting every round edge of the history made
     15 exact parts (7 names) differ. Which round edges SolidCraft keeps in one piece was not
     worked out; it would give back the 1730 curves held back here and put about 920 picks
     of rule 5 on the edge the file means.
   - **No answer** (the file stores no solid or no history of this form, the feature has no
     step of its own because it made no face, a body with a transform, no edge with the id
     in that model, a link without an id): rules 4 and 5, and the loss names all
     three ("...; the body at the sketch's place cannot be read back from the file (...);
     ...", "...; no edge of the file's body at the sketch's place stands for its edge id;
     ...").
   - Counted on the corpus (20484 links of sketches with no lost feature before them, 3763
     parts): 18532 get their edge this way. Rule 5 alone found an edge of the final body for
     10821 of them, the same point for 7378 and another edge for 3443 (the far side of a
     plate, the rim that the sketch's own feature makes); for 7417 it found none or left
     them out as "beside faces that later features make". Rule 4 gave a point for 8284, the
     same for 6425. Of the 20484 links, 17620 are projected from an edge; 1730 round edges
     wait for a second witness, about 380 have an edge that projects onto another curve, and
     about 670 get no answer from any rule.
4. **By name.** The link's edge item names an entry of type `9bb4281c` or `f4360d18` made by an
   extrude that was carried over (*Edges*). The edge as that extrude makes it must project onto
   the stored curve: for a line, both ends are the stored ends, or (the edge may be shorter by
   now) the point found lies on the stored line (within 1e-4 of its length, at least 1e-4 mm)
   and the edge runs along it; for a circle, the planes are parallel and centre and radius are
   equal; for an arc, also both ends and the point half-way; for a line that stands for a
   circle seen from its side, the planes are perpendicular and the line runs across the
   circle's centre with its diameter as length.
5. **By shape**, when rule 3 has no answer, the name gives nothing and the stored solid can be
   read: an edge of the
   stored solid (the final body) whose projection along the sketch normal is the stored curve:
   a straight edge with the same two ends; a whole circle parallel to the sketch with the same
   centre and radius; a circular edge with the same centre, radius, ends and point half-way; a
   whole circle perpendicular to the sketch for a line across it. Tolerance 1e-5 of the
   curve's size, at least 1e-5 mm. The point is the middle of that edge and must lie within
   the running bounding box of the body so far; of several such edges the one nearest the
   sketch plane is taken. This rests on the link (the file says a body edge was projected
   there) and on the final body.
   - **An edge that is not there yet is left out.** The final body also has the edges that
     the sketch's own feature and later features make, and the nearest of them is often the
     one the feature itself leaves in the sketch plane: the rim of the hole that a cut makes
     from a projected circle lies exactly where that circle is (`Flare Lever-3.ipt`
     `Extrusion3`: the 2 mm circle of a boss on the other side, projected and cut 1.6 mm
     deep; the point given was on the rim of that cut, SolidCraft took the nearest edge it
     had, the 2.5 mm rim of the body, and cut 31.4 mm³ where the file has 20.1). So an edge
     is not used when one of the faces beside it is named as made, copied, rounded or cut by
     a feature that is not built yet when the sketch is written (the feature the sketch is
     for, a later one, one not carried over; FORMAT.md "Names on faces"). A face without
     such a name says nothing. No edge left: stand-in, "the edges of the stored solid that
     project onto it lie beside faces that later features make". 12 parts that differed with
     no feature lost rebuild equal with it (`Clutch Bell.ipt`, `korek.ipt`, `Motor.ipt`,
     `Ethernet Port.ipt`, ...).
   - The rule leaves out more than it must: an edge that was there before and now lies
     beside a later face (the rim of a cap that a join has covered) is left out too and
     becomes a stand-in, which is drawn in the right place but no longer follows the body
     (`projection` losses, no exact part lost by it).
   - It does not catch every such edge: where the new face runs on smoothly from an older
     one the two are one face with the older name (`Rear Turbine Hub.ipt` `Extrusion5`: a
     bore cut on through a later boss keeps the name of the bore), and the rim is then
     still taken. Rule 3 settles both cases wherever the history answers; this rule is what
     is left for the links it cannot answer.
     The check against the stored solid at the end catches a wrong edge when the curve
     shapes the body.
6. A whole circle is picked at 2 radians from its x direction: SolidCraft puts the seam of a
   round face at angle 0, and a point there is as near to the seam's straight edge as to the
   circle.
7. **The body of the edge**. In a part whose features name several
   bodies (*Several bodies*) the point is given with the body's name (`{edge, body}`;
   document `"body"` in the link) when the file says whose edge it is: the edge's name entry
   (`9bb4281c`, `f4360d18`: its makers), or for an edge named as the place where two faces
   meet (`bf32e0a6`) the makers of both face entries (FORMAT.md), lead to features that each
   name exactly one body in their list, all the same one, and that body has a name here
   (made under a name by a step that is carried over, not joined or divided since). Else no
   body. Why: SolidCraft refuses a point on edges of two bodies ("[x, y, z] lies on edges of
   2 bodies, A and B: name the one to project with `body`"), and the refusal sends the curve
   to a stand-in (*What SolidCraft refuses*: "SolidCraft does not find the edge its id stands
   on"). `Arm - base v3.ipt` `Sketch11`: two hole rims where the bodies `Solid1` and `Solid2`
   meet face to face; the file names `Solid2`. The pair that shows it, two stacked boxes with
   a bore through both and the rim at the joint projected, is in WORKING-NOTES.

**Curves in the same place.** When two projected curves of a sketch lie in the same place (the
same ends; centre and radius; for arcs also the point half-way), only the first is made, by
whichever rule applies; the later ones get its id, and their points the ids of its points in
the same places. It is construction geometry unless a profile uses one of them. Loss
`projection` (degraded) for each later one.

**Stand-in.** A projected curve whose source is not found is drawn where the file has it, as an
ordinary line, circle or arc (steps 1, 3, 4; construction unless a profile uses it), followed by
`sketch.constraint.fix {entities: [id], fixed: true}` (document: `"fixed": true` on the curve):
it keeps its place but no longer follows the body. Loss `projection` (degraded) with the reason.
Its points get the ids of drawn points, so constraints and profiles that use it are kept.

A projection SolidCraft refuses all the same (it took another edge than meant: a feature before
the sketch was refused, so the body differs, or an edge was not there yet) is converted again
without that point: see *What SolidCraft refuses*.

### Sketch visibility

A sketch is hidden or shown as the file has it (FORMAT.md "Sketch", "Shown or hidden": bit
`0x4000` of the sketch's header, 2D and 3D; `Sketch::shown`, none for a sketch the importer
makes itself). SolidCraft's own rule is: a sketch that a feature of the design uses is
hidden, any other is shown; the design's `visibility` overrules it per sketch, by feature id
(`hidden_sketches`, `shown_sketches`). Inventor's default is the same, so only the
exceptions would need writing; but the importer's designs lose features after the document
is written (the exact body in place of the history, the sketches alone, a feature SolidCraft
refuses), and every sketch of such a design then counts as unused and would show. So
`document::write` writes:

- every sketch the file hides into `visibility.hidden_sketches`, used or not;
- a sketch the file shows into `visibility.shown_sketches` when a feature of the document
  uses it (a shared sketch, mostly); a shown sketch that no feature uses is in neither list;
- no `visibility` at all for a part without such a sketch.

The derived designs (`with_exact_body`, `sketches_only`) keep the lists; an id of a feature
that is no longer there is ignored by SolidCraft. In an assembly with part histories the ids
move with the features (`History::hidden_sketches`, `shown_sketches`), and the design's one
`visibility` holds them beside `hidden_origin`.

Report: one info item `sketches-hidden`, subject `sketches`, only for what a user would not
expect: "N sketches that no feature uses are hidden[ and M sketches that a feature uses are
shown], as in Inventor", among the document writer's items (the plugin, `--as-plugin`,
`--emit document`); for an assembly once, "in the parts' histories, ...", and not counted
among `part-history-items` (`History::hidden_unused`). A hidden sketch that a feature uses
is the normal state and is not said: a part with only such sketches has no item.

Not done: the command script (`script::write`, the route of the check) does not set
visibility; a design built from it shows a hidden sketch that no feature uses. The sketches
of an assembly file are not imported (`assembly-reference-geometry`). A part's own work
planes, axes and points are not written ("Features", the open decision): FORMAT.md has what
was found about their shown bit.

## Features

**History.** The entries are taken from the history tree (FORMAT.md "History"): the children
of the first part root's label, in list order. A feature nested under another entry is taken
before that entry (it acts where its parent stands). Every entry ends as one of:

- a feature that is converted (below), or lost with `feature-kind` / `feature-error`
  (dropped; everything after it is told that the body is no longer the file's);
- an entry that does not change the stored body: loss `feature-aside`, severity `degraded`,
  "NAME is not carried over: WHY". It does **not** count as a lost feature: fillets,
  chamfers, face picks and projections after it are still trusted. These are: a feature
  below the end-of-part marker, a suppressed feature (flag bit 0x4; loss code
  `suppressed`), a Thread (class
  `0619aa28`), a TaggingFeature (class `e899dbdf`), a 3D sketch that is not carried over
  ("3D sketches" below), a decal, the folder
  without a name `26287e96` when it holds something (empty, or holding only folders like itself, it
  is nothing);
- a 3D sketch `3ae9d8da` (FORMAT.md "3D sketches"): a SolidCraft 3D sketch of its name with
  its lines (`sketch.line3d`, two points each; the lines of a route too), its arcs (`sketch.arc3d`: start, the point
  half-way along, end) and the points no curve names (`sketch.point3d`), in mm in the part,
  each drawn by itself. In a document: a sketch on the XY origin plane with `view.three_d`
  and one `wires` entry for each (`w1`, ... curves, `q1`, ... points; WORKING-NOTES for the
  fields). It does not change the body and does not count as a lost feature. Rules:
  - **after every other step**, in the order of the history: no feature of the part is built
    from it, and nothing before it changes;
  - loss `sketch3d` (degraded) says what it holds and what is left behind: "NAME is carried
    over as a 3D sketch with 214 lines and 3 arcs, each where the file has it; nothing holds
    them there; its 1088 constraints and dimensions are not carried over; not carried over:
    2 × spline". Its constraints are never carried over. A script ties ends that meet (the
    command does); a document leaves them free;
  - not carried over, counted in that loss by what they are: a spline, a curve of a kind that
    is not read, a plane, a circle (`sketch.arc3d` draws no full turn), a line or an arc
    whose end points are not where its own numbers put them (within 1e-5 mm), a point that
    does not read;
  - the whole sketch stays behind as `feature-aside` ("NAME is not carried over: a 3D sketch
    does not change the body, and WHY") when it is empty, holds nothing that is read, does
    not read, shares its name with another entry (features find their sketches by name), or
    holds more than 1000 curves and points (a script draws each with a command and SolidCraft
    takes longer for each the more there are: 4000 lines 37 s, WORKING-NOTES; no entry of
    the corpus has as many, the largest carried over is the issue's with 217).
- a client feature `4ef32ef0` that holds no feature, only sketches and work features
  (FORMAT.md "Client features": `Driven Length` of frame members, the only such entry in
  the corpus, 148 parts): the same loss `feature-aside` (degraded, not a lost feature),
  "NAME is not carried over: it is a folder that an add-in made around A, B and C, and it
  makes no geometry; ...". The entry is the add-in's folder, and that folder is what is
  lost. What it holds goes its own way and the message says which: its sketches are
  carried over as sketches at their place (with their own losses, e.g. the projected planes
  drawn in place), the parameters of their dimensions are named and keep their values
  (`d19`; in the file the dimension measured the member's length between the projected
  start and end planes, and `G_L = d19` stays an expression), and its work features are
  named as not carried over (the open decision below, here said out loud). A client feature
  that holds anything else and no feature stays `feature-kind` (none in the corpus).
  SolidCraft has folders in the timeline (`timeline.group {name, features}`; in a design
  document `timeline_groups: [{id, name, features: [ids], parent}]`, tried headless on
  0.45.0); writing the entry as such a folder is not done.
- an entry of a node type not listed here: `feature-kind`, dropped, counts as lost;
- nothing: the folders `Solid Bodies` / `Surface Bodies`, the origin, the end marker, 2D
  sketches (converted with the feature that uses them), entries that only hold nested
  features (those are reported one by one), and, **an open decision**, work planes, work
  axes, work points, UCS and the annotations folder. They make no geometry (FORMAT.md), but
  they are not carried over and are not reported either: reporting them would add loss
  items to nearly every part. SolidCraft has `construct.plane/axis/point` to carry them
  over; until that is done this is a known gap in "nothing is dropped silently".
- Feature nodes that the tree of the first root does not reach (a part without a labelled
  root; the flat pattern under a second root) follow in node order and are treated as
  features.

A cosmetic thread could become `solid.thread`; not done.

**Imported and derived bodies.** A feature that brings in a finished body (FORMAT.md
"Features that bring in a finished body": Base, class `2d11a90c`, and derived solid, class
`eecb298e`, both with body nodes as properties 0 and 1) becomes an import of that body **as
it was when it came into the part**, at the feature's place in the history:

- The body: property 1 → the body node's `index` → the body descriptor with that number at
  offset 6 (kind 0) → the identifier of the `body` record → the step of the stored solid's
  history that made that record → the model at the end of that step (FORMAT.md "The
  history behind the model"), read by the same reader as the stored solid and written as
  STEP (`brep::read_as_made`). Never the final body: features after the import are rebuilt
  on the body they had in Inventor.
- Document: `{"type": "import", "id", "name": feature name, "file": "imported/N.step",
  "step": STEP text}` (N counts the imports from 1). The body lands in the design itself.
- Script: a script cannot carry the text, `file.insert_step` takes a path. So
  `file.insert_step {"path": "imported/N.step", "name": feature name}`, and whoever runs the
  script writes the files first: `autodesk2sc` writes them beside the script (`-o DIR` →
  `DIR/imported/N.step`; the script is run with `DIR` as the working folder) and gives them
  with `--json` as `imports: [{name, file, step}]`. `file.insert_step` puts the body into a
  new component named after the feature, where a later join makes a second body instead of
  growing it; so two commands follow, `component.move_features {"features": [name],
  "component": "root"}` and `component.delete {"component": name}`, after which the design
  is what the document gives.
- Loss `body-import` (degraded) on every such feature: the body is exact, the link to the
  file or part it came from is not carried over (nothing in the part could open it again).
- The entries around it: the imported file `fbc6c635` and its holders `c2ef1cc7` are
  nothing by themselves, their Base features are taken in order; a derived part `255d7ed7`
  was that already.
- A second feature of these classes on a body that an earlier one brought in (`…_Bodies`
  beside `Solid1::…` in mould parts; no step of the history belongs to it) is set aside:
  `feature-aside`, "it stands for a body that X has brought in already".
- Not found → the feature is lost by name (`feature-error`, dropped, counts as lost): "its
  body is not one of the solid bodies stored in the file" (no descriptor of kind 0), "the
  file stores no solid", "its body as it came into the part cannot be carried over
  (reasons of the reader)" (a surface the reader blocks on; a release before 2014; "the
  history kept with the stored solid does not say when the body was made"). Features after
  it are then told that the body is not the file's, as after any lost feature.
- SolidCraft does not read the STEP of the body (script: `file.insert_step` fails) →
  `feature-refused` (dropped), the import and its two commands are left out and the rest
  is tried.
- Not carried over: imported and derived surfaces (`feature-kind`).

A part whose solid features are all imports is **import only**: see "Checking a rebuild".

**Thin regions.** A region of a profile too thin to find a point inside (regions.rs) is left
out of the profile: loss `profile-sliver` (degraded) on the feature.

**Switched-off features.** A feature, mirror or pattern whose header has flag bit 0x4
(FORMAT.md "Features that are not in the body") is one of the entries set aside above, with
its own loss code `suppressed` (degraded) and no feature note: it does not count as a lost
feature for what comes after it, and it does not make the plugin hand out the exact body when
the history equals the stored solid. SolidCraft can keep a suppressed feature (every feature
of a document has `"suppressed"`, and there is `timeline.suppress`); writing them so is not
done.

**Profiles** (extrude, revolve and sweep). The file gives a profile as closed loops of curve pieces,
outer loops and holes (FORMAT.md "Loops"). The area meant is: a point belongs to the profile
when the smallest loop around it (by area) is an outer loop. So outer loops that overlap or
nest count together, a hole takes away what lies in it, and an outer loop inside a hole is
material again.

SolidCraft sees a sketch as regions: the pieces into which all its curves that are not
construction geometry cut the plane. A loop of the file need not be one region (another curve
may run across it, or two loops overlap), and one list of curves can bound several regions (a
circle with a line across it). So a profile is handed over as **one point inside every region
that lies in the profile's area**:

- script: `profiles: [{point: [x, y]}, ...]` with `exact_regions: true` (without it SolidCraft
  takes the whole drawn outline where a projected curve cuts it). SolidCraft stores such a pick
  by the region's curves when they name it uniquely, so it follows parameter changes;
- document: `"profiles": {"type": "points", "points": [[x, y], ...]}`, which names exactly the
  regions too (checked on 0.44.1).

Listing curves (`{curves: [ids]}`) is not used: it cannot say which piece of a curve or
which of several regions is meant, and finds nothing when a curve crosses the loop.

The regions are worked out by the importer (`regions.rs`) from the curves the SolidCraft sketch
gets that are not construction geometry, in the stored coordinates:

1. Each curve is cut where it meets another curve and where another curve ends on it. Points
   within 2e-7 of the profile's size are one point; curves that come within 1e-6 of the size
   without crossing touch in one point (a line tangent to an arc). A curve drawn twice in the
   same place counts once. Curves outside the box of the profile's loops are left out.
2. The pieces around each point are sorted by the direction in which they leave it (pieces that
   leave in the same direction, such as a line and an arc tangent to it, by how they bend). Going
   along a piece and taking the next piece clockwise at its end, again and again, walks around
   one region with the region on the left; a walk that comes out clockwise is the outside of a
   group of curves, not a region.
3. The point of a region: from points on its boundary pieces (at 0.5, 0.21 and 0.79 of up to 24
   of them) straight into the region, half-way to the first curve met; of these the one that
   keeps the most distance from all curves. A region where no such point keeps more than 8e-7
   of the size from the curves is left out (a sliver from rounding).
4. The region belongs to the profile when its point does (rule above; inside a loop is counted
   along rays from the point across the loop's pieces as the file gives them, lines and arcs
   exactly).

Ellipses and splines take part as they are, not as polylines (`curve.rs`): where two curves
meet is found between sample points (2 · degree + 2 for each knot span) and refined on the
curve; length, area and the nearest point are worked out on the curve. A loop's piece of
such a curve runs between the parameters nearest to its two end points; around a closed
curve "forward" is the way its parameter rises (for an ellipse: counter-clockwise), and a
piece across the point where the curve starts is taken as two. A path (sweep) must not
cross that point: `feature-error`. In a loft's outline such a piece is round and never one
piece with its neighbour.

The points are then converted into the frame of the SolidCraft sketch. No region found:
`feature-error` ("no region of its sketch lies in its profile").

**Extrude** → `solid.extrude {sketch, profiles, exact_regions, name, operation, direction?, distance? | through_all? | to?, distance2?, from?, taper?}`

- `profiles`: see *Profiles*.
- `direction`: `symmetric` if the symmetric flag is set, else `negative` if reversed.
- a join whose profile sketch is placed on a face (`plane: {face}`) → also `targets: ["*"]`,
  in the script only (unless the file names the bodies, *Several bodies* below); the same for a revolve and a sweep that join, and for `solid.hole` at
  several points of such a sketch. The commands take the body of the sketch's face alone
  when no body is named: the new piece is joined to it, and a second body it reaches stays
  a body of its own (`Lift Pillar.ipt`: two posts from a pattern and a beam between them,
  2 bodies for 1; `20-128 Mitre Connector.ipt`, a sweep), and of four holes two "remove no
  material" (`DiffMountRightipt.ipt` `Hole4`). A feature of a document that names no body
  takes every body it reaches, as the part does, and `["*"]` says that in a command (it is
  written into the design as `"targets": ["*"]`; SolidCraft documents it for `solid.hole`
  and takes it for the others). Checked on three boxes: with `["*"]`, with every body named
  and as a document feature without `targets` the join gives the same bodies, and a body
  it does not reach is left alone. A cut reaches every body in both; a `single` hole too.
- extent 1 or 2 → `distance` = the parameter's name; extent 5 → `through_all: true`.
- extent 1 with a second extent (property 29, FORMAT.md "A second side") → also
  `distance2` = the second distance parameter's name (document: `"distance2"` in `extent`,
  as SolidCraft saves its Two Sides extrude). `distance` runs along the direction and
  `distance2` the other way from the sketch plane; with `direction: "negative"` SolidCraft
  turns both over (checked on 0.44.1: a 10 × 10 square on XY, 5 and 12: z from −12 to 5,
  with `negative` from −5 to 12), which is what *reversed* does in the file. The range
  along the normal is −second to first (reversed: −first to second). 13 parts of the corpus
  that differed rebuild equal with it, among them a cut (`13-M3-Screw.ipt`), joins
  (`pulley.ipt`, `WHEEL.ipt` with four of them), new bodies (`ryrka2.ipt`) and a reversed
  one (`XT-SM-04.ipt`). Not carried over (`feature-error`): a second extent of another
  kind, a second distance without a parameter or not above 0, a taper on either side (what
  SolidCraft's one `taper` does with two sides was not compared; none occurs in the
  corpus). A parameter at 27 without an extent at 29 is not used. Edges and caps named on
  such an extrude: kind 10 and 12 at the end of the first side, 4106 and 4108 at the end
  of the second (as for a symmetric one); kinds 2 and 4 (the start) are not located, there
  is no cap in the sketch plane. This rests on which kinds occur (FORMAT.md), not on a part
  that needs it. SolidCraft refuses a few of these extrudes in its boolean
  (`sweep_thru_4in - Copy.ipt` `Extrusion3`, `DTM06-12SA.ipt` `Extrusion3`): `feature-refused`.
- extent 7 (up to a plane) → `to: [x, y, z]`; extent 6 (from a plane to a plane) → `from` and
  `to` (document: `"to"` and `"from"` in `extent`, with `"distance": "0"`, as SolidCraft saves
  them). SolidCraft ends the extrude in the plane through the point parallel to the sketch, on
  whichever side it lies, and does the same for `from` (checked on 0.44.1: a cut to a point
  behind the sketch plane cuts towards it with either `direction`; a point beside the body
  works; with no body yet too). The planes (FORMAT.md "Extrude"): a work plane, the plane of
  a stored face surface, or (7 only) the cap of an earlier extrude named by a face item, when
  its name entry is a `56a95f20` with one maker, entity 0 and kind 4 (start cap) or 12 (end
  cap), and that maker is an extrude carried over with a known length (by distance or by
  these rules, not through all; not symmetric). The cap is where that extrude's range ends:
  kind 12 at its far end, kind 4 at the sketch-side end, as for edges.
  - The point lies in the plane, beside everything the body can reach: along the sketch's
    x direction beyond the running box of the body, the stored solid's box and the profile
    (by a quarter of that span plus 10 mm). A point on the plane inside the body could land
    on a face, and SolidCraft then ends at that face: it refuses one that does not cover the
    profile ("the profile reaches past the To face", `Fork-Slider.ipt`, where Inventor extends
    the face) and would follow a slanted one.
  - So the relation to the plane or face is not kept: loss `extrude-extent` (degraded), "NAME
    ends at WHAT (D mm from sketch S); it is given as the plane through a fixed point and no
    longer follows the plane | that face". Work planes are not carried over at all yet, and
    SolidCraft's `to` takes a face, vertex or point, not a plane.
  - direction follows the side the plane lies on, not the *reversed* boolean (FORMAT.md); the
    range along the normal is from the start plane (the sketch plane for 7) to the end plane.
  - **Extent 7 whose plane is not read** (a surface that is no plane, a plane or face that
    is not parallel to the sketch, a face item whose face is no such cap, nothing stored):
    the end is taken from **where the walls end in the file** (below). In one plane parallel
    to the sketch → that plane through a fixed point, as above ("NAME ends at a face that is
    not read from the feature, where its walls end in the file (D mm from sketch S); …").
    On one other face of the body → `to` = a point on that face, so SolidCraft ends the
    extrude on the face itself, curved or slanted, and follows it; loss `extrude-extent`
    (degraded), "NAME ends at a face that is not read from the feature; it now ends at the
    face its walls end on in the file" (for a cut that may be the face where the material
    ends before the face that was named). Neither → `feature-error`, with the
    reason in brackets.
  - Not carried over (`feature-error`, no command): what the walls do not settle (above), an
    extent 6 whose start is such a plane or face, a symmetric one, one that ends in the plane
    it starts in.
- **Where the walls end in the file** (FORMAT.md "What an extrude's step shows"; used for
  extents 4 and 7). In the model after the extrude's own step, the walls are the faces named
  by the feature with a kind that has 16 in it. Their far end is the side *reversed* gives
  (extent 7: the side further from the sketch plane). The faces they end on are those that
  share an edge with a wall, leaving out the edges at the walls' near end and faces that
  run along the sketch normal (planes, cylinders).
  - All of them planes parallel to the sketch at one height, which every wall reaches: the
    extrude ends in that plane.
  - All on one surface that is no such plane, and a face on that surface is in the model
    before the step: the extrude ends on that face. The point given to SolidCraft is where
    the line through the first profile point along the sketch normal meets the surface,
    nearest to the walls' ends. Only when no earlier feature was lost, because the point is
    picked on the rebuilt body, and only when SolidCraft will end there too: it ends a `to`
    extrude at the first place of the face along the sketch's own normal and looks the other
    way only when there is none (WORKING-NOTES.md). So that place must be the first one the
    line meets on the walls' side, and when the walls run against the SolidCraft sketch's
    normal the line must not meet the surface on the normal's side at all (the surface is
    taken whole, which refuses more than needed). Not for spline surfaces and the others
    whose nearest point is not worked out (`blend::nearest`).
  - Otherwise nothing is taken from it: several faces, several heights, a feature without a
    step, a body the stored-solid reader stops at.
- extent 4 (up to the next face of the body; SolidCraft has no such extent):
  - the walls end in one plane → `to` = that plane through a fixed point beside the body (as
    extent 7), loss `extrude-extent` (degraded), "NAME ends at the next face of the body (D
    mm from sketch S); it is given as the plane through a fixed point and no longer follows
    the body";
  - the walls end on one face → `to` = a point on that face, loss `extrude-extent`
    (degraded), "NAME ends at the next face of the body; it now ends at the face that is
    next in the file, also when another comes to lie before it". SolidCraft trims the
    extrude with the face, curved or not (checked on 0.45.0: a round boss to the underside
    of a cylinder lying across it gives the same body as one that runs on into the
    cylinder), and refuses a face that does not cover the profile ("the profile reaches
    past the To face"): then `feature-refused`;
  - else through all plus loss `extrude-extent` (degraded), "NAME ends at the next face of
    the body, and where that is cannot be given to SolidCraft (WHY); it now goes through
    all". This is a stand-in, not a rule, and never counts as carried over: through all
    builds another body unless nothing but material lies behind the next face (true for 11
    parts of the corpus, 8 of them spring washers `DIN 127` and `DIN 128` cut through). It does not count as
    a lost feature for what follows: fillet and chamfer picks, face picks and projections are
    still taken from the final body; where the body differs later picks can miss ("no edge
    at", a named loss) and the check reports the part as differing either way. Counting it
    as lost improved no part. Without a body it is not carried over.
  - Of 272 corpus parts with an extent 4 and a reference, 75 rebuild equal by a face (65 of
    them socket screws whose `Slot` through all had filled more than the hole) and 8 by a
    plane. The stand-in remains in 117 extrudes: several faces 47, a body around the step
    that is not read 45, an earlier feature lost 11, a face made by the extrude itself 6,
    several heights 5, a face met more than once 3. SolidCraft refused 3 of the extrudes
    given a face ("nothing lies between the profile and the To object" 2, "the profile
    reaches past the To face" 1).
  - Not settled: in 34 differing parts the body after each such extrude was compared with
    its stored step. 20 extrudes are equal there, 6 depart at their own step: `VE-150/151
    Cladding.ipt` `Extrusion7` (a join to a cone ends short, volume -2906 mm³),
    `PneumaticBallValveThreaded.ipt` `Extrusion7` (area -0.1 mm²) and three cuts to the
    measured plane (`Cap.ipt` `Extrusion6`, `XYbearings_left.ipt` `Extrusion8`,
    `Yslide_left.ipt` `Extrusion14`; in two of them through all gives the same body, so the
    profile and not the extent is the suspect).
- extent 12 (a distance from a plane or face) → `from` = the plane through a fixed point
  beside the body (as extent 6), `distance` = the parameter's name and, with a second side
  (27, 29 as for extent 1), `distance2`. SolidCraft starts in the plane through the point
  and runs `distance` along `direction` and `distance2` the other way (checked on 0.45.0:
  `from` 20 mm above the sketch with 4 mm: 20 to 24, `negative`: 16 to 20, with a second 3 mm:
  17 to 24; the document keeps `"distance"`, `"distance2"` and `"from"` in `extent`). Loss
  `extrude-extent` (degraded), "NAME starts at WHAT (H mm from sketch S) and goes its
  distance from there; the start is given as the plane through a fixed point and no longer
  follows the plane | that face". Not carried over (`feature-error`): a start that is not a
  plane parallel to the sketch (a curved face: the end would be a copy of that face moved
  along the normal, which SolidCraft's extrude does not make), a symmetric one. 4 of the 6
  parts with it and a reference rebuild equal.
- Not carried over (one `feature-error`, no command): a cut or intersect while no body exists; a
  through-all or next-face extent while no body exists; an extent of another kind; an
  operation other than 1 to 4; a profile
  with a curve that has no id (SolidCraft would not know the regions it bounds), with a loop
  that is not closed, or without a region.
- `taper` = the taper parameter's name when its value is not 0.
- Remember per feature: its sketch and the range along the sketch normal it covers (needed for
  edges and face picks), and a running bounding box of the body (needed for the range of a
  through-all extrude).

**Several bodies** (FORMAT.md "The bodies a feature works on"). A feature's
list `0e6870ae` names the body it makes or the bodies it works on. In a part whose features
name one body in all, nothing of it is written: the commands' own choice is right. In a
part whose features name more than one body (487 of 10711 corpus parts: 223 up to 2018,
264 from 2019 on, where the list is read after header B):

- An extrude, revolve or sweep that makes a new body gives it its name: `body_name` (the
  document's feature: `"body_names": [name]`). The name is the label of the body node (the
  name in Inventor's `Solid Bodies` folder: `Frame - Vertical (Left Front)`), else `Solid N`.
- **A join that names a body no feature before it named or brought in makes that body**:
  it is written with operation `new` and the `body_name` (`booth.ipt` `Extrusion14`:
  operation 3, the first to name node 10; the history kept with the stored solid has 12
  bodies before it and 13 after it, and the piece touches five of them).
- A cut, join, intersect or hole names the bodies it works on: `targets: [names]` (document:
  `"participants": [names]`), instead of the command's default and of `["*"]`. A join then
  leaves alone a body it touches and does not name (`Arm - effector hinge.ipt`
  `Extrusion8`: one body for two without it), and a cut or a hole does not reach into it.
- A body can be named in `targets` only while SolidCraft has it under the one name: it was
  made by a step of this part that is carried over, in one piece (the outer loops of its
  profile overlap or share a stretch of edge; loops that meet at one point only, a tangent
  or a corner, are one piece in the file but bodies of their own in SolidCraft:
  `22.10.2025-01.ipt` `Wyciągnięcie proste1`, four regions round a circle, four bodies;
  SolidCraft makes each piece of a new body a body of its own,
  `NAME`, `NAME (2)`, ..., and refuses a `targets` with a name that does not exist), and no
  join of several named bodies has taken it since, and no step that worked on it left the
  bodies in more pieces than it found them (the solids just before and after the step in the
  history kept with the stored solid: a cut that divides the body, a join whose piece does not
  touch it; SolidCraft makes each such piece a body of its own, `NAME (1)`, ..., and a later
  feature that names the body would reach one piece only: `rosca.ipt` `Extrusión6` then
  `Extrusión7`, `GlassLinedSteelTank.ipt` `Roof Ring`). That history is asked only about the
  last step on the body, when a later feature names it (each question reads the bodies
  around a step and costs the plugin work). Where it cannot be read, the step is taken as
  leaving the body in one piece. Else the feature is written without `targets` (it works on
  every body it reaches) with the loss item `feature-bodies` (degraded).
- A mirror or pattern that copies a step making a new body together with a step limited to
  named bodies, where the new step cannot be written as a join (*Mirror*, the copy of the
  step that makes the body): SolidCraft makes the copy of the new piece a body of its own, which the copy
  of the limited step leaves alone (`Lifting frame.ipt` `Mirror1` of `Extrusion1` and
  `Extrusion2`: two bodies where the file has one). The limited step is then written
  without `targets`, with `feature-bodies`.
- Not done: bodies brought in whole (only for a split, see *Split*), bodies made by a
  mirror or pattern, a body a cut divides (its pieces).

**Revolve** → `solid.revolve {sketch, profiles, exact_regions, name, operation, axis, angle?, direction?}`
(document: `{"type": "revolve", sketch, profiles, axis, angle, convention: "sketch_normal",
operation, symmetric?}`)

- `profiles`, `operation` and the reasons for not carrying it over: as for an extrude.
- `axis`: the stored line (point × 10, direction), which must lie in the sketch plane (else
  `feature-error`). It is given as, in this order of preference:
  1. the id of a line of the profile's sketch whose two ends lie on it (within 1e-9 of the
     profile's distance from the axis): the drawn line with exactly the stored start and end
     first, then any other drawn line, then a projected one. Document:
     `{"type": "sketch_line", "curve": id}`. The file does not say which sketch line the axis was
     picked from; a line in the same place gives the same body and keeps the axis in the sketch.
  2. `"X"`, `"Y"`, `"Z"` when it is an origin axis. Document: `{"type": "world", "axis": "X"}`.
  3. `{origin, dir}` (unit direction). Document: `{"type": "line", origin, dir}`.
- extent 3 → no `angle` (a full turn; the document has `"angle": "360 deg"`). Extent 1 →
  `angle` = the parameter's name. Any other extent: `feature-error` ("its extent (kind N) is not
  supported"), no command.
- side (extent 1 only). SolidCraft turns a positive angle from the sketch plane to the side its
  sketch normal points to, whatever the direction of the axis. With `c` a point inside the
  profile, `r` its offset from the axis and `d` the stored axis direction, the stored turn
  leaves the plane towards `(d × r) · normal`: side 0 with a positive value, or side 1 with a
  negative one → `angle: name`; otherwise `angle: "-name"`. Turned over when the sketch landed on
  a face with the opposite normal. Side 2 or 3 → `direction: "symmetric"` (document:
  `"symmetric": true`), the angle is the whole angle. Another side value: `feature-error`.
- A revolve whose property 9, 10 or 12 has another value than in FORMAT.md is not carried over
  (`feature-error` "it has a setting … that is not understood"): what it changes is not known.
- A revolve with operation 5 (a surface) is not carried over (`feature-error`, as for an
  extrude).
- Remember per feature the box of the full turn of its profile (for the running bounding box
  of the body). Edges made by a revolve have no name rule; a fillet or chamfer on them is
  located by the face it left (*Edges*, rule 1). A sketch on a flat face of a revolve gets no
  face pick (loss `sketch-face`).

**Fillet** → one `solid.fillet {edges: [[x, y, z], ...], radius: parameter name, name}` per set
(the second and further sets of a feature are named `name_2`, ...). Each edge of the set is
located as *Edges* says; one that cannot be is a loss (`edge-name`, `edge-kind`) and the set is
made without it. No edge located at all: `feature-error` with the reason of the first edge.
`tangent_chain` is not written (SolidCraft's default, true: the edges that run on smoothly from
a picked edge are rounded with it), except by the rule "A fillet SolidCraft refuses, asked for
another way" below. A command script writes `turn: "mitre"`: a new `solid.fillet` without
`turn` is `auto` (it sweeps the corners the ball can pass), and the file's bodies are the
mitred ones (`Arm - forearm r.ipt` `Fillet2`: 28 faces with auto for the file's 26, 0.64 mm³
more; with mitre equal; 14 parts differ without it). A design document's
fillet without `turn` is mitre, so the document does not write it. The other properties of a fillet feature are not read (FORMAT.md
*Fillet*: five booleans of unknown meaning; they do not differ between the fillets SolidCraft
builds and those it refuses).

An edge item without ids is an edge whose name the feature has lost (FORMAT.md section 5).
For a set that has such items, every round the fillet left in the final body under a key
that none of the feature's items has is located by *Edges*, rules 1 and 1b (with the set's
radius), and added to the set. Which round belongs to which item is not known, so one loss
`edge-name` for the set stays: degraded when rounds were added ("N edges … have lost their
names in the file: the M other edges whose rounds the final body has are rounded in their
place"), dropped when none was. No part shows this rule alone yet: `Clutch Shoe - 2.ipt`
and `bar.ipt` need an extrude "to a face" first.

**Chamfer** → `solid.chamfer {edges: [[x, y, z], ...], distance, distance2? | angle?, flip?, name}`
(document: `{"type": "chamfer", edges, distance, distance2?, angle?, flip?}`).

- kind 0 → `distance` = the distance parameter's name; kind 2 → also `distance2` = the second
  distance; kind 1 → `distance` and `angle` = the angle parameter. Another kind, or a boolean
  5 or 6 that is not true: `feature-error`.
- Each edge is located by *Edges*, rule 0, else by the face the chamfer left (rule 1). That
  face also says how the cut lies: for each of the two faces beside it, how far the cut reaches
  along the face and at what angle it stands to it. It is looked for on the body **just after
  the chamfer's own step** (`brep::read_around`), which has every such face whole, and only
  then on the final body, where later features may have removed it or cut its neighbours back.
  The measured values must be what the parameters give (within 1e-6 relative; the angle within
  1e-6 rad), with one of the faces as the first: else loss `edge-kind` for that edge ("the cut
  in the file's body ... is not what its parameters give"; SolidCraft then builds another cut
  than the file has, `screw.ipt`: volume -0.02 %).
- **Which face is the first.** Kind 0 needs none. With kinds 1 and 2: the face that fits as
  the first in the measured cut; when both fit (equal distances, 45°) no face needs to be the
  first. When the cut cannot be measured (the face it left has a name of another kind, or the
  two faces beside it are not worked out) and rule 0 gave the edge: with kind 0 (or two equal
  distances) the edge is cut with the distance; otherwise the first face is the one the feature
  names (property 1, FORMAT.md "Chamfer"), looked up by its face id on the body before the
  step among the two faces of the edge, which is found there by its middle point. Not one of the two (another
  edge of a chain): loss `edge-kind` ("which of its two faces has the first distance cannot be
  told (...)").
- **Which face SolidCraft takes** (`solid.chamfer` of 0.45.0 has no way to name it): the one
  whose outward normal has the larger z **at the middle of SolidCraft's own edge**; `flip:
  true` takes the other. `distance` runs along the first face and `angle` is measured from it.
  Found by experiment (WORKING-NOTES.md, "SolidCraft's chamfer"): the comparison has no
  tolerance (a difference of 2e-10 decides), the pick point on the edge does not matter, and
  when the two z are equal `flip` changes nothing: the first face is then one SolidCraft's
  kernel chooses, which cannot be told from outside. So the importer must know which face
  looks upwards more at a place it does not know, and carries an edge over in two cases:
  1. *The answer is the same all along the edge.* The difference of the two z is taken at
     the ends, the middle and the quarter points of both edges of the cut (or of the edge
     itself); it must keep its sign with as much to spare as it varies between those places,
     and at least 1e-6. Two flat faces that are not equally steep, a flat face and a cylinder
     or cone about Z, a steep enough face across a tilted cylinder.
  2. *The place is known:* a whole circle between a flat face and a circular cylinder, where
     the cylinder is one SolidCraft builds with a known seam. A closed edge starts at the
     seam, so its middle lies across the axis from it.
     - A sketch circle that an extrude swept (same axis, centre and radius; the sketch
       written on an origin plane, a free plane or a face): the seam is where the circle
       starts, on the sketch's x direction from its centre. The cylinder's normal at the
       opposite point is compared with the flat face's; a difference below 1e-6 (the sketch's
       x is level and the flat face upright, as on the origin planes XZ and YZ) is no
       answer.
     - The wall of a `solid.hole` drilled level (direction with z = 0) that is plain or
       counterbored and has no drill point, at a flat face across its axis: the seam lies in
       the upper half (z of the direction from the axis +0.575, or +0.941 for the bore below
       a counterbore, whatever the direction and however the hole is given), so at the middle
       the wall looks upwards and the upright face does not: the wall is taken first. Holes
       with a drill point or a countersink have their seams elsewhere (z = ±1 by direction)
       and are left out, as are holes that are not level.
     Several cylinders that fit must agree.
  Else loss `edge-kind` ("which of its two faces SolidCraft takes first cannot be told (both
  look upwards alike | which of them looks upwards more changes along the edge, and where
  SolidCraft compares them is not known)"). Left out with that: two upright flat faces; a
  round edge on an origin plane's extruded circle or on a revolved, swept, mirrored or
  patterned cylinder lying level; an edge in pieces. Edges that need a flip go into a second
  command `name_2`.
- SolidCraft refuses a chamfer whose point is not on an edge ("no edge at ...": loss
  `feature-refused`); that happens when the body before it is not the stored one although no
  feature was reported lost.

**Hole** → `solid.hole {sketch, points, single?, direction? | position, direction, diameter,
depth? | to?, type, tip_angle?, cb_diameter?, cb_depth?, cs_diameter?, cs_angle?, name}`
(document: `{"type": "hole", position, direction, diameter, depth? | to?, "hole": {type,
tip_angle?, cb_diameter?, cb_depth?, cs_diameter?, cs_angle?}, "points"?: {ids, sketch,
single?}}`). SolidCraft's hole has the meanings of Inventor's (checked on 0.44.1 on a box,
volumes against the formulas): `depth` is the length of the full-diameter cylinder from the
start, a counterbore lies inside it, the cone of the drill point (`tip_angle`, the full angle)
beyond it; a countersink has `cs_diameter` at the start and the full angle `cs_angle`; without
`depth` the hole goes through all. A cut stands in its place in one case only (*Where a hole
starts*, below); a revolved cut never.

- `diameter` = the diameter parameter's name, for a tapped hole too (it is the diameter of the
  body's hole, FORMAT.md "Thread").
- kind 0 → `type: "simple"`, or `"drilled"` with `tip_angle` = the drill point parameter when
  the hole is blind and that angle is above 0 and below 180°; kind 2 → `"counterbore"` with
  `cb_diameter`, `cb_depth`; kind 1 → `"countersink"` with `cs_diameter`, `cs_angle` (both also
  get `tip_angle` under the same condition). Kind 3 (spotface): `feature-error`.
- extent 5 → no `depth`; extent 1 → `depth` = the depth parameter's name; extent 7 with a plane
  across the axis in front of the start → `to: [x, y, z]`, the point where the axis of the
  first centre meets that plane (SolidCraft ends every hole of the feature in the plane
  through that point across the axis), plus loss `hole-extent` (degraded: the plane is not
  referred to, only a point of it). Extent 7 with a face in place of the plane, a plane that
  does not lie across the axis, any other extent: `feature-error`.
- The direction is the normal of the hole's plane (of the centres' sketch as the file stores
  it, or of the hole's own frame), reversed unless *flip* is set.
- **Centres are sketch points** → the sketch is converted first (its centre points are made
  as `sketch.point` with the id `q<node number>` when no curve gives them an id) and the hole
  refers to them, so it follows the sketch:
  - one centre → `sketch, points: [id], single: true, direction`. SolidCraft then drills along
    the given direction.
  - several centres and the whole box of the body so far lies in front of the plane (seen along
    the direction) → one `solid.hole` with `sketch, points: [ids]` and no direction: SolidCraft
    drills each point into the material beside the sketch plane, which is that side.
  - several centres and the body's box reaches behind the plane → one `solid.hole` per centre,
    each `single` with the direction, named `name`, `name_2`, ... (a mirror of the feature
    mirrors all of them). Without `single` SolidCraft chooses the side itself (against the
    sketch normal when there is material on both sides; checked on 0.44.1), which need not be
    the stored one.
- **No sketch** (a placement by distances from edges, concentric, or on a point) →
  `position` = the origin of the hole's frame and `direction`, plus loss `hole-placement`
  (degraded): the hole is fixed where it was and no longer follows the edges. SolidCraft wants
  that point on a face of the body and refuses the hole otherwise (`feature-refused`).
- A tapped hole → loss `hole-thread` (degraded) naming the designation. The hole is not given
  as `thread`: SolidCraft takes a drill from the thread's minor diameter upwards and refuses
  Inventor's rounded value just below it (M4x0.7: 3.242 against 3.2422). The thread is
  cosmetic on both sides, so the body is the same.
- **Where a hole starts.** Inventor drills from the plane of the centres (FORMAT.md "Hole");
  SolidCraft's hole starts where its axis enters the body, measures its depths from there
  and leaves what other faces bound beside the axis above that place
  (docs/WORKING-NOTES.md). The two are the same hole unless a centre lies in the air above
  the body. For a hole at sketch points the importer asks the bodies the file had just
  before the hole (the history kept with the stored solid) what lies at each centre just
  behind the plane (`drill::Bodies::start`): the faces the axis passes through, each a way
  into the material or out of it, on flat faces and on round cylinders and cones.
  - On a face of the body, inside the body, in the hollow of an earlier hole (the axis never
    enters material: SolidCraft then starts in the plane too), or not told → `solid.hole` as
    above.
  - In the air, the axis entering the body further on, a hole through all or to a plane, and
    nothing beside → `solid.hole`: the same body. *Beside* is: an edge of the body, or the
    inside of a round-cylinder face at its point nearest to the axis, within the hole's
    cylinder between the plane and where the axis enters; or the axis enters by a round face
    that does not lie across it there (within a thousandth of a radian). A flat face tilted
    against the axis is none: SolidCraft drills it whole.
  - In the air otherwise (a depth, or something beside): SolidCraft's hole would be another
    one.
    - A plain hole (no counterbore, countersink or drill point), through all or by its
      depth, whose sketch holds no curve that bounds a region → a cut, the same body: for
      each centre a circle `c<n>` about the centre's point with a diameter dimension = the
      diameter parameter is added to the hole's sketch, then `solid.extrude {sketch,
      profiles: [the centres], operation: "cut", direction, through_all | distance: the
      depth parameter, name}`. It keeps the hole's name (mirrors and patterns name it), its
      diameter and depth stay parameters and it follows its sketch points. Loss
      `hole-as-cut` (degraded): not a hole feature. Not done when a circle would touch
      another of them or one drawn for an earlier hole of that sketch (the regions would
      not be the holes), nor in a sketch with profile curves (a circle would divide the
      regions an earlier feature picked).
    - Any other hole stays `solid.hole` with loss `hole-start` (degraded): its depths count
      from the face it enters and what stands beside it stays, so the body is not the
      file's. The comparison with the stored solid then gives the exact body in the plugin.
  - Not told, and so left as it was: an earlier feature is lost (the body is not the
    file's); the history has no step of the hole or a body before it cannot be read; the
    axis passes through an edge, runs in a face, or passes the box of a face that is neither
    flat nor on a round cylinder or cone (sphere, torus, spline, elliptical cone); the faces
    it passes do not come as in, out, in, out. A hole with a placement is not asked
    (SolidCraft takes its point only on a face).
  - Open: a centre inside the material with SolidCraft's through hole, which drills the
    whole body there, both ways (FORMAT.md "Hole", open); a round face the axis enters
    beside its top line when the centre is on it; material beside the axis that only a
    sphere, torus, cone or spline face bounds.
- Not carried over (`feature-error`): no body yet; the body's box lies wholly behind the start
  ("it runs away from the body"); a hole by a depth or to a plane whose start plane lies off
  the body's box and that cannot be the cut above; an extended start (property 27);
  properties 22, 23 or 26 set.

**Shell** (FORMAT.md "Shell") → `solid.shell {faces: [[x, y, z], ...], thickness, direction?,
name}` (document: `{"type": "shell", faces, thickness, direction?}`). SolidCraft's shell
means what Inventor's does (checked on 0.44.1 on a box and a cylinder, volumes against the
formulas): the default (`inside`) keeps the outer faces and leaves a wall behind them;
`outside` puts the wall on the outside and the body grows by it; the picked faces are
removed and their planes stay where they are; with no faces the body stays closed around a
hollow.

- `thickness` = the thickness parameter's name. Side 0 → no `direction`; side 1 →
  `direction: "outside"`.
- `faces`: one point for each face id of each face item of the collection, picked as
  *Faces* says on the body the file had just before the shell. An empty collection →
  `faces: []`.
- Not carried over (`feature-error`, no command; a shell that is open at fewer faces, or has
  another wall, would be another body):
  - any set of faces with a thickness of their own (SolidCraft's shell has one thickness);
  - a side other than 0 or 1; no thickness parameter, or one that is not above 0;
  - no body yet;
  - a face that cannot be picked: an earlier feature was lost (the body is not the file's,
    so a point taken from the file's body could pick any face); the body before the shell
    cannot be read from the stored solid's history (a release before 2014, a face the
    reader stops at); a face id that is on no face or on several faces of that body; a
    face item without ids; a face on which no point is found.
- Properties 6, 7 and 8 are not understood (FORMAT.md) and not used; 7 has two values that
  both occur in parts that rebuild equal to their stored solid.
- SolidCraft refuses some shells Inventor made ("the walls would meet along a line", "the
  wall reaches half the width between two opposite faces of a boss", "SMLib failed"):
  loss `feature-refused`. On one part it builds a body that is hollowed only in part
  without any error (`22-1x Part Bins.ipt`: a 2 mm wall on a body with a 2 mm foot); the
  comparison with the stored solid shows it.
- After an `outside` shell the running box of the body grows by the thickness on every
  side. The points on the removed faces are kept: a later sketch gets no face pick on a
  cap that is gone (*Sketches*).

**Sweep** (FORMAT.md "Sweep") → `solid.sweep {sketch, profiles, exact_regions, path_sketch,
path: [curve ids], name, operation}` (document: `{"type": "sweep", sketch, profiles,
path_sketch, path, operation}`, the sketches by their feature ids). What SolidCraft's sweep
does, checked on 0.44.1 with a circle of radius 3 on the path of `S3.ipt`:

- it sweeps the **whole path** whatever the order of the curves and wherever along the path
  the profile stands (path `a2, l3, a3` with the profile in the middle of `l3`: 3311.60 mm³
  = area × length of the path, in either order);
- by default the profile stays square to the path and turns with it; a path with corners is
  mitred; a closed path gives a ring;
- a profile that stands beside the path is carried at its offset from it (parts with such
  sweeps rebuild equal: `KickPlate-B.ipt`, `Detachable Piece3.ipt`).

The rule:

- `sketch`, `profiles`: the profile, as for an extrude (*Profiles*); `operation` from
  property 2.
- `path_sketch`: the sketch of the path bound; `path`: the ids the SolidCraft sketch gave
  the curves of the path's loop, in the loop's order. Both sketches are converted first.
- The profile's place is where the path goes through the plane of the profile's sketch:
  the place inside the profile's outline, else the one nearest to it; when an open path
  stops short of the plane, the end of the path nearer to it.
- Not carried over (`feature-error`, no command):
  - operation 5: "it makes a surface" (18 sweeps of the corpus);
  - a guide rail (property 11, or kind 1 at 8; 5 solid sweeps, `Hairdryer.ipt`), or
    another kind at 8;
  - a taper other than 0, a value other than 0 at 10 (neither occurs);
  - the path is not one loop in one 2D sketch, or is drawn in the profile's sketch
    (neither occurs);
  - a path curve the SolidCraft sketch does not have: a curve of a type that is not
    carried over (10 sweeps: `317b7346`, `f9372fd4`, `4507d460`), a projected curve or arc
    that was left out;
  - a piece of the path that is only part of its curve, or a curve used twice (SolidCraft
    takes whole curves; neither occurs in the corpus);
  - **the path leaves the plane of the profile at a slant** (more than 0.06° off the right
    angle at the profile's place; 12 sweeps): SolidCraft builds another body than Inventor
    there (`Chip block.ipt`: area +0.02 %, the far end 0.28 mm lower). On a **straight**
    path (lines in one line) nothing can turn, the sweep is a slanted extrusion, and it is
    carried over (`bpSupArc.ipt`: 3.7°, the part rebuilds equal);
  - value 1 at 9 (the profile is presumably not turned with the path) on a path that is
    not straight. On a straight path it makes no difference and the sweep is carried over
    without it (`StairHandrail-L.ipt`); SolidCraft has `orientation: "parallel"` for the
    day a part shows what the value means on a bent path;
  - a closed path that does not go through the profile's plane.
- Thin evidence: the path that stops short of the plane rests on one part
  (`groundingPerimeter.ipt`, rebuilds equal); a profile beside the path on six distinct
  parts (`KicPlate-A`, `KickPlate-B`, `KickPlate-Pillar`, `Detachable Piece3` equal;
  `Engine Sleve Rear`, `Engine Sleve Side` within tolerance).
- SolidCraft refuses some sweeps (`feature-refused`): "SMLib sweep: SMLib failed (status
  1001)" where the profile stands at a corner of the path with one leg of the corner in
  its plane (`Frame TP-150.ipt`, `Frame TP-151.ipt`, `SCR004 Platform.ipt`), and a few
  joins and cuts whose result its check refuses.
- The box of what a sweep made, for later features: the box of the path and the profile,
  widened by the largest distance of a point of the profile's outline from its place. It is
  an upper bound, not the body.
- Not rebuilt as Inventor has it, although the sweep is right (found on the sweep parts,
  open):
  - a join that touches nothing leaves one body with two pieces; the stored solid's STEP
    has two bodies, so the check says "bodies 1, stored solid has 2" with equal volume and
    area (`Handrail-A.ipt`, `Sbend.ipt`, `StairHandrail-R.ipt`, `Wall Handrail.ipt`).

**Loft** (FORMAT.md "Loft"). Recognised by its properties (0 `312f9e50`, 1 an
operation) → `solid.loft {sections: [{sketch, profiles: [{point}]}], name, operation}`
(document: `{"type": "loft", "sections": [{sketch, profiles: {"type": "points", points}}],
operation}`, the sketches by their feature ids), the sections in the file's order. A section
is given as a profile is given to an extrude: one point inside each region of its sketch that
belongs to it (the regions of one section become one outline; a region inside it that is
not picked is a hole). New body, join, cut and intersect, the body names and `targets` are
handled as for a sweep (`targets: ["*"]` in the script when a section's sketch lies on a face).

Carried over is the loft that SolidCraft's command can be told in full: **every section the
profile of a 2D sketch with one outline, every condition free, nothing else set**. All
other lofts are lost (`feature-error`), and the message names every setting that stands in
the way:

- operation 5: "it makes a surface" (128 lofts of the corpus);
- a section taken from the model, a face or edges of the body or curves of a 3D sketch
  (SolidCraft's sections are sketch profiles; drawing the face's outline in a sketch of the
  importer's own is not done), and a section that is a point (`solid.loft` has an apex,
  `{sketch, point}`; which sketch point the file means is not decoded);
- a condition other than free on a section (SolidCraft's `solid.loft` has no end
  conditions). Condition 1 with the weight 0 was tried as free on the two parts where it is
  all that stands in the way and whose sketches are carried over: `Fishing Rod.ipt`
  `Loft1` then differs from the file's body after its step by 0.008 mm in the bounding box,
  `Economy Seat.ipt` `Loft1` by 0.0105 % in volume. Not equal, so it stays lost;
- guide rails, a centre line, an area loft (SolidCraft has `rails`, one or two, drawn in
  sketches; not tried: 9 such lofts in 4 parts of the corpus), points mapped by hand, a closed loop;
- **a straight piece that faces a round one.** Between two sections SolidCraft builds a
  ruled surface as Inventor does, but joins the points of two paired pieces by the curves'
  own parameters, and an arc's parameter does not run evenly along it; Inventor joins them
  by the length along each piece. The two are the same surface for two lines and for two
  arcs of one angle, and differ for a line and an arc (`Wednsday02-09-2026.ipt`, a square
  to a circle: SolidCraft 34258.52 mm³, the stored solid 34299.94, FORMAT.md "Loft"). So
  each pair of neighbouring sections is compared: with as many pieces in both outlines
  (pieces of one circle counted as one) there must be a way to pair them in order, from any
  start and in either direction, in which a line faces a line and an arc an arc; with
  different numbers of pieces neither outline may have a round piece. Else the loft is lost
  and the message says between which sections. Two arcs of different angles are let
  through: the difference is small, and the check decides (`Top Clip.ipt`, arcs of 77° and
  60°: equal within the stored solid's tolerance).
- two sections in one sketch, a section with more than one outline, sections with different
  numbers of holes, a region too thin to tell whether it belongs to a section.

What SolidCraft does with what it is given (WORKING-NOTES "solid.loft"): it refuses two
rectangles in planes at a right angle ("SMLib loft: SMLib failed (status 1001)",
`holder1.ipt`), and joins whose result its check refuses (`Switch Mold_RG.ipt`
`Loft3`, `Loft4`: "Face has partially Coincident Edges"); both are `feature-refused`.
The box of what a loft made, for later features, is the box of its sections' outlines
(a loft through three or more sections can bulge out of it).

Open after it: fillets on the edges a loft made are not located (`Top Clip.ipt`
`Fillet1`, `Banjo Burner.ipt` `Fillet2`: the lofts equal the file's bodies after their
steps, the parts differ by the fillets); profiles with splines and ellipses
(`f9372fd4`, `4507d460`) keep 23 parts of the corpus from their lofts.

**Split** (FORMAT.md "Split"). Recognised by its properties (0 `b8e19019`,
3 `b8e19017`, 6 `402a8f9f`, 7 `d5daaa83`). What is carried over is **a split that trims a
solid at a work plane or an origin plane** (kind 1, tool 2): SolidCraft has no command that
trims, so it becomes two steps of the model, one command each (and one feature each in the
document):

- `solid.split_body {body, plane: {origin, normal}, body_name: "NAME (removed)", name: NAME}`
  (document: `{"type": "split", "body", "body_names": ["NAME (removed)"], "plane": {"type":
  "custom", "plane": {origin, x_dir, y_dir}}}`, x_dir × y_dir = the normal). `origin` is the
  origin of the plane node (property 5) in mm. SolidCraft leaves the body's name with the
  piece on the side the normal points to, so **the normal points to the side that stays**:
  n = `dir_u` × `dir_v` of the plane node for side 1 (property 6), −n for side 0.
- `solid.remove {bodies: ["NAME (removed)"], name: "NAME_2"}` (document: `{"type": "remove",
  "bodies": [...]}`): the piece that was cut off. It is a step built from the split
  (`Step::needs`): whoever leaves the split out leaves it out too (the script route's
  `refused` takes the `solid.remove` commands that follow a refused `solid.split_body`, the
  plugin's loop goes by `needs`), and `feature-departs` and the reports count it to the
  feature (`NAME_2`).
- **The body** is property 7. `solid.split_body` has no default body, so the body needs the
  name SolidCraft has it under. In a part of several bodies that is the name of *Several
  bodies* above. In a part whose features name one body the body gets a name only when a
  split that is carried over works on it: the step that makes it (the one extrude, revolve
  or sweep of the feature with operation new; the first one of the part when the feature's
  list of bodies cannot be read and one body is split in all) gets `body_name` (document
  `"body_names"`) with the label of the body node, else `Solid1`; a body brought in whole
  is known under the name of the feature that brought it in (the script's
  `file.insert_step` names the body after the product of the STEP file, which the importer
  writes as the feature's name; the document's import feature gets `"body_names": [feature
  name]`, without it the body would be `Body1`). A body is known by its name only when
  it was made in one piece (as in *Several bodies*).
- **A split that cut nothing off** is not written. SolidCraft refuses a split whose plane
  misses the body ("the tool does not split the body"), and a refused feature counts as
  lost. So the part is converted, the history kept with the stored solid is asked what each
  carried split did (`brep::effects_on_solids_in`, as for a lost feature), and when it
  proves for one that it left every solid as it was (`SolidEffect::unchanged`: no step, no
  part solid changed, faces divided only), the part is converted again with those splits
  lost by name: `feature-error`, "feature NAME is not
  carried over: it trims a solid, and in the file its tool cut nothing off the solid; it did
  not change the solid: ...", named under `features-left-out` and no reason for the exact
  body (*A lost feature that left the solid as it was*). The end trims of frame members
  that end square are of this kind. Without that proof (changed, not known, no stored
  solid) the split is written.
- Not carried over, each a lost feature by name (`feature-error`, dropped, counts as lost),
  "feature NAME is not carried over: ...":
  - tool 1: "it trims a solid along curves of a sketch; only a split at a plane is carried
    over" (the side it removes is not worked out);
  - tool 3: "it trims a solid at a surface body, and surfaces are not carried over";
  - kind 3 (any tool): "it divides a solid into two bodies; that is not carried over yet"
    (`solid.split_body` alone would do it for a plane: the first body of list 9 is the
    piece that keeps the name. Not done: every corpus part with such a split is NO
    REFERENCE, so nothing could be compared, and 18 of the 19 are of a release from 2019
    on, where the lists `0e6870ae` are not decoded);
  - "the body it works on has no name here that SolidCraft knows it by: ..." (made in
    several pieces, by a feature that is not carried over, or joined from several bodies);
  - "the plane it splits at could not be read", "the side it removes could not be read",
    "the body it works on could not be read".
- Kind 2 (divides faces) changes no solid and is `feature-kind`.
- SolidCraft refuses the split (`SMLib boolean: ...`, seen on 2 parts) →
  `feature-refused` (dropped), both commands left out.

Of the 634 Splits of the corpus 186 are carried over; 164 divide faces, 115 cut nothing off,
76 have no body (the loft or import that makes it is lost), 39 trim at a surface body, 29
divide a solid into two bodies, 15 trim along sketch curves, 10 work on a body without a name.

**Patterns** (FORMAT.md "Patterns"). Both writers emit the same pattern.

- Rectangular → `solid.pattern.rectangular {features: [names], dir1, count1, spacing1, dir2?,
  count2?, spacing2?, name}`; in the document `{"type": "pattern", "features": [ids],
  "pattern": {"type": "rectangular", "dir1", "count1", "spacing1", ...}}`. `dir` is the unit
  vector of the direction node (turned round when an edge direction is `reversed`). `spacing`
  is the spacing parameter; when the file gives the whole length of the row instead, the
  expression `length / (count - 1)`.
- Circular → `solid.pattern.circular {features, axis: {origin, dir}, count, angle?,
  reversed?, name}`; in the document `"pattern": {"type": "circular", "origin", "axis",
  "count", "angle", "reversed"?}`. SolidCraft shares a full turn out evenly and gives a
  smaller angle a copy at both ends (checked on 0.44.1), which is what the file means by a
  whole angle, so the angle parameter is passed as it is. When the file's angle is the step
  between copies: no `angle` (a full turn) when step × count is a full turn, else the
  expression `step * (count - 1)`; more than a full turn is an error. A negative angle turns
  the other way in both programs. The turn is right-handed about the axis in both;
  `reversed: true` when the file's flag is set (not for a full turn).
- `count` is the name of the parameter the count is tied to (`17b3e814`) when that parameter
  is a plain number; else the number itself, and when a parameter was tied to it the loss
  `pattern-count` (degraded).
- **Copies the pattern leaves out** (the list `8d6ef0be`, FORMAT.md "Patterns"; 28 patterns
  of the corpus, 7 file names). SolidCraft's patterns make every copy and have no way to
  leave one out (`solid.pattern.rectangular`, `.circular` 0.45.0), so the pattern is written
  whole and the body has the copies the part leaves out: loss item `pattern-skipped`
  (degraded), with how many and where. It explains a rebuild that differs (no
  `feature-departs` beside it). Not done: writing the copies that are kept as several
  patterns (along one direction every kept place k is the second copy of a pattern of two
  with the spacing (k − 1) × step; that gives up the count as a parameter).
- The repeated features are named by what they became. Not carried over, each with loss
  `feature-error` naming the reason, and counting as a lost feature for everything after it:
  a pattern with an empty list (a pattern of the whole solid), one that repeats a lost
  feature or a hole, or only entries that make no geometry (see *Mirror*), a direction of another
  kind, any of the flags that are not understood set, a spacing or count that is not
  positive, a spacing or angle whose parameter is missing or of another unit.
- Suppressed copies have not been found in the bytes; a pattern with some would differ from
  the stored solid, which the check shows.
- The body's extent used for later features grows by the boxes of the repeated extrudes and
  revolves at the far copies.

**Mirror** → `solid.mirror {features: [names], plane, name}`; plane is `"XY"`, `"XZ"`, `"YZ"` when
it is an origin plane, else `{origin, normal}`. A mirrored feature that was not carried over:
loss `mirror-source`.

*The copy of the step that makes the body* (FORMAT.md "The history behind the model": a mirror
or pattern of the feature that made the body leaves one body). In the file the copy of the
step that made a body is a piece of the same body, joined where it touches. SolidCraft replays
a `new` step as a new body for each copy (`solid.mirror` has `combine` for mirrored bodies only,
and `touching` for the copies of joins only). So when a mirror or a pattern names the first
step of the script that makes a body, that step is `new`, and every step since that added
material is a join (no other `new` step, no body brought in, no split: one body is all there
is), the step is written as `join` (document: `"operation": "join"`). A join while no body
exists makes the body, with its `body_name` when it has one, and its copies join it; `touching`
stays `separate`, so a copy that does not touch stays a piece of its own, as in the file.
Nothing is lost, and a join copied along keeps its `targets` (*Several bodies*). Not done: the
copy of a `new` step while other bodies exist (the copy could join them too; `combine` after the
mirror would need the names of both pieces): it stays a body of its own, which the check shows.
SolidCraft can refuse a pattern whose copies now join the body (`feature-refused`, "no radial
sector of the edge takes the new edge use": `2-2-2 Habonim Man BW-BW-BW.ipt`
`Circular Pattern2`).

*A source that makes no geometry* (owner's decision, 2026-11-21). A source of a mirror or a
pattern that is an entry the converter sets aside as leaving the body as it is (suppressed,
below the end-of-part marker, a cosmetic thread, a tagging feature, a second feature on a body
brought in already, an add-in's folder: loss `suppressed` or `feature-aside`) or a work
feature (work plane, axis, point, UCS) leaves nothing to repeat. The mirror or pattern is
built from its other sources, and the loss that names the source is `degraded`
(`mirror-source`, `pattern-source`: "... which is not carried over and leaves the body as it
is (why); there is nothing of it to mirror"), so it is no lost feature for the plugin's rule.
A source that is a lost feature stays `dropped` (`mirror-source`) or makes the whole pattern
lost (`feature-error`); so does a mirror or pattern with no other source.

**Anything else**: loss `feature-kind` (dropped).

### Sheet metal

A sheet-metal feature (the classes Face, Plate, Flange and Contour Flange: FORMAT.md "Sheet
metal: the Plate") is a feature of a kind not carried over (`feature-kind` or `feature-error`,
dropped), as is every other kind this crate does not read. The part as `import` gives it is that
history, with the Plate lost.

A part with a Plate is converted a second time with the first Plate as a *living flat base*
(`Part::living_sheet`), and `check()` gives that conversion only when its history measures
Exact or WithinTolerance against the stored solid. A design that only comes closer to the solid
and still differs is not given. Without a confirmed living base (no stored solid, check skipped
or failed, the budget used up, whatever `content` the user chose) the part is the first
conversion. A consumer that does not run `check()` gets it too.

The living conversion:

- Only a Plate that stands alone is taken (not one under a Face or a flange), and only the
  first: a second Plate, a Face, a Flange or a Contour Flange is a lost feature, named, with why.
  The flat pattern and the A-side definition are entries without folded geometry (`feature-aside`).
- The base is a `sheet_base` from the Plate's sketch (`sheet.flange` of the base type; the
  regions of the sketch by a point in each, the curves must close into loops one by one), with a
  sheet rule of the style's `Thickness` and `BendRadius` (any case; also `sheet_thickness`,
  `bend_radius`), in the design's `sheet` section, not the timeline.
- The stored solid must be one body, one flat sheet of that thickness with a face on the sketch
  plane; the side of the material is derived from where the solid lies across the plane.
- The features after it are converted on the body the file has after the Plate.
- Losses: `sheet-base` (degraded) and `sheet-k-factor` (degraded): the file's unfold factor is
  not read; the design document needs one, and it is 0.44, what SolidCraft 0.54.1 gives a rule
  made without one.

The extra design costs a round of the check's budget (fuel and time, the time estimated by what
the check has taken so far); none is started that would pass `Budget::PLUGIN.ms`.

Public samples (six of the 16 files of Autodesk's sheet-metal punch tool; each has a single
Plate, `Plate1`):
the living base is given for the three `bridge_*`/`round emboss2` pairs, Inch and Metric.
Not decoded, each a follow-up that needs a public part: Bend and Corner (their class is not
known), Face (no sample has one), Flange and Contour Flange, a second Plate, Convert to Sheet
Metal, a stored body recognised as sheet metal, the unfold factor. Nothing is checked against a
flat pattern.

## Edges

SolidCraft picks an edge by a point on it. An edge item's u32 values are `index` values of edge
ids; each edge id has a key into the name table (FORMAT.md section 5). A fillet or chamfer
removes the edges it works on, so the final body does not have them; these rules find a point,
tried in this order:

**0. By the edge itself, before the feature** (fillets and chamfers). The history kept with the
stored solid has the body as it was just before the feature's step, and in it the edges that
carry the feature's edge ids (FORMAT.md "Edges that a feature refers to";
`brep::read_given_edges`). Used only when no earlier feature was lost: the point lies on an edge
of the file's body, and SolidCraft takes the nearest edge of the body it has built.

- The feature's step is the oldest one in which a face gets a blend name with the feature's
  `index` as its only maker; the model is put back to what it was before that step.
- For every id of the edge item: each edge whose attribute has that id and the id's key gives
  the point half-way along it. An id that stands on several edges (the named edge had been cut
  into pieces) gives a point for each. The points are taken as the records have them, so no
  `transform` record of the stream may be other than the identity.
- An edge that the feature's step neither removed nor changed was not worked on in the file:
  it is not picked, loss `edge-name` ("the file's own body still has the edge after the
  feature").
- No answer (the stream has no history of this form, no step of the feature, a transform, no
  edge with the id, an edge whose curve cannot be read): rules 1, 1b and 2 are tried,
  and when they fail too the loss gives their reason and this rule's ("...; and no edge of the
  file's body before the feature stands for its edge id", "...; and the body before the feature
  cannot be read back from the file (...)").
- Edge items without ids have no attribute and are not located by this rule (*Fillet*).
- Checked on the corpus statistics in FORMAT.md (39583 of 39611 such edges are removed by the
  feature's step).

**1. By the face it left** (fillets and chamfers). The stored solid names the
face that a fillet or chamfer left in place of an edge: (feature index, edge key), one maker
only (FORMAT.md "Names on faces"). The edge ran where the two faces beside that face meet.
Used only when the stored solid can be read and no earlier feature was lost (then the body
the feature works on is the one the file had, and the point lies on an edge of it).

- *Fillet.* The named face must be a cylinder, torus or sphere with the fillet's radius, or a
  spline surface. For an edge e₁ of that face with the face F₁ on its other side: a ball of
  the radius lying against F₁ at the middle of e₁ (on either side of F₁) has its centre c on
  the axis of the cylinder (the centre line of the torus' tube, the centre of the sphere).
  For another edge e₂ with face F₂: the point of F₂'s surface nearest to c must be one radius
  away, on the same side, and on e₂. Then F₁ and F₂ are the faces that were rounded, and the
  point is where their two surfaces meet, searched from where the tangents at the two points
  of contact cross (exact for two planes) by shortest steps onto both surfaces; it must stay
  in the plane of c and the two points of contact. Lengths agree within 1e-6 (relative, at
  least 1e-6 mm); where e₁ or e₂ is a spline, three times its tolerance + 0.001 mm more.
- *Chamfer.* The named face must be a plane or a cone. For two edges e₁, e₂ of it with the
  faces F₁, F₂ on their other sides: F₁ and F₂ are the faces that were cut when, for each of
  e₁ and e₂, four points of the edge (start, a quarter, half and three quarters along) are
  equally far from where the surfaces of F₁ and F₂ meet (each point is moved onto both
  surfaces by shortest steps). The point is the one reached from the middle of e₁; the two
  distances and the angles between the cut and each face go to the chamfer rule above.
  Where several pairs of faces fit (a cut that ends on a neighbouring cut), the pair whose
  distances are what the parameters give is taken.
- The surfaces of F₁ and F₂ must be planes, circular cylinders or cones, spheres or ring
  tori; with a spline surface, an elliptical cylinder or cone or a self-cutting torus the edge is
  not located. Neither is it when the two faces are tangent where they meet (`Pillow Ball
  Bushing.ipt`: a round between a cylinder and a ball of the same radius).
- No such face (a later feature removed it, the feature's result was only kept as copies, or
  the name is of a kind not read), or no two faces fit: a fillet goes on with rule 1b, then
  rule 2; a chamfer loses the edge (`edge-name`).

**1b. By the two faces it names** (fillets). Rule 1 needs the two rounded faces beside the
round. A round as wide as a face takes that face away, and the round then lies between other
faces. The name of the edge still says which two faces met there: an entry `bf32e0a6` with
the keys of two face names (FORMAT.md section 5). Used under the same conditions as rule 1.

- The surface of a named face is taken from, in this order:
  1. the faces of the final body with that name: same makers (feature and copy number, in
     the same order), entity and kind (`56a95f20`, `0645c2a5`), or the round of that
     feature and edge key (`0bdc96e0`, `8e5d4198` with one key);
  2. for a face of an extrude that was carried over (one maker): the plane of the cap
     (kind 12 the far end, 4 the start, 4108 the far side of a symmetric one; entity 0);
     for kinds 20 and 4116 the plane swept by the sketch line `entity` or the cylinder
     swept by the sketch circle or arc;
  3. for the copy 2 of a mirror that was carried over (makers: mirror, extrude): the
     surface of 2, mirrored.
- The round that the fillet left for the edge key must be a cylinder, a ring torus or a
  sphere of the fillet's radius. For the middle of each of its edges, c is the nearest point
  of where the ball's centre ran (the axis, the centre line of the tube, the centre). The
  nearest points of both surfaces to c must be one radius away (1e-6 relative): the ball
  that made the round lay against both named faces there. The point is where the two
  surfaces meet, searched as in rule 1 from where the two tangents cross, and must stay in
  the plane of c and the two points of contact. Of the places found, the one whose c is
  nearest the mean of all is taken (the middle of the round; its ends may reach past the
  ends of the edge).
- Not located: no round for that key in the final body, a round on a spline surface, a
  named face of a kind not listed (faces of a hole, of a revolve that the final body no
  longer has, of a pattern copy that is gone, entry types not decoded), or the ball does
  not touch both (`Small Burner.ipt` `Fillet1`: the round is not where the two named faces
  meet; not understood. `Front Shock Brace.ipt` `Fillet3`: where an edge between an earlier
  round and a face was shorter than the radius, the round is a sphere and its ball lies
  against other faces). Loss `edge-name` with the reason of this rule and of rule 1.

**2. By name** (fillets, and projected sketch curves). The key's name table entry gives
feature, sketch entity and kind:

- kind 18, entity is a point → that point, half-way along the feature's range
- kind 10 / 2 / 4106, entity is a line → the line's midpoint on the end / start / far-side cap
- kind 10 / 2 / 4106, entity is a circle → the point at 2 radians on the circle on that cap
  (not at 0, see *Projected curves*); an arc → the point half-way along it
- an entry of type `f4360d18` is read like `9bb4281c`
- an entry of type `bf32e0a6` gives no point here: without the round in the final body there
  is nothing to check the two surfaces against (rule 1b)
- unknown feature or entry: loss `edge-name`; unknown kind: loss `edge-kind` (both dropped).
  For a fillet the message gives both reasons, of this rule and of rule 1.

## Faces

SolidCraft picks a face by a point on it (a point off every face is refused: "no face at").
A feature names a face through a face id; the stored solid has the face id's `index` on the
face it stands for (FORMAT.md "Faces that a feature refers to"). So the face is looked up in
the model **as it was just before the feature's step** (`brep::read_before_shell`; the
history kept behind the stored solid), where it still exists, and a point on it is worked
out there (`pick::face_point`):

- Places to start from: on every edge of the face the points a quarter, half and three
  quarters along. From each, straight into the face (across the edge, on the side where
  the face lies: outward normal × loop direction) by 29 lengths, from the size of the
  face (the diagonal of the box around its edge points) down to 1/16384 of it, each
  dropped back onto the face's surface.
- A point counts when the nearest edge of the face is at least 0.6 of the way gone away
  from it, and the same holds at every share of the way looked at (1/65536 to 1/2 by
  halves, then 5/8, 6/8, 7/8): the way never comes near an edge, so it has not left the
  face. Edges are taken as their whole curves (a line or circle beyond the edge's ends
  counts too), which only makes the rule stricter.
- Of the points that count, the one farthest from the edges is taken: the middle of a
  round cap, half-way across a ring or a strip.
- No point: a face on an elliptical cylinder or cone or a self-cutting torus (no nearest-point
  rule), a face without edges, a face too thin or too tangled for the places tried.

The point is on the face the file means only while the body SolidCraft has built is the
body the file had, so a face is picked only when no earlier feature was lost. The trap of
a degraded extent (*Extrude*, the through-all stand-in of extent 4) applies here as it does to edges.

## What SolidCraft refuses

A script stops at the first command SolidCraft refuses. The `autodesk2sc` program (and
`autodesk2sc.rebuild`) then leaves that command out, adds a loss and runs the script again, at most
50 times:

- a `sketch.constraint.*` or `sketch.dimension` (it repeats or conflicts with what the other
  constraints determine): that command alone, loss `constraint-refused`. Once the 50 are
  used up, a refused constraint still does not end the rebuild, one time only: it and every
  later command of its kind in its sketch are left out (the later ones untried, each a loss
  `constraint-refused` that says so), and the script runs on with the geometry as drawn
  (`T_20240.ipt` `Boceto1`: 121 of its 270 symmetries are refused, each "neither entity can
  move" or "conflicts with" the others). A second refusal after that ends it.
- a `sketch.project` of a body edge (`refs: [{edge}]`): the part is converted again
  (`inventor_core::import_avoiding`) with the sketch's name and that point given as refused, at most
  12 times. The converter then does not use that point: for an edge found in the history
  (*Projected curves*, rule 3) the point its name gives is tried if it is another one, else
  the curve is a stand-in ("SolidCraft does not find the edge its id stands on"); an edge
  found by name is looked for by shape, an edge found by shape gives way to the next one, and
  when nothing is left the curve
  is a stand-in (loss `projection`, "SolidCraft does not find the edge its name gives"). What
  was left out of other sketches and of the features before is left out of the new script
  again, command for command, with its loss; what was left out of this sketch is tried again
- the `sketch.create` of a sketch on a face pick (`plane: {face}`; "the selected planar face
  no longer exists", "face point is ambiguous", "the selected face is curved"): the command
  is given the sketch's own frame as its plane instead (`script::free_plane`, without
  `project_edges`) and the sketch is kept, loss `sketch-face` (degraded: "sketch NAME was
  placed on a face; it is now a free plane at the same position: SolidCraft does not take
  the point given for the face (...)"). That is where a design document's sketch lies in
  the same case (*Sketches*), so the two routes build the same body. It is done again in a
  script written anew (after a projection or a fillet asked another way). Only the `autodesk2sc`
  program does this; `autodesk2sc.rebuild` leaves the sketch out
- any other command inside a sketch: the whole sketch from `sketch.create` to `sketch.finish`
  (the ids of what follows count on every command), loss `sketch-refused`; features that need
  the sketch are then refused in turn
- a `solid.*` feature it cannot build: that command alone, loss `feature-refused`
- a feature it builds without an error, leaving a body it cannot measure (`bodies[].error` in
  the measure reply, no volume; `solid.fillet` does that on some parts): the script ran to
  its end, so the feature is looked for by running the script up to one `solid.*` command and
  up to another, halving the range each time; the first feature after which a body has such
  an error is left out like a refused one, loss `feature-refused` ("feature NAME is left out:
  SolidCraft built it without an error, but cannot measure the body it leaves (...)"). Not
  blamed on a feature when the body is already like that before the first one (a body brought
  in whole). Features after such a fillet are refused with errors about the body
  ("SMLib: solidcore: ... a support's analytic surface is not its NURBS form's
  parametrisation"), and they are not to blame: so at the first `solid.*` feature a script is
  refused at, the script up to it is measured too, and when a body is already unmeasurable
  there, the feature that left it so is the one left out. That is done once per part (one
  more run); a body that turns unmeasurable after another refusal is found at the end, with
  the refusals between blamed on the features that met it. Only the `autodesk2sc` program does
  this, and only for a script.

The refusal is the line `error: step N (command): reason` of SolidCraft's output; a kernel check
adds further lines after it, which belong to the reason.

### A fillet SolidCraft refuses, asked for another way

SolidCraft 0.45.0 refuses some fillets as one command that it builds when asked differently.
The `autodesk2sc` program tries that for a refused `solid.fillet` (also one that leaves a body it
cannot measure) when no feature or sketch was left out before it, for at most 8 fillets of a
part:

1. `tangent_chain: false` (`FilletWay::PickedOnly`): exactly the edges the file names. The
   file names every edge the fillet rounded, so the chain adds nothing the file has.
2. one `solid.fillet` for each edge, in the file's order (`FilletWay::EdgeByEdge`; the first
   keeps the name, the others are `NAME edge 2`, ...). Not tried for a fillet with one edge
   or one that a later mirror or pattern names.

A way is **used only when it is proven**: the part is converted with it
(`inventor_core::import_with`), the script or document is cut after the fillet's last command and
rebuilt, and the body is compared (`oracle::verdict`: exact, or within the tolerance of a body
with approximated faces) with the body the file had just after the fillet's own step
(`inventor_core::body_after`: the stored solid's history, written as STEP and measured). It is not
tried further when the file has no single readable body of that moment. The order matters
and other orders build other bodies (`xl320_box.ipt` `Fillet2`: the file's order gives the
file's body, the reverse order 21.7 mm³ less), and one fillet per edge can build another body
than the file's where the rounds meet (`Bed Slider.ipt`, `Servo_Attachment.ipt`,
`bottom_frame_2.ipt`, `bar.ipt`): hence the measurement, never the way alone.

A way that is used is a loss `fillet-way` (degraded): "NAME is built as N fillets, one for each
edge in the file's order: ..." or "NAME rounds exactly the edges the file names ...". Else
the fillet is left out (`feature-refused`). A document gets the same treatment in
`autodesk2sc --emit document`: SolidCraft names the feature a document fails on ("NAME: reason"),
and when that is a fillet the same ways are tried with the document cut after it. The plugin
does the same on the design it stages (*The plugin's loop*, below).

The script file written is the one that ran. A design document is not stopped: SolidCraft
opens it and marks the features it cannot build.

### The plugin's loop (decided 2026-11-21)

The plugin gets the same helps for its design document, through the host's `evaluate`
interface. The code is `inventor_core::selfcheck::check`; the plugin gives it `evaluate` as the
host and `autodesk2sc --as-plugin` gives it `solidcraft-cli` (`selfcheck::Host`: `open` a design,
`look` at it with the timeline rolled to a feature or to the end, measure a `solid` given as
STEP), so the check's plugin column runs the plugin's own code.

1. The stored solid is staged and measured, then the history. One look at a staged design is
   `inspect.measure` (the bodies; a body that cannot be measured has an `error` and no
   volume) and `document.inspect {"bodies": false}` (the `timeline`: `id`, `name`, `error`,
   `warning`, `ms` of each feature). `inspect.measure` alone names no failed feature.
2. While the timeline holds a feature with an `error`, or a body cannot be measured:
   - **An unmeasurable body** is looked for first: once per part before the first failed
     feature, and over all features when none failed. The staged design is rolled
     (`timeline.roll_to {"feature": id}`) to one feature and to another, halving the range;
     the first feature after which a body has an `error` is the one to blame, unless the
     body is already so before the first feature (a body brought in whole).
   - **A fillet** that is the first to fail (or the one to blame), with nothing left out
     before it, is asked another way as above (picked edges only, then one fillet for each
     edge; at most 8 fillets of a part). The part is rewritten in place
     (`Part::with_fillet_asked`, the same steps and loss as `import_with` gives), staged,
     rolled to the fillet's last step and measured; the way is kept only when that body
     equals the body the file had after the fillet's own step (`inventor_core::body_after`,
     staged alone as an import and measured), as in the script route.
   - **Otherwise the failed features are left out**: all that fail at once (the one to blame
     alone when a body was unmeasurable), and with them every step built from one of them
     (`Step::needs`: the sketch of an extrusion, revolution, sweep or hole, the features a
     mirror or pattern repeats). Each is a loss in the script route's words (`feature-refused`:
     "feature NAME is left out: SolidCraft could not build it (REASON)", "... built it
     without an error, but cannot measure the body it leaves (...)"; `sketch-refused` for a
     sketch; "... it is built from OTHER, which SolidCraft could not build" for what goes
     with it), and the feature's entry is marked lost. The design is written again, staged
     and looked at, and the loop goes on with what it shows.
3. The last look is compared with the stored solid and `oracle::given` decides. A
   feature SolidCraft refused counts as lost (`lost_that_count`), so a design with a refused
   feature is not handed out as "equals the stored solid" (a design can measure equal with a
   failed feature in it, `Nacelle.ipt`): the user gets the exact body, and
   the report names the feature and SolidCraft's reason. When the exact body
   is given and a sketch was left out, the exact-body design is written from the design
   without that sketch.

A failed feature left out of a document changes no body (SolidCraft builds what it can
either way), so the look after leaving out confirms the measure and shows what else fails;
it is what finds features that only failed for lack of the one before.

**The budget** (`selfcheck::Budget::PLUGIN`). The plugin has no clock (`clock::now()` is 0 in
an importer) and cannot read its fuel, and SolidCraft stops it at its time limit (the time in
`evaluate` counts) or its fuel limit with no design at all. So the helps run on estimates, and
stop before a limit instead of at it (the limits themselves, and what a part too large for
them gets: "When a part is too large for the plugin" below):

- time: a design that was looked at costs 2 × Σ `timeline[].ms` + 1 ms per KB (SolidCraft's
  own time for the features, doubled for staging and measuring; a STEP body before it is
  measured: 3 ms per KB). The two measures every import needs count too. Nothing more is
  opened once the sum would pass 30 000. The next design is taken to cost what the last one
  did; the design without the failed features what the features that stay took (a feature
  can take long to fail: 42 s for one fillet of `eyebolt_small.ipt`).
- fuel, for the helps alone: 3 000 000 + 70 per byte to stage a design, 330 per byte more to
  write it from the part, 1500 per byte of the final solid's STEP text to read a body out of
  the stored history; at most 500 000 000 (kept when the plugin's fuel limit was raised, so
  that the helps do the same on every part). Measured: staging 60 per
  byte, writing 170 to 290, a body of the history 370 to 1070.
- at most 12 designs opened by the helps.

When the budget ends the helps, the plugin decides with what it has: a fillet that was not
asked another way is left out like any failed feature; the features known to fail are left out
of the design and named as lost even when the design without them is not looked at again
(`looked_at: false`). The report then has the item `check-stopped` (info: "The check of the
rebuilt history did less than it does when it has the time: ..."). The helps never end an
import: every error of the host inside them falls back to the design from before.
`details.helps` of the report (and the same keys in `NAME.plugin.json`) says what was done:
`left_out` (`name`, `why`: refused / unmeasured body / needs, `error`), `fillet_ways`,
`failed_features` (still failing in the design handed out; empty unless a look failed),
`unmeasured_bodies`, `looked_at`, `stopped`, `designs_opened`, `estimated_ms`,
`estimated_fuel`.

Not done by the helps: a part whose stored solid the reader cannot carry over is not staged
at all (history unchecked), so a failed feature in it is neither seen nor named.

### Appearance: the part's colour

Each part's component gets the part's Inventor appearance as its SolidCraft appearance
(`inventor_core::appearance`): `appearances.components["ID"] = {color, name, opacity}`
(WORKING-NOTES), `name` the appearance's name as Inventor shows it, `color` its diffuse colour
(each channel × 255, rounded), `opacity` its alpha. The colour is read from the file, never
taken from the name (FORMAT.md "The part's appearance and material"):

1. The appearance the part's property set names as active, and the style node of that name.
2. No style of that name: the style the app segment refers to, when its library id is the
   one the property set gives (the name is written in another language than the style's);
   the appearance keeps the name the property set gives.
3. No active appearance named (releases up to 2010): the style the app segment refers to.
4. Otherwise the colour is not known: nothing is set and the report says so
   (`appearance-unknown`, info, with the name and the reason: no app segment, a style that
   cannot be read, no definition of that name or library id). No table of names stands in.

Always on, no import option: the colour is a fact of the file like the solid, the form stays
as short as it is, and the appearance is changed or removed in SolidCraft like any other.

- A part alone: `document::write` sets it for the part's one component, so the history, the
  exact body and the sketches-only design all hold it. The report's item `appearance` (info,
  after the first item and the legend) names the appearance, its colour as `#rrggbb`, the
  opacity when it is under 1, and how it was found when not by name.
- An assembly: each part's component the appearance of its part file, and the component of
  a changed solid that of its part; the weld beads and the assembly's own components none.
  One item `appearance` lists the appearances with how many parts have each (the 12 most
  used), one `appearance-unknown` per reason names the parts without.
- An appearance with an image (wood, textured plastics): the colour stored with it is set
  (often white, the image carries the look) and the item names the image as not carried
  over.
- With `status_colors` on, its colours replace the appearances (the option is a view of the
  import's result) and the items say that the appearances are not shown.
- Not looked at, and said in the item: an appearance of a single face or body (stored with
  the solid's faces, FORMAT.md), and one given to a part in an assembly only.
- The command line: a design document (`--emit document`, `--as-plugin`, an assembly) holds
  it; the command script, which the check uses, does not set it. The report's `appearance`
  (name, colour, opacity, image, how found; or `unknown`) says what the file gives in every
  mode, and `autodesk2sc part.ipt --appearance` prints it alone. `appearances` is left out of
  the key of a kept answer (`--cache`): it changes no body.
- The material's physical values (density and more, in the material node) are not taken from
  the app segment; the material's name and density come from the iProperties as before.

### Colours by import result (option `status_colors`)

Owner's decision, 2026-11-25, off by default: the import form's checkbox "Colour by import
result" (`status_colors`, boolean; missing or null = off, anything else is refused). With it
on, each part's component gets an appearance that says how the part came in
(`inventor_core::status_colors`), written as `appearances.components["ID"] = {color, name,
opacity: 1}` (WORKING-NOTES), so every placement of the part shows it, in place of the part's
Inventor appearance ("Appearance: the part's colour"). Okabe-Ito colours, told apart with the common colour
blindnesses; a traffic light from "nothing to do" to "do not trust":

| status | colour | name of the appearance | a part alone (first report item) | a part in an assembly |
|---|---|---|---|---|
| verified | green `#009e73` | Inventor import: history matches | `history-exact`, `history-within-tolerance` | `Kept::History` without `although` |
| unchecked | yellow `#f0e442` | Inventor import: history not checked | any other history (`history-unchecked`, not checked, `exact-body-unavailable`) | never (a history is always checked there) |
| exact solid | orange `#e69f00` | Inventor import: exact solid, no history | exact body, `history-import-only` | a component with an import feature: the part's solid, a changed solid, the weld beads |
| differs | red `#d55e00` | Inventor import: history differs | `history-kept`, `no-solid` that builds a body | `Kept::History` with `although` (kept on request) |

No body (`sketches-only`, `no-solid` without a body), no colour. The legend is the report's
second item (`status-colors`, info): the colours in use first (in an assembly with how many
components have each), then the others. An assembly's own components (sub-assemblies) get
none: their parts carry it. Off, nothing of it is written. The command
line route does not colour (`autodesk2sc` has no such flag yet).

### When a part is too large for the plugin (decided 2026-11-21)

SolidCraft stops a plugin that has used the fuel, the memory or the time its manifest asks
for, and the user then gets no design, only the message. The manifest asks for what
SolidCraft allows without asking the user anything (docs/WORKING-NOTES.md "The plugin's
limits"): fuel 100 000 000 000, memory 128 MiB, 600 s. A part that needs more gets less of
an import instead of none. What is left out, the least needed first (`budget::Level`; each
level leaves out what the one before does):

| Level | Left out | The user gets |
|---|---|---|
| `no proofs` | the proofs of what lost features did to the solid ("What a step did"): each is then "not known", which counts as a change | history when no feature is lost, else the exact body |
| `no helps` | and the helps of the check: one measure of the history as it is written; a feature SolidCraft refuses is still left out and named, without a look at the design without it | as above |
| `exact body unchecked` | and the check: nothing is staged or measured | the exact body with parameters and sketches; with no reference the history unchecked, as for any part |
| `sketches only` | and the stored solid: it is not unpacked, or not read to its end | the parameters and sketches, no body and no features (first report item `sketches-only`, dropped) |

The plugin cannot read its fuel or a clock, so it decides from what it can count
(`budget::plan`, `budget::after_solid`; the same functions in `autodesk2sc --as-plugin`):

1. **Memory, before the solid is unpacked.** The solid segment may unpack to (128 MiB − 8 MiB
   − 2 × file bytes) / 4.3 bytes; a larger one is left packed: `sketches only`. (Measured
   peak per unpacked byte: 2.3 to 3.0 on four parts of 17 to 24 MB, 4.2 on the one of 37 MB,
   `White King Body.ipt`, which needs 171 MiB.) After the STEP text is written: 8 MiB + 2 ×
   file + 1.5 × solid node + 3.2 × STEP text must fit, else `sketches only` (the design with
   the exact body holds the text; it is written into the design's bytes in place,
   `document::exact_body_bytes`, not copied once more).
2. **Fuel that follows the size.** 400 per byte of file and solid node, 100 per byte of the
   solid node for the proofs, 500 000 000 for the helps. The first level whose sum is within
   90 % of the limit. At 100 billion this leaves nothing out of any part of the corpus
   (the largest, 44 MB, is estimated at 21 billion; 8.6 measured).
3. **Work that does not follow the size is counted** (`budget::spend`): on spline surfaces
   one unit for each control point weighed into a point and each grid point looked at for
   the nearest (testing the vertices and edges of faces against their nets is nearly all a
   stored solid with many spline faces costs: 94 billion fuel for a part of 0.6 MB), in a
   sketch one unit for each two curves set against each other. A unit is taken as 520 fuel
   (300 to 500 measured). The work allowed is what 75 % of the limit leaves after the sizes
   (139 million units for a small part); the other quarter is for what neither tells (7 to
   10 billion measured on parts with large sketches). When it is used up, no further face
   on a spline surface is read: the body being read is not carried over (reason "too much
   work for the plugin's limits"), and so is every body with such a face asked for after it.
   - Used up while the final solid was read (it is read first): `sketches only`.
   - Used up later, on the history kept with the solid (the bodies features brought in or
     left behind, the edges before a step, and last the proofs): what was still asked is
     not known. The features that needed it are lost, with that reason; at least
     `no proofs`.
4. **Time.** 2 × 3 ms per KB of the solid node (the two measures every import needs) beyond
   the limit: `exact body unchecked`. No part of the corpus comes near it at 600 s.

The report says it: item `too-large` (degraded, subject `import`: "The part is too large for
everything an import does: WHY. Left out: ..."), `details.over_budget` (`level`, `skipped`,
`why`, `estimated_fuel`, `estimated_ms`, `work_allowed`; null when nothing is left out),
`details.design` "parameters and sketches only" at the last level. `NAME.plugin.json` of
`autodesk2sc --as-plugin` has the same `over_budget`, `gives` "sketches only" at the last level,
and `tools/check.py` counts the parts on its second summary line ("N too large for the
plugin's limits"). The script route knows none of this: its verdicts have no limit.

Not decided here: a part whose uncounted work alone is beyond the limit still gets no
design. None is known in the corpus; the measurement is docs/WORKING-NOTES.md "The
plugin's limits".

## Checking a rebuild

The reference is the solid stored in the part, written as STEP (next section). Both it and the
rebuilt design are measured by SolidCraft (`solidcraft-cli eval`, or `inspect.measure` through
the plugin's `evaluate`; the replies have the same `bodies[]`). All bodies are taken together:
body count, total volume and area, the box around all of them and the volume-weighted centre of
mass. The rebuild is **exact** when the body count is equal, volume and area agree within
1e-5 relative (at least 1e-5 absolute) and every bounding-box corner and the centre of mass
within 0.001 mm. When it is not, but the stored solid is not exact itself (`tolerance_mm` > 0,
see "Approximated faces"; or SolidCraft reports edges of it off their faces, "The gap SolidCraft
finds", which widens the area only) and the numbers agree within the limits widened by that, it
is **within tolerance** (never "exact"; the numbers that needed the wider limits are named).
Otherwise it **differs**, and each number that is off is named (`volume -1.2%`, `bounding box
off by 0.5 mm`, ...). One implementation: `oracle::verdict` (`oracle::differences` for the
exact limits); the CLI (`NAME.report.json` → `reference`, with `tolerance_mm`),
`tools/check.py` (EXACT, WITHIN TOLERANCE, DIFFERS, ...) and the plugin all use it.

**One body in several pieces** (owner's decision, 2026-11-20). A join that touches nothing
gives one SolidCraft body made of separate pieces, while the STEP of the stored solid gives one
body per piece. A rebuild with **fewer** bodies than the stored solid is therefore no
difference when every other number (volume, area, bounding box, centre of mass) is equal by
the limits above (exact or widened) and the total of the kernel's shells (`kernel.shells` of
each body) is the same on both sides (when both give it). SolidCraft's measure reply does not
count the pieces of a body: `kernel.shells` counts each piece and each void (a closed hollow
box is 1 body with 2 shells), so the shell total stays the same when pieces are split into
bodies, but it cannot tell a piece from a void; the rule rests on the other numbers being
equal. It is never silent: the verdict stays exact (or within tolerance, and the body count is
not among the numbers that needed the wider limits) and the report carries the note "bodies 1,
stored solid has 2: one body in several pieces" (`oracle::note`; `reference.notes` in
`NAME.report.json` and on the summary line, beside the differences in `tools/check.py`, in the
plugin's `history-exact` / `history-within-tolerance` item and `notes` of its check). When
anything else differs, the body count is named among the differences.

**More** bodies than stored (owner's decision, 2026-11-21): a stored body whose pieces touch only
along an edge (written once for each piece) or at a vertex is one body of one shell in the
STEP, and SolidCraft's rebuild makes a body of each piece. The reader counts the pieces: in the
outer shell of each stored solid the groups of faces that hang together through edges they
share (`brep::Solid::pieces`, `Reference::pieces`; SolidCraft's measure reply cannot tell). A
rebuild with more bodies than stored is no difference when every other number is equal (as
above), it has no more bodies than the stored solid has pieces, and its shell total is the
stored one plus one for each piece beyond the first of a stored body (when both give it). The
note is "bodies 2, stored solid has 1: one stored body in several pieces". A stored solid of
one piece (pieces that share an edge, or a count the reader does not give) stays a
difference. Shown on the three corpus parts that differed in the body count alone with
more bodies (`Water Jug Lid V2.ipt`, `Tapadera.ipt`, `innerHousingBody.ipt`): each stored body
is 2 pieces, its edges are the two rebuilt bodies' edges together (20 = 8 + 12 on the first)
and two vertices are shared; all three are exact with the note.

**Import only.** When the design SolidCraft was given holds imports of bodies and no feature
that makes or shapes a body (`Part::import_only`; after refused features were left out), a
rebuild that equals the stored solid proves the reader and SolidCraft's STEP import, not a
history: the body is the same one, written twice. Such a part is labelled apart and never
counted as exact: `reference.import_only: true` in `NAME.report.json` (the `verdict` stays
exact / within tolerance / differs, the summary line says "import only"), **IMPORT ONLY**
in `tools/check.py` and in `docs/RESULTS.md` (a column of its own; a part that is import only
and differs is DIFFERS). Its loss codes do not count under "What blocks the most parts":
nothing more can be rebuilt from such a part. A part with an import **and** rebuilt
features after it is checked and counted like any other (EXACT when it is equal); its
`features.import` in the report says how many bodies came in whole. In the plugin the
first report item of an import-only design is `history-import-only` (info) in place of
`history-exact`.

**No solid** (owner's decision, 2026-11-21). When the stored-solid reader reads every body of
the file and none is a solid of the part (its only reason is "no solid body", `brep::NO_SOLID`,
`oracle::no_solid`: sketch-only parts, skeletons, surface-only parts) and the rebuild builds no
solid body either (none, or only bodies SolidCraft reports as not closed:
`oracle::builds_solid`), the verdict is **no solid**: nothing is compared and the part is never
counted as exact (`reference.kind` "no solid", `verdict` "no solid" in `NAME.report.json`; NO
SOLID in `tools/check.py`; a column of its own in `docs/RESULTS.md`, under "Unchecked or
failed"). When the rebuild does build a solid there, it **differs** ("the history builds 1
solid body (V mm³) where the file holds no solid body"; `verdict` "differs"). When the rebuild
holds a body SolidCraft cannot measure, or it failed, nothing is known and the part is no
reference or rebuild failed. The plugin measures the history in that case too and
gives it whatever it builds (there is no exact body to give), with the item `no-solid`.
All 331 corpus parts whose only reason is "no solid body" are no
solid (286 have no feature at all; the others' features are surfaces or fail), none builds a
solid.

When the stored solid cannot be carried over there is **no reference**, with the reasons of the
reader (next section). A STEP that SolidCraft does not read right is no reference either
(`oracle::unusable`): no body, a body not closed or skipped as open, another number of bodies, fewer faces
in its kernel than were written (more is fine: a closed face may be split at its seam), or the
remark that faces were turned over. The faces are the kernel's (`kernel.faces` of each body):
the body's own `faces` counts neighbouring faces on one surface as one (the two halves of a hole,
a plane cut in two by a later feature), so it is smaller for a body that is whole; it is used
only when the kernel's count is missing. What the import says about a STEP file stands on its
feature (`timeline[].warning`), not in the bodies' `notes`; both are read. Then only the box of
the stored solid's vertices is
compared with the rebuilt box (tolerance 0.001 mm): `match`, `contains` (rebuild reaches at
least as far: expected for round parts, which have vertices only on seams), `inside` (rebuild is
smaller), `differs`, `unknown`. This check is weak and always shown as `bbox only: <result>`;
a part is never called correct on it.

What the user gets (plugin):

| Stored solid | Check in the host | Design |
|---|---|---|
| carried over | exact, no feature lost that counts | the feature history (`history-exact`; `history-import-only` when it is nothing but bodies brought in whole) |
| carried over | within tolerance, no feature lost that counts | the feature history: it builds the true faces, the stored body only their approximations (`history-within-tolerance`, info) |
| carried over | differs, or a feature lost that counts | the exact body |
| carried over | `evaluate` failed | the exact body if a feature was lost that counts, else the history (unchecked) |
| not carried over | none | the feature history, unchecked (`history-unchecked`, degraded: it could not be compared with the solid stored in the part, the reasons, and it may differ from it) |
| the file holds no solid body | the history measured | the feature history (`no-solid`: info when the history builds no solid either, nothing compared; degraded when it builds one, which differs and has no exact body to stand in for it) |

A lost feature is a `FeatureNote` with `lost`, or the subject of a `dropped` loss with code
`feature-*` or `mirror-source` (`oracle::lost_features`). It **counts** unless the stored
solid's own history proves that it left every solid of the part as it was (next paragraph;
`oracle::lost_that_count`). When the history is given and lost features did not count, the
report names them in a second item, `features-left-out` (degraded): "N feature(s) of the part
are not carried over; they did not change the solid: NAMES ...", and the summary line ends
"; N feature(s) that did not change the solid are not carried over". Each of them still has
its own `dropped` item.

**A lost feature that left the solid as it was** (owner's decision, 2026-11-21). For every
feature that is not carried over the importer asks the history kept with the stored solid
(FORMAT.md "The history behind the model") what the feature did, per part and per feature,
never by its name or class (`brep::effects_on_solids`, called once per part by `import`;
the answer is `FeatureNote::solid`, a `SolidEffect`):

| Finding (`history`) | `solid` | Counts | When |
|---|---|---|---|
| `no step` | `unchanged` | no | no name in the stored solid lists the feature as a maker, and no step lies where its own could be |
| `no part solid changed` | `unchanged` | no | each of its steps left every solid of the part as it was: it made or changed other bodies (surfaces, closed bodies that are no solid of the part at the end), or hung names on faces |
| `faces divided only` | `unchanged` | no | a step changed records of a solid of the part, and the solid has the same outlines before and after it |
| `changed the solid` | `changed` | yes | a step made a solid of the part, or the solid has other outlines after it (also when a later feature undid it) |
| `not known` | `not known` | yes | the file keeps no history of its solid or it cannot be read, a solid of the part cannot be read before or after the step (an open body), the feature's node gave no `index`, or its neighbours' steps stand the other way round |

*Which steps are a feature's.* The features named as makers (at any place of the list) by the
names made in a step are the step's features; the oldest step that names a feature is its
own. A lost feature answers for that step and for every newer step that names it and is no
other feature's oldest (three such steps in the 108 file names measured). A feature that no
name lists answers for **every** step between the own steps of the nearest features before
and after it in the history that have one, whatever those steps name: any of them may be its
own. A feature the browser does not list (a flat pattern's `Definition1`, a node that could
not be read) has no place, and answers for every step of the history that is no feature's
own. This errs to the safe side: a lost feature beside a mirror of the whole solid (which
makes no names) answers for the mirror's step and counts.

*What a step did.* The questions are asked in this order, the cheap ones first; only the
last reads bodies, so a lost feature costs the plugin little (reading the bodies at every
step took 5.5 times the importer's time on `Spur Gear21.ipt`, 4.8 MB with 18 lost
features).

1. Everything the step made or removed is an attribute (record name ending in `attrib`),
   and every other record it changed equals its copy from before in all fields but the
   first (the attribute it carries): the step changed no body.
2. The step made the body of a solid of the part (a body of descriptor kind 0 at the end):
   changed.
3. None of the records the step made or changed (as in 1) is among the records a solid of
   the part consists of after the step (everything its `body` record leads to through
   references other than first fields: lumps, shells, faces, loops, coedges, edges,
   vertices, points, curves, surfaces): no solid of the part changed. The step worked on
   other bodies: surfaces, or closed bodies that are no solid of the part at the end.
4. A `face` or `point` record the step removed was among the records of such a solid before
   the step: changed. (Dividing a face removes neither. Joining two faces into one would be
   called a change here, which errs to the safe side.)
5. Otherwise each solid of the part the step touched is read as it was before and after
   the step. Not readable at either moment (an open body): not known. The same points,
   curves, edges, surfaces and faces: not changed. Otherwise the **outlines** decide: equal
   → faces divided only, else changed.

*The outline test* (`brep::outline`; this is the test for "faces divided only"). For every
surface of the body with the side its material is on (a plane as outward normal and
distance, any other surface as its stored values and sense), all faces on that surface are
taken together: every use of an edge by one of them is a piece of a curve walked in one
direction, with the face on its left. A piece walked both ways (an edge between two faces on
the same surface, a seam) is dropped; pieces that follow each other on one curve are joined,
so what remains per surface, curve and direction is where runs of edges start and end (lines
as direction and nearest point to the origin, circles as centre, normal and radius, other
curves as stored; lengths in steps of 1e-7 mm). Two closed bodies with equal outlines are
the same solid: on each surface the faces cover the region left of the same oriented
boundary, and the edges of a valid body do not lie on each other, so the runs are told by
their ends. Dividing a face, or putting a vertex on an edge, leaves every outline as it is;
a cut, a join, a moved or turned face does not. No volume is computed and SolidCraft is not
asked: the test runs in the plugin. It can only err towards "changed" (a divided face whose
pieces got another record of the same curve or surface that is not equal value for value).

Found on the 268 corpus parts with the reason "a feature lost" (988 lost entries): 712 `no part solid changed`, 226 `no step`, 20 `faces divided only` (`Split1` with a face
collection, 4 file names; no other of the 1364 steps in the histories of the 108 file names
has that finding when all are asked questions 1 and 5), 30 `changed the solid`. With questions 1, 3
and 4 switched off (every step decided by reading the bodies) 984 entries got the same
finding and 4 of `Spur Gear21.ipt` were "not known" (its solid is an open body at that
time) where the records answer.

**The user's choice** (requested 2026-11-20). The importer option `content` ("Feature history",
first in the form) is one choice of three: `checked` ("Keep if it matches", the default) is
the rule above, `history` and `exact` follow. Any other value is
refused (`options.content`). With `history` ("Always keep") every "the exact body" row above gives the feature history instead. The check still runs and stands
in the report. The first report item is then `history-kept` (degraded): it names the option,
the reason the history does not stand (what differs, or which features were lost) and how to
get the exact body. `details.design` is "feature history, kept on request" and the summary
line says "kept on request, does NOT match the part". The option changes nothing in the other
rows. It is a field of the form because 0.44.1 gives an importer no other way to ask
(WORKING-NOTES).

**The exact solid only** (decided by the owner 2026-11-21). For a very large part SolidCraft
can need longer than the importer's deadline (600 s) or more memory than it has to stage and
measure the history and the stored solid inside `evaluate`, which the plugin cannot
interrupt: the import fails and the user gets nothing. With `content` set to `exact`
("Leave out (faster)") the plugin does none of it:
the plan is raised to the level `exact body unchecked` (`budget::exact_only`; its `why` stays
the plan's own, so no `too-large` item comes of the choice), the proofs are left out
(`budget::NO_PROOFS_CHOSEN`: they decide nothing when nothing is checked), no body after a
refused fillet is read, nothing is staged and no function of `evaluate` is called, not even
`reset`. What the user gets:

| The part | The design | First report item |
|---|---|---|
| a stored solid carried over | the exact body with parameters and sketches (`document::exact_body_bytes`, as the fallback) | `exact-body-chosen` (dropped): the history was neither built nor checked because of that choice; import again with another for the features |
| a stored solid that cannot be carried over | the history, unchecked (what the import gives for it without `evaluate` anyway) | `exact-body-unavailable` (degraded): no exact body to give, why, and that nothing was compared |
| no solid body in the file | the history (sketches, parameters, what was converted), not measured | `exact-body-unavailable` (degraded), "the part holds no solid body" |
| a stored solid too large to be read | the parameters and sketches only, as without the option | `sketches-only` |

`details.check` is
`{"status": "not checked", "reason": "the import option for the exact solid only is on"}`,
`details.design` "exact body", `details.over_budget` null unless the part is also too large.
`autodesk2sc part.ipt --as-plugin --exact-only` decides the same with the same functions
(`NAME.plugin.json` then has `"exact_only": true`); docs/WORKING-NOTES.md "The option
exact_only".

**One rule, two callers.** The table above is `oracle::given` (with `oracle::lost_that_count`
for "a feature lost"); the plugin decides with it, and `autodesk2sc part.ipt --as-plugin` reports the
same for the check without a plugin installed: it writes the document as the plugin does
(`document::write` on the part as first converted) and runs the plugin's own check on it
(`selfcheck::check` with the plugin's budget, *The plugin's loop*) with `solidcraft-cli` as
the host: `solidcraft-cli eval NAME.document.json` for a look (bodies and timeline in one
reply), `eval ROLL.json --in NAME.document.json` with one `timeline.roll_to` for a look at
a rolled design, the STEP file for a body. It writes `NAME.plugin.json`: `gives` (`history`, `import only`,
`history unchecked`, `exact body`), `reason` (`exact`, `within tolerance`, `no reference`,
`not measured, no feature lost`, `differs`, `a feature lost`, `not measured, a feature lost`),
`verdict`, `differences`, `lost_features` (every lost feature), `lost_that_count` (those
that stand in the way of the history; the others are proven to have left the solid as it
was), the keys of the helps (`left_out`, `fillet_ways`, `stopped`, ...), `document` and
`stored` (the measures). `NAME.document.json` is left as the design the plugin would hold.
`NAME.report.json` of every route lists the lost features with the finding as
`not_carried_over` (`name`, `reason`, `solid`, `history`, `finding`), and the feature's
`dropped` loss ends with the finding in words ("...; it did not change the solid: in the
history kept with the stored solid its step only divided faces").
Three things differ from the plugin. Two do not change the body: the stored solid is measured
from its STEP file, not inside a document, and `keep_history` is off. The third is the time
budget: `timeline[].ms` comes from the answer cache, as measured when the answer was first
asked, often in a full run with every core busy; the plugin on an idle machine sees smaller
times and stops later, so the column can name fewer fillet ways than the plugin finds
(`AM-0129 Small Final Gear 20T.ipt`: history in the plugin, exact body in the column). The
column has no fuel limit of its own, but it decides as the plugin does what a part too large
for the plugin's limits gets (`over_budget`, "When a part is too large for the plugin").

`tools/check.py` runs this for every part after the script route, within the same time limit
and through the same answer cache, and keeps it apart from the verdicts as `plugin` in each
row of `check-report.json`: a second summary line ("plugin would give: N history, ..."), the
table "Script verdict and what the plugin would give", the section "Routes disagree" and a
column in the parts table. `tools/record_run.py` records the counts (`plugin` in
`docs/results.json`, column "Plugin gives history" in `docs/RESULTS.md`). The pairs that say
the same: EXACT or WITHIN TOLERANCE with history, IMPORT ONLY with import only, DIFFERS or
REBUILD FAILED with exact body, NO REFERENCE with history unchecked. Why the others happen:

- **EXACT, plugin exact body, "a feature lost"**: the document equals the stored solid too,
  but the part has a feature that is not carried over (surfaces such as `RevolutionSrf1`,
  `ExtrusionSrf1`, `Boundary Patch1`, `Stitch Surface1`, `Srf1::Derived`; `Driven Length`
  and `Split1` of frame members) and the stored history does not prove that it left the
  solid as it was. The check's verdict does not look at losses; the plugin's rule does.
  Cases: a lost feature changed the solid and the rebuild is equal all the same
  (`VE-150 TopDishedEnd.ipt` and `VE-151 TopDishedEnd.ipt` `Extrusion2`, 5 parts each;
  `elevador_caixa_com_estabi_v2 (2).ipt` `Extrusão11`, `Extrusão12`; `Spur Gear21.ipt`, 17
  features); a flat pattern's `Definicja1`, which the browser does not list and which
  therefore answers for a later step of another feature (`SD.00.00.00.01.ipt`).
- **EXACT, plugin exact body, "differs" with a failed feature**: the plugin asks a refused
  fillet the same ways as the script, but within its budget (above). Also `TA02.ipt`
  (extrusions the document does not build; out of fuel in the plugin), `TARM04b.ipt` and
  `WA02.ipt` (the document differs with no failed feature).
- **DIFFERS, plugin history**:
  - **A projected edge that is another one than the file's** (`HW 8 Part 3.ipt`,
    `SD.00.02.00.02.ipt`, `TA02c.ipt`; `top temp.ipt` is counted here without proof: in
    `Szkic4` a tangent to a projected arc moves three lines in the script). The point
    given for the edge is the middle of the file's edge, and in SolidCraft's body another
    edge passes there (`HW 8 Part 3.ipt` `Sketch5`: an upright edge of the first body, which
    projects to a point and no line). The document says "projected edge changed shape and
    was rebuilt; constraints on it were removed" as a warning and keeps the curves as
    drawn; in the script the ids of the lines after it shift by one, a dimension lands on
    the wrong line or on none ("unknown sketch entity `l2`"), and the profile moves. Both
    routes have the wrong edge; only the script shows it. Open (the pick, *Projected
    curves*).
  - **A fillet or chamfer edge point where edges of two bodies lie** (`6807-outer.ipt`
    `Chamfer2`): the command refuses ("lies on edges of 2 bodies ...: name the one to chamfer
    with `body`"), the document's feature takes the first body, which is the file's here.
    SolidCraft's; pair in WORKING-NOTES.
  - **The same feature on bodies equal to 1e-8 mm³ fails in the script and is built in the
    document** (`WA01.ipt` `Extrusion30`, `Y-linear bearing shroud-B.ipt`
    `Extrusion3`, `PneumaticDiaphragmValveGlued.ipt` `Extrusion8`, `Cycloidal gear 02.ipt`
    `Fillet2`, `Arm - forearm r.ipt` `Mirror2`), as `bar.ipt` `Fillet1`. SolidCraft's;
    WORKING-NOTES.
- **The plugin gives a history with a failed feature in it** (`gschw_10_01.ipt`): `Chamfer1`
  fails in the document, the body without it is still within the stored solid's tolerance,
  and the plugin's rule does not look at `timeline[].error`. `failed_features` beside a
  `history` shows these.

The plugin's own limits (`fuel`, `memory_mib`, `deadline_ms` in `plugin.json`) are not
measured by the column; it reports what the plugin's estimate says (`over_budget`).

The exact body is the history document with its features replaced (`document::with_exact_body`):
first `{"type": "import", "id": next free id, "name": part name, "file": "NAME.step", "step":
STEP text}`, then the history's sketches with their ids (so sketches on faces find the body's
faces), and the same `params`. The first report item says which design it is: `history-exact`
(info) or `exact-body` (dropped, with the reason).

## Where a rebuild departs

A rebuild that differs from the stored solid says nothing about which feature is wrong. The
file does: with the stored solid it keeps the bodies as they were after every feature's own
step (FORMAT.md section 6, "The history behind the model"). So the rebuilt design is rolled
to each feature in turn and compared there (`autodesk2sc --depart`, `crates/autodesk2sc-cli/src/depart.rs`;
`tools/depart.py PART_OR_DIR...` prints it and groups several parts).

- **The rebuilt side.** The command script as the check runs it (with its retries), then
  for every `solid.*` command `timeline.roll_to {feature}` and `inspect.measure {}`, all in
  one `solidcraft-cli run --results` (one answer in the check's cache). A feature owns the
  steps named after it (`NAME`, `NAME_2`, ..., `NAME edge N`); the bodies after its last
  step are its bodies. A feature that is left out (refused, not carried over) keeps the
  bodies of the feature before it, so it shows as the one that departs.
- **The file's side.** The solids of the part just after the feature's step
  (`brep::read_after`, `Source::bodies_after`), each written as STEP and measured by
  SolidCraft like the reference. The step is the oldest one in which a face gets a name
  with the feature as its only maker; a pattern or mirror of features makes no such face
  and has the oldest step in which a name lists it among its makers. A body that is still
  there at the end and is no solid of the part (a surface, a construction body) is not
  counted; a body a later feature joined into another is.
- **The comparison** is the check's own (`oracle::verdict`: body count, volume, area,
  bounding box, centre of mass; all bodies of a moment together), with the tolerance of the
  bodies read at that moment.
- **Not compared**, and named with the reason: a feature without a step (a cut that makes
  no face, a feature the file did not build), a body brought in whole (`file.insert_step`
  is not rolled to), a moment whose bodies the reader cannot carry over or SolidCraft
  cannot measure.
- **What is reported.** The first feature after which the two differ, the last one before
  it that is equal, and the features between them that could not be compared (one of them
  may be the one that departs). `--depart` walks the features in the file's order up to
  the first that differs; `--depart-all` compares every feature (a later feature can make
  the bodies equal again: a difference that a cut removes).

**The loss item `feature-departs`** (degraded; script route). When the script's rebuild
DIFFERS and no loss item explains it (no feature, sketch, mirror source or edge is lost:
`depart::explains`), `autodesk2sc` looks for the departing feature by halving (each look costs
one STEP measurement; the rolled measures are one run) and adds the item to that feature:
"feature X is carried over, but the body SolidCraft builds is not the file's from it on",
with the differences there, the last equal feature and the features between that cannot be
compared. The report has the same under `reference.departs` (`at`, `kind`, `status`,
`differences`, `equal_after`, `not_compared`; `not_known` with the reason when the script
cannot be rolled). The item says where, not why: the feature's inputs can be right and
SolidCraft builds them differently (the table below). When SolidCraft says of the file's
body at that feature that it needs repair, or that edges lie off their faces, the item says
so: then the file's numbers may be the ones that are off. The plugin does not do this
(`selfcheck` has no budget for it yet).

**The parts that differ although nothing is lost** (a survey of the corpus). The set:
DIFFERS, and no dropped loss item of a feature, sketch, mirror source or edge (`feature-kind`,
`feature-error`, `feature-refused`, `mirror-source`, `edge-name`, `edge-kind`,
`sketch-refused`) other than lost features proven to leave the solid as it was: 141 parts,
92 file names. By the feature at which they depart and what the numbers there show
(`tools/depart.py` on all of them; "settled": the rule is in place; "named": a loss item says the cause;
"located": `feature-departs` names the feature, the cause is open):

| Group | Parts / names | Cause, and how the numbers show it | Whose | State |
|---|---|---|---|---|
| The file's body there is not sound | 26 / 18 | SolidCraft says the body the file kept after that feature "needs repair before it can be modelled" and measures it with numbers that cannot be right: in `TA03.ipt` the body after a pattern of cuts has 141 mm³ more than before it, in `PISTON.ipt` a join removes material. The rebuilt body looks the same (`TA03.ipt`, pictures) | the stored-solid reader's STEP or SolidCraft's STEP import; not the history | located; the item says the file's body is not sound |
| An extrude or revolve builds another body | 22 / 18 | volume and area of the feature itself differ (`bearingHousing.ipt` +379 for +929 mm³, `storage.ipt`, `frame_uni_vert.ipt`, `nitR2.ipt`): profile regions, extent or place; several causes, not separated | open (ours first) | located |
| Extent that is a stand-in | 21 / 9 | the feature has `extrude-extent` or `hole-extent` (to the next face, to a face, through all as a stand-in) and departs there (`Generator.ipt`, `DDR Connector.ipt`, `Structural Support.ipt`) | ours, known | named before (`extrude-extent`, `hole-extent`) |
| Area only, 1e-5 to 1e-4 | 17 / 13 | volume equal, area off, and edges of the file's body lie up to 0.008 mm off their faces (SolidCraft's note on the STEP). `Piston Pin.ipt` by hand (a pin of radius 1.7399 cut by a cylinder of radius 6.9215 across it): area 168.08818 mm²; rebuilt 168.08815; the file's body as SolidCraft measures it 168.08265. The rebuild is right | the reference: `tolerance_mm` is 0 though the stored intersection curves are approximations | settled: the gap SolidCraft reports widens the area limit ("The gap SolidCraft finds"), these parts are WITHIN TOLERANCE |
| A pattern leaves copies out | 16 / 4 | the pattern's change is a whole number of copies less in the file (`M178-1001.ipt`: 9 for 11 times 923.42 mm³); the list `8d6ef0be` names the copies | SolidCraft has no way to leave a copy out; the importer could write several patterns | named (`pattern-skipped`) |
| A fillet builds another round | 16 / 8 | `Hinge-Kikplate.ipt` (radius as wide as the face), `M178-4001-XX.ipt`, `Base.ipt`, `tampa 2.ipt` | SolidCraft's presumably (WORKING-NOTES, fillets); not separated | located |
| A chamfer at a corner | 6 / 6 | where three chamfered edges meet Inventor cuts the point off with a corner face (d³ / 12 more for a right corner); SolidCraft lets the three planes meet in a point. `kloc.ipt`: 40.3333 for 40.2500 mm³ (0.5 mm, 8 corners), `Back cover for servo motor 250 W.ipt`: 290.6667 for 288 (2 mm, 4 corners); the other four have other corners and are presumed | SolidCraft's (repro) | located |
| A hole removes another volume | 6 / 6 | blind holes remove 11 to 13 % more than the file (`dipoleArmRest.ipt`, `flywheel.ipt`), a counterbore almost twice as much (`Wheels1.ipt`: 300 for 159 mm³) | open (ours first) | located |
| A mirror | 4 / 4 | `HB01b.ipt`: the mirror adds nothing in the file and a second body here; `Aluminum Tube Bent ....ipt`: two bodies for one | ours: the copy of a `new` step was a body of its own | settled for the step that makes the only body (*Mirror*): both parts are EXACT |
| Several bodies | 3 / 3 | a join gives one body where the file has two with the same volume (`Arm - effector hinge.ipt`) | ours | settled (*Several bodies*); the hinge departs at `Hole4` by 0.003 mm of the centre of mass |
| A shell | 2 / 2 | volume and area 1e-5 off (`NematostellaImager_illuminationplate.ipt`) | open | located |
| The body is built with another value than the parameter's | 1 / 1 | `chain.ipt`: the first extrude is 25 mm in the file's body; its distance parameter stores 2.5 and 1.25 (cm) and the formula says 12.5 mm (6 parts of the corpus have a parameter with two values) | the file's, or a value not understood | located |
| Bodies brought in whole | 1 / 1 | `03-MQ.ipt`: 50 mesh bodies are brought in before the first feature; after it the rebuild has 8 bodies for 50. The moments before it are not compared (a body brought in is not rolled to) | open (ours first) | located at the first feature that can be compared |


## The stored solid as STEP

The reader (`brep.rs`) turns the current model of the stored solid (FORMAT.md section 6) into a
neutral model in mm; the writer (`step.rs`) writes that as ISO 10303-21 text with the AP214
schema (`AUTOMOTIVE_DESIGN`), one `MANIFOLD_SOLID_BREP` per solid, units mm and radians.

The stream of the releases 2008 to 2013 (FORMAT.md "The stream of releases 2008 to 2013") is
read by the same reader: both texts and both sets of marker names are taken,
`layouts::solid_coedge_numbered` says by the stream's version whether a coedge holds the
number before its pcurve, and `layouts::body_descriptor` reads the body node of either
length. Nothing else is release-dependent, so every reason below holds for those streams
too. Of the 731 corpus parts of those releases 84 are NO REFERENCE (211 DIFFERS, every one
with losses of the history; 101 are of 2011, whose history is mostly not read). What blocks
the 84, by reason (a part can have several): `transform (not identity)` 41,
`spline-surface (cyl_spl_sur)` 28, `face without edge loop` 13, SolidCraft reads the STEP as
an open body 8, leaves faces out 7, turns faces over 2, cannot measure it 2,
`intcurve-curve (blend_int_cur)` 4, `spline-surface (rb_blend_spl_sur)` 3 and
`intcurve-curve (par_int_cur)` 2 and `spline-surface (rot_spl_sur)` 1 (4 parts of 2008 and
2009 whose spline records are not worked out), `spline-surface (edge off the surface)` 3,
`lump with several shells` 2, `solid body is not in the stream` 2, `sum_spl_sur` 1, `vertex
off the surface` 1. Not measured: the assemblies' changed solids of
2011 to 2013 and the sketch curve stores of 2013 files, which go through the same reader.

Reading rules:

- The part's solids are the `body` records whose identifier is named by a body node of kind 0
  (FORMAT.md "Which bodies are the part"). Other bodies are not part of the final solid: they
  are left out and counted (`other_bodies`). No body of kind 0: "no reference" (`no solid body`).
  A kind 0 identifier without `body` record: `solid body is not in the stream`.
- From each such body follow lump → shell → face → loop → coedge → edge → vertex → point and
  the surfaces and curves they use. Records not reached this way are not looked at.
- Each lump is one solid. A lump with several shells is a solid with voids: its outer shell is
  the one whose vertex box contains the vertex boxes of all the others with room (more than
  1e-6 mm) on every side; the others are the voids. When no shell is such: reason
  `lump with several shells`.
- **Anything that cannot be carried over exactly makes the whole part "no reference"**, with a
  list of what was in the way; no partial STEP is written. The reasons are named after the
  record: any record name met where a surface,
  curve or topology record is expected, `cone-surface (elliptical cone: a face beyond its
  apex)` (a face on the other half of the double cone than the net written for it, below;
  not seen in the corpus), `transform (not identity)`,
  `wire`, `subshell`, `face without surface`, `unknown tag XX`, and `malformed <record>`
  when a record does not have the fields FORMAT.md lists.
- A solid body with a face of a surface body (`sides` = `0A`) or with a coedge that has no
  partner although its edge has a curve (a free edge): reason `solid body is not closed`
  (not seen in the corpus).
- **An edge of four faces** (the body touches itself along it; FORMAT.md "Edges where the
  body touches itself") is written **twice**: two edges on the same curve and the same two
  vertices, each between two faces, so that the STEP is an ordinary closed shell. The two
  faces of a piece of material share one of them: a reversed coedge and its partner. Only
  where one loop holds both sides of a gap, the faces on either side of each gap share one (a
  forward coedge and its partner): the loop then runs there and back along one edge, which
  SolidCraft takes ("N slits of no area left out of the faces they lie in"), and not along two
  edges that enclose nothing, which it refuses ("loop encloses no (u, v) area";
  `xy-mount-rightipt.ipt`). Both ways are the same faces on the same surfaces: nothing is
  left out or moved, and volume, area and box do not depend on the choice (15 of the 16
  names with such a loop were read both ways by SolidCraft, with equal numbers). Every coedge of the file is
  written, also those of a loop that runs there and back (32 parts measured with and
  without them: equal). The shell and the lump stay as stored: one solid per lump, also
  when its faces fall into several closed sets that touch only along edges.
  Any other ring of partners (three coedges with a face of a surface, partners that do
  not alternate, more than four): reason `edge shared by more than two faces` (4 parts,
  all with `solid body is not closed` too).
  SolidCraft 0.44.1 on this (synthetic files, hand-calculated): two boxes of 10 mm edge to
  edge with the edge written twice in one shell read as 1 closed body, 2000 mm³, 1200 mm²;
  with the edge written once and used by four faces the file is refused ("a solid touching
  itself along an edge whose faces do not alternate between material and space round it";
  0.45.0 reads this file too, with the same numbers),
  while a plate with two square holes that touch along an edge reads right both ways
  (7000 mm³, 3400 mm²).
  Of the 115 corpus parts with such edges 87 have a reference (54 distinct names). Of
  the other 28, 9 are held by a reader reason of their own (`intcurve-curve (vertex off the
  curve)` 5, `solid body is not closed` 4) and 1 by `lump with several shells`; 18 are
  SolidCraft's reading, 17 of them at faces without such an edge or the same without it:
  "faces turned over" (`50-601.ipt`,
  `50-60x Zero Gravity Tool Balancer.ipt`, 10 parts: the same with the loop there and back
  taken out), "an edge lies 15.9 mm off the face's surface" on a spline surface
  (`Propeller.ipt`, 5; the face has no such edge), "a loop across a closed spline surface's
  seam" (2; a torus face without such an edge, and another lump of the part). One is the
  balls of a bearing (`DIN 628 SKF - SKF 7203 BEY.ipt`): a whole sphere whose only loops
  are circles there and back, "a face whose boundary does not lie on its surface"; without
  those loops it would be a whole ball, which is written without bounds and read (below).
- Tolerant vertices, edges and coedges (FORMAT.md "Tolerant records") are read as the plain
  ones: the vertex at its stored point, the edge on its stored curve; the coedge's own curve
  is not used. The STEP then has gaps of up to the stored tolerances between a vertex and
  the end of its edges or between an edge and its faces; the largest tolerance used is
  `Solid::gap` (mm; up to 0.076 in the parts this brings in, median 0.0007). The checks that
  a vertex lies on its spline curve and that vertices and edges lie on a spline surface are
  widened by the tolerances of the vertices and the edge involved. Of the 71 corpus parts
  this brings in (18 distinct), SolidCraft imports 63 (15 distinct) closed and whole; it
  reports "faces turned over" on `Valve.ipt` (1 face) and `PC, RACK MOUNT, 2U.ipt` (2 faces)
  and an edge 5.2 mm off its face on `Rear Casing.ipt`. Which faces these are and whether
  the stored data or the import is at fault is not known; the check treats all three as "no
  reference".
- An edge without a curve is dropped from its loop; a loop made only of such edges becomes a
  loop that is a single vertex.
- A spline curve is taken as its stored points (FORMAT.md "Spline curves"). Where it is not
  exact it is the stored approximation of the true intersection of the two faces, within
  its tolerance (some µm): the faces keep their exact surfaces, so volume and area are not
  touched beyond that; SolidCraft notes such edges ("edges lie off their faces' surfaces ...:
  their tolerances are the gaps they have"). Both vertices of the edge must lie on the spline
  at the edge's parameters within 0.001 mm + 3 × tolerance (on a closed curve after moving
  the parameter into the knot range by whole periods), else: reason
  `intcurve-curve (vertex off the curve)` (not seen in the corpus). A definition that is not
  a spline and no helix: reason `intcurve-curve (<name>)` (not seen in the corpus).
- A spline surface is taken as its stored net (FORMAT.md "Spline surfaces"): the first net
  found directly inside its definition, whatever the sub-kind; the recipe is skipped. A
  definition without a net that is no helix surface: reason `spline-surface (<name>)`, seen
  for `VBL_SURF`. The normal is ∂/∂u × ∂/∂v of the net, turned over
  when the record's `sense` is reversed, and once more for an `off_spl_sur` whose inner
  surface has a reversed `sense`. The range ends after the definition are not used: the
  loops bound the face.
- **Helix curves and surfaces** (FORMAT.md "Helix curves and surfaces") store exact numbers
  and no points, and STEP has no helix: they are written as B-splines made here
  (`helix.rs`), in the parameters of the record (the helix angle; u and v of the surface).
  A helix is no polynomial or rational curve, so these are approximations, made as near as
  1e-7 mm (`helix::FIT`): cosine and sine of the angle become one spline of degree 7 with
  knots of equal width that goes through the true values at the place of each control point
  (the mean of its knots; the height along the axis, linear in the angle, is then exact);
  the knots are made narrower until the error measured at 16 points of every span, with a
  quarter on top, is below the aim. That takes 11 to 19 control points a turn for radii
  from 1 to 100 mm (30 at 4 m). A surface is the product of such splines: degree 1 by 7 for a line
  (exact along the line), 7 by 7 for a circle, closed in u when the circle is whole.
  The measured error is the spline's `tolerance`: about 4e-8 mm for helices up to 100 mm
  radius, more only where a spline would need over 60 000 spans. So a part with a face on
  a helix surface has `tolerance_mm` > 0 and can be WITHIN TOLERANCE at best, with limits
  that are the exact ones in practice (tolerance × area is far below 1e-5 of the volume).
  A helix edge alone does not set `tolerance_mm`, like every spline curve.
  Not written, with the reason `intcurve-curve (helix_int_cur: <why>)` or `spline-surface
  (helix_spl_line: <why>)`, `(helix_spl_circ: <why>)`: `tapered` (the number after the
  pitch is not 0), `not a circular helix about its axis`, `no helix`, `line out of the
  plane through the axis`, `left-handed frame` (circle surfaces: the formula was checked on
  right-handed frames only), `no circle`, `empty range`; an unbounded range or other
  names than the four `null` ones: `malformed intcurve-curve` / `malformed spline-surface`.
  None of these occurs in the corpus.
- The net is the surface only where its fit tolerance is 0. Elsewhere it is the stored
  approximation of a surface the file describes by its recipe alone, within that tolerance
  (up to 0.5 mm in the corpus, median 0.007 mm). The largest tolerance among the faces of a
  part is `Solid::surface_tolerance()`; see "Approximated faces" below for what that means
  for the check.
- Every vertex of a face on a spline surface must lie on the net within 0.001 mm + 3 × its
  tolerance, and 7 points between the ends of each of its edges within that + 0.01 mm + 3 ×
  the tolerance of the edge's curve; else: reason `spline-surface (vertex off the surface)`
  or `spline-surface (edge off the surface)` (neither seen in the corpus: these catch a net
  that is not the face's surface). The nearest point of the net is searched from the four
  nearest points of a grid (4 or the degree per knot span, at most 240 per direction; along
  a helix 8 points per pitch of arc, 4 to 64 per span: the next turn of a thread is nearer
  than a knot span is long, and a coarser grid starts the search on the wrong turn) by
  Newton steps that are halved until they come closer; past the end of a direction in which
  the net closes the search goes on at the other end.
- A face with no loop of edges (a whole ring on a torus has no loop at all; a whole ball has
  at most its poles, as vertex loops) is written as an `ADVANCED_FACE` without bounds, its
  vertex loops left out (points, no boundary): SolidCraft reads that on a sphere and on a
  torus whose tube does not cross its axis, but refuses a sphere face whose vertex loops are
  not at its frame's poles (WORKING-NOTES "Reading our STEP"). On a torus whose tube crosses
  its axis (apple or lemon) and on any other surface it refuses a face without bounds:
  reason `face without edge loop` (in the corpus only `POLARIS-K1XY.ipt`: balls revolved
  2.4e-5 mm off their axis, so lemons).

**Frame of a sphere.** A sphere is the same surface whatever its pole and seam, but SolidCraft
0.44.1 reads a sphere face reliably only when one of its loops runs around the pole axis: with
edges through a pole it turned the round end of a pin inside out (`IO Interface Module.ipt`: 15
ends, volume off by 15 balls), and with both poles inside a face whose loops are all holes it
did the same (balls of the `SKF 618` bearings). SolidCraft 0.48.1 refuses many a face that
holds a pole at all ("the frame's axes are not unit and square", report draft 27), and read
every face whose two poles lay outside it (below). So the writer
chooses the pole (an axis: both its ends are poles):

1. An axis whose two poles lie outside every face of the sphere (all faces on that surface, of
   every solid), as far from all their edges as it goes, if further than 0.001 radius. Tried:
   400 directions spread evenly over the sphere (a golden-angle spiral in the stored frame),
   then the loop directions of step 2, the twelve fixed ones of step 4 and the stored pole; the
   first of the clearest wins. A point lies on a face when, at the nearest point of the face's
   loops (followed as points: circles and ellipses in steps of 3.75 degrees, splines by 16 per
   span between the points nearest to the edge's ends), it is on the face's side (the left
   seen against the outward normal; at a corner the sum of both sides). A face without loops
   (a whole sphere) holds every point.
2. Else (a face holds a pole whatever the axis: a whole sphere, a hemisphere, a ball with a
   small hole) the rule of 0.44.1: for every loop of the sphere's faces a direction, the normal
   of an edge that is a whole circle; for a loop of several edges the direction from the
   centre to the mean of the edges' start vertices and of 4 points per knot span of their
   spline curves. The pole is the direction whose axis stays furthest from all edges.
3. Else the stored pole, if that clear.
4. Else the clearest of twelve fixed directions in the stored frame.

"Far from the edges" is the distance of the axis from the edges' curves, whole (more than the
edge, which only makes the choice safer): exact for circles, 48 points for other ellipses, 32
per knot span for splines (with 400 directions tried, an axis would otherwise slip between
the samples of a circle: a hemisphere of `Power Module.ipt` got a pole on its edge, "faces
turned over"). The seam direction is the stored `u`, made perpendicular to the pole.

Measured on 0.44.1 for steps 2 to 4 on the 58 distinct corpus parts with a sphere: 57 import
closed and whole. Measured on 0.48.1 for step 1: own shapes (caps of 2 to 80
degrees with the pole 0.3, 5 and 90 degrees outside, lenses 0.6 degrees wide, bands, a groove
3 mm wide holding the pole, two caps of two solids on one sphere) all read closed with the pole
outside, while a pole inside was refused at many places, even on the axis of the face's one
circle (a cap of 8 degrees about (1, 0.2, 0.1); about x it reads). A face that must hold a pole
stays at risk (a ball less a cap of 8 degrees about (1, 0.2, 0.1) is refused with every pole
tried but one): there is no rule for it but SolidCraft's fix. Of the 1513 corpus parts with
a sphere face, 19 read open with either frame and show no pole message. One part is worse
with this rule: `LP-2A update.ipt` (a hollow whose end is a sphere face looking at
its centre) measures 0.18 % less volume, the area equal, with every pole tried but the one in
the face's middle (WORKING-NOTES); the 5 "near" have edges off their faces (tolerance 3e-3 to
1.2e-2 mm) and differ in the area by 2e-6.

**Border of a spline surface beside its faces.** A stored spline surface is often a hair
larger than the face on it, and the edge's curve is a fit of its own, not a row of the surface.
SolidCraft 0.52.0 reads such a face in about 2 s where a millisecond is usual, when the
surface's border lies 0.00006 to 0.0007 mm beside the edge (WORKING-NOTES "Reading our STEP",
#25553), and takes the face as cut off at the border where the edge runs past it. So
the writer moves such a border away (`step::spline_borders`, `SplineSurface::longer`):

- For every spline surface, the vertices of all faces on it are looked up on it (their
  parameters, and the surface's speed there in mm per parameter). In a direction the surface is
  not closed in, an end whose border lies more than 0.00001 mm and less than 0.002 mm beyond a
  vertex (parameter distance times speed) is written 0.005 mm further, by the speed at the
  vertex that asks for most.
- Written further means the same surface, a longer piece of it: the end knots move, and the
  degree-many control points at that end become the blossom of the end piece at the new knots
  (with weights: in homogeneous coordinates). Nothing inside the old range changes.
- Left as stored: an end whose knots are not clamped (multiplicity degree + 1), a move of more
  than a twentieth of the knot range (the surface hardly moves across that border), a weight
  that would not stay positive; and every surface of a solid whose edges lie more than
  0.005 mm off their faces (`Solid::edge_off`): no border gets past such edges, and SolidCraft
  carries those patches on itself ("spline patches continued past their knot range").
  `Handle_MIR.ipt` (edges 0.2 mm off) read with 6 faces turned over when its borders were moved.

`Aluminum 2x1x1 C.ipt` (48 such faces at its bends, the border 0.00008 mm beyond their vertices):
the body its history starts from reads in 2.8 s where it took 89 s, closed, the volume equal
to nine digits, the area 0.027 mm² larger (the 48 slivers past the old borders). In a 5 %
draw of the corpus (869 parts) no verdict moved; of the bodies written differently two read
much faster (`Aluminum 2x1x24 C.ipt` 70 s to 0.4 s, `SCL04_M-Step.ipt` 43 s to 1.6 s), the
others within a second of before.

| Stored | STEP |
|---|---|
| point of a vertex | `VERTEX_POINT` on a `CARTESIAN_POINT` (× 10) |
| edge | `EDGE_CURVE(start, end, curve, sense is forward)` |
| edge, closed (one vertex) on an `intcurve-curve`, against its curve | `EDGE_CURVE(vertex, vertex, the curve turned round, .T.)`: the same edge on the same curve, the curve written a second time turned round as a reversed `intcurve-curve` is (when another edge runs along it, the stored way stays too). SolidCraft 0.52.0 takes a closed edge on a B-spline along its curve whatever `same_sense` says; only the vertices tell it the direction of an edge, and a closed edge has one. See "Closed spline edges" below. Not for an edge cut for a winding face: its parts have two vertices each |
| edge, the outer circle of a thin flat ring | two `EDGE_CURVE` on the one `CIRCLE`: from the vertex to the point across the centre (a `VERTEX_POINT` of its own) and back; every loop gets both, in its direction. A thin flat ring is a plane face bounded by exactly two whole circles about one centre with inner radius > 0.9 × outer radius (`step::thin_ring_outers`); see "Thin flat rings" below |
| `straight-curve` | `LINE` through origin along direction |
| `ellipse-curve`, ratio 1 | `CIRCLE`, placement (centre, normal, major), radius \|major\| |
| `ellipse-curve`, ratio < 1 | `ELLIPSE`, same placement, semi-axes \|major\| and ratio · \|major\| |
| `intcurve-curve` | `B_SPLINE_CURVE_WITH_KNOTS(degree, points, .UNSPECIFIED., closed, .F., multiplicities, knots, .UNSPECIFIED.)` with the stored knots and the full multiplicities (degree + 1 at both ends), points × 10; closed = stored closed or periodic. With weights the complex entity `(BOUNDED_CURVE() B_SPLINE_CURVE(..) B_SPLINE_CURVE_WITH_KNOTS(..) CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(weights) REPRESENTATION_ITEM(''))`. A curve whose `sense` is reversed is written turned round (points, weights, multiplicities reversed; knots reversed and negated), so that the edge rule stays the same |
| `intcurve-curve` with `helix_int_cur` | the same entity with the spline made for the helix (reading rules): degree 7, no weights |
| `spline-surface` with `helix_spl_line`, `helix_spl_circ` | `B_SPLINE_SURFACE_WITH_KNOTS` with the net made for it: degree 1 or 7 in u, 7 in v, no weights |
| `ellipse-curve`, ratio > 1 | `ELLIPSE` with the placement's x along normal × major and the semi-axes swapped (the first must be the larger) |
| coedge | `ORIENTED_EDGE(edge, sense is forward)` |
| loop | `EDGE_LOOP` in `next` order inside `FACE_BOUND(.., .T.)`; a vertex-only loop is `VERTEX_LOOP` |
| `plane-surface` | `PLANE`, placement (origin, normal, u) |
| `cone-surface`, sine 0 | `CYLINDRICAL_SURFACE`, placement (centre, axis, major), radius \|major\| |
| `cone-surface`, sine 0, ratio ≠ 1 | `SURFACE_OF_LINEAR_EXTRUSION(ellipse, VECTOR(axis, 1))` with the `ELLIPSE` of the cross-section written as for an `ellipse-curve` (normal = axis). Its STEP normal (tangent of the ellipse × axis) points away from the axis, so same_sense follows the rule of the cylinder. All 61 corpus parts this brought in (13 distinct) import closed and whole |
| `cone-surface`, sine ≠ 0 | `CONICAL_SURFACE` with radius \|major\| and half angle atan \|sine / cosine\|; its placement axis is `axis` when sine / cosine > 0 and −`axis` otherwise (a STEP cone widens along its axis) |
| `cone-surface`, sine ≠ 0, ratio ≠ 1 | STEP has no elliptical cone: the rational `B_SPLINE_SURFACE_WITH_KNOTS` that is exactly the surface (`step::elliptical_cone`), written as a `spline-surface` with weights. Around (u, closed): the cross-section ellipse at height h, a cos t · major + b sin t · (axis × major) with a = s(h) · \|major\| and b = ratio · a (s(h) of FORMAT.md), as four quarter arcs of degree 2 counter-clockwise about `axis` from t₀: 9 points, at t₀ + kπ/2 on the ellipse (weight 1) and between them at t₀ + π/4 + kπ/2 √2 times as far out (weight √½), knots 0 to 4 (multiplicities 3, 2, 2, 2, 3). t₀ is the first of π/64, 2π/64, ..., 31π/64 that keeps half a degree (in t, modulo a quarter turn) from every vertex of the faces on the surface, else the clearest of them (`step::net_start`): never on the ellipse's axes, where SolidCraft 0.52.0 left a face of `beak_lower.ipt` out ("pcurves failed ... knot multiplicity"; the same net started 1e-9 rad off the axes, or anywhere else tried, read whole; the half degree from the vertices is a precaution, not measured). Along (v): degree 1 from h₀ to h₁, knots h₀, h₁. h₀ and h₁ are the lowest and highest heights over the axis of the vertices and the three points inside each edge of every face on that surface, each widened by a quarter of their distance plus a thousandth of \|major\|, but towards the apex by at most half the way there, and to the apex itself (a row of 9 equal points) when a face reaches it (s ≤ 0 within rounding). ∂u × ∂v points away from the axis, so same_sense follows the rule of the cone. A face beyond the apex (s < −1e-9 at a point of its edges): reason `cone-surface (elliptical cone: a face beyond its apex)`. Read by SolidCraft 0.52.0 exactly (WORKING-NOTES "Reading our STEP") |
| `sphere-surface` | `SPHERICAL_SURFACE`, placement (centre, pole, u) after "Frame of a sphere", radius \|radius\| |
| `spline-surface` | `B_SPLINE_SURFACE_WITH_KNOTS(degree u, degree v, points, .UNSPECIFIED., closed u, closed v, .F., multiplicities u, multiplicities v, knots u, knots v, .UNSPECIFIED.)`: the points × 10 as one list per u (each along v), the stored knots with the full multiplicities (degree + 1 at both ends), closed = stored closed or periodic. With weights the complex entity `(BOUNDED_SURFACE() B_SPLINE_SURFACE(..) B_SPLINE_SURFACE_WITH_KNOTS(..) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(weights, as the points) REPRESENTATION_ITEM('') SURFACE())`. No seam edges and no pcurves are written |
| `torus-surface`, \|minor\| ≤ major | `TOROIDAL_SURFACE`, placement (centre, axis, u), radii major and \|minor\| |
| `torus-surface`, \|minor\| > \|major\| | `DEGENERATE_TOROIDAL_SURFACE` with radii \|major\| and \|minor\| and select_outer = major > 0 (the outer part; `.F.` is the inner part) |
| face | `ADVANCED_FACE(bounds, surface, same_sense)`; same_sense = sense is forward when the STEP normal is the stored normal, the opposite otherwise. The STEP normal is the stored one for a plane; for cylinder and cone (STEP: away from the axis) when cosine > 0; for a sphere (STEP: away from the centre) when radius > 0; for a torus (STEP: away from the centre line of the tube) when minor > 0, and the other way round on the inner part of a self-cutting torus, where the STEP normal points to the centre line; for a spline surface (STEP: ∂/∂u × ∂/∂v) when the reading rule above says so |
| face on a ring torus that keeps the handle (every loop a hole) | the same `ADVANCED_FACE` with a first bound of its own: the torus's two seam circles (*Torus faces that keep the handle*, below) |
| lump with one shell | `MANIFOLD_SOLID_BREP` on a `CLOSED_SHELL` |
| lump with voids | `BREP_WITH_VOIDS(outer CLOSED_SHELL, (voids))`. Each void is `ORIENTED_CLOSED_SHELL(*, CLOSED_SHELL, .F.)`: STEP wants the shell as seen from inside the void and then turned over, so its faces are written with the opposite same_sense and their bounds as `FACE_BOUND(.., .F.)` (the loops still run for the stored normal) |

Checked by hand (SolidCraft's measurement of the written STEP against the formula):

| Part | Shape | Formula | Volume mm³ |
|---|---|---|---|
| `0.25 Ball.ipt` | ball R 3.175 with a hole r 1.5875 through its centre | 4/3 π (R² − r²)^1.5 | 87.07865116659795 (equal to 16 digits) |
| `ASME B16.9 Short Radius 90 Deg Elbow 2 x 0.065.ipt` | quarter of a hollow ring, R 50.8, tube 30.226 / 28.575 | π/2 · R · π (r₁² − r₂²) | 24336.899419813 (equal to 14 digits) |

| `Detachable Piece3.ipt` | closed hollow frame, flat faces only: outer shell 19392000, void 16592280 (own sum over the faces of each shell) | outer − void | 2799720 (SolidCraft 2799719.99999998) |
| `Frame TP-150.ipt` | the same kind: 4040592 − 1904400 | outer − void | 2136192 (SolidCraft 2136192.00000001) |
| unit test `hollow_solid` | cube of 10 with a hollow cube of 4 | 10³ − 4³ | 936 (SolidCraft 936.0, area 696) |

Elliptical cones (SolidCraft 0.52.0): the hand-made frusta and halves of WORKING-NOTES
"Reading our STEP" measure as their formulas to 14 digits. On the corpus parts with such faces
SolidCraft's area of the STEP equals the area Inventor stored in the file (Design Tracking
Properties id 59) within 1.8e-9 on `Fan Cover Mold_Fan Cover_IN8_1_1`, `_IN7_1_1`,
`_SA1_SSLFK5MY` and `_SA2_SSLFK5MY` of every release (tolerance 0 or 0.0011 mm) and within
6.3e-6 on `_CR_1`, `_IN1_1_1`, `_CV_Base` and `_CV_1` (approximated faces, tolerance 0.026 mm).

Helix surfaces (SolidCraft 0.45.0), solids built from `helix::curve` and
`helix::surface` with flat ends in planes through the axis. A flat region in such a plane
carried along a helix of the angle θ sweeps the volume θ · ∫ ρ dA (the advance along the axis
adds nothing), so:

| Solid | Formula | Volume mm³ (SolidCraft) | Area mm² (SolidCraft) |
|---|---|---|---|
| rectangle ρ 8 to 10, 1.5 high, pitch 4, one turn: two flat helicoids, two cylinders as line surfaces | θ (10² − 8²) / 2 · 1.5; area: helicoids θ [½ (ρ √(ρ² + b²) + b² asinh(ρ / b))] from 8 to 10 with b = pitch / 2π, twice; walls θ · 1.5 · (8 + 10); ends | 169.646003294 (169.646003350) | 402.408180958 (402.408180544) |
| the same, ten turns | | 1696.460032938 (1696.460030465) | 3970.081809580 (3970.081800648) |
| disc of radius 2 about a helix of radius 10, pitch 7, one turn (a spring wire: circle surface closed in u, its seam edge used twice as the files do) | π 2² · 10 · θ; area of the tube by integrating \|∂/∂u × ∂/∂v\| | 789.568352087 (789.568348845) | 817.170188882 (817.170187254) |
| the same, 8.3 turns | | 6553.417322323 (6553.417292697) | 6599.043556755 (6599.043541237) |

All four are read as one closed body with every face and no remark. Corpus: `BK -
01.00.00.08.ipt` is such a spring (wire 0.2, helix radius 1.25, 30 turns, three faces):
π 0.2² · 1.25 · 60π = 29.60881320, SolidCraft measures 29.60881205 on the STEP (4e-8).

`tests/fixtures/bar.ipt` (32 torus faces) gives one closed body of 2515371.61 mm³.

**Approximated faces.** A spline surface with a fit tolerance above 0 is not the part's true
face but a net near it, so the STEP is no longer exact, and SolidCraft measures the net.
Worked by hand on `pifhose.1202420070353.ipt`, a hose: a ring of radii 9.525 and 7.875 mm
swept along a cubic curve of length 178.50619 mm, with a 0.1 mm straight piece at each end.

| | Volume mm³ |
|---|---|
| True: π (9.525² − 7.875²) · (178.50619 + 0.2) | 16118.427 |
| The nets (`sweep_spl_sur`, tolerance 0.01 mm) lie inside the two true tubes by 0.00226 and 0.00187 mm on average (0.0048 mm at most): 2π · 178.5 · (−9.525 · 0.00226 + 7.875 · 0.00187) | −7.6 |
| SolidCraft's measurement of the STEP | 16111.599 (−6.83, −4.2e-4 of the volume) |

So the import of a net is right, and a net can move the volume by far more than the 1e-5 the
check allows; the bound is (area of the approximated faces) × tolerance, here 19 516 mm² ×
0.01 mm = 195 mm³. Of the 975 distinct corpus parts with a STEP, 133 have a face with a
tolerance above 0 (largest 0.50 mm); of the 138 distinct parts that spline surfaces brought
in and SolidCraft imports whole, 15 have none, and for 21 the bound with the whole area of
the body stays below 1e-5 of the volume (median of all: 4e-3).

So the reference carries `tolerance_mm` t = the larger of `Solid::surface_tolerance()` and
`Solid::gap` (tolerant vertices and edges): how far the STEP may be from the true part
(`oracle::Tolerance`; the report also gives `approximated_mm3` and `gap_mm`, below). With t = 0
the check is the exact one above. With t > 0 a rebuild that is not exact is compared again with
widened limits (`oracle::Limits::widened`). V, A, D are volume, area and box diagonal of the
stored solid; no limit is ever tighter than the exact one.

S, the most material between the stored and the true faces, is the smaller of t · A (every
face at most t off) and `approximated_mm3` + `gap_mm` · A. `approximated_mm3` = Σ over the
distinct spline surfaces with a tolerance of tolerance × area of the whole net (3-point Gauss
on every knot span): a face is a part of its net, so this bounds the volume between those faces
and the true ones. A tolerant edge or vertex leaves the faces on their exact surfaces and only
their boundaries up to `gap_mm` off; gap · A bounds that generously.

| Number | Limit | Why |
|---|---|---|
| volume | max(1e-5 · V, S) | the material between stored and true faces |
| area | max(1e-5 · A, (S / V) · A) | offsetting a convex body changes its area relatively less than its volume (ball 2/3, cylinder 1/2, slab 0), so area gets the relative volume limit |
| centre of mass | max(0.001, S · D / V) mm | the material moved lies within D of the centre |
| bounding box | max(0.001, t) mm | a face moves the box by at most t |
| bodies | equal | |

A match within these is **within tolerance**: never counted as exact, and in the plugin, with
no lost feature, it gives the history (table above).

**The gap SolidCraft finds** (owner's decision, 2026-11-21). Many stored bodies have edges
that lie off their faces (the intersection curves are stored as approximations) where the
reader's `tolerance_mm` is 0. SolidCraft says so when it reads the STEP, as the `warning` of
the import feature in `timeline[]` of `solidcraft-cli eval` and of `document.inspect` (the
plugin's look through `evaluate` sees the same text): "solid #139: 4 edges lie off their
faces' surfaces by more than 0.00001 mm: their tolerances are the gaps they have (up to
1.417e-3 mm)", mm, one clause per solid, joined by "; ", sometimes ended "(+N more)".
`oracle::reported_gap` takes the largest "up to" of the stored solid's measure (0 when none).
Such a body's faces are exact surfaces trimmed by edges up to g off them: what SolidCraft
measures of its area is off, the material it bounds is not. So g widens the **area only**
(`Limits::with_edge_gap`): the area limit becomes max(1e-5 · A, (g · A / V) · A), the relative
limit the reader's own gaps give (`gap_mm` · A / V, table above); volume, bounding box,
centre of mass and body count keep the exact limits, and g is never added on top of the
reader's tolerance (a rebuild is within tolerance by the reader's widened limits, or by the
exact ones with the area widened by g, not by a mix). Within tolerance, never exact; the
report's note says "the area is compared within the gap of up to G mm between the stored
body's edges and their faces" (`oracle::gap_note`), `tolerance_mm` is the
larger of the reader's and g, `NAME.report.json` → `reference.edge_gap_mm` gives g. One
comparison: the CLI, the check's plugin column and the plugin all use `oracle::verdict`.
A STEP whose uncertainty is the edges' gap (*The uncertainty written*, below)
is read without that warning, or with a smaller one for the edges still further off: g is
the larger of the reported gap and the uncertainty written (`oracle::edge_gap`,
`Tolerance::edge_off_mm`, `reference.edge_off_mm` in the report; 0 when the file keeps 1.E-5).

Why the area only: on the first try g widened every number as the reader's gaps do
(volume g · A, centre of mass, box), and `Worm Gear Housing.ipt` (g = 0.19 mm) passed with
volume +0.23 % and centre of mass 0.19 mm off. Hand checks (areas from the features'
dimensions; hand / rebuilt / stored, mm²): `Piston Pin.ipt` 168.08818 / 168.08815 /
168.08265, `Piston_Bushing.ipt` (a tube cut by a cylinder across it) 558.18724 / 558.18723 /
558.17620, `9mm Mounting Hub.ipt` (a tube with a radial hole through one wall) 1589.99068 /
1589.99071 / 1590.02144, `Piston.ipt` (a bored cylinder with a cross hole) 2578.56350 /
2578.56356 / 2578.62259, `shaft2.ipt` (a shaft with two cross holes) 8384.65411 /
8384.65415 / 8384.74122: the rebuild is right each time, the stored body's area off by 1e-5
to 1e-4. On the corpus every part this rule accepts (29 parts, 19 file names) has its volume
within 5.5e-6, box within 1e-8 mm and centre of mass within 4.4e-4 mm; the largest relative
area difference accepted is 9.1e-4 (`3P.03.09.02.JS.rib 9 foam.ipt`, g = 0.013 mm; not
checked by hand), then 2.1e-4 (`wirnik.ipt`) and 1.2e-4 (`Fork-Slider.ipt`).

Why not t · A alone: on the 163 distinct corpus parts with t > 0 (138 compared) S is a
median 3% of t · A, and with t · A `Carb intake nipple.ipt` (t = 0.025 mm, volume −0.22%,
area +0.52%) passed as within tolerance although its history had lost a fillet; with S it
differs (3.7 × its volume limit).

**Closed spline edges** (measured on 0.52.0; `step::Topology::edge`). An `EDGE_CURVE` from a
vertex to itself on a `B_SPLINE_CURVE_WITH_KNOTS`, rational or not, is read along its curve:
`same_sense` `.F.` is not used. Its own shape: a round bar (r 5, h 10) whose rims are closed
cubic splines (16 pieces, inner knots twice, as the files store an intersection curve). With
both rims `.T.` it reads closed, 785.398163 mm³; with one rim `.F.` on the curve turned round
(the same edge) "1 faces turned over" and "a face with several loops around its axis", left
open; with both `.F.` a body of volume 0 with "3 faces turned over". On a corpus face (a hole
through a tube wall: a cylinder between two closed splines) all 16 combinations of the two
`EDGE_CURVE` and the two `ORIENTED_EDGE` flags read by the `ORIENTED_EDGE` flags alone. On a
`CIRCLE`, an `ELLIPSE` and a closed rational spline that is exactly a circle `.F.` is read
right. So the writer never gives `.F.` to a closed edge on a spline: it turns the curve
round, which is the same geometry (the rule in the table above).

**Thin flat rings.** SolidCraft 0.44.1 takes a plane face between two whole circles that are
close together the wrong way round: it says "N faces turned over: their loops disagree with
their same_sense", leaves the volume as it is and counts the ring's area negative (the body's
area comes out smaller by twice the ring). Whether it happens depends on where the two circles
have their vertex. Shown on a tube written by hand (radii 15.5 and 15.4, height 10, inner top
circle starting across from the outer one): area 1941.504 in place of 1960.919; rings of 15.5
and 15.0 or wider are read right. With the outer circle written as two arcs the same tube and
rings 1e-4 mm wide are read right, wherever the vertices are; with both circles as two arcs
the thinnest fail again, so only the outer one is split. Three corpus parts have such rings
and read with too small an area without the rule (`D-68355---0.ipt` −0.52 %,
`TS-40GZ495.ipt`, one `wheel.ipt`); with it `D-68355---0.ipt` is exact against its history. SolidCraft does
not use `same_sense` at all: a file with the flag of any face inverted measures the same, the
loops alone decide.

Faces turned over that are no thin ring stay "no reference": a spline face with 14 holes
(`ringOuter_Split_MIR.ipt`), a plane face of 31 arcs and lines (`Trimmed Leaktite ... Hopper
V3.ipt`), `PC, RACK MOUNT, 2U.ipt`, `Valve.ipt`, sphere faces whose loops are all holes
(`Pacman-friday21.ipt`: a ball with a wedge cut out and a hole through it; *Frame of a sphere*).

**Torus faces that keep the handle** (measured on 0.52.0; `step::torus_seams`). A face on a
ring torus (`TOROIDAL_SURFACE`) can be the whole torus but for some holes: none of its loops
goes round the axis or round the tube, and the face lies outside each of them (the ring of an
eyebolt where its shank runs into it). Bounded by those loops alone SolidCraft reads the holes
as the face: "N faces turned over", the body closed without the ring's material (the known
defect of WORKING-NOTES "SolidCraft's own defects"). The same face with the torus's two seam
circles as a bound of its own reads right, so the writer adds it:

- Which faces: on a torus with 0 < minor ≤ major, with an edge loop, every loop followed as
  points (`loop_polyline`) in (angle round the axis, angle round the tube), each point's
  angles the nearest to the ones before: the loop comes back to its start in both, and its
  signed area there has the sign of a hole (a loop runs counter-clockwise about the face's
  normal; the torus's own normal, away from the tube's centre line, is ∂/∂u × ∂/∂v, so a hole
  has a negative area when the face's normal is that one and a positive area otherwise).
- A point on the axis (a torus with minor = major: its tube reaches the axis) has no angle
  round the axis; `atan2` gives rounding noise there, and another in the plugin (WebAssembly)
  than on the command line. Such a point takes the angle of the point before it (the loop's
  first that of the first point off the axis), and the loop is closed along that point's line.
  `Life Fitness IC7.f3d` (Fusion; three bodies, each a sliver from the axis point in a
  fillet's corner): by the noise the plugin wrote the sliver as the whole torus but the
  sliver, a body 157.9 mm³ smaller (the torus's 2π²·2·2²), which SolidCraft read as closed
  with every face.
- Where: the circle round the axis at the tube angle in the middle of the widest tube angle
  the loops leave free, and the circle round the tube at the angle round the axis in the
  middle of the widest one free there; each needs 0.02 rad free, else the face stays as it is.
- How: one `VERTEX_POINT` where the two circles meet, two closed `EDGE_CURVE`s on `CIRCLE`s
  (round the axis and round the tube, both with rising angle), and as the face's first bound
  the loop round the axis, round the tube, back round the axis, back round the tube (seen
  from the tube's inside: tube first). The loop has no area and adds no boundary: the face is
  the same.

Checked against histories that rebuild with no relevant loss: `eyebolt_ss_375.ipt` (a ring
and a shank, 3 faces) 15489.1596 mm³ and 6518.738 mm² from the STEP, 15489.159626 and 6518.7386
built (6960.2 mm³ without the rule: the ring had no mass); `centeringRing.ipt` 3822.29334 and
2429.4246 against 3822.2933449 and 2429.4247 built (its face was taken for a file error
before: the loop does run for the stored normal, the face is the torus but for the patch).
Own shape (`out/scratch` repro 3): a ring (radii 20 and 5) with a flat cut by the plane x = 23,
9869.6044 − 131.04 = 9738.57 mm³ expected, 9738.568 read with the seam circles, volume 0 and
"faces turned over" without.

**The uncertainty written** (measured on 0.49.1; `step::uncertainty`). The
header's `UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(u), ...)` is what SolidCraft takes as
the file's modelling tolerance: an edge whose gap to a face it bounds is above u gets a
tolerance of its own (the warning of *The gap SolidCraft finds*), and a body with such edges
costs more at every later step (the imported part's check, the flat model, the mass
properties) and is a worse partner for a later feature. SolidCraft's gap of an edge is three
times the distance of the edge from the face, taken at a few points evenly along the edge;
its own STEP export writes its largest gap as u. So the writer does the same:

- d = the largest distance found between an edge and a face it bounds (`Solid::edge_off`,
  mm). On a plane, cylinder, cone, elliptical cylinder or cone, sphere and torus the distance of a
  point is exact or first order (`Surface::distance`); points: the edge's ends, 32 even
  pieces, and for a spline edge the quarters of each knot span inside the edge (at most 32
  spans, evenly chosen: a spline through points of the true curve is on the faces at its
  knots and off between them). On a spline surface: the distances the reader's own check of
  the edge against the surface finds.
- u = 3 · d rounded **up** to two digits (SolidCraft's samples are not ours: with three
  digits 44 edges of one part stayed just above u). u ≤ 1.E-5: the file keeps 1.E-5.
- u is kept at 1.E-5 (the warning and the cost with it)
  when u > 0.1 mm, when 2 · u is more than the solid's shortest edge or than the distance of
  its nearest two vertices that are not in one place (1e-9 mm), and when a face is written
  in half turns (*Winding faces in half turns*: the pieces' edges are shorter than the
  stored ones). Why: SolidCraft does not take a tolerance above the shortest edge ("the file
  states a tolerance of 0.05 mm, but the part has edges as short as 4.934e-2 mm: read at
  1.233e-2 mm", a quarter of that edge), the edges then stay off their faces, and what it
  reads can be another body: a corpus part with an edge of 2.8e-4 mm written with u = 0.0042
  came in as open surfaces, with 5.E-5 to 1.E-4 as a closed body that "needs repair", with
  3.E-5 as with 1.E-5. Also when u reaches a face's narrowest band, the height of a face on a
  cone or the centre radius of a torus (*Thin faces*, below).
- Nothing else in the text changes, and a solid whose edges lie on its faces gives the same
  bytes as with 1.E-5 (three exact fixtures read with 1.E-3, 0.1 and 10. measured the same to
  the last digit: an exact body does not depend on u).

What it changes in the numbers: the body count, faces, box and centre of mass stay; the
volume to 1e-11 relative; the **area** of a body with such edges moves in its 6th to 7th
digit (largest seen 5.2e-6 relative), below the comparison's 1e-5 and below what such a
body's area is off anyway (1e-5 to 1e-4 by the hand checks above; the five hand-checked
parts' areas did not move). Against the area Inventor itself stored in the file (Design
Tracking Properties id 59, cm²; 178 of 411 sampled corpus parts have it and a measured solid;
with u = 1.E-5 SolidCraft's area equals it within 1e-9 on 106 of them): of the 9 whose
area moved, 7 moved towards it and 2 away, no move more than a tenth of that part's
distance from it. So no direction is proven; the moves are inside the measure's own error on such bodies.

80 of 368 sampled STEP texts get a raised u. A body with tolerant edges is a worse partner:
`Aluminum 3x1x17 C.ipt` (and the 16 siblings of its folder) starts with an import feature (a
folded body kept as its stored solid), and a later cut of SolidCraft's goes wrong on it with
1.E-5 (volume +106 %), right with u = 0.0024.

How the limit 2 was found: the 113 sampled parts with a raised u, each read with u at the
smallest edge or vertex distance divided by 1.5, 3, 6 and 12 whatever its own gap is, against
the file with 1.E-5: bodies, faces, closed, warnings, volume (1e-7) and area (1e-5) changed
on 16, 12, 9 and 5 of them. So a tolerance near the smallest edge harms whatever the factor;
what keeps a part safe is that u is the part's own gap and no more. With u = 3 · d the 411
parts show no body, face, box or verdict change from a quotient of 0.9 up; 2 leaves room.

**Thin faces** (measured on 0.49.1). With a raised u SolidCraft read 7 corpus stored solids
open ("left out: face #N") and moved the volume of one (`Tapa de botones.ipt`, +0.0018 %);
each read right with the same text and 1.E-5. Read with u stepped from 2.E-5 upwards, each
broke at a u near one size of one face, so u is also kept at 1.E-5 when u reaches:

- the narrowest **band** of a face (`Solid::band`): the smallest distance two edges of one
  face that share no vertex keep over three points in a row of 64 even pieces of the one,
  measured from the other's curve (a line or ellipse, bounded by its pieces less their sag)
  or from its pieces (a spline). A cylinder face between a circle and an arc 0.001 mm apart
  broke at u = 0.0015 (0.001 kept), one between two circles 0.002 apart at u = 0.002 (0.0015
  kept). A touch at one point (a hole's circle tangent to a line, 5e-5 mm) is no band and did
  no harm up to 3.E-4; a sliver between two edges that meet at its ends neither (a cylinder
  strip 0.001 mm high read right with u = 0.0016, 2.3e-5 high with 2.4E-4: those parts read
  open with 1.E-5). Measured by the reader after the bodies (`bands`),
  only up to 3.3 · d, so a solid whose edges lie on their faces costs nothing;
- the height along the axis of a face on a **cone** (not a cylinder): a cone of 89.99°
  rising 4.1e-4 mm over its face read with another volume from u = 6.E-4 (3.E-4 kept);
- the radius of the centre circle of a **torus** (`DEGENERATE_TOROIDAL_SURFACE` 0.0023 mm, 7
  mm tube): broken from u = 0.003 (0.002 kept).

The factor is 1 (u < size), not the 2 of the edges: of the 71 corpus parts that read right
only with a raised u the closest are a band 3.4 times u and a cone 3.2 times u; the sizes in
the parts that broke are 0.15 to 0.83 times u.

Not separated: a face on a **spline surface closed in one
direction** that SolidCraft "imported as surfaces" ("the imported face's seam edit left a
trim crossing the base period", or a pcurve "off the spline's knot range") with u: a spring
(`PiezoPusher-CounterPusher-Spring.ipt`, broke between u = 0.006 and 0.01; written 0.022), a
collar (between 1.E-4 and 1.5E-4; written 7.3E-4), a lofted arm (between 5.E-4 and 7.E-4;
written 0.0083), and the camera mount (between 0.008 and 0.01; it is kept at 1.E-5 anyway by
a band of 2.3e-4 between two spline edges, a band it survived up to 0.008, so there the rule
is safe but not the cause). One part with such faces is exact only with its raised u
(`5P.00.01.02-IB-VTP-Rudder-DEPRECATED.ipt`: a loft on its imported base body, whose two
closed spline faces get u = 0.028) and loses that with a guard on closed spline faces; neither the loops (one loop of 4 to 11 edges in all), the closed direction nor the
vertices' distance from the seam (2.2e-5 to 7 mm in the losers, 8e-6 in the winner) tell them
apart. So that guard is not written: it would return 3 parts' references and 3 assemblies
(two with the spring, one with the collar) and cost the one EXACT. A part with a thin face
that none of these sizes catches (a sliver between two faces, not between two edges) is not
covered either; the full corpus run is the check.

**Winding faces in half turns** (decided 2026-11-23; `winding.rs`, written by `step.rs`). A
face on a circular cylinder or cone whose boundary reaches round the axis more than one turn (a
thread's root or crest, the wall of a coil: a band between two helices) is written as pieces of
at most half a turn, as SolidCraft's own STEP export writes such faces: SolidCraft's STEP import
can loop for ever on the whole face (repro 21, `Screw_M3x5mm_4.ipt`) and reads the pieces in a
second. The rule:

- Which faces: every loop is a closed run of edges that does not go round the axis (its angle
  about the axis, followed along the loop, comes back to where it started), and one loop
  reaches round more than 2π (with a hair of 1e-9 for rounding). Faces with a vertex loop,
  elliptical cylinders and cones, tori and spline surfaces stay as they are, and so does every
  face of exactly one turn or less.
- And a **band with no free ruling** (`winding::free_ruling`): two loops go round the axis (the
  rims) and the other loops (holes, windows, slots) between them take every angle, so that no
  ruling runs from rim to rim without meeting one (the angles each loop reaches, followed as
  above, cover the turn but for less than 1e-6 rad). SolidCraft 0.52.0 has to add a seam to a
  band and refuses this one ("not supported yet: a band whose other loops leave its seam no
  angle"; with a ruling free in 0.001° it reads). Such a band is cut on two lines, a and a + π,
  taken modulo a turn: two pieces, or more where a loop reaches from one line to the other.
  Its rims may be closed edges (a whole circle or closed spline on one vertex): a closed edge
  is followed from its vertex round to it, a closed spline also from a vertex inside its knot
  range, on past the curve's end; the part of such an edge across the curve's end is written
  as one spline (the piece up to the end and the piece from the start joined, the knot between
  them `degree` times; `winding::spline_between`). Every other band stays whole.
- Where: in the angle about the axis, measured from the stored surface's reference direction,
  at a + k·π for every k inside the face. a is the first of 0, π/64, 2π/64, ... that keeps half a
  degree from every vertex of the face and from every point where an edge turns back round the
  axis (so no cut meets a vertex and no piece is a sliver); none keeps it: the clearest.
- How: each edge that a cut line crosses gets a new vertex there, on its own curve (found by
  halving the step between samples of the angle along the edge). Lines and arcs keep their
  curve: the edge's parts are edges on it between the new vertices. A spline edge's parts each
  get their own piece of the spline, cut out by inserting the cut parameters up to the degree
  (the same curve up to rounding; SolidCraft reads a long helix shared by a hundred edges
  twice as slowly as the pieces, see WORKING-NOTES). A cut within 1e-9 of the knot range from a
  knot is made at the knot (a knot span of almost nothing is refused: "portable B-rep: knot
  multiplicity"). The neighbouring face uses the same parts. On each cut line the crossings, sorted along the axis, pair up from below;
  each pair is a straight seam edge (a `LINE` between the two new vertices: a ruling of the
  surface). The pieces are traced as arc of the loop, seam, arc, ...; each lies between two
  neighbouring cut lines. A loop that meets no cut line (a hole) goes into the piece it lies in.
  Two faces that cut the same edge within 1e-9 of its length share the vertex.
- Each piece is an `ADVANCED_FACE` on its own copy of the surface whose reference direction
  points across the axis from the piece's middle, so the surface's seam never touches the
  piece (SolidCraft's export does the same). The sense and the loops' direction are the face's.
- A face whose loops cannot be followed (a closed edge unless the face is a band with no free
  ruling, an open edge on a closed spline, a spline edge whose vertex lies more than
  1e-3 mm from its curve or against the edge's sense, an edge written as two halves for the thin
  rings above) or whose cut does not give pieces between neighbouring lines (an odd number of
  crossings on a line, a hole in no piece or in two) stays whole.

SolidCraft merges the pieces again when it reads them (the measured face count is the face's
own: `Screw_M3x5mm_4` 48 faces written, 23 read; a coil of its own export 22 and 14). Own
numbers (unit tests `winding::tests`, measured by `tests/test_winding.py`): a cylinder r 10, h
12 and a cone frustum r 10 to 6, h 12, each side two faces between two helices of 2 turns (each
face 2.5 turns, six pieces): volume π r² h = 3769.911184307752 (SolidCraft 3769.9111843077526),
area 1382.300767579509 (1382.3007675795066); cone π h (r0² + r0 r1 + r1²)/3 = 2463.00864041439
(2463.0086404143963), area 1063.0702498991623 (1063.0702498991616).
142 corpus parts have such faces.
A band with no free ruling, own shape (`out/scratch` repro 2, by hand): a tube (radii 10 and 8, h
10) with two windows through its wall, from -100° to 100° and from 80° to 280°: 879.645943 mm³;
each wall as one face is refused, as two halves it reads closed with that volume and the area
1373.16803 and no remark. Of the 33 corpus parts (22 names) SolidCraft refused for such a band,
21 read whole with the rule; the rest have such a band on a sphere, a torus or a self-cutting
torus, or loops the rule does not follow.

**What SolidCraft does not take.** Of the 346 corpus parts whose STEP was written and was no
reference, 240 (172 distinct) were whole: closed, every face in the kernel, only SolidCraft's
own face count smaller; they have a reference since the check takes the kernel's count. The
other 106 (62 distinct) are left open or lose a
body; SolidCraft's remark names the face. By the first reason, parts (distinct):

| Parts | SolidCraft says | Faces |
|---|---|---|
| 27 (18) | "an edge lies N mm off the face's surface" | bands round a cylinder, cone or torus with holes or closed spline edges, and closed spline surfaces. Every edge of a plane, cylinder, cone, sphere or torus face of these 18 parts lies on its surface within its curve's tolerance (the ends and three inner points of each edge against the surface's equation: at most 0.0035 mm); for spline surfaces the reader checks the same. Turning the surface's reference direction (the seam) makes the same file import whole at a few angles out of 72, with no pattern (`sonotubeInner.ipt`, `1 Aerre CV BW-BW.ipt`, whose face has only lines, circles and ellipses); a face of these taken alone is read right |
| 22 (10) | "not supported yet: a loop across a closed spline surface's seam without a seam edge" | also on cylinders, cones and tori: a loop that crosses the seam without winding round |
| 14 (14) | cut off: the remark holds three reasons and "(+N more)" | most have "edges split where they pass through a face's pole" |
| 11 (3), 10 (2), 4 (4) | "a loop winding around a surface more than once or in v"; "a band whose other loops leave its seam no angle"; "an edge of a face that winds round its axis, whose pcurve takes more than 4000 pieces" | |
| 18 (13) | one or two distinct parts each: a face round an open surface of revolution with one bound, a UV trim finer than SMLib's knot resolution, a band whose loops reach each quarter line, a band whose rulings meet another loop, a rational net left at its range end (`Pin.ipt`, 5 copies), a cone flatter than 0.003° ("a NURBS form that is not its analytic surface"), a B-spline with 4186 points, a loop that jumps the v range, a closed edge on an open curve, faces turned over | |

Since then a band with no free ruling is written in two halves (*Winding faces in half
turns*); no other way of writing the other faces that SolidCraft takes was found.

Known limits of SolidCraft 0.44.1 reading these files (the STEP is right, the import is not;
the check must treat an open body, a missing face or the warning "faces turned over" as "no
reference"). Of 320 corpus parts that got a STEP through spheres, tori, voids and spline
curves, 318 import closed, whole and with the right body count; the failures seen:

- `Motherboard Heat Sink.ipt`: a bent round wire; its six torus faces between two tube circles
  fail with "an edge lies 0.95 mm off the face's surface" although the circles lie on the
  torus; the body is left open.
- `Shock Bushing.ipt`: "the mapped B-rep does not validate: portable B-rep: knot
  multiplicity" on a face with a closed spline edge (degree 3, inner knots twice); no body.
- `Pin.ipt` (a cross hole in a round pin): "off the spline's knot range on a rational net"
  on a cylinder face bounded by two spline edges; left open.
- `M178-2003.ipt`: "not supported yet: a loop across a closed spline surface's seam without a
  seam edge"; `Tire - 2.ipt`: "not supported yet: a band whose other loops leave its seam no
  angle".
- Spline surfaces (all 535 corpus parts they brought in were imported, 148 distinct ones):
  497 (138 distinct) give closed bodies of positive volume with the right number of bodies
  and kernel faces and no face turned over; SolidCraft adds the seam edges of faces that wind
  around a closed net itself. The 10 distinct parts that fail, all left open or without body:
  "not supported yet: a loop across a closed spline surface's seam without a seam edge"
  (`Combustion Chamber.ipt`, `Exhaust Manifold.ipt`, `Carb Spring.ipt`, `Tuned Pipe.ipt`);
  "a loop winding around a surface more than once or in v" (`AL_Tube_01.ipt` and its copy);
  "a band whose other loops leave its seam no angle" (`Fan.ipt`); "an edge lies 9.7 mm (3.0,
  0.39) off the face's surface" (`Intake Casing.ipt`, `Rear Compression Fan 03.ipt`,
  `Suspension_Spring.ipt`) although the reader finds every edge of these faces on its net.
  In 12 more of the 138 (`Capacitor 1000 UF.ipt`, `Hairdryer.ipt`, `Engine Case Rear.ipt`,
  ...) the body is closed and its kernel has every stored face, but SolidCraft's own count of
  faces is smaller; the check takes the kernel's count ("Checking a rebuild").
- The self-cutting torus has few samples: the outer part imports in 69 corpus parts, the inner
  part in one (`Turbine Shaft.ipt`); neither has a hand-checked volume.
- A torus face measures slightly differently with the place of its seam: moving one vertex of
  the pipe elbow above along its circle changed the volume by 3e-5 relative. Rebuilds are not
  affected so far (1252 distinct parts checked): the 16 EXACT parts with
  torus faces agree with the stored solid within 2.5e-11 in volume (all EXACT parts: 2.5e-11),
  although SolidCraft places the seams of the rebuilt tori itself; no part at all lies between
  2.5e-11 and 3e-4. The five closest that differ (3e-4 to 8e-4) each have a lost feature, one
  has sphere faces, none torus faces; the closest with torus faces differs by 2.3e-3 (area 2%).
  So the 1e-5 limit stays for exact solids.

- Helix curves and surfaces (on the 68 corpus parts that have them, 51
  distinct names): 56 parts (39 names) import closed, with every face and no face turned
  over. SolidCraft's own limits keep 6 open: a band on a cylinder or cone between two helix
  edges of more than 64 turns ("a face that winds 115.8 turns about its axis, past the 64 a
  form takes", `SD.00.04.00.02.ipt`, a ball screw; "an edge of a face that winds round its
  axis, whose curve has too many knot spans", `01-Electronic-Compartment-Height-Adjusted.ipt`,
  67 turns: the same with 8 spans a turn, the fewest a spline of degree 7 can do with), "a
  band whose other loops leave its seam no angle" (`Main Axis Shaft.ipt`), "a band winding
  round its axis whose rulings from its vertices meet another loop first" (`BiThread.ipt`),
  "cone with a negative radius or a semi angle outside (0, 90°)" (`Rubber Link bent.ipt`: a
  cone face, not a helix one), a stored net left at its range end (`support_joint.ipt`).
  `Ch5_tut4.ipt` has three faces turned over that are no helix faces (turning the helix nets
  over on purpose adds exactly the helix faces to that count, on four parts tried: the
  normal rule is the one SolidCraft reads from the loops). A B-spline with some thousands of
  control points in one direction is refused ("a B-spline with 4497 control points": the 116
  turns of the ball screw at degree 5; 4186 were refused on another part before), one reason
  for degree 7; degrees 3, 5 and 9 and an aim of 1e-5 mm were tried on the six parts and
  open none of them. The other 6 stay
  with reasons of the reader that the helix reason had hidden: `VBL_SURF` (`Base.ipt`) and
  `spline-surface (edge off the surface)` on stored nets (`Compress Spring11.ipt`,
  `Compress Spring12_MIR.ipt`: a circle edge 0.3 mm off a `sweep_spl_sur` net;
  `winding_staircase.ipt`: one point of a closed edge is found 13.9 mm off a `sweep_sur` net
  on which its neighbours lie; `sharpener-concept-oneill.ipt`: edges 1.2 mm off stored nets
  that run over 57 radians). Whether the nets or the search
  for the nearest point are at fault there was not looked into.

No newly carried-over part rebuilds from its history without losses (the 35 distinct parts
that do had a STEP before), so spheres, tori, voids and spline curves are checked by the hand
calculations above and by the import being closed, not yet against a rebuild. The same holds
for spline surfaces: none of the 148 distinct parts they brought in rebuilds without losses
(126 compare as "differs" against the stored solid, 22 fall back to the bounding box for the
SolidCraft limits above).

## File properties (decided 2026-11-22)

The iProperties (FORMAT.md section 7) go into the design's metadata (`document.metadata`,
top-level `metadata` of a design document), the same in both writers: the document
carries the object, the command script sets it with `document.metadata.set {values}` as its
first command. `inventor_core::iprops` reads the sets and builds the object; `Source` puts it in
`Part::metadata` and its loss items after the conversion's. iProperties hold names of people
and companies; they are carried over because the user asks for them by opening their own file.

**SolidCraft's design properties** (its seven: project, part_number, revision, author,
organization, description, license) take text only. Default mapping (the user can change it,
"The user's mapping" below), only where the meaning is the same:

| Design property | iProperty (set, id) |
|---|---|
| `part_number` | Part Number (Design Tracking 5) |
| `description` | Description (Design Tracking 29) |
| `revision` | Revision Number (Summary 9) |
| `project` | Project (Design Tracking 7) |
| `author` | Author (Summary 4) |
| `organization` | Company (Document Summary 15) |

Nothing goes to `license`. Not a design property, because SolidCraft has no design property
of that meaning: Title, Subject, Keywords, Comments, Category, Manager, Designer, Vendor,
Material (SolidCraft's `material` is a property of a component), Creation Date, the custom
properties; they are the component's (below). A value of only white space is not mapped
(SolidCraft would remove the property). A value SolidCraft would refuse (over 4096 bytes, or a
control character other than tab, line feed, carriage return) is not mapped: loss
`property-not-mapped` (degraded), one item for the design property and the component's field
it would fill; it stays under `com.autodesk.inventor`.

**The part's component** (decided 2026-11-22: the Design Properties dialog shows only its
seven fields, and a component's properties show in bills of materials): its own fields

| Component field | iProperty (set, id) |
|---|---|
| `part_number` | Part Number (Design Tracking 5) |
| `description` | Description (Design Tracking 29) |
| `revision` | Revision Number (Summary 9) |
| `material` | Material (Design Tracking 20): the text only, what bills of materials say it is made of; the bodies' physical material is not set |

and as free properties `{name: text}` every other iProperty that has a name and a value, custom
ones included, under its Inventor name (the key under `com.autodesk.inventor`: an established
name or the custom property's dictionary name; one known by its id only, `id N`, is not a free
property and stays under the tool key alone). Project, Author and Company are free properties
as well as design properties; Part Number, Description and Revision Number are the
component's fields and the design's properties. Values as text: text as it is, numbers as
written under the tool key (`0.63`, `7`, currency `2.5`), dates as the same UTC text
(`2023-05-22T00:00:00Z`), booleans `true` / `false` (Inventor's Yes/No not decided), CLSIDs as
their text. Text of only white space has no value and is left out. A custom property of the
name of one already given is `NAME (custom)`. What SolidCraft would refuse (WORKING-NOTES: a
name over 128 bytes, with a control character or of white space only; a value over 4096
bytes or with a control character other than tab, line feed, carriage return; more than 256
free properties, the later ones in set order) is not made a property of the component: loss
`property-not-mapped` (degraded); it stays under `com.autodesk.inventor`. In the document the
fields go to the component's `metadata`, the free properties to its `properties`; the script
sets both with one `component.metadata.set`. The check's cache key leaves both out, as the
design's metadata (`KEY_IGNORES_PARAMS_OF`, `KEY_IGNORES_COMPONENT_KEYS` in `autodesk2sc-cli`).

**Everything under `com.autodesk.inventor`**, mapped or not:
`{"iproperties": {SET: {KEY: value}}}`. SET is the name Inventor stores in the set (fixed by
its FMTID, also for the 5 parts that store none): `Inventor Summary Information`, `Inventor
Document Summary Information`, `Design Tracking Properties`, `Inventor User Defined
Properties`. KEY is the iProperty's name where FORMAT.md establishes it (`Part Number`,
`Creation Date`, ...), the dictionary name for a custom property, else `id N` (never a
guessed name); a name met twice in a set gets ` (id N)`. A set with no value is left out.
Values: text as text; integers, floats and currency (value / 10000) as numbers; booleans;
dates (FILETIME) as UTC text `YYYY-MM-DDTHH:MM:SSZ` (the "no date" of Design Tracking 33
then reads 1899-12-30); CLSIDs as `{XXXXXXXX-XXXX-...}` text. The sets' own ids (0
dictionary, 1 codepage, 255 set name, 0x80000000 locale) are not properties.

Not carried, by design and said here once, not per part: pictures (type 71: the thumbnail,
Summary 17, and the second picture of Design Tracking 28) and the property sets that are not
iProperties (FORMAT.md section 7: data of Inventor and its add-ins, the empty Windows sets).

Loss items: a value of a type the reader does not take, or a float that is not finite
(`property-type`, dropped); text that is not valid UTF-16 (`property-text`, degraded, read
with replacement characters); an iProperty stream that cannot be read (`properties-unreadable`,
dropped); when the object is larger than the 65536 bytes (compact JSON) SolidCraft keeps under
one tool's key, the largest values are left out one by one until it fits
(`property-too-large`, dropped). The corpus (10711 parts) has none of these:
the largest object is 22 KB.

**The user's choice** (plugin option `file_properties`, "iProperties", a
string with `oneOf`): `default` "Map to design properties" (the above: design properties,
the component's fields and free properties, and the tool key), `inventor` "Inventor names
only" (only `com.autodesk.inventor`; the design properties and the component's properties stay
empty), `none` "Don't import" (no metadata and no component properties; one `info` item
`properties-not-imported` says how many iProperties were left out). The part is its one
component whatever the option. Another value is refused (`options.file_properties`). The form opens with the default
each time unless the user ticked "Remember these options" (SolidCraft 0.50.0), and "Restore
defaults" there is the reset.
`autodesk2sc` takes the same option with `--option file_properties=VALUE` (`content` is
`--as-plugin` / `--exact-only`), read by the same code (`iprops::Options::of`).

**The user's mapping** (owner's decision, 2026-11-22; not dropdowns in the form): a file
`inventor-import.json` in the folder of the opened part says where each target comes from. The tables above are its defaults; "reset" is deleting the
file. The plugin reads it with the `input_folder` permission (one approval at Install; an
importer reads nothing above its file's folder, so only that folder counts). The offline
editor `mapping/inventor-import-mapping.html` writes it (README). One example:

```json
{
  "format": "inventor-import-mapping/1",
  "iproperties": {
    "part_number": "Part Number",
    "project": {"set": "Inventor User Defined Properties", "name": "Order"},
    "license": null,
    "material": "None"
  }
}
```

- `format`: exactly `inventor-import-mapping/1` (a later format gets another number).
  Required. No other top-level key besides `iproperties`.
- `iproperties` (may be left out: all defaults): one entry per target, a target left out has
  its default. The targets, what they fill and their defaults:

| Key | Fills | Default |
|---|---|---|
| `part_number` | design property and component field `part_number` | `Part Number` |
| `description` | design property and component field `description` | `Description` |
| `revision` | design property and component field `revision` | `Revision Number` |
| `project` | design property `project` | `Project` |
| `author` | design property `author` | `Author` |
| `organization` | design property `organization` | `Company` |
| `license` | design property `license` | none |
| `material` | component field `material` | `Material` |

- A value is one of: `null` or `"None"` (the target stays empty); `{"set": SET, "name":
  NAME}` (owner, 2026-11-22: iProperties by set, as Inventor addresses them), the iProperty
  of key NAME in the set SET, both exactly as kept under `com.autodesk.inventor` (above): SET
  one of `Inventor Summary Information`, `Inventor Document Summary Information`, `Design
  Tracking Properties`, `Inventor User Defined Properties` (`iprops::set_names`); NAME an
  established name, a custom property's dictionary name (the first of a name; the second is
  `NAME (id N)`), or `id N` for one known by its id only; both non-empty text, exact case. Or
  the shorthand, a standard iProperty by the name Inventor shows, which means the set
  FORMAT.md section 7 establishes for it: the 16 that hold text, `Author` (Summary 4),
  `Category` (Document Summary 2), `Comments` (Summary 6), `Company` (Document Summary 15),
  `Description` (Design Tracking 29), `Designer` (Design Tracking 41), `Keywords` (Summary
  5), `Manager` (Document Summary 14), `Material` (Design Tracking 20), `Part Number` (Design
  Tracking 5), `Project` (Design Tracking 7), `Revision Number` (Summary 9), `Subject`
  (Summary 3), `Title` (Summary 2), `Vendor` (Design Tracking 30), `Web Link` (Design Tracking
  23); these names and `None` are matched ignoring ASCII case (they differ in more than case,
  so no other one can be taken). Not offered as a shorthand (they are reached through their
  set): Creation Date, Estimated Cost and Density (not text), File Subtype, Saved With and
  Appearance (written by Inventor or a style of the model). The shorthand list is
  `iprops::PICKS`; the editor's copies of it and of the set names are checked against
  inventor-core by a test.
- Through a set any value is taken, as text the way a free property of the component is
  (above: numbers as written under the tool key, `2.5`; dates as UTC text; booleans `true` /
  `false`), so a number or a date can fill a target too. A shorthand takes text only, as the
  default mapping.
- Not found (the part has no such set, or no such key in it): the target stays empty, one
  `info` item `property-not-found` per target, subject `SET: NAME` ("the design property
  project left empty: the part has no iProperty "Order" in Inventor User Defined Properties",
  or "... the part has no set Some Add-in"); the import goes on. A set name the reader does
  not know is not an error of the file (another part may hold it): it is not found.

Rules: one iProperty may fill several targets. A target set to none stays empty. An
iProperty that a target takes and that has no text value in the file (missing, white space
only, or not text) leaves the target empty, as in the default. A value SolidCraft would refuse
is one `property-not-mapped` item per target. The free properties follow the choice: every
named iProperty with a value is a free property of the component unless it fills one of the
component's fields (`part_number`, `description`, `revision`, `material`) by the user's
choice, matched by set and key (a value taken through its set too); so with `part_number` =
`Title` the Title is the component's
part number and not a free property, and Part Number becomes one (nothing is given twice,
nothing disappears from the component).

**Reading the file.** Only with `file_properties` = `default`; with `inventor` or `none` it is
not looked for (those map nothing). The plugin asks `source.size("inventor-import.json")`
first (it answers none for a missing file; a `source.read` of a missing file would end the
import, WORKING-NOTES), the exact name, and reads it only when it is there. `autodesk2sc part.ipt`
reads `inventor-import.json` beside the part the same way, `--mapping FILE` reads that file
instead (one that is not there is an error of the command), `--no-mapping` reads none. So the
batch scripts, which run the installed plugin once per part, use the file of each part's
folder. Without the `input_folder` approval that first `source.size` ends the import, and the
plugin cannot find out beforehand whether it has the approval (WORKING-NOTES); how a part imports then is the owner's decision (open).

- No file: the default mapping and nothing in the report.
- A file that is used: one `info` item `mapping-file-used`, subject the file, "the iProperties
  were mapped as inventor-import.json says".
- A file that cannot be read, is larger than 64 KiB, is not UTF-8 JSON, has another `format`,
  an unknown key, an unknown target or a value that is none of the above (`{"custom": ...}`
  included): never silent and
  never a partly applied mapping. The whole file is set aside, the part gets the default
  mapping and one `degraded` item `mapping-file-invalid` names the file and the first problem
  ("iproperties.material: "Steel" is not an iProperty name ..."). The import goes on (the
  user still gets the part).

## Assemblies: finding the files (decided 2026-11-22)

`inventor_core::assembly` reads an assembly's list of referenced files (FORMAT.md section 8,
"Reading it"); `inventor_core::finder::find` finds them. The search is one function over a
`Folder` ("what a folder can answer": `resolve` a path, `named` files of a name or "cannot
list", `read` a file); the command line and the plugin differ only in the folder they give it.

For each reference of an assembly at folder D:

1. A document kept inside the assembly (`**…*LocalDocs*KEY*NAME`): found inside the file when
   it has the storage `LocalDocs/KEY`, else missing. No folder is asked.
2. **The stored path**, taken relative to the folder of the assembly's own stored path (same
   drive or share only; names compared ignoring case) and applied to D. Found there: done (the
   internal name is not compared; on the corpus such a file has the stored internal name in
   99.76 %).
3. **Beside**: D + the file name.
4. **By name** (only a folder that can list): every file of that name in the project. With the
   one beside it: the candidates, nearest first (steps up and down from D). One candidate:
   found. Several: each candidate's own internal name (guid B of its `UFRxDoc`) is read; the
   nearest one that carries the reference's internal name is taken (several carry it: copies of
   one document, any is right). None carries it: **ambiguous**, the nearest taken.
5. Otherwise missing, with the paths tried. When a wider folder is given (the project on disk
   for the plugin's reach), the reference is looked for there too: found there it is **not
   reachable** (below the opened assembly's folder or outside it), else missing.

Sub-assemblies that are found (or taken from an ambiguous choice) are read and searched the
same way from their own folder; each file is listed once; a reference back to an assembly
above it is marked as a cycle and not followed.

The two folders:

- **Project** (`finder::Disk`, `autodesk2sc --references --reach project`): the project root is
  `--root` when given; else the nearest folder at or above the assembly that holds an `.ipj`;
  else the assembly's folder. Names are matched ignoring case in folders and files (the files
  come from Windows). `--root` wins over an `.ipj` below it because on the corpus taking the
  `.ipj` folder as the root loses 102 references (a library or Content Center folder beside
  the project's folder). The project file itself is not read (its workspace and library
  paths are not decoded).
- **Plugin** (`finder::PluginReach` over a `finder::Source`, `--reach plugin`): only below
  the opened assembly's folder, only a known path (step 2 when it stays below, step 3), the
  file name's case ignored when exactly one file of that folder matches, folder names exact,
  no `..`, no listing (WORKING-NOTES "Assemblies"). On the command line the host's rule is
  imitated by `finder::DiskSource`; the plugin's `Source` is `finder::HostSource` over the
  host's `source.resolve`, `source.size` and `source.read` ("Assemblies: the plugin"). It
  must never ask for a path it was not given by `resolve` (a refused call ends the import).
  The plugin has no wider folder to look in, so a reference whose stored path leaves the
  opened folder (it climbs above it, or lies on another drive) is **outside**
  (`Outcome::Outside`, only in a bounded folder, `Folder::bounded`): not tried, and reported
  as `part-not-reachable` with what the user can do.

Each assembly file is read once: `finder::find_with` hands its bytes to the caller while
they are there (the occurrences are read from the same read).

Loss items: `part-not-found` (with the paths tried), `part-not-reachable` (where it is, or
where the assembly keeps it, why the plugin cannot read it, and "Open the assembly from a
folder that contains its parts, or import it with the command line or the batch script"),
`part-ambiguous` (how many candidates, which one was taken); the text is `finder::loss`.

## Assemblies: occurrences and placement

`inventor_core::occurrences::read` gives the occurrences of one assembly as a flat list (FORMAT.md
section 8, "After the list" and "Occurrences"); `autodesk2sc X.iam --occurrences [--check] [--root
DIR]` prints them as JSON with the sub-assemblies followed down (the finder's tree: each file
once, a cycle marked).

**The list** is the blocks of `UFRxDoc` that stand for an occurrence (kind 0 or 2, not the
block of a factory behind a member), in their order. Each block names its document by the
`id` of a reference and carries the `occurrence id`; everything else is joined to it:

| What | From | Joined by |
|---|---|---|
| document | the block's `reference id` → the entry of the list of references; 0: no document (`Placed::NoDocument`: weld bead, wire, virtual component) | - |
| placement | `232792bc` | `occurrence id` |
| flags, label, pattern, box | `90874d61` and its component record | the placement's `index` (from 2015), the component record's `occurrence id` (up to 2014, and when the index names another node) |
| the name the browser shows | `767a2031` | `occurrence id` |

**The transform.** `Placement { rotation, translation }`: a point p of the placed document,
in its own coordinates, as a column vector, in mm, stands in the assembly at
`rotation · p + translation`. `rotation[i]` is row i of the stored matrix (cells 4i to
4i + 2), `translation` is cells 3, 7, 11 times 10 (the file stores cm). Through a
sub-assembly: `outer.then(&inner)` = rotation `R_outer · R_inner`, translation
`R_outer · t_inner + t_outer`. A matrix whose rows are off unit length or square by more
than 1e-6 is not taken: the occurrence has no placement and says why (none in the corpus).
A mirror image (determinant −1) is kept and reported (`mirrored`; none in the corpus).
What SolidCraft's `assembly.occurrences` wants (column-major, WORKING-NOTES) is the
transpose of the row-major 4 × 4 ("Assemblies: the design").

**The name**, in this order: the browser's entry; the occurrence's label; the block's
`name`; the default rule (the reference's display name, else its file name without
extension, `:`, the block's `instance`), which is presumed. Every source the file holds is
kept in `Names`, and `name_from` says which was taken. Of 66177 occurrences with a document
all but 13 have a browser entry; where the file holds a second source it equals the
browser's name in 63018 and differs in 3146 (the default rule in 2667 of them: the browser
shows the display name of the placed file itself, which the list of references does not
carry; the label in 479).

**Flags** (of `90874d61`; none when the occurrence has no such node: 157 in the corpus, the
144 occurrences without a document of releases up to 2014 and the 13 without a placement): suppressed (0x100; confirmed on a family assembly whose
table switches parts), pattern element (0x04000000; confirmed: every occurrence a pattern
element names has it and no other, 8369 of 8369) with the pattern's node and the element's
number, grounded (0x02000000; **presumed**). Visibility is not read (not found).

**Named reasons, never a guess:**

- release 2007: the blocks are not decoded; releases before 2011: the occurrence nodes are
  not decoded (4 assemblies of the corpus): the file has its list of references and no
  occurrences;
- blocks that do not read as FORMAT.md frames them: the reason says which block and where
  (none in the corpus from 2009 on);
- an occurrence whose block names a reference the list does not have, or a placement no
  block names: `Placed::Unknown` with the reason (none in the corpus);
- a block without a placement node: the occurrence is listed without a placement (13 in
  the corpus, all with a document).

**The check** (`--check`; a help for the reader's own verification, the real one is "Checking
an assembly"):
per occurrence the box the assembly stores for it against the solid stored in the part, and
for a sub-assembly against its own occurrences placed. Results: `equal` (within 0.01 mm of
the points on the solid), `within bounds` (larger than those points, no larger than what
the faces can reach: neither confirmed nor contradicted), `differs` (how), `not checked`
(why). The numbers are in FORMAT.md "The stored box against the document".

## Assemblies: the design

`autodesk2sc X.iam -o DIR [--root DIR] [--no-run | --check-only]` (`inventor_core::assembly_design`:
`read` reads the files, `write` makes the document; `inventor_core::assembly_check` opens it in
SolidCraft once before it is given, "Assemblies: the plugin") writes `NAME.document.json`,
one `PART.step` per part placed (` (2)` and on when two parts share a name),
`NAME.report.json` and, unless `--no-run` or `--check-only`, `NAME.sc` and the measure
`NAME.measure.json`. The files are found as
"Assemblies: finding the files" says, project reach. **The document is the only route**: no
command script is written for an assembly (the plugin returns a document; a script would only
repeat it). `autodesk2sc PLAN.json --plan` makes the same design from a plan written by hand (tests).

**Structure**, copied from what SolidCraft's own STEP import makes of an assembly
(WORKING-NOTES "Assemblies"):

- one component per **assembly file**: the opened one at the top (`parent: 0`, its one
  occurrence `NAME:1` at the identity, grounded), each sub-assembly file once, its `parent`
  the assembly that places it first (walked from the top, in the file's order);
- one component per **part file** (each file read once; two files of one name stay two
  components), its `parent` the assembly that places it first, holding one import feature
  with the part's stored solid as STEP (`inventor_core::Source::reference`), named after the part,
  and the component properties as the part importer sets them (`document::component_object`).
  On the command line route and with the plugin's option `content` set to `exact` that is
  all (`assembly-parts-as-solids`, info); with the plugin's other choices the component holds
  the part's feature history instead when it holds ("Assemblies: parts with their history").
  The part's document metadata is not carried over;
- one **occurrence per occurrence of each assembly file** (`component`: the part's or the
  sub-assembly's component; `parent`: the component of the assembly file it stands in; `name`:
  the reader's name, trimmed, or `COMPONENT:N` when it has none). A part placed 20 times is one
  component and 20 occurrences; a sub-assembly placed twice is one component whose own
  occurrences show up under each placement (SolidCraft composes the transforms down the
  tree, as `Placement::then` does);
- **one rigid group** (`assembly.rigid_groups`, named after the assembly, in the top
  component) with every occurrence but the top one, as the STEP import holds its placements;
  an occurrence whose (presumed) grounded flag is set is also `grounded: true`
  (`occurrence-grounded-presumed`, info).

**The transform** is SolidCraft's `transform[j][i] = rotation[i][j]` (j < 3),
`transform[3] = [t, 1]` in mm: the transpose of the reader's row-major placement
(`assembly_design::transform`). The rotation is first made exactly orthonormal (Gram–Schmidt;
the reader takes rows within 1e-6, SolidCraft refuses more than about 1e-7). Proven by
`tests/test_assembly_design.py`: `bar.ipt` turned 90° about x and shifted 500 mm in z
measures at x [−518.52, 518.52], y [−15, 15], z [372.40, 640.00], as calculated by hand; a
sub-assembly turned about z and shifted moves its parts likewise.

**Left out, each a loss item gathered per reason with the count and the first names**:
`occurrence-suppressed` (info: not placed, as Inventor shows it), `occurrence-mirrored`,
`occurrence-no-placement`, `occurrence-no-document` (weld bead, wire, virtual component),
`occurrence-unknown`, `occurrence-other-document`, `occurrence-over-placements` (SolidCraft
walks at most 100000 placements of a design and leaves the rest out without a word: the top
assembly's occurrences, in the file's order, are kept while what each brings, itself and every
placement below it, still fits, the others left out whole; `assembly_design::MOST_PLACEMENTS`),
`part-no-solid` (the stored solid cannot be
carried over: the reader's reasons), `part-solid-refused` (SolidCraft does not import the
part's solid: its reason) and `part-over-budget` (the plugin's limits do not pay for the part:
which limit and why; both in "Assemblies: the plugin"), the finder's `part-not-found` / `part-not-reachable`
(occurrences left out) and `part-ambiguous` (the nearest taken and placed), `document-inside`
(a document kept inside the assembly), `assembly-cycle`, `assembly-unread` (a sub-assembly
whose occurrences do not read is placed empty). Pattern elements are placed as plain
occurrences (`occurrence-pattern`, info, once). Always: `assembly-constraints` (degraded: the
occurrences stay where the file has them), `assembly-properties` (info). The features made
in the assembly files are named one by one (`assembly-feature-not-imported`; "Assemblies:
features of the assembly").

**The report**: `totals` (occurrences of all assembly files, `placed`, `left_out` by code,
`parts` placed, `parts_read`, `sub_assemblies`, `files_missing`, `files_ambiguous`,
`parts_refused`, `parts_over_budget`, `bodies_placed`), `route` ("command line" or
"plugin"), `check` (`outcome`: opened / parts left out, not opened again / nothing placed /
not opened, with `why`; `designs_opened`, `seconds`, `bodies`, `refused` with SolidCraft's
reasons, `as_surfaces`), `parts` (name, file, STEP file, solids, `tolerance_mm`, `blocked`
or `left_out`),
`instances` (every body placement: the path of occurrence names as SolidCraft names a placed
body, `top:1/sub:2/pin:1`, the part, rotation by rows and translation in mm composed down the
tree; the expectation of the assembly check; `changed`: the entry of the report's
`changed` when features of an assembly changed that occurrence), `changed` (per occurrence
that features of an assembly changed: the assembly file, the path of occurrence ids from it
down, and the solid that file stores for it, `step` beside the design as
`NAME.changed-K.step` with `solids` and the tolerance, or `blocked` with the reasons),
`document.bytes`, `rebuild` (ok, message, seconds, bodies) and `loss`. `totals` has
`assembly_features` (features, of them removing, adding, no_body; reference geometry;
unread; changed_occurrences placed), null for a plan that names none.

## Checking an assembly

**A design larger than SolidCraft opens by default**:
SolidCraft 0.49.1 opens design files up to 256 MiB unless the user raises the limit
(Preferences > General > Largest file to open; `--max-file-size`), and refuses a larger one
with that advice. The design holds the STEP text of each placed part once, so the crash-test
dummies of the NHTSA sets come to 277 to 676 MB (a skin of 67 MB, approximated faces of 0.5 mm,
and twenty more of 4 to 21 MB). The command line names it: item `design-over-open-limit`
(degraded, `budget::DESIGN_OPEN_LIMIT_BYTES`), with the size and where to raise the limit;
the design is written as it is. The importer's own opening and the check open it with the
default limit, so neither opens it (constraints "not written: SolidCraft gave no answer",
check ASSEMBLY DIFFERS "SolidCraft did not open the design"). The plugin never comes near it
(its memory ceiling is 128 MiB).

`tools/check.py` checks every `.iam` under its folders after the parts (`tools/check_assembly.py`;
`--no-assemblies`, `--only-assemblies`, `--assembly-sample N`; `tools/corpus.py run` checks both
kinds, each counted and reported apart). An assembly has no stored solid of its
own, so the reference is put together per placed body:

1. `autodesk2sc X.iam -o DIR --root SET --no-run` writes the design and the report; `SET` is the
   assembly's set (the first folder below the given folder, two below `github`). When
   SolidCraft does not open that design in step 4 (a part's import feature fails), the design
   is written once more with `--check-only`: the importer's own check leaves out the parts
   SolidCraft refuses (`part-solid-refused`, which makes the assembly INCOMPLETE), and that
   design is checked. **A part SolidCraft refused when measured alone** (step 2: its STEP
   text "STEP import: no bodies ...", not a body without a volume) fails as an import feature
   in the design too: the check gives such parts to the importer
   (`autodesk2sc --check-only --refused FILE`, `{"parts": {STEP SHA-256: SolidCraft's words}}`,
   `check_assembly.refused_alone`), which leaves them out before its first opening
   (`part-solid-refused`, "... (measured alone: ...)"), and the check does not open the
   `--no-run` design first. That saves the opening that would find them (two for an
   assembly without constraints: the check's and the importer's). Not for a design over
   SolidCraft's open limit (the `--no-run` report names `design-over-open-limit`): its first opening refuses the file for its size before any part, and without
   the parts it may fall below the limit and be opened for minutes (`472-0000`: 273 MB, 252 MB
   without them); it is opened with them and named. The plugin has no such
   answers and keeps its order (it learns them by opening the design). An assembly without
   such a part costs one opening.
   An assembly with constraints to make (`totals.constraints.to_make`) is written once more
   with `--check-only` in any case (only the importer's own opening makes them). **One opening
   then serves the importer's proof of the joints and the check**: the check
   measures the parts (step 2) and foresees its commands of step 4 on the design without
   constraints, `joint.list` appended, and gives them as `--check-also FILE`. The importer's
   opening of the design as handed over (`assembly_check::Host::joint_conflicts`) runs them in
   place of `joint.list` alone, as the check runs them (`solidcraft-cli run --results`, without
   `--allow-errors`), takes the conflicts from the last reply and writes `NAME.check.json`
   (`document_sha256` of the bytes opened, `commands`, `build`, `replies`, `seconds`). The
   check takes those replies for its step 4 only when its document has that SHA-256, the
   commands it now reckons on it are those (in order) and its SolidCraft build is that one
   (`check_assembly.shared_replies`): the same bytes, the same commands, the same program, so
   the same replies it would get itself. Anything else (joints dropped or parts left out, so
   another document; other bodies chosen; the run failed: a failed feature or a body name not
   foreseen, the importer then asks `joint.list` alone with `--allow-errors`) and the
   check opens the design itself, as `--recheck` always does. The importer's conflicts and
   design do not change: without a failed feature `--allow-errors` changes no reply, and the
   commands before `joint.list` change nothing in the design. Its cache keeps that answer
   under `assembly joints at open with the check's commands SHA` (SHA of the commands and the
   build); an answer kept under `assembly joints at open` alone still serves the proof (the
   check then has its own answer kept or opens the design).
2. **Each part's STEP is measured alone** (`solidcraft-cli eval PART.step`), once per STEP text:
   the answer is kept in the check's cache (`out/cache/BUILD/assemblies/part-SHA.json`) and
   shared by every assembly that places the part; a part SolidCraft cannot measure (no volume,
   STEP refused) leaves its placements "not compared". Such a part counts in the body count
   as the bodies SolidCraft lists of its STEP alone (closed or not), not as its stored solids:
   the two differ where SolidCraft reads pieces as one body.
3. **Expectation of each placed body** (report `instances`, rotation R by rows, translation t):
   volume and area of the part's body unchanged (relative 1e-6), centre of mass at R·c + t
   (1e-3 mm), and the box as "bbox only": equal to the moved box of the part's box when R maps
   axes onto axes, else the body must lie inside it; no box for the bodies of a part whose
   STEP holds a face without bounds (WORKING-NOTES "Reading our STEP"), and for those of a
   STEP with a spline face a slack of 1e-4 of the body's box diagonal beyond the 1e-3 mm
   (`BOX_SPLINE`: SolidCraft's box of such a body can stop short of it, differently where it
   stands; an error of orientation that the centre of mass does not show moves the box by a
   share of the body's size). A body that needed the slack is counted (`bodies.box_slack`)
   and named in the row's notes; a body built by its part's history gets none. **A part whose stored solid may be off
   the true part** (the report's `tolerance_mm` > 0, with `approximated_mm3` and `gap_mm`:
   `oracle::Tolerance`) is compared, where it is not equal so, within the limits of the parts'
   check (`oracle::Limits::widened`, "Approximated faces"; `check_assembly.widened_limits`,
   per body with the part's tolerance): such a body is right, counted in `bodies.
   within_tolerance` and named in the row's notes, and the verdict stays EXACT or INCOMPLETE.
   SolidCraft measures such a solid differently where it stands (WORKING-NOTES). The gap
   SolidCraft itself reports between a stored body's edges and faces, which widens the parts'
   area limit, is not used here: the parts' measures kept by the check do not hold SolidCraft's
   notes, and keeping them would mean measuring every part again. **A placed body SolidCraft
   cannot measure** (no volume; its words, e.g. "the integrator's step control cannot meet the
   accuracy") is not compared: `bodies.not_compared`, `not_measurable` by reason, and the row
   is INCOMPLETE ("placed bodies not compared: SolidCraft could not measure them where they
   stand, the part alone it measures"), never DIFFERS.
4. **The design is opened once**: `solidcraft-cli run SCRIPT --in NAME.document.json --results`
   with `inspect.measure {names_only}` (every body counted, nothing measured) and
   `inspect.measure {bodies: [...]}` for the bodies chosen in 5. Each body is named as SolidCraft
   names it (`check_assembly.design_names`): over the import features in document order, each
   body takes the first free name of `BASE`, `BASE (2)`, `BASE (3)`, ..., BASE the import's
   own name (its first body's name alone); two part files of one name, of two bodies each, give
   `X`, `X (2)`, `X (3)`, `X (4)`, never `X (2) (2)` (WORKING-NOTES). Every import feature
   counts, also one whose part SolidCraft lists but does not measure alone (a body without a
   volume): its bodies' names are kept with that answer (`names`) and take their place in the
   order, though they are never compared; the first placement of a component, walking the
   document's tree in its order, by that plain name, every other one `NAME (top:1/sub:2/pin:1)`
   or `"NAME"@occ[10/15]` (occurrence ids; a `"` in NAME after a backslash). When the names were not foreseen the design is asked
   once more with the names it gave.
5. **Which bodies are measured**: SolidCraft's measure is a mass integration per placed body,
   as long as the part's own, so a whole large design cannot be measured within the limit. The
   cost of a body is its part's measure time less 0.4 s of start, halved (SolidCraft measures
   the bodies of one call side by side); opening is reckoned at 5 s + 4 s per MB of document;
   at most half of what `--timeout` leaves after opening is spent measuring, one placement of
   each part before a second placement of any (`check_assembly.choose`). **Only the assembly
   decides it**: the parts' measure times are those kept with their answers, the same whether
   a part is measured now or its answer is kept, and the parts' own measures are not reckoned
   in, never the time a run has left (a first run and a cached one measure the same bodies).
   **A part whose measure did not finish** in an earlier run
   (marked, `part-SHA.timeout`), or that another assembly of the same run was measuring and
   marked when it ran out, is not measured again: its placements are "not compared"
   ("its measure alone did not finish within the limit in an earlier run (not tried
   again)"), as a part SolidCraft does not measure, and the assembly is checked with the rest
   (INCOMPLETE at best) instead of running out of time. Such a mark is kept
   by `--only-timeouts` (a part's measure is one call that keeps nothing between attempts: a
   retry would only repeat it) and cleared by `--retry-timeouts`, `--no-cache` or a longer
   `--timeout`. A first run whose parts take long can run out of time instead:
   TIMEOUT, below. (Reckoning the parts in at half their summed times measured nothing of the
   229 bodies of `A-Platform`, which a cached run measures in a minute.) Every other body is **placement only**: its transform in
   the document, composed down the tree, against the report's composed placement (this checks
   the writer, not SolidCraft's placing, which every measured body checks).
6. **Completeness**: the report's `totals.left_out` by code; `occurrence-suppressed` does not
   make an assembly incomplete.

Verdicts (counted apart, never in the parts' numbers): ASSEMBLY EXACT (every occurrence placed,
every body as expected), ASSEMBLY INCOMPLETE (what is placed is right; occurrences left out,
placements not compared, or placed parts that a feature of the assembly changed, by reason), ASSEMBLY DIFFERS (a body missing, extra, elsewhere, with
another volume or area, or SolidCraft did not open the design), NO REFERENCE (nothing placed, or
no part measured), TIMEOUT (over `--timeout`, default 300 s: the time the assembly's own
processes ran, waiting for one of the check's process slots not counted; processes killed; a
part or design that ran out of time is marked in the cache and not tried again unless
`--retry-timeouts`; so is the importer's call, and the input of
its own opening named in its `running` file, each when that one call ran 80 % of the limit;
an assembly that runs out of time again in `--only-timeouts` or `--retry-timeouts` is marked
whole, and the next run lists it as TIMEOUT at once with that reason, until the next retry
clears the marks; the marks hold for a rebuilt importer too), ERROR. TIMEOUT is the check's time limit by the wall clock, not a finding on the design: the
row says so ("the check's time limit (wall clock), not a finding on the design"), and it can
differ between a first run and a cached one (kept answers take no time) or between machines;
compare it apart from the verdicts. Loss codes (constraints, features, parts as solids) are counted in
"What blocks the most assemblies", not as verdicts. Reports: `check-assemblies.md`, `.html`,
`.json`, `.run.json` (importer hash, SolidCraft build, `--plugin`, time; `--only-timeouts`
mixes rows only of the same) and `check-assemblies.log` (each kind has its own log, which
`tools/progress.py` reads by that kind's verdict words); when parts ran too,
`check-report.md` and `.html` begin with a summary line per kind ("Parts (.ipt)", "Assemblies
(.iam)") and have a section for each. `check-report.json` stays the parts' list.
`tools/record_run.py` records the assemblies as the block `assemblies` of the run (never added
to the parts' counts); `tools/check.py` `KINDS` lists the kinds, so drawings will be one more.

**What the plugin would give** (`tools/check.py --plugin`): each assembly is imported a second
time with `autodesk2sc X.iam --as-plugin` (the plugin's code: its reach, its limits, its check; next
section) and that design is checked by steps 2 to 6 with a time limit of its own. The row gets
`plugin` (the same verdict words, `left_out` by reason, `gives`: the plugin's own word); the
report a second summary line, the cross table of the two routes, the occurrences the plugin
leaves out by reason, and a column "Plugin would give" in the list. No verdict of the first
route changes. `tests/test_check_assembly.py` checks both on plans made by hand.

**Occurrences that a feature of the assembly changed** ("Assemblies: features of the
assembly"). The assembly file stores the occurrence's solid after its own cuts and holes. The
report names the placement (`instances[].changed`) and gives that solid as STEP
(`changed[].step`, in the part's coordinates). The design places the changed solid
("Assemblies: the changed solid placed"): the report's instance has `placed_as` (the entry of
`changed` whose solid stands there; its `step` is the import feature's file beside the
design) and the expectation of that placement is that solid, measured alone and moved by the
placement, compared as every body is (`check_assembly.source`, `facts`); the row's
`by_features.placed` counts them. A placement still placed as its part (a changed solid not
read: releases 2011 to 2013, the plugin's limits, an occurrence not placed; or one SolidCraft
does not import: the importer's own opening finds it and places the part) is compared with
its part, so a wrong placement stays DIFFERS, and its changed solid, measured alone as a part
is (kept by its text), is compared with the part's stored solid measured alone: same number
of bodies, volume, area, centre of mass and box, exact or within the tolerance of either
solid (`check_assembly.by_features`). Such a placement whose two solids differ is counted
apart (`bodies.by_assembly_feature`, the row's `by_features`: placements, differ, equal,
not_compared by reason, an example) and the assembly is ASSEMBLY INCOMPLETE, never EXACT:
"N placed bodies differ from their part by an assembly feature". One whose changed solid is
not read (releases before 2014, the plugin's route, a solid SolidCraft does not measure) is
"changed by an assembly feature, not compared" and INCOMPLETE as well. The report's "What
blocks the most assemblies" lists both reasons, and a line counts the bodies and assemblies.

## Assemblies: the plugin

The plugin's entry opens `.iam` as well as `.ipt` (`autodesk-import/plugin.json`,
`crates/autodesk-plugin/src/assembly.rs`). The work is `inventor_core::assembly_import::import`, the
same code that `autodesk2sc X.iam --as-plugin` runs with the disk in place of the host's files and
`solidcraft-cli` in place of `evaluate`; the design is written by `assembly_design::write` as
on the command line. Each part follows the option `content` ("Feature history") as a part
opened alone does ("Assemblies: parts with their history", decided 2026-11-24); with `exact`
every part is its stored solid, and the item `assembly-parts-as-solids` names the option. The
option `file_properties` and the mapping file hold for every part: **the mapping file is the
one beside the opened assembly** (`inventor-import.json`, read as for a part), also for parts
in folders below it.

**Reach.** `finder::HostSource` stands between the finder and the host (`HostFiles`:
`source.resolve`, `source.size`, `source.read`): paths relative to the opened file's folder
with `/`; a path that is not plain (empty, `.`, `..`, a backslash, a drive, a control
character) is never asked; a file is read only after `size` answered for it (a `read` of a
missing file, like any refused call, ends the import whatever the plugin does with the
error); the opened file is read as `""`; nothing is read beyond the host's 1 GiB for one
import (the files not read are named: `files-unread`). Sub-assemblies are followed; each file
is read once. A file outside the opened folder is `part-not-reachable` with the sentence
above. Without the `input_folder` approval the host refuses the first file the plugin asks
for and ends the import with its own message, which names the permission ("permission denied:
input_folder: reading NAME beside the imported file needs the input_folder permission").

**The check before the design is handed over** (`inventor_core::assembly_check`, one code over a
`Host` that opens a design and says what SolidCraft made of it: `evaluate` in the plugin,
`solidcraft-cli run --allow-errors` on the command line). A part whose STEP SolidCraft does
not import does not make the design unopenable: its import feature fails, and
`solidcraft-cli` refuses to work on a design with a failed feature unless `--allow-errors`
is given. So:

1. the whole design is opened once, nothing measured (`document.inspect {"bodies": false}`
   for the timeline, `inspect.measure {"names_only": true}` for the number of bodies);
2. every import feature with an `error` is a part SolidCraft refuses (all of them show in the
   one opening): the part is left out, `part-solid-refused` with SolidCraft's reason and its
   occurrences counted and named;
3. the design is written again without them and opened once more (the design that is handed
   over has been opened without a failed feature);
4. an import feature whose `warning` says "imported as surfaces" is a part that is placed but
   has no closed solid: it stays, `part-as-surfaces` (info).

The report's first item says how it ended: `assembly-checked` (info: opened by SolidCraft, how
many bodies, what was left out), `assembly-unchecked` (degraded: SolidCraft could not be
asked, gave no answer, or the opening was estimated beyond the time the import has; the
design holds every part that was read, and a part SolidCraft refuses would show as a failed
feature), or `assembly-empty` (no part placed). The check never costs the design. Its budget
(`assembly_check::Budget::PLUGIN`): at most 3 openings and 400 s of SolidCraft's time,
estimated before an opening from the size of the STEP texts (`selfcheck::Budget::time_of_solid`)
and after it from the timeline's own `ms` (the plugin has no clock; the deadline is 600 s with
the time inside `evaluate` counted).

Why the whole design and not each part alone (both measured in the real plugin on an assembly
of 34 parts read, 10 MB of design, one part refused): the same fuel within the ladder's step
(20.3 to 21.6 billion against 18.9 to 20.3 without any check: 65 fuel for each byte staged),
the same time (45 s against 17 s without; SolidCraft's import of the STEP texts is the cost
either way); the whole design needs two calls where the parts need one for each, and only it
shows that the design the user gets opens as a whole.

**Limits** (100 billion fuel, 128 MiB, 600 s; `budget::Assembly`, shared with the part's
budget: the same counted work, `budget::spend`, and constants). The size of a file tells
neither fuel nor memory: 125 fuel a byte on one assembly, 6000 on another, where three springs
of 0.3 to 1.6 MB need 835, 167 and 50 million counted units (the tests of their faces against
their spline nets) and the search grids of one of them 117 MiB. So nothing is decided from
the sizes beforehand:

- of a file only what is read from it is taken out (`PartFile::open_segments`: an assembly
  file's three segments with the occurrences, a part file's stored solid, and the property
  streams; an assembly file of 33 MB held 60 MiB more when every stream was copied);
- the parts are read **the smallest file first**, each decoded, written as STEP and freed
  before the next; only the STEP texts are held (once: `write` moves them and the lists that
  hold them into the document, `give_back` returns them for the next writing; the document is
  staged and written in pieces of 1 MiB, never held as bytes);
- **fuel** (measured on 86 assemblies; the plugin cannot
  read its fuel): a running estimate of what was done, from what each part read held, and
  before each part what it may use. Done: 0.1 billion, 60 a byte of the assembly files, and
  for each part 9 million, 15 a byte of its file, 90 a byte its solid segment unpacks to, 250
  a byte of its STEP text and 500 a counted unit of spline work; the end (the design put
  together, staged for the check and handed over) 100 a byte of STEP text held and 1000
  bytes an occurrence. Fitted to the plugin's own fuel by bisection: estimate / truth over
  the 86 at least 0.98 (4 under, by at most 2 %, within the 3 % of the bisection), median
  1.24, 90 % 1.69, at most 2.28; over the 63 of more than 3 billion median 1.19, 90 % 1.56,
  at most 1.83 (the spread is the cost of a unit of spline work, 420 to 500 by part). The
  end measured 36 to 108 a byte on eight designs (100 taken). The estimates may fill 90 %
  of the limit. A part may use what is left less what the parts after it are taken to
  need (9 million and 1000 a byte of their files, the median of the parts above 1 MB), and
  at least a quarter of what is left: a small part with far more spline work than its size
  tells (a spring) does not take the larger parts' fuel, the last part gets all;
- **memory**: a part takes the larger of its file opened (3.0 a byte: its bytes and the
  packed solid segment copied out of them; 2.7 measured on a file of 14.7 MB that is nearly
  all segment) and its solid read and written (4.0 a byte the solid unpacks to, 0.7 a byte of
  search grids, 1.7 a byte of STEP text), and 1 MiB: over the 25 000 parts measured
  (allocator counts in a probe build) estimate / truth for parts of more than 2 MiB at least
  0.998 (2 at 0.998), median 1.54, 90 % 1.93, at most 2.8 (above 10 MiB: median 1.37, 90 %
  1.61). A segment that may not unpack whole is unpacked up to its limit beside its packed
  data, so its limit is also (room less 1.2 a byte of the file) / 3; a Zstandard frame larger
  than the limit is not decoded (its header tells the size). In use besides a part: the
  texts held, 2 MiB and 2.5 KiB a part (measured at most 4.7 MiB with 1347 parts). The
  plugin's memory never shrinks and **freed memory is not always used again**: while a part
  is read it grew by up to 0.6 of the part over the memory it had (49 MiB free inside,
  19 MiB grown), and up to 1.4 of the part and 5 MiB over what was in use; with both the
  growth was never more than 2.6 MiB beyond them, and 4 MiB are kept for that. So before
  each part the room is the smaller of (124 MiB less the memory now) / 0.6 and (124 MiB less
  what is in use less 5 MiB) / 1.4. **The memory now is read** by the plugin
  (`memory_size(0)`, `Reading::memory`); `autodesk2sc --as-plugin` cannot read it and takes the
  estimate (what was in use and 1.4 of each part read and 5 MiB), so near the memory limit
  the check's plugin column may place a part the plugin leaves out. The texts held and 4 MiB
  for the end (the design in pieces of 1 MiB, the report: measured at most 2 MiB) must fit
  as well;
- a part's file that does not fit the room opened is not read; a solid segment that would
  unpack beyond what the room or the fuel allows is not unpacked; beyond either allowance
  while it is read (its spline work, solid and STEP text count against both:
  `budget::allow_at_most`, `hold_solid`, `hold`, `text`; the STEP writer writes no more)
  the work is **ended where it stands** (`budget::stopped`), what was read of the part is
  thrown away, and the next part is read. A part opened alone is read under `budget::allow`;
- after each part what it held is fed back (`Assembly::read`: its file, solid, text, grids
  and work), and only what is ahead is estimated. `details.budget` holds the estimates of
  fuel and memory and the memory read (`memory`).

**The defined outcome when an assembly does not fit: the design without the parts the limits
do not pay for**, each left out as `part-over-budget` (dropped) with the limit and the
reason (more work than was left for one part; more memory for its solid and grids; its solid
too large for the memory left; the estimate at the limit) and its occurrences counted and named; the
summary says how many. Chosen because the alternative is no design at all (SolidCraft stops
the plugin at a limit and gives nothing), and smallest first because it keeps the most parts
and loses the few that cost the most. `details.budget` holds the estimates.

**The report** stays within the host's limits (`assembly_import::report`, tested): at most
4000 items, summary 240, title 120, subject 256, message 1024 and code 128 characters and
bytes, 1 000 000 bytes in all; when it is larger the lists in `details` go first
(`details.cut`), then items from the end, and an item `report-cut` says how many.

**What the plugin cannot help.** A part whose STEP SolidCraft does not finish importing
costs the whole assembly: an `evaluate` cannot be ended, and without the check the returned
design does not open either (one screw of 23 faces in two corpus assemblies, WORKING-NOTES
"Assemblies in the plugin"). The estimates are safe, not exact: on the 86 assemblies measured 8 parts
in 8 assemblies are still left out that the limits would have held (the budget switched off,
the same assemblies import whole under the limits): 3 for the fuel estimate, 5 for the
memory one (WORKING-NOTES "Assemblies in the plugin").

`autodesk2sc X.iam --as-plugin [-o DIR]` writes the same design and `NAME.plugin.json` (`gives`:
assembly / assembly unchecked / nothing placed; the report as the user gets it);
`--as-plugin --no-run` is the plugin when SolidCraft cannot be asked. It reads only below the
assembly's folder, as the plugin does (`--root` is not used).

## Assemblies: constraints

A reader only: `inventor_core::constraints` and `autodesk2sc X.iam --constraints [--check] [--root DIR]`
give what the file holds; the writing is the next section. The bytes are in FORMAT.md
section 8, "Constraints and joints".

**What the reader gives** (JSON, one entry per constraint of the opened assembly; lengths
mm, angles degrees):

| Field | |
|---|---|
| `kind` | mate, flush, angle, tangent, insert, symmetry, motion rotation, motion rotation-translation, transitional, joint rotational / slider / cylindrical / planar / ball / rigid, projected reference (kind 11), add-in association (kind 12), unknown N |
| `name`, `renamed`, `number` | the browser name: the user's, or `Kind:number` for mate, flush, angle, tangent, insert (none for the other kinds: their default word was not seen) |
| `suppressed` | header flag `0x100` |
| `turned` | per side: its normal or direction is taken reversed (`0x400000`, `0x800000`) |
| `opposed_or_undirected` | insert: opposed (else aligned); angle: undirected |
| `explicit_reference` | angle: the third side is the vector the angle is measured about |
| `from_imates` | made by matching two iMates |
| `value` | the offset (mm), angle (degrees) or ratio with the parameter's name; none: 0 |
| `limits` | `lower`, `upper` when the file stores them (whether each is in use: `state`, bits `0x2` and `0x4`, not told apart) |
| `parameters` | every parameter with its role (joints: several) |
| `sides` | two; three for symmetry and for an angle with a reference vector |
| `owner` | add-in association: the text the node ends with (the add-in's id) |

Per side: `path` (the occurrence ids from the opened assembly down to the document that owns
the geometry; empty: geometry of the assembly itself), `occurrences` (the same by name),
`document` and `document_kind` (the file found for it), `geometry` (the copy the assembly
keeps: plane with origin and normal, line, direction, point, circle, cylinder; **in the
owner's own coordinates**, so a part's face is where the part's own design has it; a
projected reference's `curves` with their `id`: side 1 in the source part's coordinates,
side 2 in those of the sketch that holds them, FORMAT.md "Kind 11") and
`entity` (what the copy stands for: a face or an edge with the numbers of its name, work or
origin geometry with the feature's `index`, an iMate by name, or unknown with the reason).

A side stands in the assembly at the placements of its path composed outer · inner
("Assemblies: occurrences and placement") applied to the copy.

**`--check`** looks each side's entity up in the stored solid of its part
(`constraints::resolve` on `brep::named`): the face or edge that carries the name, as a
geometry of the copy's kind (a plane with the face's outward normal; an axis, a circle's
normal and an edge's direction take the copy's sense, the solid has none for them). When
several entities carry the name (a face cut in pieces, a swept face whose end is not named),
the one equal to the copy is taken and the side says `picked_by_copy`. Then the constraint is
measured twice, on the copies and on the entities from the solids, each placed by its path:
`length_mm` and `angle_rad` away from what the kind asks (`constraints::residual`; the rules
per kind are in FORMAT.md "What the kinds mean on the geometry"); `holds` within 1e-4 mm and
1e-6 rad.

What resolves in a stored solid: planar faces, the axis and the surface of cylinders and
cones, circles and lines of edges, a point on an edge (centre, middle, end), named through
sketch entities, holes, fillets and chamfers, shells, sheet-metal flanges and imported
solids. What does not: work and origin geometry (known by the feature's `index` in the part
or by the node in the assembly; the copy gives the geometry all the same), sides defined by
an iMate, cone, sphere and torus copies (not decoded), a handful of rare entry types.

**Proposal for the kinds not written yet** (the other mates and tangents, joints; mate,
flush, insert, axis mates, angle and tangent of a plane and a cylinder are written: next
section). The copy already is a pick: a
point on the face (the plane's origin, a point of the circle) in the part's coordinates, and
SolidCraft resolves a face or edge given as a point. So a constraint can be written from the
reader's output alone, also where the entity is not found by name; the name lookup is the
proof that the right entity was meant.

| Inventor | Sides | SolidCraft | Value, flags | Open |
|---|---|---|---|---|
| mate | plane, plane | `assembly.constraint.create` `mate` | `offset` = value | the sign of the offset against SolidCraft's |
| mate | line, line | `concentric` (two round faces or an axis); with an offset `distance` | `flip` from `turned` (aligned or opposed, only when side 1 is turned) | axes that are work axes or edges need a line snap |
| mate | point, line | `point_on_axis` | | |
| mate | point, plane; line, plane | relation `point_on_plane`, `line_on_plane` (`joint.create`) | offset | whether they take an offset |
| mate | point, point | none seen | | loss item, or a ball joint |
| flush | plane, plane | `flush` | `offset` = value | sign |
| insert | circle, circle | `insert` (two round edges) | `offset`; opposed or aligned → `flip` | whether `flip` means the same; "lock rotation" (presumed bit `0x2000`) has no counterpart seen |
| angle | two directions | `angle` (written: next section) | | |
| tangent | plane, cylinder | `tangent` (written: next section) | | round on round, cone, sphere, torus have no counterpart |
| symmetry | three planes | none | | loss item |
| motion rotation (ratio), rotation-translation | two directions | `joint.gear`, `joint.rack_pinion` | ratio | they relate joints in SolidCraft, faces in Inventor |
| transitional | | `joint.cam` perhaps | | 2 in the corpus: loss item |
| projected reference (kind 11) | the source's curves, the sketch's curves | none: a link between a sketch of one part and the solid of another, not a placement | | loss item, named (below) |
| add-in association (kind 12) | work geometry, faces, edges | none: no placement rule (it holds as a coincidence in 45 %) | | loss item with the owner's text |
| joint rotational, slider, cylindrical, planar, ball, rigid | two sides with a copy each | `joint.create` `revolute`, `slider`, `cylindrical`, `planar`, `ball`, `rigid` | their parameters by role, limits | written: "Assemblies: writing joints" |
| limits | | joint `limits` | lower, upper | which is in use |
| suppressed | | leave out, name it | | loss item or a suppressed joint |

Rules the writer must keep: creating a constraint in SolidCraft moves side `b`, so every
occurrence must still stand where the file has it afterwards (the assembly's check runs
after the constraints; one that moves a body is left out and named); a constraint that does
not hold in the file itself (about 1.5 % of the checkable ones: unsolved, conflicting or
suppressed) must not be written as if it did; a constraint whose side is not carried over is
a loss item with its name.

## Assemblies: writing constraints

`inventor_core::assembly_constraints`; the command line only (`autodesk2sc X.iam -o DIR`, `--check-only`,
`--plan`; `assembly_check::Constraints::Made`): the plugin cannot make a constraint (its joints:
"Assemblies: joints in the plugin"; each constraint it would ask for is
`assembly-constraint-not-imported` "not written by the plugin: ..."). Under `--no-run`
SolidCraft is not asked and nothing is written ("not written: … (--no-run)"). SolidCraft's
side is in WORKING-NOTES "Assemblies: constraints in a design".

**Which are written.** A constraint of the opened assembly is asked for when all of these
hold, else it is a loss item with the first reason that applies:

1. its kind and copies have a rule (table below), else `assembly-constraint-not-imported`
   ("KIND: not imported yet", "mate of line and plane: not written yet");
2. it is not suppressed, else `assembly-constraint-suppressed` (info);
3. both sides are a face or an edge of a part (not work or origin geometry, not an iMate, not
   undecoded), and each side's occurrence path leads to an occurrence placed in the design
   (`not-imported` with the reason);
4. **the proof**: it holds on the assembly's own copies of its sides, each placed by the
   occurrences of its path as the design places them (`constraints::residual`, 1e-4 mm and
   1e-6 rad, the rule of `--check`). The copies are the evidence, not the entities found by
   name: they exist where the lookup fails, and a corpus survey found no constraint that holds
   on the copies and fails on the named entities. Else `assembly-constraint-not-satisfied`
   (info). SolidCraft then measures it again on the faces it picks (no conflict, below);
5. each side has a point SolidCraft can pick (it takes the face or edge nearest to the point;
   `constraints::pick_in_solid` gives it with its kind, `constraints::Pick`):
   for a plane (`face`) a point inside the named planar face of the part's stored solid
   (`constraints::inside_plane_face`: the copy's origin where it lies inside, else beside the
   middle of a straight edge; inside is told by a ray's crossings with the face's edges), the
   copy's origin where none is found (the origin alone, often on an edge or off the face, made
   SolidCraft take the face beside it: 194 of 750 conflicted at 90° on 60 assemblies, 26 with
   the point inside); for the axis of a
   round face or a circle edge (`circle`) a point found in the part's stored solid
   (`constraints::pick_in_solid`: on the cylindrical wall a quarter of the way from its lower
   rim to the upper, not half way, which is a tie between the rims when the design is opened
   (WORKING-NOTES "a pick half way between two rims"); on the
   circle, which must be a rim of a cylindrical face, as SolidCraft takes round edges only
   there; each such part file is read once more for it); for a tangent's round face a point on
   its cylindrical wall as for an axis; for an angle's direction copy (the copy has no place)
   the face or edge of the name along it: a planar face whose normal it is (`face`, inside), a
   round face whose axis it is (`circle`, on the wall), a straight edge (`edge` at its middle
   with `z` along it), a circle edge whose normal it is (`circle`, a rim of a cylinder); else
   `not-imported` with the reason (the axis of a cone, a countersink's rim, a side not found in
   the solid);
6. at most `MOST_MADE` = 400 per assembly (making them grows with the square of their number).

| Inventor | Copies | SolidCraft (`assembly.constraint.create`) | `offset` | Orientation |
|---|---|---|---|---|
| mate | plane, plane | `mate`, `face` picks | the value (from a's plane along its outward normal to b's) | strict, as the file has it |
| flush | plane, plane | `flush`, `face` picks | the value | strict |
| mate | line, line (axes of round faces or circle edges), value 0 | `concentric`, `circle` picks | none | SolidCraft takes the parts' |
| insert | circle, circle | `insert`, `circle` picks | ± the value: both are asked, the one that holds is kept (the sense of a's end face is SolidCraft's) | `flip` false: the parts' (aligned or opposed) |
| angle (undirected, directed, explicit) | two directions (of planar or round faces, straight or circle edges) | `angle`, `face`, `circle` or `edge` + `z` picks; an explicit angle's third side (the reference vector) only for the proof | `angle` = the file's value folded into 0 to 180° (−30 → 30, 210 → 150) | SolidCraft's angle is the angle between its frames' z, b's reversed unless `flip`: both `flip` false and true are asked, the one that holds is kept |
| tangent | plane and cylinder, either order | `tangent`, `face` pick for the plane, `circle` pick on the wall | the gap along SolidCraft's outward normal of the face: d − r or −d − r (d the axis's distance along the copy's normal), the file's value first where it is one of them; outside it is the value, inside −(2r + value) | none |

SolidCraft's side of the two (WORKING-NOTES "Assemblies: constraints in a design"): its angle has
no sense (a value and its negative, and v and 360° − v, hold alike), so a directed angle and one
about a reference vector are written without theirs: the joint holds where the parts stand, but
SolidCraft would take the mirrored placement as well once a part is out of the rigid group.
They are named in an info item `assembly-constraint-angle-sense` (and `totals.constraints.
angle_sense_not_kept`). Its tangent takes only a planar face and a cylindrical one, as `circle`:
two round faces, a cone, a sphere or a torus have no SolidCraft constraint (feature request 24),
so a tangent of two cylinders is `not-imported` ("SolidCraft has no constraint for it"), the
others by their kinds; its offset is measured outside the round face only, so an inside tangent
is written with the gap that puts the axis where it stands.

Not written yet, each `not-imported` by reason: tangents other than plane and cylinder (above),
symmetry, motion, transitional, unknown kinds; mate of axes at a distance, of straight
edges, of points, of a line and a plane, of a point and a plane or a line; sides on work or origin
geometry or iMates (also an angle's: 3469 of its sides in the corpus are work planes).

**Kinds 11 and 12 are named, not written** (FORMAT.md "Kind 11", "Kind 12"):

- a **projected reference** (kind 11) ties curves in a sketch of one part to the edges of
  another part they were projected from: it shapes the adaptive part, it places nothing.
  The imported part keeps the result (its stored solid, and in a history its sketch with the
  curves as they stand); the link itself is `assembly-constraint-not-imported` "projected
  reference: geometry of one part projected into a sketch of another (an adaptive part); the
  part keeps its shape, the link to the other part is not imported". Nothing in SolidCraft is
  made for it: a part comes in as its stored solid or with its own history, and no command
  of the importer's routes ties a sketch of one component to a body of another;
- an **add-in's association** (kind 12) is kept by an add-in of Inventor between two pieces
  of geometry (a generated bolted connection and the faces it sits on, a harness part and
  its connectors, a pipe run and its fittings); the file holds no rule for it and the simple
  coincidence holds in less than half. It is `not-imported` "add-in association (OWNER):
  kept by an add-in of Inventor between two pieces of geometry; it is no placement rule and
  is not imported", one item per owner text.

**Constraints and joints in the files of sub-assemblies**. Each sub-assembly file that is read is also read for its
own constraints and joints, those between its own occurrences (`Plan::nested`: the file's
`PlanConstraints`, as the opened assembly has its own).

*How SolidCraft holds them* (WORKING-NOTES "joints and constraints inside a placed
sub-assembly"): a joint between two occurrences of one component is one joint of the design
whose sides name the occurrences inside that component; it names no placement and holds in
every placement of the component alike, because an occurrence inside a component has one
transform for all of them. It can be made only through the component's **first placement**:
the path from the design's root on which every occurrence is the first of its component in
the document's order; through any other placement SolidCraft refuses it.

*The rule.* A sub-assembly file's constraint or joint is written **once per component of that
file in the design**, not once per placement:

- once in the file's shared component, asked through its first placement
  (`assembly_constraints::roots`: for each component of an assembly file the first occurrence
  that places it, and so on up to the top; the placement composed on the way). The sides'
  paths, picks and frames are those of the file, carried into the design by that placement;
- once more in each **copy** of that component (a placement with an occurrence that an outer
  assembly's features changed has a component of its own: "Assemblies: the changed solid
  placed"), asked through the copy's first placement. A copy's joint that is not made (its
  side lies on the changed solid where the face is gone) is counted and named apart; the
  constraint itself counts as written by its shared component;
- the same conditions and the same proof as for the opened assembly's (the list above): rule,
  not suppressed, sides on parts, **it holds on the copies of its sides placed as the design
  places them** — one check per file and component, not per placement: a rigid motion of the
  whole sub-assembly changes no residual, and SolidCraft holds one joint for all placements —
  a pick in the stored solid, made by SolidCraft without a conflict, and no conflict when the
  design as written is opened (`joint.list` names a conflict once per joint, whatever the
  number of placements);
- a constraint of a sub-assembly both of whose sides lie inside one of **its** sub-assemblies'
  occurrences is refused by SolidCraft ("both origins are on one component") and is
  `refused` with those words, as it is at the top;
- a sub-assembly file none of whose components is placed in the design (every placement left
  out) has nothing to hold its constraints: `not-imported`, "its sub-assembly is not placed
  in the design";
- **the order and the limits**: the opened assembly's constraints first, then each
  sub-assembly file's in the order the files are read; `MOST_MADE` = 400 constraints in all
  (a copy's counts as one more; what is over is `not-imported` with that reason);
- **they never cost the opened assembly its own**: the opened assembly's constraints are
  asked by their own refusals alone (`MOST_REFUSED`, `MOST_REFUSED_MS`); those of
  sub-assemblies are asked while that rule holds counted over **all** refusals, then no more
  (`refused`, "not asked: ..."), so one round face that SolidCraft refuses in a sub-assembly
  does not end the asking for the opened assembly;
- **only in a design that opens fast enough** (`budget::NESTED_CONSTRAINTS_OPEN_MS` = 50 s
  estimated for one opening, 3 s for each MB of the solids' STEP text, so 16.7 MB;
  `assembly_constraints::inner_off`): making constraints makes an opening 1.5 to 2.6 times as
  long and the design is opened once more to prove them, and an assembly that had none of its
  own to make gains both openings. Above the estimate every constraint of a sub-assembly is
  `not-imported`, "not written: opening this design (N MB of solids) is estimated to take
  SolidCraft X s, and the constraints of sub-assemblies are made only up to 50 s ...". The
  importer has no clock (the plugin has none) and does not know the limit of whoever runs it,
  so this is an estimate, not a guarantee (numbers below). Three rules more:
  - *a refused opening tells the time*: SolidCraft's reply to an opening that ends in a
    refused constraint still holds the timeline of its features (the replies before the
    failed step); their time counts for that opening in the refusals' rule of the
    sub-assemblies' constraints and as the estimate of the next opening, when it is longer
    than the estimate from the size (`refused_open_ms`). So one refusal in a design that took
    longer than 50 s to open ends the asking of every constraint of a sub-assembly (`not-imported`,
    "... is estimated to take SolidCraft X s ...", X the time measured), and the design is
    opened once more without them, instead of twice or three times more: one part can take far
    longer than its size tells (a spring of 0.69 MB of STEP took 44 s of an opening of 81 s,
    4.3 MB in all, estimated at 13 s). The opened assembly's own constraints keep their rule
    (estimated times only);
  - *a checkpoint before them*: the commands of an opening make the opened assembly's
    constraints first (in their own order, round sides first), then `joint.list` and a save
    of the document, then those of sub-assemblies (`assembly_check::CHECKPOINT`, only when
    there are both). When one of the sub-assemblies' is refused and they are then given up
    (the rule above), the answer for the opened assembly's is the one at the checkpoint, and
    the design is not opened again for them alone: one opening is spent for nothing at most
    (without it, `element`: 4 openings and 385 s, 0 of 178 written; with it 2);
  - *what is counted to make is what is made*: without SolidCraft (`--no-run`) the size rule
    holds as well (`assembly_check::nested_off_by_size`), so `totals.constraints.to_make` does
    not count constraints of sub-assemblies that `--check-only` would not ask. The assembly
    check takes the importer's opening (`--check-only`) only for a design with constraints to
    make, so an assembly with none of its own in a design above 16.7 MB is not opened by the
    importer for nothing;
- **names**: the joint is named `SUB/NAME` (`Gearbox/Mate:3`; `SUB` the sub-assembly's name,
  with ` (2)` and on when two files share it), in a copy `SUB, copy 2/NAME`; the opened
  assembly's keep `NAME`. Every joint name of the design is unique as far as the files' names
  are;
- **flexible sub-assemblies**: the occurrence's flags hold no bit known to mark one (FORMAT.md
  "occurrence flags": not identified; it needs a file of known state), and nothing but
  the occurrence's matrix is read to place a sub-assembly's parts. The design places every
  placement of a sub-assembly with the positions its own file stores, which is what the
  joints written in its component hold; a placement that Inventor shows flexed otherwise
  would differ in position already (the check's question, not this rule's). Not written, not
  named: open.

*The report.* The constraints and joints of sub-assemblies count in `totals.constraints`
with the opened assembly's (`read`, `by_kind`, `to_make`, `written`, `written_by_rule`,
`left_out`, `reasons`, `by_kind_outcome`); `totals.constraints.in_sub_assemblies` holds their
share: `files`, `constraints`, `joints`, `by_kind` (counted once per file), and `to_make`,
`written`, `written_by_rule`, `left_out`, `reasons`, `copies` (`asked`, `written`: the joints
of the copies). Those **not** written are not spread over the opened assembly's items: one
item `assembly-constraints-nested` (degraded; info when every one is suppressed or does not
hold in its file) says how many of how many are not written, the reasons with their counts
(the five most frequent), and the first five names. The joints' notes (limits, values, angle
sense) name them by their full names in the items the opened assembly's use.

*The plugin* writes the joints of sub-assemblies as it writes the opened assembly's (as
SolidCraft saves them, sides named by the occurrences inside the component; proved on the
stand-in design, where each side's occurrence stands where the first placement puts it), in
the same proof and its budget; the constraints are `not written by the plugin`, counted in
`assembly-constraints-nested`.

*Found* on 80 assemblies whose sub-assembly files hold constraints or joints (601 such files:
10233 constraints and 325 joints): not written, by reason, 3745 a side's occurrence is not
placed (the corpus lacks the parts), 1661 the design opens too slowly (five designs of 18 to
41 MB), 1564 a side on work or origin geometry, 936 mates of points, of a line and a plane, of
cones, 441 add-in associations, 259 projected references, 335 a side not found as the kind
its constraint needs in the stored solid, 281 not asked after a refusal, 34 do not hold in
their file, 27 made but not holding on the faces SolidCraft picks, 116 others. Without the
50 s rule three designs of 18 to 42 MB that took 205 to 285 s ran past 300 s; an assembly
close to the limit can still cross it when a constraint of a sub-assembly is refused (one
opening more: 228 to 275 s on one of 4.5 MB).
**How.** The commands go into the check's opening (`assembly_check::Host::open_with`): after
`document.inspect` and the body count, every `assembly.constraint.create` (named `cI.V`,
`quiet`), then `joint.list` (its conflicts) and `file.save` of the document as JSON (its
`assembly.joints`). A side's occurrence is given with its `path` from the design's root (a part
in a sub-assembly placed twice). The design as written has its one rigid group, so a constraint
is made where the parts stand; every occurrence is grounded while they are made (the group does
not hold a part inside a sub-assembly then: WORKING-NOTES), so nothing moves and one that does
not hold there is a conflict. Then:

- a command SolidCraft refuses ends the run: that constraint is `assembly-constraint-refused`
  with SolidCraft's words, and the design is opened again without it; after `MOST_REFUSED` = 4
  refusals, or when the openings spent on refusals and the next one are estimated above
  `MOST_REFUSED_MS` = 30 s, the rest is not asked (`refused`, "not asked: …"; the Suspension
  samples took 13 s an opening and timed out with four); a constraint with a round side
  on the same spot of the same part as a round side refused for "no cylindrical face" is not
  asked (`refused`, the same part placed many times);
- **an opening too slow for the proof**: when the features of the opening that
  made the constraints took SolidCraft more than `budget::CONSTRAINTS_OPEN_MS` = 240 s (the
  sum of its timeline's `ms`; the report's `check.constraints_open_s`), none of them is written
  (`not-imported`, "not written: SolidCraft took N s to open this design and make them, more
  than the 240 s within which constraints are written: proving them opens the design once
  more, and both openings would take too long"), the design is not opened for their proof, and
  that opening answers for the design without them (a refusal in it as well: no opening more
  for the others). 240 s is 80 % of the corpus check's 300 s, the share at which the check
  marks an input as not finishing: after it the proof cannot finish. On the corpus the
  slowest opening that made constraints took 219 s (237 constraints written), the 240
  assemblies of 10 to 100 MB with constraints that finish took at most 147 s; a share of a
  third (100 s) would cost 11 of them 561 constraints (60 s: 37 and 1527). The five
  assemblies that run out of time with two openings took 93 to 189 s for theirs: inside the range of those that finish, so no share by the first opening leaves
  out theirs alone, and this rule does not let them finish;
- a part SolidCraft refuses (`part-solid-refused`) leaves out the constraints on its
  occurrences, and the next opening asks for the others again;
- of each constraint made, the first joint without a conflict is copied into the design as
  SolidCraft saved it (its `values` reproduce the placement), renamed as the file names it
  (`Mate:3`), its id above every id of the document; one whose every joint conflicts is
  `refused` ("SolidCraft finds that it does not hold on the faces it picks where the parts
  stand");
- **the proof at open** (`assembly_constraints::prove_at_open`, `Host::joint_conflicts`): the
  design as it is handed over (its own flags, the joints copied and numbered as written) is
  opened once more with `joint.list` alone; a joint it lists in `conflicts` there is left out
  (`refused`, "SolidCraft made it where the parts stand, but finds that it does not hold when
  the design with it is opened", the conflict as detail), and when that opening gives no
  answer none is written ("not proved to hold where the design is opened"). Made without a
  conflict is not proof enough: SolidCraft solves the saved joint again at open, from what it
  saved of each side. That opening counts in `designs_opened`; the joints left are the ones
  of the design that was opened (one dropped is not opened again without it: with every
  occurrence held, a joint that holds does not depend on another);
- when SolidCraft gives no answer with the commands, the design is opened again without them
  and none is written (the check does not depend on them).

**Structure** (decided: the conservative one, nothing moves, nothing is lost). Grounding
and the one rigid group stay ("Assemblies: the design"); the constraints are joints beside them. At open the
rigid group holds every occurrence and the joints agree with it (no conflict), so nothing
moves; the user sees and edits the constraints, and they act once a part is taken out of the
group (or the group is deleted). The design with the joints is opened by the rebuild
(`NAME.sc`) or by `tools/check_assembly.py`, not again by the importer.

**The report.** `totals.constraints`: `read`, `unread`, `by_kind`, `to_make` (constraints there
were commands for), `written`, `written_by_rule`, `left_out` by code, `reasons` (`CODE:
reason` → count). Items `assembly-constraint-not-imported` (degraded), `-not-satisfied`
(info), `-suppressed` (info), `-refused` (degraded), one per code and reason with the count and
the first five names; `assembly-constraints` says how many were read, written by rule and left
out (info only when every one is written). The `constraint-*` codes without `assembly-` are a
part's sketch constraints.

`tools/check_assembly.py` asks for the importer's own opening (`--check-only`) when the report
has constraints `to_make`, and counts joints of the design that conflict where the parts stand
as a difference (`joint_conflicts`).

## Assemblies: writing joints

Inventor's joints (rigid, rotational, slider, cylindrical, planar, ball; FORMAT.md section 8,
"Joints") go the way of the constraints above: read with the constraints
(`constraints::read`), proved on the placed copies, asked of SolidCraft after the constraints in
the same opening, copied into the design, proved again at open. The plugin writes them
another way (next section).

**What is read.** Each side's copy is a frame (`Geometry::Frame`: origin and the three axes in
its part); `Constraint::joint_flipped`, `joint_gap`, `role(ROLE_ANGLE | ROLE_SLIDE)`,
`joint_limits(angular)`; the side's entity is what the frame's origin is taken from (an edge of
the part, work geometry, or not decoded: it is named in `--constraints` and not needed to write
the joint). `autodesk2sc X.iam --constraints --check` prints for each joint `joint` (flipped, status,
gap, angle, slide, limits) and under `check.copies` the placed frames, `frames` (`at_mm`,
`turn_deg`, `z_deg`: side 1's frame seen from side 2's) and `holds`.

**The proof** (`constraints::residual`, `JointMeasure`): with both frames placed by their
occurrences, the freedoms the kind takes away must be zero within 1e-4 mm and 1e-6 rad, as the
table of FORMAT.md says (rigid: frames equal but for the gap; rotational: one origin and one
axis; cylindrical: one axis; slider: along x, nothing turned; planar: one plane; ball: one
point; z alike, or against each other when the joint is flipped). The angle and the slide the
file stores are not part of the proof: a joint that holds stands where its parts stand, and
that is what is written. A joint that does not hold is `assembly-constraint-not-satisfied`, a
suppressed one `-suppressed`, one with a side on the assembly's own geometry or on an
occurrence that is not placed `-not-imported`.

**The command.** SolidCraft's joint takes two origins, each a point with its `z` and `x`
(`{occurrence, path, point, z, x}`, design coordinates), so the frames of the file are given as
they are; no face or edge is picked and nothing is looked for in the stored solid.

| Inventor | `joint.create` `type` | Sides | Further |
|---|---|---|---|
| rigid | `rigid` | `a` = side 2's frame, `b` = side 1's | `offset` = gap, `angle` 0 |
| rotational | `revolute` | the same | `offset` = gap; `limits: [[low, high]]` in degrees |
| cylindrical | `cylindrical` | the same | `limits: [angle, slide]` |
| planar | `planar` | the same | `offset` = gap |
| ball | `ball` | the same | |
| slider | `slider` | `a`: `z` = side 2's x, `x` = side 2's z; `b`: `z` = side 1's x, `x` = side 1's z (its reverse when the joint is flipped) | `flip: true`, `offset_x` = gap, `limits: [[low, high]]` in mm |

`flip` is true when the file's joint is **not** flipped: SolidCraft's plain joint sets z against
z (the file's flipped), its flipped one makes the frames equal. With side 2 as `a` and side 1
as `b` SolidCraft measures as the file does: `offset` is `at` z, the angle of a revolute or
cylindrical joint is `turn`, the distance of a cylindrical joint is `at` z. A slider slides
along z in SolidCraft and along the frames' x in the file, so its frames are given with the
two axes exchanged (always as equal frames, hence `flip: true`); the gap along the file's z is
then SolidCraft's `offset_x`. No `values` are passed: with every occurrence held, SolidCraft
solves them where the parts stand (WORKING-NOTES), and they come out as the file's `turn` and
`at` (tests/test_assembly_joints.py, every kind aligned and flipped with both signs).

**Limits.** Carried when both ends are in use and the joint stands between them: `[min(start,
end), max(start, end)]` (the file's two ends are in no order), an angle's moved by whole turns
to where the joint stands (178.5° to 360° at 0° becomes −181.5° to 0°). Not carried, and named
(`assembly-joint-limits`, degraded, the joint is written without them): only one end in use
(below), the joint
outside its limits where the file places the parts (SolidCraft would move the part to the
nearest limit and report a conflict), limits of a freedom the kind does not have.

**One end in use**. The file's meaning is known (FORMAT.md "One limit in use":
the end in use bounds on the side of the other stored end, 5 of 5), but SolidCraft 0.48.1
has no limit with one end, on either route: `joint.create` refuses a pair with a missing or
`null` end, `joint.limits` asks for "both `min` and `max`, or neither to clear", and the
design document's `limits` entry is a pair of two numbers (`null` in it: "invalid type:
null, expected f64", the design does not open). A pair with an invented far end would be a
limit the file does not hold, so it is not written. The joint is written without the limit
and the item says what the user can set by hand: "written without the limit of its slide:
only one end is in use in the file, and a SolidCraft limit needs both a minimum and a
maximum", with the end per joint in `totals.constraints.details` ("minimum −15.55 mm in use
(the file's start); its end 355.55 mm is not in use; the joint stands at 272.94 mm"). The
same on the plugin's route (`limits` stays `null` for that value). WORKING-NOTES holds the
note for a feature request.

**Stored values.** When the angle or slide stored with a joint is not where the parts stand,
the joint is written where they stand and the item `assembly-joint-value` (info) names it,
with both numbers in `totals.constraints.details`.

**Outcomes** use the constraints' codes: `assembly-constraint-refused` when SolidCraft refuses
the command (both sides on one occurrence: "a joint needs two different occurrences") or finds
a conflict when it makes the joint or opens the design; the budget of refusals and the limit
of `MOST_MADE` count constraints and joints together. `totals.constraints.joint_notes` counts
the two `assembly-joint-*` items by reason; the item `assembly-constraints` says "N
constraints and M joints read".

Not carried: the roles `0x0903` to `0x0c03` of a few rigid joints and the bits `0x8`, `0x40`,
`0x800`, `0x1000` (not known), a joint's status byte (a joint with a status that does not hold
is left out by the proof; one that holds is written).

## Assemblies: joints in the plugin

`inventor_core::assembly_joints`, `assembly_check::Constraints::ByHand`; the plugin and `autodesk2sc X.iam
--as-plugin` (also `--plan --as-plugin`) share it. SolidCraft's `evaluate` runs five commands on
a staged design (`document.inspect`, `inspect.measure`, `model.edges`, `model.faces`,
`timeline.roll_to`; WORKING-NOTES "Assemblies: what `evaluate` allows for joints"), so the
command line's way (SolidCraft makes each constraint and joint, `joint.list`, `file.save`, the
design opened again) has no equal in the plugin.

**Constraints are not written by the plugin.** A constraint's saved sides are SolidCraft's
result of finding a face or rim from a pick (`face_center`, `circle_center` with `face`, `end`,
`x` and `values`), which the plugin cannot reproduce, and a constraint written another way
could not be told from a wrong one. Each constraint the command line would ask for (its rule
exists, it is not suppressed and holds on the placed copies) is
`assembly-constraint-not-imported` "not written by the plugin: SolidCraft lets an importer open
and measure a design but not make a constraint in it, and only SolidCraft finds the faces a
constraint is made on (the command line route writes them)"; the others keep their own reasons.
No pick is looked for in the parts' solids (`Reading::constraints` = `ByHand` reads the
constraints only: no part file is read a second time). Feature request 25 says what the host
lacks.

**Joints are written as SolidCraft saves them.** A joint's sides are frames the file gives
whole, and SolidCraft saves a joint made from frames as nothing but those frames: `snap {type:
point, point, z, x}` in the side's component coordinates. The plugin takes the same
`joint.create` as the command line asks for (the rules and the proof on the placed copies of
"Assemblies: writing joints" unchanged) and writes what SolidCraft saves for it
(`assembly_joints::saved`):

- each origin's point, z and x carried from the design's coordinates into its component's
  (the occurrence transforms of its path composed);
- the occurrence: the outermost occurrence on the side's path that is not the first placement
  of its component (in the document's order), with the rest of the path as `inside`; the
  part's own occurrence alone when every one on the path is a first placement (seen on two
  levels of sub-assemblies placed twice: `{occurrence: S:2, inside: [T:1, bar:1]}`);
- `values` where the parts stand, with a's frame (side 2) and b's frame (side 1; z reversed and y
  with it unless `flip`): revolute the turn from a's x to b's about a's z; slider the distance
  along a's z; cylindrical both; planar b's origin's x and y in a's frame and the turn; ball the
  z-y-z turns of b's frame in a's (α = atan2(R₁₂, R₀₂), β = acos R₂₂, γ = atan2(R₂₁, −R₂₀); with z on z only α + γ is given and
  SolidCraft halves it, against z α − γ, halved likewise);
  rigid none. With the rigid group SolidCraft solves these again at open, and a wrong value
  of a free freedom is neither moved nor a conflict (tested), so they are for the user;
- `limits` one per value (angles in radians), `null` where none is carried; `offset`,
  `offset_xy` (a slider's gap first), `angle` (radians), `flip` only when true; `name` as the
  file names it, `id` above every id of the document (as on the command line);
- both sides on one occurrence: not written (`assembly-constraint-refused` "a joint needs two
  different occurrences: both of its sides are on one", which SolidCraft refuses to make).

On the plan of `tests/test_assembly_joints.py` (every kind aligned and flipped, both signs, the
limits, a ball in a sub-assembly) the 31 joints written this way equal those SolidCraft saves
on the command line in every field (1e-9; the test `ThePluginsRoute`).

**The proof: a stand-in design** (`assembly_joints::proof`, `held`; `Host::settle`). Opening
the design as written proves nothing in the plugin: `joint.list` is refused, `document.inspect`
says nothing of joints, a staged design's joints are solved only after `timeline.roll_to`, and
with the rigid group (or the file's grounded flags) a joint that does not hold moves nothing.
So the joints are opened on a design of their own: one occurrence for each occurrence a side is
on (by its path), each its own component placed where the design places that occurrence, in the
design's root, nothing grounded, no rigid group; in each three boxes of 1 mm, one at the first
joint origin on it and two 50 mm along its component's x and y; the joints as written (sides on
the stand-ins). After `timeline.roll_to {}` and `inspect.measure {}` a box whose centre is more
than 1e-3 mm from where the design places it shows that SolidCraft moved its occurrence to
satisfy a joint: **every joint with a side on an occurrence that moved is left out**
(`assembly-constraint-refused` "SolidCraft moves a part when it solves the joint where the
design places the parts (on a stand-in design with the joints and nothing held): the joint, or
another on the same part, does not hold there"). One that holds may be left out with one that
does not (a part dragged along); none that does not hold is kept. When the stand-in design gives
no answer, no joint is written ("not written: not proved: ..."). Boxes instead of the parts: a
joint of frames picks no face, so the parts' solids play no part in it, and the stand-in design
costs milliseconds where the design costs the import of every STEP text again.

The tie case of the command line (WORKING-NOTES "a pick half way between two rims") cannot
arise: no pick. Staged with nothing held, the tie case's conflict does show as a move (the
part moves 9.5 mm and 180°); with the rigid group or the file's grounded flags it does not.

**In the check.** The joints proved are put into the design before the check's opening
(`assembly_check::run`): the design handed over has been opened by SolidCraft with its joints
(and its rigid group: nothing moves). The stand-in design is opened once, before the first
opening (`proof_ms`: 0.5 s and 5 ms a joint in the check's time; not one of its three openings;
`details.check.joints_proof_opened`); when parts are left out and the design is opened again,
the joints are written again for it, as proved. When the opening with the joints gives no
answer, the design is opened again without them and none is written.

**The report** is the command line's (`totals.constraints`, the items `assembly-constraint-*`,
`assembly-joint-*`, `assembly-constraints`), with `to_make` counting the joints.

## Assemblies: parts with their history (decided 2026-11-24)

The owner's decision: through the plugin an assembly's parts follow the option `content` as a
part opened alone does, "Keep if shape is correct" the default; the corpus run's assembly
check keeps the parts as their stored solids. `assembly_design::Content`:

| `content` | plugin's title | each part |
|---|---|---|
| `checked` (default) | Keep if shape is correct | its feature history when the rule of a part opened alone keeps it (the history equals the stored solid, or is within its tolerance, and no lost feature counts), the limits pay for it, and it builds the same bodies beside the other parts; else its stored solid |
| `history` | Always keep | its history also when it does not give the stored solid, named per part (`part-history-kept`); its stored solid only when the history cannot be read or the limits do not pay |
| `exact` | Leave out (faster) | its stored solid; no history is read |

`autodesk2sc X.iam --as-plugin` is the plugin's default; `--exact-only` is `exact`, `--keep-history`
is `history`. Without `--as-plugin` (the command line route, which writes the constraints)
every part stays its stored solid.

**Two readings** (`inventor_core::assembly_history::read`, called by `assembly_design::read`).
First every part's stored solid is read, the smallest file first, within
`budget::Assembly`: the history never changes what an assembly places.
Then each placed part with a solid is read once more, again the smallest file first (the most
parts have their history when the limits end it): the whole file is opened, the history
converted with the part's parameter prefix, its document written, its beginnings built
(below), and `selfcheck::check` asked with the part alone, exactly as for a part opened alone (the
same helps, the same `oracle::given`). The stored solid's STEP text read before is lent to the check as the
reference and stays held, so a part can go back to its solid at any time. Host: the plugin
stages the part's design through `evaluate` (`Evaluate` of a part); `autodesk2sc` runs
`solidcraft-cli eval`.

**Not asked at all**: a part with a lost feature that counts (`oracle::lost_that_count`, known
from the conversion alone). The rule gives the exact solid for it whatever its history
measures, so SolidCraft is not asked (`part-history-lost-features`); with `history` it is
asked, since the history is kept.

**The beginnings first** (`assembly_history::in_prefixes`). SolidCraft cannot be stopped
inside a command, a design is built whole when it is opened (WORKING-NOTES "A design cannot
be opened unbuilt"), and one part's history can take it minutes where the assembly of the
solids opens in seconds. What follows a slow feature is rarely faster. So before the whole
document of a part, shorter ones are opened: cut off after a fillet, chamfer, shell, mirror,
pattern, sweep or loft in the second half of its features that are no sketches (not after
the last), the last three such places, the shortest first; only the features' times are
read (`Host::timeline`: `document.inspect`). The part is given up
(`part-history-over-budget`, with the feature and the times) when the features of one of
them took more than the part may (half the check's time: 15 s of the features' own time,
less when little is left), or those it adds to the one before more than a third of that.
What it cannot prevent: a single feature that takes minutes with nothing slow before it,
or in the first half.

What becomes of a part (`PartDef::kept`, code of the report item when it is its solid):

| code | severity | the part is its stored solid because |
|---|---|---|
| `part-history-differs` | dropped | the rebuilt history does not give the stored solid (with the differences), or gives it in another number of bodies (`assembly_history::other_bodies`: alone that counts as equal, `oracle::verdict`, but each placed body is compared where it stands) |
| `part-history-lost-features` | dropped | a lost feature counts (named) |
| `part-history-combined` | dropped | alone the history gives the solid, in the assembled design it does not (below) |
| `part-history-over-budget` | dropped | time, fuel, memory or the host's read limit did not pay for it (with the numbers) |
| `part-history-unchecked` | dropped | SolidCraft could not check it, or the assembled design was not opened with it |
| `part-history-bodies` | dropped | its features name bodies (a part of several bodies, a split): body names are the design's |
| `part-history-unread` | dropped | the file cannot be read again or converted |
| `part-history-none` | info | its own history is a body brought in whole, which is the stored solid |
| `part-history-cancelled` | info | the user ended the import |

A history that was not measured and has no lost feature ("history unchecked" for a part
opened alone) is not kept here: inside an assembly only a history seen to give the solid is.
A part without a stored solid is left out (`part-no-solid`).

**Parameters.** A design has one list. Every parameter of a part with a history is named
`PREFIX` + its name (after the names are made valid as for a part alone), in its definition
and in every expression (`Source::import_named`, the converter's `param_prefix`).
`document::parameter_prefix`: the part's name with every character but ASCII letters and
digits as `_`, runs of `_` as one, none at the end, at most 32 characters, `p_` in front when
it does not start with a letter; `_2`, `_3`, ... when another part has the same (case
ignored); then `__`. No two parts can so give one name (a name never ends in `_` nor holds
`__` before the prefix's end). The user sees `seitenteil__d0`; the report says so once
(`assembly-part-histories`).

**The design** (`assembly_design::write`). The features of the histories come first, part by
part (parts with a mirror or pattern first, then the smaller files), each part's features in
its component with ids of their own (`document::rebase` moves a part's document: the ids and
every id by which a feature names another); then the import features of the other parts;
then the components, occurrences and the rigid group. `params` holds the parts'
parameters in that order. `Written::history_features`, `history_parts`, `feature_parts` say
which feature is whose.

**The proof beside each other** (`assembly_check`, `assembly_history::not_as_alone`). A
feature of one part can reach the bodies of another (WORKING-NOTES "several parts' histories
in one design"), so what each history builds alone is not yet what it builds in the design.
The measure: the timeline rolled to the last feature of the histories, the bodies measured,
rolled to the end again (`Host::history_bodies`). For each placement of each part with a
history, each body its history built alone must be there: volume and area within 1e-6
relative, the centre of mass within 1e-4 mm of the alone one moved by the placement.

1. **The histories alone** (`assembly_check::histories_alone`, for two parts with a history
   or more): the design without its import features is opened and measured. It builds the
   histories as the whole design does (a body brought in whole neither changes a history nor
   is changed by one, and the histories stand first), in the time of the histories and not
   of the solids, which is what makes it affordable for a large assembly. A part with a
   feature that fails there, or with a body that is not there, goes back to its solid
   (`part-history-combined`) and the rest is opened again, four times at most
   (`MOST_HISTORY_PROOFS`), then every part is its solid.
2. **The whole design** is opened ("Assemblies: the plugin": refused solids, joints) and the histories
   measured in it once more: this is the proof of what is handed over. A part that differs
   there goes back as well and the design is written and opened again; after two such
   designs every part is its solid (`MOST_HISTORY_ROUNDS`).

Bodies no part accounts for, or no answer: every history goes. A design whose histories were
not proved (no time, no host, no answer) is never handed over with them
(`part-history-unchecked`): the user then gets the design of the solids, as without the
option. With `history` nothing goes back and step 1 is not asked; a part that differs beside
the others is named (`part-history-combined`, degraded).

**The budget.** Time: of the `assembly_check::Budget` (400 s of SolidCraft's time in the
plugin) are kept back 60 s for a check that takes far longer than its size tells
(`HISTORY_SURPRISE_MS`: one part in a hundred is a single design that SolidCraft builds for
a minute, and a design once handed to it cannot be stopped) and two openings of the design of
the solids (3 ms a KB of STEP text each: the design with the histories and, should they not
hold there, the one of the solids). From the rest each part's check is taken as SolidCraft's
own times say afterwards (`selfcheck::Spent::ms`, and the beginnings built before it), and for a history kept the time to build
it twice more (alone with the others, and in the whole design). Before a part is asked, its
check is taken to need `budget::history_ms`: twice the solid's time, 20 ms a KB of its file
and 300 ms; a part whose estimate does not fit three times is not asked (`part-history-over-budget`), nor are the larger
ones after it unless theirs fits. The time the checks took counts in `assembly_check`'s
budget (`Plan::checks_ms`). There the design of the histories alone is opened only when the
time left pays for it, the whole design and the design of the solids after that, and a whole
design with histories only when the time pays for it and for the design of the solids; if not, every history goes
(`part-history-over-budget`) and the design of the solids is opened as it would be without
them. So a second design with histories (after one whose histories did not all hold) is
opened only when the time is there, and a design opened for the histories is none of the
three the check may open for refused solids.
Fuel and memory (`budget::Assembly::admit_history`, `history`): the file opened whole and
converted as a part alone (400 units a byte of file and solid, 100 a byte of solid for the
proofs, the designs staged, the counted work at most a tenth of what is left, the helps
500 million at most); memory 2 bytes a byte of the file, 4.3 a byte of the solid unpacked
and 2.2 a byte of its STEP text, within what `part_room` leaves of the 128 MiB beside
everything held; a history kept is held as 8 bytes a byte of its features. The host's read
limit (1 GiB an import): a part whose file would pass it is not read again
(`Folder::left`). None of this can cost a part its solid: the first reading is paid before.

**The report.** Summary: "N parts with their feature history, M as exact solids". Items:
`assembly-part-histories` (how many, and the parameter names), one item per code above with
the parts (five named, the rest counted) and each one's reason, `part-history-kept`,
`part-history-items` (the codes of the parts' own items by count: a part's own items are not
listed in an assembly's report, open the part alone to read them), and the first item says
that the parts with history build the same bodies in the design as alone.
`details.parts[].status` is `history` or `exact solid` (with `no_history`: the code);
`details.content`, `details.check.history_checks_ms`, `history_proofs`, `history_rounds`.

**Checking.** `tools/check.py --plugin` imports with `--exact-only` (the parts as solids); `--plugin-history` (for a sample) imports with the plugin's
default and checks the same way: each placed body against its part's stored solid moved by
its placement. A body built by a history is named by SolidCraft (`Body1`, ...), so it is
found among the bodies no import feature accounts for, by where it stands. It is compared
within the limits of the parts' check (`oracle::REL` 1e-5 for volume and area), by which its
history was kept; a body brought in whole stays at 1e-6. A part whose kept history builds
another number of bodies than its stored solid (only with `history`) cannot
be compared body by body: its bodies are "not compared" and the row is INCOMPLETE ("placed
bodies not compared: their part's feature history builds another number of bodies"), never
EXACT. The stored solids
of the parts with a history are written beside the design for that (`Imported::solids`).

## Assemblies: features of the assembly

What the files hold is in docs/inventor/FORMAT.md "Features of the assembly"; the reader is
`inventor_core::assembly_features` (`read`: the features in the browser's order with kind,
group, number, name, the occurrences each is applied to, the assembly's own work geometry
and sketches, the occurrences that have a changed solid; `stored`: the bodies of
`AmBREPSegment`, read as a part's stored solid). `autodesk2sc X.iam --features [--check]` prints
what it gives (`--check` writes each stored body as `NAME.stored-INDEX.step`).

**The features themselves are not written into a design.** Their result is: an occurrence
they changed is placed with the solid the assembly stores for it ("Assemblies: the changed
solid placed"). What is said (`assembly_design::feature_losses`, for the opened
assembly and every sub-assembly that is placed, each file once):

| Item | Severity | When |
|---|---|---|
| `assembly-feature-as-solid`, subject the feature's name | degraded | an extrusion, revolution, hole, fillet, chamfer, or a pattern or mirror of them, every occurrence it changes placed (in every placement) with the solid the assembly stores: "its result is placed as the exact solid the assembly stores (the occurrences); the feature itself is not imported and cannot be edited", in the plugin with content other than `exact` also that the occurrence is that solid whatever the option "Feature history" says, and always that the solid is the occurrence as the assembly was saved last (it can lag the part's file: one such case known, `Motor_Bracket.iam`) |
| `assembly-feature-not-imported`, subject the feature's name (`Hole 3`, the user's name when renamed) | dropped | such a feature whose result is missing for some or all of its occurrences: with the kind, the assembly file, the weldment's folder (preparations, machining), the occurrences placed with the stored solid, those placed as their part files hold them (`sub:1/pin:1`; five, then the count) and why for the first of them: the solid is not carried over (the reader's reason: releases 2011 to 2013; the plugin's limits; SolidCraft does not import it), an outer assembly stores it changed again and that solid is not carried over, the occurrence is not placed, or the assembly stores no solid for it |
| `assembly-weld-as-solid`, subject the weld's name | degraded | a fillet or groove weld whose weldment's bead solid is placed ("Assemblies: the weld beads placed"): "its bead is placed as part of Welds (the one solid the weldment file stores for all its fillet and groove welds, where the file has it, N bodies); the weld itself is not imported and cannot be edited", and that the solid is the beads as the weldment was saved last |
| `assembly-feature-not-imported` | dropped | a fillet or groove weld whose bead solid is not placed, with why: the weldment is not placed, the solid does not read (the reader's reason), the plugin's limits, SolidCraft does not import it, the weldment has no single occurrence without a document at its origin to stand for the beads |
| the same code | info | a cosmetic weld: it marks edges and has no body |
| `assembly-reference-geometry`, one per assembly file | info | what of its reference geometry is not imported: UCS, sketches, welding symbols, finishes, and work planes, axes and points that do not read: counts by kind and the first names. The work planes, axes and points beyond the origin's are construction geometry (`assembly-work-geometry`, "Assemblies: the assembly's own work planes, axes and points") |
| `assembly-features` | dropped | the features of an assembly file do not read (a release before 2011, a segment that does not parse, an item that does not read): whether it has any is not known |

An assembly without features of its own gets none of these. The name of a feature that was not renamed is the kind's
English word and the stored number; Inventor shows the word in its own language.

**The occurrences that are changed** come from the participant bodies, not from the features'
lists: `Plan::changed` holds, per assembly file, the occurrence path, the body node's index
and the solid that file stores for it (read after the parts: "Assemblies: the changed solid
placed"). `write` marks the instance (`Instance::changed`): an occurrence inside a
sub-assembly can be changed by the sub-assembly's own features and again by an outer
assembly's, and the outermost assembly that stores a solid for the whole path is the one that
shows (its solid is made after the inner one's); `Instance::placed_as` is the outermost whose
solid is read, the one the design places.

**Proof on geometry** (all 160 assemblies of the corpus with a changed occurrence, sub-assemblies
included: 476 changed solids; SolidCraft measures the STEP of each and of its part's stored
solid, each alone):

- 355 pairs measured. **349 have less material than their part, with a box inside the
  part's box** (the same box in 158, a smaller one in 191; between 2 millionths and 96 % of
  the part removed, median 16 %); **6 are equal** to their part (the feature names the
  occurrence and takes nothing from it); none has more material, none reaches outside its
  part's box.
- The solid is **in the part's own coordinates**: its box lies in the part's box for every
  pair, also for the 200 occurrences inside sub-assemblies and for occurrences that are
  turned and moved in the assembly (first seen on `rimAssembly.iam`: the occurrence stands
  1.8 m from the origin, the stored solid has the part's box and 1199.74 mm³ less).
- Containment (SolidCraft intersects the two solids, `solid.combine`, 60 pairs in 47
  assemblies, small first): of the 39 intersections it computed, **38 have the volume of
  the changed solid** (to 2e-9 of it): the changed solid lies wholly inside its part, it is
  the part less the material taken. One does not (`Motor_Bracket.iam`, one cut on a plate:
  the changed solid has 3597 mm³ where the part's file has holes, three of them whole): the
  assembly's solid is of another state of the part than its file holds now, although the
  reference's stored revision is the file's (not understood; a solid the assembly made
  before the part was changed would look so). 14 intersections SolidCraft refused or did
  not finish, 7 pairs with several bodies were not tried.
- Not compared: 58 solids of releases 2011 to 2013 (the stream is not read), 54 whose
  occurrence is not placed (the part's file is not found or has no solid), 9 that SolidCraft
  measures without a volume (one wire part of several weldments: the STEP of the changed
  solid does not close; not looked into).

So the solid an assembly stores for a changed occurrence is the reference for that
occurrence, and the check uses it ("Checking an assembly"). The weld bead body (48
weldments): "Assemblies: the weld beads placed". Open: the cosmetic welds' descriptor of kind
4, and 9 bodies that no participant names.

## Assemblies: the changed solid placed

An occurrence that features of an assembly changed is placed with the solid that assembly
file stores for it (FORMAT.md "Features of the assembly"; proved in the part's coordinates,
"Assemblies: features of the assembly"), in place of its part's stored solid or history.

**Reading** (`assembly_design::read_changed`, after the parts' solids and before their
histories). Each assembly file with changed occurrences is read once more (`AmBREPSegment`
only, `assembly_features::stored_within`: the bodies of the wanted body node indices), each
solid written as STEP with its occurrence's name as the product's, so that SolidCraft names
the body after the occurrence. The command line reads every one (the report gives them all,
also of occurrences not placed). Within the plugin's limits (`budget::Assembly`) only those
whose part is placed are read, the smallest assembly file first, after every part's solid is
paid: `admit` with the file's size (as a part's file; the host's read limit counted), the
segment unpacked within the allowance's limit, the work and memory counted as a part's
(`allow_at_most`), each STEP text held only while `holds` says the design still fits, and
`read` after the file. What the limits do not pay for stays `Err` with "the limits SolidCraft
sets the plugin did not pay for reading it: …" (`CHANGED_OVER_BUDGET`), and its occurrence is
placed as its part, named. No new option, permission or limit.

**The design** (`assembly_design::write`):

- a changed solid that is read gets **a component of its own**, named after the occurrence
  (its name in the design, `bar:3`), with the part's component properties, holding one import
  feature of the same name (file: the name with `<>:"/\|?*` as `_`, `.step`, made unique
  against the parts' files: `bar_3.step`); the import features of the changed solids follow
  those of the parts (`Written::changed_features`), their components the parts';
- the occurrence places that component; the other occurrences of the part keep the part's
  component. A part all of whose placements are changed gets no component (it would place
  nothing), and is not counted in `totals.parts`;
- **nested**: a sub-assembly file is one component shared by all its placements, and its own
  features' solids are in that component (they change its occurrence in every placement). An
  occurrence inside it that an **outer** assembly changed needs its own body in that one
  placement only: the occurrence of the sub-assembly then places **a copy of the sub-assembly's
  component** (same name, the same occurrences with ids of their own), in which that occurrence
  places the changed solid's component; deeper paths copy each sub-assembly on the way down,
  and no further (`Variant`: an assembly file with the outer solids that apply inside it, made
  once per distinct set and shared where two placements need the same). Every placement keeps
  its path of names (`top:1/sub:1/pin:1`), so the bodies' names and the check are unchanged in
  form. The outer assembly's solid goes before an inner one's; a solid not read changes
  nothing (the inner one, if read, shows);
- the rigid group holds every occurrence, those of the copies too; `totals.placed` counts each
  file's occurrences once.

Without a changed solid that is read nothing of this is written: the components, ids and
order are those of the walk above.

**Constraints and joints** on a changed occurrence keep their sides: an occurrence is followed
from the top through the copies (`Written::variant_ids`, `variant_at`; `assembly_constraints::
follow`). A joint's frames are in the component's coordinates, which are the part's: the
changed solid is in the part's coordinates (proved, above), so the same frames hold. A
constraint's pick is a point on the part's face: where the face is cut away there, SolidCraft
takes the face around it (tested: a pick inside a pocket gives the same face as one beside
it); where the face is gone whole, it takes another, finds that the constraint does not hold
("off by"), and the constraint is left out by the existing rule (`assembly-constraint-refused`),
never written to conflict (`tests/test_assembly_changed.py`).

**The check before handing over** (`assembly_check`): a changed solid whose import feature
SolidCraft refuses is set to `Err` ("SolidCraft does not import it (…)",
`CHANGED_REFUSED`) and the design written and opened again: its occurrence is placed as its
part. The parts' histories (`assembly_history::not_as_alone`) do not count a placement that
shows a changed solid.

**The plugin and `content`**: a changed occurrence is always its exact changed solid,
whatever `content` says: its part's history describes the part without the assembly's
feature. The other placements of that part keep their history by the existing rule. The
feature's item says so (owner informed: the exact shape wins, named).

**The report**: `instances[].placed_as`, `changed[].file` (and `step`: the same file) for a
solid placed; `totals.assembly_features.changed_placed` (placements showing a changed solid)
and `as_solid` (features whose result is placed whole); the items in "Assemblies: features of
the assembly". The stored solid is the occurrence as the assembly was saved last: one of 39
intersections computed (`Motor_Bracket.iam`) is of another state of the part than its file;
the item says that the solid can lag the part's file; it is not solved.

## Assemblies: the weld beads placed

A weldment with fillet or groove welds stores their beads as one solid (body node index
`layouts::WELD_BEAD_BODY_INDEX`), **in the weldment's own coordinates**, and has one
occurrence without a document, at its origin, that stands for them (FORMAT.md "Features of
the assembly", with the proof on geometry). The beads are placed as that solid.

**Reading** (`assembly_design::read_beads`, after the changed solids; `Plan::beads`, one
`BeadSolid` per weldment file whose features have a fillet or groove weld). The occurrence
is the weldment's one occurrence that places no document and stands at the identity
(`bead_occurrence`; else the beads are not read and the reason is kept: none or several such
occurrences, no placement, not at the origin). The solid is read from `AmBREPSegment` as a
changed solid is (`read_stored`, the same code), as STEP whose product is the beads' name.
Within the plugin's limits only weldments that are placed are read, the smallest file first,
after every part's solid and every changed solid: `admit`, `holds` and `read` as for a
changed solid; what the limits do not pay for stays `Err` ("the limits SolidCraft sets the
plugin did not pay for reading it: ..."). The option `content` does not change it. No new
option, permission or limit.

**The design** (`assembly_design::write`):

- per weldment file whose beads are read, **one component `Welds`** (`Welds (2)`, ... when a
  part, sub-assembly or occurrence of the weldment has that name; `BEAD_NAME`) inside the
  weldment's component, without properties or material (the file gives the beads none),
  holding one import feature of the same name (file `Welds.step`, made unique against the
  other STEP files); its import feature follows those of the changed solids
  (`Written::bead_features`), its component theirs;
- the bead occurrence of the file places it, named `Welds:1`, at its own placement (the
  identity), in the file's order of occurrences, in every component of the weldment (its
  shared one and every copy of it), held by the rigid group like every occurrence; its
  presumed grounded flag counts as any occurrence's;
- the solid's lumps come in as bodies of their own: `Welds`, `Welds (2)`, ... (SolidCraft's
  rule for the bodies of one import);
- every placement is a `BeadInstance` (path of names to `Welds:1`, the composed placement):
  the report's `bead_instances`, beside `instances` (the parts' bodies), and `beads` (per
  weldment: file, name, solids, tolerance, `file`/`step` when placed or `blocked`);
- the weldment's occurrence without a document is placed, so it is not
  `occurrence-no-document`; when the beads are not placed it is left out as
  `weld-beads-not-placed` (dropped, with why), counted among the occurrences left out.

Without a weldment's beads read nothing of this is written. **The check before handing over**: an import feature of the beads
that SolidCraft refuses sets them to `Err` ("SolidCraft does not import it (...)"), the
design is written and opened again without them.

**The items** ("Assemblies: features of the assembly"): every fillet and groove weld of a
weldment whose beads are placed is `assembly-weld-as-solid`, degraded: the shape is there,
the weld is not (it cannot be edited, its size and kind are not carried over), so it still
counts as a loss, as `assembly-feature-as-solid` does for a cut. A cosmetic weld stays info.
`totals.assembly_features.welds_as_solid` counts the welds, `bead_placements` the placements
of bead solids.

**The check** (`tools/check_assembly.py`): each placement of a bead solid is a body of its own
kind, measured against the bead STEP measured alone and moved by its placement, as a part's
body is; the row's `beads` counts them (`bodies`, `compared`, `differ`), and the summary says
"weld bead bodies: N compared, N differ". A weldment whose beads are not placed is ASSEMBLY
INCOMPLETE by its `weld-beads-not-placed` occurrence.


**A weldment without beads**. The bead occurrence is told by what the
file marks it with (FORMAT.md "The bead occurrence's record"): its node's record is a
`33f69125` (`Occurrence::weld_beads`), it is the weldment's only occurrence without a document,
and it stands at the origin (`bead_occurrence`; each of the three is required, also for
placing a bead solid as above). A weldment whose features hold **no fillet or groove weld**
stores no bead solid (none of the 362 in the corpus has one), so its bead occurrence stands
for nothing: it is **not placed and not a loss** (not in `left_out`, no item), and it is
counted in the report's totals as `bead_standins` (each weldment file once, as `occurrences`
counts the file's occurrences once). No item: the occurrence is no part of the product a user
would miss (Inventor shows no bead body for such a weldment), a cosmetic weld already has its
own info item, and an item per weldment would repeat the same sentence in every assembly
that places one; the count keeps it visible. Otherwise: an occurrence
without a document that is not proved a bead occurrence (not marked, not the only one, not
at the origin, its features not read) is `occurrence-no-document`; a weldment with fillet or
groove welds whose bead solid is missing or does not read is `weld-beads-not-placed`.
Not handled: a bead solid stored without fillet or groove welds (none in the corpus) would
not be read.

The check counts the stand-ins apart, beside the bead bodies ("weld bead stand-ins without
beads: N in M assemblies"); they make no row ASSEMBLY INCOMPLETE.

## Assemblies: the assembly's own work planes, axes and points

What the files hold is in docs/inventor/FORMAT.md "Features of the assembly" ("The assembly's own work
planes, axes and points"); `assembly_features::read` gives each with its geometry
(`Reference::work`: plane origin and u, v; axis point and direction; point; mm, in the
coordinates of the assembly file) and whether it is shown (flag `0x4000` and the file's active design view).

**Written on both routes** (the document is the only route of an assembly), by
`assembly_design::write`, into the component of the assembly file that owns them: the opened
assembly's top component, each sub-assembly's shared component, and each copy of it that a
changed occurrence inside makes (it stands for the same file). One feature per work plane,
axis and point after the origin, in the browser's order, after every other feature of the
document, its id after the rigid group's (the joints follow it):

| Inventor | SolidCraft feature (`component`: the assembly file's) |
|---|---|
| work plane | `construction_plane`, `plane: {type: custom, plane: {origin, x_dir: u, y_dir: v}}` |
| work axis | `construction_axis`, `def: {type: two_points, a: {type: point, p: point}, b: {type: point, p: point + 100 mm · direction}}` |
| work point | `construction_point`, `def: {type: at, point: {type: point, p}}` |

- **Fixed.** Each stands where the file has it, as fixed geometry: it does not follow the
  face, edge, plane or parameter Inventor defined it on (the definition is not read). The
  stored result is proved where the file places the parts (FORMAT.md).
- **The origin is not written**: the first three planes, three axes and the point of every
  file are the identity of its coordinates, which is the origin SolidCraft gives every
  component itself (proved on 473 of 473 assemblies). A renamed origin plane keeps
  SolidCraft's name for it (`XY`).
- **Names**: the browser's name, made unique over the design's features by SolidCraft's rule
  for a copy (`NAME (2)`, `NAME (3)`, ...; `NAME(2)` after a closing parenthesis): SolidCraft
  refuses a construction plane whose name another feature has, and hides by name. The names
  of the origin's items (`O`, `X`, `Y`, `Z`, `XY`, `XZ`, `YZ`, any case) count as taken. A
  sub-assembly placed in two components (its shared one and a copy) gets the second set
  renamed so.
- **Hidden** when the file hides it (FORMAT.md "What a design view hides"): its name in the
  document's `visibility.hidden_origin`. An item is shown when it has flag `0x4000`, the
  file's active design view has no entry naming it, and that view does not hide its kind
  (`VIEW_HIDES_USER_PLANES`, `_AXES`, `_POINTS`: Inventor's View > Object Visibility, each
  kind by its own switch; "All Workfeatures" is the three together). `Work::by_kind` tells
  an item hidden by its kind alone from one switched off itself, and the item
  `assembly-work-geometry` counts the two apart. Each assembly file's own active view
  decides for its own work geometry, in the opened assembly and in every sub-assembly
  (presumed for a sub-assembly: which of its views the parent shows is not decoded). A file
  whose root names no view (about 6 % of the corpus's assemblies) has the flag alone.
  A part's own work planes, axes and points are not written at all ("Features": an open
  decision), so nothing of them shows in an assembly either.
- Not written: the three planes, three axes and point of a UCS (a coordinate system of its
  own; SolidCraft has none), sketches, welding symbols, finishes, and a work plane, axis or
  point whose numbers do not read (not finite, a plane without two directions, an axis
  without a direction).

**Report items**, per assembly file placed:

| Item | Severity | Says |
|---|---|---|
| `assembly-work-geometry` | info | how many work planes, axes and points are construction geometry of the file's component (first names), that they are fixed where the file has them and do not follow what they were defined on in Inventor, how many are hidden as the file hides them one by one and how many by the file's Object Visibility setting for their kind, and the names that were changed to be unique |
| `assembly-reference-geometry` | info | what is not imported: UCS (a coordinate system: three planes, three axes and a point; not carried over), sketches, welding symbols, finishes, work geometry that does not read (with why) |

`totals.assembly_features` gains `work_geometry` (construction features written, all
components) when there is any.

Only assemblies with work geometry of their own beyond the origin get these (473 of the
corpus' files, and the assemblies that place them as sub-assemblies). The features add no body: the check measures bodies only.

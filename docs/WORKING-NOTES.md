# Working notes

Lessons that are neither format facts ([FORMAT.md](inventor/FORMAT.md)) nor conversion rules
([MAPPING.md](inventor/MAPPING.md)) nor project rules ([../CLAUDE.md](../CLAUDE.md)). One line each, with
the reason. Add a line whenever an agent reports a new trap; delete one when it stops being true.
SolidCraft behaviour is that of the supported release (CLAUDE.md) unless a line says otherwise.

## SolidCraft behaviour found by testing

### Picks, sketches and profiles

- An edge or face pick snaps to the nearest one with no tolerance: a wrong point silently takes a
  wrong edge, so every pick is checked against stored geometry before it is emitted.
- A face pick within 0.1 % of the body diagonal of another face is refused as ambiguous.
- A face pick where an earlier fillet or a shell removed the face is refused ("the selected
  planar face no longer exists"); the importer gives such a sketch a free plane.
- A sketch on a face pick that finds no flat face: `sketch.create` refuses it, a document
  (`{"type": "face", "plane", "at"}`) opens the sketch on the plane written beside the pick with
  **no error and no warning**. The script puts the sketch on that plane too and reports
  `sketch-face` (MAPPING "What SolidCraft refuses"): count those losses to see how often the pick
  rule misses.
- `sketch.project {axis}` gives a stub from −100 to 100 mm; it does not close a profile region.
- A second projection of the same edge in one sketch is refused; make it once and reuse the id.
- `sketch.project` with an edge point takes the nearest edge the body has at that moment; a point
  on an edge that a later feature makes gives another edge and no error. A point on edges of two
  bodies is refused unless `body` names one (MAPPING "Projected curves", rule 7); the link then
  follows the body named.
- `sketch.project` of a round edge gives the edge as SolidCraft has it, divided where its own
  faces have their seams (angle 0 of an extruded circle), not where the file does: the arc can be
  shorter or longer than the file's, a rim can come out as an arc where the file has a circle,
  with no error, and the profile along it loses its region (`E-Clip.ipt` `Sketch4`). Straight
  edges come out as the file has them. `sketch.inspect` after the projection shows what was drawn.
- A projection whose point lies where another edge passes takes that edge in both routes. The
  document warns on the sketch ("projected edge changed shape and was rebuilt; ..." or "... was
  re-found on the nearest geometry") and keeps the curves as drawn; in a script an edge that
  projects to a point makes no line, and every later line id is one lower than the writer
  counted. `timeline[].warning` of the document's `eval` is the cheapest sign of a wrong pick.
- `profiles: [{point}]` needs `exact_regions: true`, else the pick takes the whole outer curve
  (`solid.loft` takes exactly the region without it).
- A profile pick given as a point stays a point in a document; a script pick is stored as curves
  when they name the region uniquely. Points do not follow later parameter edits.
- Two lines that are not exactly parallel are dimensioned as an angle; give a point and a line.
- A document whose sketch constraints conflict is opened as drawn (warning "the sketch
  constraints conflict (k1, ...)", nothing solved). The same constraints as commands are solved
  one by one: a wrong one that can be met moves the geometry, later ones are refused. So the
  document route hides wrong constraints that the script route shows (MAPPING "Checking a
  rebuild").
- **Ellipses and splines in a sketch**:
  - `sketch.ellipse {center, major, minor_radius, axes: false}`: `center` must be coordinates
    (a point reference is refused). It makes `p<n>` (centre), `p<n+1>` (end of the major axis)
    and the id `e<n>`. Extrudes exactly (π·a·b·h). No ellipse with ends: `sketch.trim` of an
    ellipse leaves `conic` curves.
  - `sketch.spline.control_knots {points, degree, knots, weights?}`: degree 1 to 9, knots with
    degree + 1 equal ones at both ends, weights with degree 2 only. Points are coordinates or
    point references (`"l1.end"`); each point by coordinates takes the next `p<n>` (one counter
    with the ellipse's and the projections' points). A point by coordinates on an existing point
    gets a coincident constraint by itself. Exact for degrees 2 to 5, inner repeated knots and
    conics.
  - A closed spline (first control point = last) bounds a region; `profiles: [{point}]` picks
    regions bounded by splines and ellipses as it does others.
  - **Fillets beside a face cut by a spline are slow** (`Bottom - Anvil.ipt`: one parabola in a
    cut, then four fillets; the script alone 218 s, most in the last two fillets; `sketch.conic`
    is not faster). Parts with such curves are TIMEOUT candidates at 300 s; with `--timeout 2400
    --retry-timeouts` most finish.

### Parameters, text parameters and 3D sketches

- **A text parameter** is `parameters.add {name, expression: TEXT, unit: "text"}`; in a
  document it is not in `params` but in a list of its own:
  `{"format": "solidcraft/77", "name": "d", "units": "mm", "params": [], "features": [],
  "text_params": [{"name": "JOBNUM", "text": "F-6802"}]}`. An empty text is taken. Names are
  one set with the number parameters' (a second `A` is refused; so are unit and function
  names).
- `parameters.add` with `unit: "text"` trims the text and takes one pair of quotes off when
  the text starts and ends with the same kind and holds no other of that kind (`"quoted"` →
  `quoted`, ` a ` → `a`, `""` → empty). Between quotes of a kind the text does not hold it
  is kept as it is, spaces at the ends too (`"say 'x' "`, `'5" pipe'`). A document's `text`
  is taken as written.
- **`document.inspect` and `eval` do not list text parameters** (their `params` are the
  numbers only); `parameters.list` does: `{"name", "text", "unit": "text", "value": null}`.
- **Expressions keep units** as a product of powers: with `a`, `b`, `c` lengths, `al` an angle
  and `n` a plain number, `a / 2`, `a * b / c`, `n * 5 mm`, `a * (al / 90 deg)` are lengths,
  `a / b` and `a / 1 mm` plain numbers, `al / 2 + 10 deg` an angle, the same in a script (with
  and without `unit`) and in a document (30 expressions tried, all as worked out by hand).
  Inventor's `ul` has no word: a number without a unit is written bare (`tag_width / 2`).
- **A bare number without `unit` is a length in a script**: `parameters.add {name: "k",
  expression: "3 / 2"}` gives 1.5 mm; with `unit: ""` it is the plain 1.5.
- **A 3D sketch** is `sketch.create3d {name}`, then `sketch.line3d {points: [[x,y,z], ...]}`
  (2 to 500 points, one line a segment), `sketch.arc3d {start, through, end}`,
  `sketch.spline3d {points}` (through fit points; `sketch.spline3d.control_point` was not tried),
  `sketch.point3d {point}`, `sketch.finish`; world points in mm. There is no full circle. In a
  document it is a sketch on the XY origin plane whose `sketch` has `"view": {"three_d":
  true}` and `wires`:
  `{"id": "w1", "fit": [[0,0,1.5],[10,20,30]], "pts": [[0,0,1.5],[10,20,30]], "space":
  "component"}` a line; a point is the same with one point and the id `q1`; an arc adds
  `"arc": {"center", "start", "end", "normal", "radius"}` with `fit` = start, a point on it,
  end. `id`, `fit` and `pts` are needed ("damaged design: 3D curve arrays, ids or coordinate
  spaces are invalid" without `pts`); `space` and `view` are not. The arc runs
  counter-clockwise about `normal` from `start` to `end`.
- **`pts` is what is drawn, and SolidCraft keeps it as written**: an arc given with its three
  `fit` points as `pts` stays a corner of two segments through save and edit. `sketch.arc3d`
  writes points a step of 2·acos(1 − 0.001 mm / radius) apart (50 segments for half a turn of
  radius 2 mm, 497 of radius 200 mm); the importer writes the same.
- **Ends that meet are tied in a script, not in a document**: `sketch.line3d` commands of
  two points each leave the issue-2 sketch (214 lines, 3 arcs) with 627 degrees of freedom,
  the same curves as `wires` of a document with 1311 and no `wire_constraints`.
- **A script takes longer for each 3D curve the more there are**: 500 `sketch.line3d` 0.6 s,
  4000 37 s (16000 as `wires` of a document open in 0.2 s).

### Features

- A script stops at the first refused command; a document opens and marks what cannot build.
- **A script and a document do not mean the same where a default differs.** A command fills in
  what a document feature leaves open (`targets`, `participants`, an anchor on the face a sketch
  is on, profiles as curves instead of points). `solidcraft-cli script DESIGN|DOCUMENT --out
  FILE` writes any design as `timeline.add {feature}` commands: run it on the design a script
  saved and on the document, and compare the two features field by field.
- `solidcraft-cli run SCRIPT --results` gives for every `solid.*` command `bodies`,
  `created_bodies`, `changed_bodies`, `removed_bodies` and `warning`: the body names at any step
  without cutting the script.
- `solid.extrude` `to` takes one point and decides by itself what it is: on a face (also 0.1 mm
  off it) the extrude ends on that face and is trimmed by it, curved or slanted; away from every
  face it ends in the plane through the point parallel to the sketch.
- `to` on a face the extrude can meet twice (cylinder, cone, sphere) ends at the first place
  **along the sketch's own normal**, and looks the other way only when there is none there;
  `direction` and the side of the point do not count. A point is therefore given only when that
  place is the one the file has (MAPPING.md "Where the walls end in the file").
- A `to` extrude that resolves to nothing can pass with no error and no change
  (`MotorFlexHub.ipt` `Extrusion3`). Its refusals when it does object: "the profile reaches past
  the To face" (no extension of the face, unlike Inventor), "nothing lies between the profile and
  the To object", "the To object is where the extrude starts".
- `from` with `distance`: starts in the plane through the point and runs `distance` along
  `direction`, `distance2` the other way; saved as `"from"` beside `"distance"` in `extent`.
- **Where `solid.hole` starts** (0.52.0, on blocks and bars of our own; `single`,
  `direction`, a list of points and `old_surface_start` change none of it). Inventor drills
  from the sketch plane; "equal" below is: equal to a cut extrude of the hole's circle from
  the plane, which removes the cylinder from the plane on in every case tried.
  - It starts where its axis enters the body, and a depth counts from there: a centre 4 mm
    above a step 3 mm thick, depth 5, drills through the step where 1 mm is asked.
  - What other faces bound beside the axis above that place stays: the centre over a slot
    narrower than the hole drills the slot's floor alone (a block 20 x 20 x 7, a slot 1.5
    wide and 5.5 deep, a hole of 2.7 from the top plane: 2626.4117 mm³ where the whole
    cylinder gives 2615.9903); a centre 1 mm beside a wall 4 mm taller leaves the wall.
  - The face it enters by is drilled whole when it is flat, however tilted (a wedge of 1°
    to 45°: equal to the cut). A round one not always: across a bar of radius 12.7, a hole
    of 6.477 beside the top line by 0, 1 and 2 mm is equal, by 5 mm it leaves 0.46 mm³ of
    760, by 8 mm 6.1 of 634.
  - A centre on a face whose hole reaches over a lower step beside it: equal.
  - An axis that never enters material (along a smaller hole that is already there, the
    plane on the face or 4 mm above it, through one wall or two): it starts in the sketch
    plane, depths from there: equal.
  - A sketch point inside the material (a block 10 thick, the plane at 6): a through hole
    drills the whole block, both ways (125.66 mm³, not 75.40 or 50.27), with `flip` too.
- `solid.hole` refuses Inventor's rounded minor diameter as a tap drill (M4x0.7, M6x1); a
  `position` on no face is refused.
- `solid.hole` at several points of a sketch on a face drills that face's body alone (warning "2
  of 4 holes remove no material", `participants: [body]`); a document's hole without `targets`
  and `participants` drills every body under the points, as `targets: ["*"]` does. A `single`
  hole and a cut reach every body either way.
- A join whose sketch lies on a face joins that face's body only (the default `targets`): a
  second body the piece touches or ends on flush stays separate (`Lift Pillar.ipt`).
  `targets: ["*"]` names every body (documented for `solid.hole` only; `solid.extrude`,
  `solid.revolve`, `solid.sweep` take it and save it): the same bodies as a document feature
  without `targets`; `[]` and `touching: one_body` change nothing, `"all"` is an unknown body.
  The script writes it (MAPPING *Extrude*).
- A join that touches nothing gives one body with two pieces; the check takes that as equal to
  the stored solid's two bodies (MAPPING "One body in several pieces").
- **Fillets.**
  - `solid.fillet` takes one radius: a fillet with several radius sets becomes one command per
    set, built one after the other, where Inventor solves them together (likely why the 20 mm
    set of `bar.ipt` `Fillet1` was refused; not proven).
  - A fillet larger than the neighbouring faces allow is refused ("the fillet is larger than the
    faces beside its edges allow", "max 12.84 mm" on `bar.ipt`).
  - A new `solid.fillet` without `turn` is `turn: "auto"` (the command list still says mitre); a
    document's fillet without `turn` is built mitred. The script writes `turn: "mitre"` (MAPPING
    "Fillet").
  - "no edge at …" on a fillet was in every case looked at a body that already differed (a
    degraded extent, a lost or refused feature), not a wrong pick.
  - A fillet can leave an empty body and report no error (`VE-151 LegPatchPlate.ipt` `Fillet1`,
    volume 0). Only the check against the stored solid shows it.
  - A fillet whose radius is larger than the face it rolls onto: Inventor ends the round at the
    far edge of the face, SolidCraft carries the face on (`Hinge-Kikplate.ipt` `Fillet3`). No
    error, no loss item yet.
  - A fillet can fail on the body the file really had where it worked on a body with rounds
    missing (`Engine Sleve Rear.ipt` `Fillet3`, "failure to calculate intersection of fillet
    surface with side face").
  - SolidCraft's body check refuses some fillets that build right with `--validation off`
    (`Controlador-sonido.ipt` `Empalme2`, "SmBSplineCurve::Test #11 Bad SpeedPt"; own repro: a
    0.4 mm wall between two quadratic splines, r 0.5 where a boss meets it; report draft not
    sent).
  - A blend whose contact line just touches a hole's or pocket's edge at one point is refused
    ("the largest radius/distance that fits is 0.999 mm"); two top edges of a tab that runs
    tangentially out of a ring, filleted together, are refused above about 1.25 mm on 3 mm
    faces ("tangent propagation blended ..."; `tangent_chain: false` refused too). Repro 18 and
    20 (`reports/to-send/`); nothing for the importer to change.
- A fillet or chamfer edge point where edges of two bodies lie: the command refuses ("... lies
  on edges of 2 bodies, Body1 and Body2: name the one to chamfer with `body`"), a document
  feature takes the first body without a remark (`6807-outer.ipt` `Chamfer2`).
- **Chamfers at a corner.** Where three chamfered edges meet SolidCraft lets the three planes
  meet in a point; Inventor adds a corner face and removes d³ / 12 more at a right corner
  (`kloc.ipt`: -40.25 against -40.333 mm³). No option of `solid.chamfer` changes it. Repro:
  `differs-nothing-lost/chamfer-three-edges-at-a-corner.json`.
- **Patterns cannot leave copies out.** Repro:
  `differs-nothing-lost/pattern-with-copies-left-out.json`.
- `solid.chamfer` with one distance does not always build Inventor's cut: where the file's cut
  measures 0.12695 and 0.127 mm along its faces for a 0.127 mm chamfer (`screw.ipt`), the body
  differs (volume -0.02 %); the importer keeps the loss "the cut in the file's body ... is not
  what its parameters give".
- **SolidCraft's chamfer** with two distances or a distance and an angle (`solid.chamfer` takes
  `edges`, `distance`, `distance2` | `angle`, `flip`, `tangent_chain`, `body`; the saved design
  keeps nothing more): no parameter names the first face. Measured on boxes, cylinders and holes:
  - The first face is the one whose outward normal has the larger z at **the middle of
    SolidCraft's own edge** (a tilted cylinder's end face is first up to 28°, the wall from 30°;
    the crossing computes to 29.9°). Where the edge is picked makes no difference.
  - No tolerance: a box turned by 1e-8° (z differs by 2e-10) is decided by that difference.
  - Equal z (two upright faces): the same face is first with and without `flip`, so the other
    cannot be asked for; on the four upright edges of `solid.box` it is the face whose boundary
    runs downwards along the edge. Nothing outside the kernel tells it.
  - A closed round edge starts at the seam of its cylinder, so its middle lies across the axis
    from the seam. An extruded sketch circle starts on the sketch's x direction from its centre
    (XY and XZ have x = X, YZ has x = Y; free planes their `x_dir`). `solid.cylinder` and the
    wall of `solid.hole` with a level axis: the seam's direction from the axis has z = +0.575
    whatever the axis, +0.941 for the bore below a counterbore. A hole with a drill point or a
    countersink has z = +1 or -1 by direction. For axes that are not level the seam was not
    worked out (it is not one rule).
  - `tangent_chain` is true by default: a picked edge takes its smooth neighbours with it. The
    importer gives every edge of the feature and does not set it.
- `solid.shell`: `faces` must be given, `[]` makes a closed hollow; a point off every face is
  refused ("no face at"). `outside` grows the body by the thickness and leaves the planes of the
  removed faces where they are. With several bodies a shell without faces needs the body named.
- A shell can answer "rebuild ok" and leave a wrong body; only the comparison with the stored
  solid shows it. Other shells Inventor built are refused: "the offset is refused: ...
  step_gaps", "relating the operands' entities failed", "the walls would meet along a line",
  "an edge of its offset closes to nothing".
- `solid.sweep` sweeps the whole path wherever the profile stands on it and in whatever order
  the curves are given; a profile beside the path keeps its offset. Where the path leaves the
  profile's plane at a slant it builds another body than Inventor (`Chip block.ipt`), so the
  importer carries such a sweep over on a straight path only. It refuses ("SMLib sweep: SMLib
  failed (status 1001)") a profile at a corner of its path with one leg in the profile's plane
  (`Frame TP-150.ipt`).
- `solid.loft`: sections are sketch profiles (`{sketch, profiles}`) or an apex (`{sketch,
  point}`), 2 to 50; no end conditions, no closed loop, no centre line, no point mapping
  (`surface.loft` has `continuity`, a surface only); `rails` 1 to 16 (`rail_fit` only with one
  or two), not tried.
  - `profiles: [{point}]` takes exactly the region the point is in; two points in regions that
    share an edge give one outline, a ring and its disc the filled outline; `"all"` and indices
    work. `[{curves: [ids]}]` is refused when another curve cuts the region. A wrong count is
    refused ("2 profile points are given, but Sketch12 has 1 profiles").
  - Two sections give a ruled surface (circle to circle the cone, n lines to n lines planes).
    Paired pieces are joined by the curves' own parameters: a line to a quarter circle rules by
    the arc's rational parameter, not by the angle (Inventor's way). Sections of different piece
    counts are paired somehow; not worked out. Three sections and more: one smooth face along the
    loft.
  - `operation` `new` (with `body_name`), `join`, `cut`, `intersect` as for an extrude.
  - Document feature: `{"type": "loft", "sections": [{"sketch": id, "profiles": {"type":
    "points", "points": [[x, y]]}}], "operation": "new_body", "body_names"}`; a script's picks
    are saved as `{"type": "curves", "loops": [[ids]]}`.
  - It refuses ("SMLib loft: SMLib failed (status 1001)") two rectangles whose planes stand at a
    right angle (`holder1.ipt`).
- Closed surface results (a full Surface Revolve, closed Surface Sweep, Loft, ...) stay surface
  bodies ("Stitch it into a solid first"); the importer writes none of these commands.

### Bodies

- **Bodies by name.** `body_name` on `solid.extrude`, `solid.revolve`, `solid.sweep`,
  `solid.box` names the body a `new` operation makes (saved as `"body_names": [name]`); a new
  body in two pieces becomes `NAME` and `NAME (2)` (also a `new` extrude whose regions meet at
  points only; the file keeps one). `targets: [names]` on a join, cut or hole (saved as
  `"participants"`) limits it to those bodies; a name that does not exist is refused. A join of
  two named bodies keeps the first one's name. A join with `targets: [NAME]` whose piece does
  not touch `NAME` makes a body of its own, `NAME (1)` (warning "the joined piece doesn't touch
  ..."). `solid.mirror` of a `new` step with a join limited by `targets` gives the copy as a body
  of its own; with `targets: ["*"]` the copies join.
- **A join while no body exists makes the body** (an extrude; `body_name` names it as on a
  `new`), saved as `"operation": "join"`. `solid.mirror {features}` and the patterns replay a
  `new` step as a new body for each copy, also where the copy shares a face with the original
  (two bodies, volume equal, area more by the shared faces); the copies of such a first `join`
  join the body. `touching` and `participants` on the mirror change nothing for a `new` step.
- **The name of a body that is brought in.** `file.insert_step` names the body after the STEP
  product (the importer writes the feature's name there); a document's `import` feature names it
  `Body1` unless it holds `"body_names": [name]`. The first unnamed body is `Body1` in both
  routes. `body.rename` is no timeline feature: it rewrites the name in the features that made
  the body.
- **Splitting and removing bodies.**
  - `solid.split_body {body, plane: {origin, normal} | "XY" | work plane name, name,
    body_name?}`: `body` is required. The piece on the side the normal points to keeps the
    name; the other is `body_name`, by default `NAME (1)` (a second split: `NAME (1)'`). Each
    side is one body, also in several lumps. The answer has `created_bodies`, `changed_bodies`,
    `removed_bodies`. A plane that misses or only touches: "the tool does not split the body". A
    body SolidCraft's own check fails cannot be split.
  - `solid.remove {bodies: [names], name}` takes bodies out from there on. No command trims: a
    trim is a split and a remove.
  - Document: `{"type": "split", "name", "body", "body_names": ["piece"], "plane": {"type":
    "custom", "plane": {origin, x_dir, y_dir}}}` (normal x_dir × y_dir) and `{"type": "remove",
    "name", "bodies"}`. A split that misses fails the remove after it ("unknown body `X`").
  - A refused feature counts as lost, so a split that the file shows to have cut nothing off must
    not be written (MAPPING.md "Split").
- `file.insert_step` takes a path, not the STEP text, and puts the body into a new component
  named after `name`. A later join does not reach a body in a component (it makes a second
  body), a cut does. `component.move_features {features: [name], component: "root"}` then
  `component.delete {component: name}` give what a document's `import` feature gives.
- A document's `import` feature carries the text in `step`; `file` is only a label.
- Some bodies of imported files are refused as STEP ("no bodies", "knot multiplicity") although
  the final solid of the same part is read; the import is then left out (`feature-refused`).
- A cut or join on an imported body can run past the time limit (`Battery_Grid_Black.ipt`, 94
  projected edges on the imported body).
- The measure reply has no count of a body's pieces. `kernel.shells` counts pieces and voids
  alike (closed hollow box: 1 body, 2 shells).
- A stored lump whose pieces touch only along an edge is one body in the STEP; the rebuilt
  history gives one body per piece ("bodies 2, stored solid has 1" with equal volume and area:
  `Water Jug Lid V2.ipt`, `Tapadera.ipt`, `innerHousingBody.ipt`). The file writes that edge once
  for each piece (stored kernel edges = the two bodies' edges together, two vertices shared), so
  the reader can count the pieces; the check takes that as equal (MAPPING "One body in several
  pieces").

### Reading our STEP

- **A spline face is read in about 2 s, not in a millisecond, when its surface's border lies
  0.00006 to 0.0007 mm beside an edge that is not one of the surface's own lines** (0.52.0; all
  of it in `import step.read_solid`, `solidcraft-cli run FILE.step --profile`). Closer, further,
  or with the edge on a row of the surface it is quick, and the time adds up face by face.
  Inventor stores such faces: the surface a hair larger than the face, the edge's curve a fit of
  its own. `Aluminum 2x1x1 C.ipt` (corpus, `62019S__2020-2021_CAD`) has 48 at its bends, in the
  body it starts from (`Fold1`, 1618 faces): 89 s to read, 2.3 s without them; SolidCraft's own
  export of that body reads as slowly. Reported as #25553 (own repro). Our STEP
  writer moves such a border 0.005 mm away (`docs/inventor/MAPPING.md` "Border of a spline
  surface beside its faces"): 2.8 s.
- A sphere face comes in inside out unless a loop runs around the pole axis, and a face that
  holds its frame's pole is refused at many places ("the frame's axes are not unit and square",
  "a loop round a pole that misses its seam's angle"; in a shell the face is left out and the
  solid comes in "as surfaces"); a pole outside every face read in every case. The frame can
  also turn a hollow over (counted as material, no remark), and `LP-2A update.ipt` is right only
  with the pole at its face's middle. The rule is MAPPING.md "Frame of a sphere"; report draft
  27 still holds.
- A face without bounds (`ADVANCED_FACE` with no `FACE_BOUND`) is read on a sphere and on a
  torus whose tube does not cross its axis, alone or as a void, in any frame, volume and area
  exact (torus R 10 r 3: 1776.5288 mm³, 1184.3525 mm²; ball r 5: 523.5988, 314.1593). On a
  `DEGENERATE_TOROIDAL_SURFACE` (apple, lemon) it is refused ("not supported yet: a face
  without an edge loop"), and so is a sphere face whose only loops are `VERTEX_LOOP`s off its
  frame's poles (at the poles they read). A whole torus with a seam circle and a cross-section
  circle (one vertex, loop e1 e2 −e1 −e2) or cut in two along circles, and a ball cut in two or
  three along circles, read right as well.
- **The box of a body with a face without bounds is not exact**: a whole ball of 1.3462 mm
  is measured 1.3133 mm wide on one axis, the side depending on where the body stands (a
  bearing's balls differ among themselves); volume, area and centre are right. The assembly
  check compares no box for such a part. Alone it shows on a ball whose sphere axis is tilted
  18° to 25° from a main axis: the box ends at the pole's height (#24861).
- **The box of a body with spline faces can stop short of the body, differently where it
  stands** (0.52.0): `Canopy` of `VTOL_Fusion.f3d` (`davinciucberkeley-collab__DBF-VTOL`; 17
  faces, its top at z = 55 inside a spline face, its highest vertex at 54.994) measures z up
  to 54.99635 mm alone, and 62.30000, 70.00000 and 39.99850 with every `CARTESIAN_POINT` of
  the same STEP but the root placement's origin moved by 7.3, 15 and −15.0015 mm in z
  (`autodesk2sc FILE --check-only -o DIR`, then `solidcraft-cli eval Canopy.step` on each
  text); volume, area and centre of mass are equal in all. That is 3.65e-3 mm, 1.5e-5 of the
  box diagonal; the 145 other bodies with spline faces measured in three designs have the box
  of their solid alone to 1e-10 mm. The checks of placed bodies give such a body
  (`B_SPLINE_SURFACE` in its STEP) a box slack of 1e-4 of its diagonal
  (`check_assembly.BOX_SPLINE`) and count the bodies that needed it (`bodies.box_slack`).
- Some correct files are misread (body left open, faces turned over or left out, "knot
  multiplicity", "edge lies N mm off the face"). "Turned over" changes the area with no error
  (counted negative; thin flat rings, MAPPING "Thin flat rings"), so the check treats all of
  these as no reference. `same_sense` itself is ignored: the loops decide.
- **The check sees three remarks only**: a "faces turned over" that comes fourth or later
  ("(+N more)") is not seen, and such a stored solid is taken as the reference when it is
  closed with every face.
- **A closed edge on a B-spline** (one vertex) is read along its curve: `EDGE_CURVE`'s
  `same_sense` `.F.` is not used (0.52.0; rational or not, wherever the vertex lies on the
  curve; a `CIRCLE`, an `ELLIPSE` and a rational spline that is exactly a circle are read
  right). The face then has "several loops around its axis", is "turned over", or its "inner
  loops written the way their outer loop runs" are "turned round" by the reader (which can
  put a wrong file right and a right one wrong). The writer turns the curve round instead
  (MAPPING "Closed spline edges"). Repro 1 in `out/scratch/open-body/repro/`. Reported: #25088.
- **A band with no free ruling** between its rims (holes at every angle) is refused ("a band
  whose other loops leave its seam no angle"); a ruling free in 0.001° is found. Written as two
  halves between two rulings it reads right, also with windows that reach across a cut line
  (MAPPING "Winding faces in half turns"). Repro 2, reported: #25089. Not covered: such bands on a sphere, a
  torus or a `DEGENERATE_TOROIDAL_SURFACE`.
- **A torus face that is the torus but for some holes** reads as those holes ("faces turned
  over", the ring without mass) unless its two seam circles bound it; the writer adds them
  (MAPPING "Torus faces that keep the handle"). Repro 3, reported: #25090. With them the remark "N faces on a
  sphere or torus that are the outside of their loops given the surface's seams" goes too.
  The same on a sphere (every loop a hole, `Pacman-friday21.ipt`) is still turned over.
- Its own `faces` count is lower than the kernel's (`kernel.faces`) whenever neighbouring faces
  lie on one surface (two half cylinders of a hole count as one). Compare the kernel's count;
  more faces than written is normal (a face split at its seam).
- What the import says ("faces turned over", "imported as surfaces", "left out: face #N: ...")
  is in `timeline[0].warning` of the `eval` reply, not in the bodies' `notes`. It holds three
  remarks; the rest is "(+N more)". `#N` is the entity number in the file.
- To find the face behind a remark, write the file again with only some faces in its
  `CLOSED_SHELL` (imported as surfaces, the remark repeated, their area given), or one face as an
  open shell (`SHELL_BASED_SURFACE_MODEL`). A face that fails in its shell can be read right
  alone.
- Where a full circle has its vertex, and where a cylinder has its reference direction, changes
  what SolidCraft makes of a correct file (thin rings; bands with holes). Try both before
  calling a face wrong.
- An edge used by four faces (a body touching itself) is read when written once with the faces
  alternating round it, or as two edges on one curve. A loop there and back along one edge is
  taken ("slits of no area left out"); a loop of two edges on the same curve is refused ("loop
  encloses no (u, v) area").
- **Winding faces** (MAPPING.md "Winding faces in half turns"): a thread-root cylinder face that
  winds several turns between two helices can hang the reader (`Screw_M3x5mm_4`, repro 21; it
  depends on the last bits of axis and direction, nothing reliable to snap), so such faces are
  written in half turns, as SolidCraft's own export does (each piece its own
  `CYLINDRICAL_SURFACE`, `LINE` seams, helices as `SURFACE_CURVE` pieces with `PCURVE`s; reading
  merges the pieces again). Traps there: edge parts that refer to one long stored helix read
  slowly, so each part gets its own piece of the curve (knot insertion); the spline flanks stay
  whole and long screws still read about twice as slow as the one-face form; a cut that falls on
  a knot of the helix but for the last bit makes a 1e-16 knot span ("knot multiplicity", face
  left out), so cuts are snapped to the knot.
- **Measuring a placed body got slower with its distance from the origin, and fails far out**:
  the spring of `Handrails.iam` (one B-spline surface of degree 7 × 7) in an occurrence moved
  along x measures in 3.6 s at 0, 53 s at 3000 and fails at 10000 ("SMLib mass properties ...
  status 1022"); 0.48.1 measured it in 3 to 6 s everywhere. Own simple shapes measure fast at
  any distance, so an own repro still needs a large high-degree spline surface (draft not sent).
  In the check this is "N placed bodies not compared: SolidCraft could not measure them where
  they stand"; nothing of ours to change.
- **An elliptical cone** has no STEP surface; the rational net of MAPPING.md (degree 2 × 1,
  9 × 2 points) is read exactly. Hand-written frustum, half-axes 20 and 10 at z 0, scale 0.5
  at z 10: volume 3665.191429188091 (π a b H (1 + s + s²) / 3 = 3665.191429188093), area
  1656.4101684743614 (64 × 64 Gauss points per quarter: 1656.410168474361); with the
  vertices off the seam, the seam on the minor axis, halves cut through either axis (faces
  across the seam) and a half cone up to its apex (a row of 9 equal points) all exact to 14
  digits. "N seam edges added to faces that wind around their surface" comes with every
  closed net and is harmless. `SURFACE_REPLICA` of a `CONICAL_SURFACE` with a
  `CARTESIAN_TRANSFORMATION_OPERATOR_3D` whose axes are not unit is read with the axes made
  unit (a round cone, the edges 3.5 mm off it): no other exact way. A net whose arcs meet on
  the ellipse's axes can lose a face ("pcurves failed ... knot multiplicity",
  `beak_lower.ipt`, depending on the last bit of a knot), hence the start off the axes.
- Measurement noise is below 2.5e-11 relative on every exact part, torus faces included; nothing
  lies between that and 3e-4. The 1e-5 limit is not too tight.
- Some rebuilds run for many minutes (`Engine Head.ipt` 21): `tools/check.py --timeout`
  (default 300 s) marks them TIMEOUT and kills the part's whole process group.

### Components and properties

- **Design properties**: `document.metadata` gives `metadata` (the object as saved, other
  tools' keys too) and `properties`, SolidCraft's seven: project, part_number, revision, author,
  organization, description, license (text or null); title, material and free names are refused
  by `document.metadata.set` ("not a design property"; `material` and free `properties` belong
  to a component, `component.metadata.set`, which refuses the root). The seven take text of at
  most 4096 bytes without control characters (tab, LF, CR pass; U+0001, U+0085 do not), "" or
  null removes; any other key must be reverse-DNS and hold an object of at most 65536 bytes as
  compact JSON. A saved design has it as top-level `metadata`, keys sorted. A document opened as
  given is not checked against these rules, so the importer keeps to them itself. An importer's
  returned `metadata` survives `file.import` and `file.save`. In the app the "Design
  Properties" dialog shows the seven as editable text; a tool key appears only under "Other
  tools' data" as one truncated line of raw JSON, so `com.autodesk.inventor` is not readable
  there. How the app shows component properties was not seen.
- **A component's free properties** (`component.metadata.set {component, properties}`): a name
  is 1 to 128 bytes UTF-8, not white space only, no control character; `.`, `/`, `=`, braces,
  `part_number` are plain names. A value is at most 4096 bytes, no control character but tab,
  LF, CR; `""` or null removes it, `" "` is kept; a number or boolean becomes text. At most 256
  names. The fields part_number, description, revision, material, finish: 4096 bytes, the same
  characters. All or nothing; `file.save` keeps what the reply shows. A document opened as
  given is not checked (oversized names and counts survive), but a value that is not text is
  refused on open ("invalid type: integer `5`, expected a string").
- STEP export carries the design's description as `FILE_DESCRIPTION`, author and organization
  as `FILE_NAME`; no part number, revision, project, material or free property; the products
  are named after the design (`Untitled`) and the components.
- **A part as one component**: a document with `components: [{id, name, parent: 0, metadata,
  properties}]`, `occurrences: [{id, component, parent: 0, name: "NAME:1", transform: identity,
  grounded: true}]` and `component: id` on every feature (ids after the features';
  `identification_color_index`, `next_id` may be left out) gives the same bodies and numbers as
  the design at the root, with edge picks as points resolving; `file.import` and `file.save`
  keep components, occurrences, `metadata` and `properties`. SolidCraft numbers features,
  components and occurrences from one counter; the writers keep them apart (a clash was not
  tried). The component commands refuse a name two components hold ("ambiguous component ...;
  use a numeric component ID"): a script's `file.insert_step` of the part's own name is named
  otherwise and renamed back.
- **Names and references**: `component.create` and `file.insert_step` drop white space at the
  ends of a name (Rust's `trim`, not U+200B or U+FEFF) and keep the rest (inner spaces, control
  characters, `/ : . \ | " #`, 300 characters, `root`); white space only gives `ComponentN`; a
  name two components hold is accepted. `file.insert_step` trims the feature's name too, and
  with an empty `name` names the component after the file and the feature after the STEP
  product. A reference is not trimmed. A component reference that is a number in canonical form
  (`"3"`, not `"03"`) is the id of a component when one has that id, else a name; a feature
  reference prefers the name (`timeline.rename {feature: "3"}` renames the feature named `3`).
- **Appearances in a design document**: `appearances: {bodies: {"BODY NAME": look}, components:
  {"COMPONENT ID": look}}` at the top, a look `{color: [r, g, b] 0–255, name, opacity}`. An
  importer's `appearances.components` survives `file.import` and `file.save`; `appearance.chain`
  of every body then resolves to the component's look. Asked headless: `appearance.chain
  {target: {body: NAME}}` or `{component: NAME}` gives `active` (`face`, `body`, `component`,
  `material`) and per step its `look` (`color` as `#rrggbb`, `name`, `opacity`); an `opacity`
  under 1 is kept as written (tests/test_appearance.py).

## What an importer plugin can do

### Interface, install and the options form

- `wit/plugin.wit` is what `plugin check` accepts: it compares the component with the host and
  names the first difference ("expected variant case named unsupported"), so a wrong WIT is
  found without running the plugin. Only the functions a component really imports are
  compared: to check a function, call it. SolidCraft ships no WIT text; an interface is found
  with `plugin check` on dummy components (a name the host links gives "type mismatch with
  ...", any other "function implementation is missing").
- Plugin work on the command line: `--plugins-dir DIR` (an importer installed there by one run
  is used by the next), `--keep-plugin-approvals`, `solidcraft-cli plugin check FOLDER|ZIP`,
  `solidcraft-cli plugin test ZIP` (runs the package's `tests/*.json`; not used), `plugin.grants`,
  `plugin.revoke`, `named` on `file.import`. In a script `file.import` takes `path`, `format`,
  `options`, `named` only (no `importer`).
- **Reinstalling into the app's plugin folder from the command line needs
  `--keep-plugin-approvals`**: without it `plugin.install {replace: true, approve}` keeps the
  approval for that run only; the grant store the app reads (`DIR/.grants`) keeps the old hash
  and the app refuses every import ("stored plugin grants need re-approval ..."). A script that
  imports after an install that approved `input_folder` needs the flag too, or the mapping read
  ends the import. `plugin.grants` (with the flag) shows `status: "current"`.
- An importer gets no settings, storage or dialog of its own: `storage@0.1` is refused for an
  importer ("an importer or a plugin without a runtime has none"); `forms@0.1` is linked for
  command plugins only (`plugin check` refuses it on an importer) and headless fails the whole
  `plugin.run` with "interactive_required"; `design@0.1` (`get-token`, `runtime.listeners`) is
  command world only. `dialog@0.1` (export `update-fields(entry, params)` with `"dialog_hook":
  true`) **works on an importer**: `file.import` calls it with the options (schema defaults
  filled in) before `import-file`; headless its reply is ignored, an error from it ends the
  import, and it may not read the file. What its reply does in the app's form is not known (no
  app check made). None of the three adds an approval step.
- Every call is a fresh instance: nothing persists between imports (a static counter is 1 in
  each `import-file`, also for two imports in one script).
- A package holds importers only or commands only ("ship an importer as a plugin of its own").
- The only input is the options form drawn from `input_schema`. Since 0.50.0 the app remembers
  its values when the user ticks "Remember these options" (per entry, user preference
  `plugin_importer_options`; fields that no longer fit the schema start from the defaults;
  removing the plugin forgets them); with it off File › Open imports at once with the
  defaults. A plugin does nothing for it. Scripts, the command line and MCP never read the
  memory, so the batch scripts and the checks are not touched by what a user ticked (one
  headless try with a settings folder of its own agreed; not proven that it was read).
- **The form**: fields sorted by key unless the schema says `"x-solidcraft-field-order":
  "declared"` (the manifest does: `content`, "Feature history", comes first). Fixed width; a dropdown shows about 26 characters of a
  choice's title (keep titles at most 24). A field's `description` is its tooltip (the owner
  does not want the choices explained there). The manifest's `description` stands above the
  fields (at most 240 characters, no line break); a list in that one line read as a blob. A
  `description` in a `oneOf` entry is accepted but not drawn. Schema keywords it reads:
  `x-solidcraft-icon`, `x-solidcraft-selection`, `x-unit`; since 0.50.0 also section headings
  and help links (`x-solidcraft-section`, `x-solidcraft-help`) and an entry's `"file_first":
  true` (older releases refuse it), none used.
- An option of `"type": "string"` with `oneOf` (`const` + `title`) and a `default` is taken by
  `plugin check` and install; the host checks `file.import` options against the `oneOf` before
  the plugin runs ("could not open bar.ipt: must be one of ..."); the plugin's own check stays
  for `autodesk2sc` and other callers. The approvals do not change with an option (only the
  hashes).
- **An option object is checked against `input_schema` one level down**: an option declared
  `{"type": "object"}` without `properties` refuses any key in it ("is not an input of this
  entry"). An option the schema does not declare is refused too. Our options are flat strings.
- **Button names**: an entry's `label` (`Inventor`, `Fusion`) is its ribbon button's text and its
  group in the Open dialog; without it the button shows the entry's `name` (`open`). The label
  is part of the `approval` hash.
- **Plugin icon**: `"x-solidcraft-icon": "icons/autodesk_import.svg"` at the top of the
  importer entry's `input_schema`, the file shipped in the zip (`tools/package-plugin.sh`
  copies `autodesk-import/icons/`); used for the ribbon button, menu rows and dialog header. A
  top-level `icon` or an entry's `icon` is refused. The SVG must pass SolidCraft's icon rules
  (`viewBox="0 0 64 64"`, absolute `M L C Q A Z` paths, circles, groups, masks, clip paths;
  colours only the `source` values of its icon palette or `currentColor`; round joins and caps;
  at most 64 KiB). `plugin check`, install and `plugin.list` do not look at the file (a refused
  icon is only logged by the app), so `tests/test_plugin_icon.py` checks the rules. Images are
  not part of the `approval` hash. The import report shows SolidCraft's own import icon; the
  interface has no icon field for it.

### Limits and `evaluate`

- **The plugin's limits** (`/usr/share/doc/solidcraft/README.md` "User resource ceilings"):
  - Without `runtime.limits` a call has 10 000 000 fuel, 64 MiB and 5000 ms. The host's default
    ceilings are 100 000 000 000 fuel and 128 MiB (Preferences > Plugins).
  - fuel up to 100 000 000 000: `plugin check` clean, Install asks nothing. One more: `plugin
    check` fails, it installs, and `file.import` is refused until the user raises "Max plugin
    fuel".
  - memory up to 128: nothing. 129: `plugin check` warns, Install asks the user to allow the
    memory, the import is refused until allowed.
  - `deadline_ms` 1 to 600 000 for an importer (30 000 for a command), no approval; 3 600 000 is
    refused.
  - A change of the limits changes the approval hash but adds no kind of approval.
  - `log`: one message over 1 KiB, or more than 64 KiB in one call, ends the import with `log
    size`. Every line goes through `autodesk_core::host_log::Logger`, which cuts a long one in
    the middle.
  - The manifest asks for the most of each that needs nothing from the user: 100 000 000 000,
    128, 600 000. To try other ceilings headless: `--plugin-limits FILE` with `{"max_fuel": N,
    "max_memory_mib": M}` and, at Install, `"approve": {"memory_mib": M}`.
- **What `evaluate` tells an importer about a staged design.** Commands it allows:
  `inspect.measure`, `document.inspect`, `model.edges`, `model.faces`, `timeline.roll_to`
  (`timeline.inspect` and everything else refused, PermissionDenied; feature request 25,
  #21712).
  - `inspect.measure` gives `bodies`, `body_count` and `total` only: no `timeline`, no warnings,
    so a plugin that asks it alone sees neither a failed feature nor what the import of a STEP
    says.
  - `document.inspect {"bodies": false}` gives `timeline[]` with `id`, `name`, `type`, `error`,
    `warning`, `ms` (SolidCraft's time for the feature), `rolled_back`, `suppressed`, and
    `params` and `sketches`. `"timeline": "summary"` leaves `ms` out; `"measure": true` adds the
    bodies (no `total`). SolidCraft's warning on a STEP body whose edges lie off their faces
    ("K edges lie off their faces' surfaces by more than 0.00001 mm ... (up to G mm)") stands
    there on the import feature; the check widens the area by it (MAPPING "The gap SolidCraft
    finds"; widening volume and centre of mass too let a real difference through).
  - `timeline.roll_to {"feature": id or name}` (`{"position": n}`, `{}` for the end) works on
    the staged design; a measure after it gives the body at that step. Cheap: 20 looks took
    1.4 s on a design that takes 4.6 s to build. Headless: `solidcraft-cli eval ROLL.json --in
    DESIGN` with the one command in `ROLL.json`.
  - A failed feature left out of a document changes no body.
  - `clock::now()` is 0 in an importer, and the plugin cannot read its fuel; the CLI prints no
    fuel either.
  - The time limit (`deadline_ms`) counts SolidCraft's time inside `evaluate`. A failing feature
    can take most of it (one fillet of `eyebolt_small.ipt` takes 42 s to fail). A running
    `evaluate` is not interrupted at the limit: the refusal comes when it returns (after 627 s
    at 600 s; some never came back within 750 s). So the plugin can neither foresee nor end an
    `evaluate`, and SolidCraft's build of the returned design is not held to the 600 s at all
    (`Combustion Shell.ipt`: 496 s for the history the plugin wrote).
- **What the plugin's work costs** (fuel by lowering `runtime.limits.fuel` in copies of
  `plugin.json` in 6 % steps): one staging with both looks 0.4 to 3 million plus 60 per byte
  staged; writing the design from the part 170 to 290 per byte (24 when it is mostly STEP
  text); reading the stored solid once more 260 to 1430 per byte of its STEP text; a body of the
  history (`body_after`) 370 to 1070. The wasm part is small in time (5 billion fuel in under a
  second); the time is SolidCraft's: 1.1 to 1.9 times Σ `timeline[].ms` for a design, 0.3 to
  2.8 s per MB for a STEP body. What is left on the heavy parts is the stored-solid reader
  testing vertices and edges against spline nets (`SplineSurface::nearest` looks at the whole
  grid for every point). Memory peak by bisection of `memory_mib`: `White King Body.ipt` 171
  MiB (37 MB solid node), `Intake Fan.ipt` 122.
- The plugin's helps depend on SolidCraft's times, so on the machine's load: a part can get the
  exact body in one run and the history in the next (`AM-0129 Small Final Gear 20T.ipt`).
- Parts with no stored solid that can be carried over and a slow history (`Sprager.ipt`: no
  design after 900 s) cannot be helped by the plugin or by the option for the exact body.

### Batch import (`batch/`, `tests/test_batch.py`)

- `solidcraft-cli run --in part.ipt` and `run part.ipt` do not use the importer (the file is read
  as a script). A script does: `[{"command":"file.import","params":{"path","options"}},
  {"command":"file.save","params":{"path"}}]`. Paths are relative to the caller's folder.
  `file.save` overwrites without asking.
- `--results --json-out FILE` writes the replies as JSON with sorted keys, two spaces, one key
  per line: `[0].loss_report.details.design` says what the plugin gave,
  `details.check.status` how it was checked, `[0].errors` the failed features. The `.sh` reads
  these lines with `sed`; `details.check` comes before `details.features`, so the first
  `"status"` line is the check's.
- A failed step of `run --results --json-out FILE` writes `{results, error: {step, command,
  error}}` to FILE, not a list: a reader must check that it is one. A failed import: exit code
  1, one line `error: step 1 (file.import): ...` on stderr, nothing saved. Without the plugin
  the line ends "no installed, enabled importer plugin reads this file".
- No PowerShell on this machine: `batch-import.cmd` is first run by the `windows-latest` job of
  `.github/workflows/plugin.yml`.

## SolidCraft 0.54.1 against 0.52.0

- Design document `solidcraft/77` (0.53 and 0.54 moved it from 75). The plugin interface, the
  capabilities and what `plugin check` says of the zip are unchanged.
- The release notes say a file opened with an importer plugin has no size, fuel or time limit
  any more (0.54.0). Not measured here yet: the plugin's own limits and its refusals of large
  Fusion designs still stand as written.
- `document.certify_geometry {on}` is a new design setting, off by default: blends, corner
  patches and offset sheets are sampled, not proved. On or off made no difference to the two
  parts below.
- **A fillet that built in 0.52.0 is refused**: `Low speed shaft.ipt` (windmill set), Fillet2:
  "SMLib fillet: ... Fillet Corner Error: Unable to Compute Geometry". The part opens as its
  exact solid; it left `tests/starter.json`.
- `VE-151 LiftingLug.ipt` (2019 samples) measures an area 0.0010 % off its stored solid and is
  WITHIN TOLERANCE where it was exact.
- On the 5 percent sample the parts' verdicts are otherwise as on 0.52.0 (3 became EXACT, 1
  DIFFERS); every cached answer is asked again, so the first run is slow and its TIMEOUT count
  is read only after `--only-timeouts`.

## SolidCraft 0.52.0 against 0.50.0

- Design document `solidcraft/75` (0.51.0 had 72 to 74). The plugin interface, the capabilities
  and what `plugin check` says of the zip are unchanged. A saved design is a zip container by
  default; `--save NAME.json` writes plain JSON.
- A document marked 69 still opens, and every feature of it is then saved with
  `least_face_piece_order: true`; one marked 75 has no such field.
- **A new sketch point on an existing free point is not made.** A point of `sketch.point`,
  `sketch.line`, `sketch.circle.center` or `sketch.arc.center_point` within about 1e-7 mm of
  an existing one takes that point: the id it would have had (`q12`, `c3.center`) does not
  exist, and a later constraint, dimension or hole naming it is refused ("unknown entity",
  "no point `c3.center` in the sketch"). `connect: false` makes the point; the script writer
  gives it on all four. Points are joined where the file joins them: by a named corner
  (`l1.end`) or a constraint. Reported: #24863.
- **A coincident constraint between two points of curves makes them one point.** Between
  points of lines, circles and arcs (`l1.end`, `c1.center`), at one place or apart, the call
  makes no constraint and answers `point`: the id that stays, the point of the curve made
  first, whichever side it is given on. Sketch commands still take the other id; `solid.hole`
  does not ("no point `c1.center` in the sketch"), so the script writer names a hole's points
  by the id that stays (`script::merged_points`). A point of `sketch.point` is not merged: it
  gets a constraint. Reported: #24862.
- **Parts exact on 0.50.0 that differ on 0.52.0** (13 after the fixes above): features
  SolidCraft no longer builds (a sweep with a corner in `KickPlate-B`, 5 files; a fillet, a
  revolve, three extrudes: "radial sector search", "not a closed solid", "relating the
  operands' entities failed"), a hole whose body departs by 0.001 % (`Cross Bar`), and a round
  edge that now projects into a sketch as an arc, not a circle, which shifts the ids of the
  circles after it (`AC02`, `pi-holder`).

## The corpus run: time and traps

### Where the time goes

- **The parts are short once their answers are kept**: the importer's two calls on a part take
  about 0.07 CPU s (median 0.009 s wall). What is left is the parts at the limit: on 2026-12-02
  16 of 17,716 took about 65 % of the phase's slot time, 6 of them on the plugin's route alone
  after the script route was TIMEOUT at once. A run no longer starts a route that ran out again
  in the last retry (below); a part that runs out for the first time is paid once.
- **The assemblies are SolidCraft's time, not the importer's**: the importer writes a 10 MB
  design in 0.3 s; SolidCraft opens it in 6 to 8 s (reading and checking each part's STEP is
  nearly all of it, `--validation off` saves nothing) and the check's time follows the megabytes
  of design. A design whose answer is kept costs about 1 s, so a run is long only for the designs
  that are new or that the importer now writes differently. An assembly with constraints is
  opened once for the importer's proof and the check together (`--check-also`).
- **Measuring a large assembly design takes far longer than opening it**: the time is
  SolidCraft's mass integration, once per placed body (`--profile`: `solidcore mass_properties`).
  The check measures each part's STEP once and only as many placed bodies as fit (MAPPING.md
  "Checking an assembly").
- **Making constraints in an opening makes it 1.5 to 2.6 times as long** as a plain opening (not
  growing with the square of their count), and a refused constraint opens the design once more
  without it; after one refusal of such a design the constraints are not asked again
  (`MOST_REFUSED_MS`). An opening's time can be far above the 4 s per MB the check reckons.
- **One part can make an opening far longer than its size tells** (`element.iam`: 44.5 s of an
  81 s opening is one 0.69 MB spring with one helical spline face). The importer takes the
  opening's own time from the reply to a refused one and keeps a checkpoint before the
  sub-assemblies' constraints (MAPPING "Constraints and joints in the files of sub-assemblies").
- **Where run 52's 14 assembly TIMEOUTs go**: none is the importer's own work (`--no-run` takes
  0.1 to 19 s); every one is SolidCraft's time. One plain opening of a 30 to 160 MB design takes
  84 to 227 s wall and 300 to 1250 CPU s; an assembly with constraints costs two such openings
  plus the measure. One part alone can do it (a 0.8 MB cam shaft brought in as surfaces, 152 s on
  one thread, twice). A part SolidCraft refuses inside the design costs a whole opening more,
  because the importer learns it only by opening the design. A 9.6 MB wire with approximated
  faces takes longer than 300 s to measure alone, so assemblies placing it never reach their
  design.
- **Whether an assembly with constraints finishes depends on what earlier passes kept**, not on
  the time of its first opening: each pass keeps what it got (the first opening in one pass, the
  proof in the next).
- **More jobs do not cost more CPU**: the run is CPU-bound and an opening's helper threads take
  the free cores. Pinned to one CPU (`taskset -c 3`) an opening took 35 s CPU against 11 s: its
  helper threads (`step-checks`) want cores of their own; `RAYON_NUM_THREADS` changes nothing.
  The owner's limit is 6 jobs.
- What is left when nothing is asked: a part 0.074 CPU s, an assembly 0.3 CPU s, the check's own
  Python about 1 % of that.
- Each parts' run says where its time went: `seconds` in every row of `check-report.json` (the
  script route; `plugin.seconds` the plugin's), the phase's `started` and `seconds` in
  `check-report.run.json` (a retry's in its `retries` entry), and one line in the report and the
  log: median, the share of the slowest 1 %, what the parts at the limit took.
- Each assemblies' run says where its time went (`work` in `check-assemblies.run.json`, last line
  of `check-assemblies.log`): the importer's calls apart (`write` = `--no-run`, `prove` =
  `--check-only`, `plugin` = `--as-plugin`) with each kind's CPU seconds (`os.wait4`: not those
  killed with it, so a killed importer's SolidCraft is missing). Compare CPU seconds: the wall
  time of a sample is its tail.

### Traps of the run

- **A TIMEOUT count is comparable only after the same retries, and a run that changes every
  design starts from nothing.** Each importer call keeps every answer SolidCraft gave it before
  it was killed, so a second and a third attempt finish what one cannot; a change to the bytes of
  every design asks everything again, and most such assemblies are not inside 300 s on one cold
  pass. Read a TIMEOUT count after `--only-timeouts` (twice when a change rewrote most designs)
  and say how many passes it took.
- **One input gets two attempts, the second in `--only-timeouts`; after that its mark is
  confirmed** (`KEY.tried` when the retry forgets a mark, `KEY.confirmed` when the input is
  marked again there) and the retries after it do not ask SolidCraft for the same bytes again:
  a quiet pass costs what is new or what the importer now writes differently, not every known
  timeout (2026-12-02: 16 parts took 40 minutes two at a time, every round). The price: an input
  near the limit (205 s once, past 300 s twice) stays TIMEOUT; `--retry-timeouts` or a longer
  `--timeout` ask again, and a new SolidCraft build starts a new cache. The marks of whole files
  (`file-*`, `assembly-*`, `importer-*`) are never confirmed.
- The marks are cleared once in a run, before its parts. (Cleared again before the assemblies,
  the marks the parts' retry had just set were gone.)
- `tools/check.py` on an overloaded machine writes "no result after 299 s" into the cache; a
  later plain run then says TIMEOUT without trying. `--only-timeouts` clears it, once: run that
  pass on a machine that does nothing else, or its second timeout is confirmed
  (`--retry-timeouts` undoes it).
- **A timeout is paid in full in every run unless it is marked.** An input `solidcraft-cli` ran
  on alone for 80 % of the limit is marked (`out/cache/*/HASH.timeout`) and is TIMEOUT at once
  in later runs until the importer writes something else for it; `--retry-timeouts` tries again.
  A part killed while many short rebuild rounds added up is not marked: the next run has those
  rounds kept and gets further, so a part can go from TIMEOUT to a real verdict with no change.
  The importer's own call on an assembly is marked at 80 % (`importer-HASH.timeout`, key over its
  arguments and the file's size and time, not the binary; the importer then exits 4, read as
  TIMEOUT), and an assembly that runs out of time again under `--only-timeouts` or
  `--retry-timeouts` is marked whole (`assembly-HASH.timeout`, per route) until the next retry.
  A part is marked the same way (`file-HASH.timeout`, per route: key over the path, the route
  and the file's size and time): the runs after the retry give TIMEOUT, or "not known: timeout"
  for the plugin's route, without starting the importer. The plugin's route is marked also when
  the script route left it no time in the retry: started alone it would get the whole limit.
- A TIMEOUT depends on the machine's load: do not read one as a regression. A part that builds
  more takes longer, and the plugin column's measurement shares the part's 300 s ("not known:
  timeout"); a change that keeps more sketches can make a part with many refusals TIMEOUT on its
  first check. Run such a set twice more before calling it a regression.
- **Fresh runs differ in the bodies measured** of large assemblies: which bodies `choose` takes
  follows the parts' measure seconds kept with their answers, which depend on the load of the
  run that measured them. To compare two versions of the check, give both a cache holding only
  the same parts' measures (`part-*.json`). TIMEOUT stays on the wall clock: compare TIMEOUT rows
  apart.
- **A second run in the same tree is not a time measurement** (the answers are kept per tree):
  compare times with `--no-cache` on both and read CPU seconds; beside a full run the same
  assembly ran 205 s once and past 300 s twice.
- **Replaying kept answers needs the importer that wrote them**: a change to the STEP text
  changes every key of the importer's cache. Build the importer of the run (`git worktree add
  --detach DIR COMMIT`, own target) and put a stand-in `solidcraft-cli` that exits 1 first in
  `PATH`, so that nothing missing is asked.
- **`tools/check.py FILE.iam` looks for the parts below the file's own folder** (`set_root`), so
  an assembly whose parts lie two folders up comes out with `part-not-found`. To check named
  assemblies as the corpus run does, call `check.assemblies_only` with the corpus as the top
  folder.
- **A design over the open limit keeps its refused parts**: `--refused FILE` (parts SolidCraft
  refused alone left out before the importer's first opening) saves an opening only for a design
  SolidCraft opens. A design over the 256 MB (MiB) open limit that drops below it without its
  refused parts ran SolidCraft on the whole design (2.6 GB, past 300 s) where the opening would
  have refused it at once; so the check gives no `--refused` when the `--no-run` report names
  `design-over-open-limit` (`check_assembly.write_refused`, tests/test_check_open_limit.py). A
  shortcut that changes what is opened must be checked for every way the opening it replaces
  could have ended.
- **At most 100000 placements**: SolidCraft walks a design's occurrence tree up to 100000
  placements (the root, the top occurrence and every occurrence where it stands, each placement
  of a sub-assembly counted with everything below it; also at most 64 levels) and stops there
  without a warning: the bodies further on are not in the design. The importer leaves the top's
  occurrences that do not fit out whole and names them (`occurrence-over-placements`).
  `inspect.measure {bodies}` takes at most 10000 names.
- **`inspect.measure {bodies: [...]}` refuses the whole call for one unknown name**;
  `{names_only: true}` costs nothing. **Body names in an assembly design are made unique per
  body from the import's own name**: each body of an import feature takes the first free name of
  `BASE`, `BASE (2)`, `BASE (3)`, ... over the design (BASE the product name), so the second file
  of a part of several bodies continues the numbers (`X (3)`, `X (4)`), never `X (2) (2)`; a part
  not measured alone still takes its names. The first placement of a component is plain, the
  others `NAME (top:1/sub:2/pin:1)` or, in some designs, `"NAME"@occ[10/15]`, NAME there with
  a backslash before each `"` (`"1/2\" Hex"@occ[285/727]`; before a backslash too, assumed:
  `check_assembly.placement_named`).
- **`solidcraft-cli eval SCRIPT --in DESIGN` measures every body after the script**, so a cheap
  question to a large design is no cheaper: `run SCRIPT --in DESIGN --results --json-out F`
  gives the commands' replies alone.
- **A design with a failed feature**: `eval` opens it and measures what was built
  (`timeline[].error` names them); `run --in` and `run` of a script with `file.import` fail ("N
  timeline feature(s) failed, so nothing was written"; `--allow-errors` writes the bodies). One
  part STEP SolidCraft cannot import fails that part's import feature; the design opens. A
  `file.import` whose importer returns such a design succeeds with `errors: 1`.
- **A solid that will measure without a volume says so when it is imported**: the import
  feature's `warning` holds "imported as surfaces: pcurves failed on 2 of 22 faces…" (also
  `defects` of kind `imported_as_surfaces`; `part-as-surfaces`). A part's stored solid may also
  measure without a volume (not closed or not consistently oriented): its placements cannot be
  compared.
- **A part whose STEP SolidCraft reads in other bodies than the stored solid has** is not
  compared in an assembly, but it counts as the bodies SolidCraft lists of it alone.
- **SolidCraft measures an approximated solid differently where it stands**: a stored solid
  with `tolerance_mm` 0.2 measured 1e-5 relative off its volume alone at its placement (area
  equal to 1e-14): its faces do not close exactly, so the boundary integral depends on the
  origin. The rule of the parts' check for such solids applies (MAPPING "Checking an assembly"
  3); an exact stored solid stays at 1e-6.
- **"What blocks" lists break ties by set order**, which changes with Python's hash seed:
  compare counts, not the order of equal ones.
- **Assembly lines must not go into `check-run.log`**: `tools/progress.py` counts a line that
  starts with a part verdict word as a part (they go to `check-assemblies.log`).
- The reasons "SolidCraft leaves faces of the stored solid out" and "... as an open body" stand
  on the same parts: their counts must not be added.
- The document route costs one more SolidCraft call per part with a reference (median 0.5 s
  when none is kept). A document that needs more than the time the script route left is "not
  known" and is tried again in every run.
- The `ms` in a cached `eval` answer are from the moment it was first asked, often a full run
  with every core busy. The plugin column's time budget counts with them, so it ends the helps
  earlier than the plugin on an idle machine does (MAPPING "One rule, two callers"). Compare
  designs, not `stopped`, between the column and the real plugin.
- A part the real plugin cannot finish within its limits is seen by the check only as far as
  the plugin's own estimate goes (`plugin.over_budget`, "The plugin's limits" above). What
  SolidCraft itself does to the plugin shows only when the plugin itself runs (`--plugins-dir`,
  a script with `file.import`, and `run --allow-errors`: without it an import whose design has a
  failed feature looks like a failed import and is none).
- A converter rule that asks the stored solid's history (`around`) once per step can push a part
  past the plugin's work limit ("no proofs") with no change to its verdict: look at the "too
  large for the plugin's limits" count after such a rule.

## SolidCraft's own defects

### SolidCraft 0.45.0 and later: the defect reports

Repros and issue numbers in `~/.local/share/solidcraft-inventor-import-repro/reports/`
(`INDEX.md`; `RERUN-0.46.1.md` the last full rerun). What was fixed by 0.46.1 is left out here;
the rest was unchanged then and has not been rerun since.

- **STEP import can return a closed body with a wrong volume and no error** (loop order of a
  cylinder face, #20527; a rod with a cross hole and a joined tube, "volume sign", #20530; a face
  crossing a closed spline surface's seam, #20528): never take a closed import as right without
  comparing its volume.
- STEP import depends on order: the order of a face's bounds, of the faces in the shell, or
  where a cylinder's seam lies can decide between refused, right and wrong volume.
- A seam vertex a few times the stated precision off, towards the side the face's edge leaves
  into, makes the face refused ("loop across ... seam without a seam edge"); the other side is
  accepted.
- At most 4096 control points per B-spline. Rational nets are not extended past their knot range
  even within the file's tolerance; non-rational nets are. "UV trim on [0, 1]" comes from the
  edge's own parameter range. A loop running the wrong way gives "a face with several loops
  around its axis". The band and winding limits are not plain turn counts (spans per turn
  matter); a band that winds more than 64 turns is not taken.
- A closed edge whose vertex is not at its closed curve's start is refused for any end gap on a
  polynomial cubic ("spline seam endpoints do not coincide"), on a rational curve from about
  1e-7 mm; with the vertex at the start gaps up to 1e-3 mm pass.
- An edge on a closed B-spline across the curve's start whose first vertex lies 1e-13 to 1e-11
  (in parameter) from an inner knot but not on it: the whole solid is refused ("portable B-rep:
  knot multiplicity"). **Our writer snaps such vertex parameters onto the knot.**
- A torus face bounded by one loop without seam edges, the torus minus a disc, is read "turned
  over" with no mass; the disc side reads right. Torus faces that keep the handle want seam
  edges, as SolidCraft's own export writes.
- The thin flat ring turned over (#20514); a loop of two edges on one line where the faces of
  each edge are tangent is refused ("contradictory edge orientations" or "loop encloses no (u,
  v) area"); paired there-and-back it imports.
- One closed B-spline curve split into edges whose last piece is under about 5 to 10 % of its
  span gives "one bound"; `SURFACE_OF_REVOLUTION` and `DEGENERATE_TOROIDAL_SURFACE` bands try
  only their quarter lines for a seam (the same band as a `SPHERICAL_SURFACE` reads).
- A closed B-spline surface over several close turns of a wire, cut at a grazing angle, loses
  its face ("an edge lies N mm off") or stalls; #20575's `-hang-b` returns as surfaces on later
  builds, not closed.
- Fillet and chamfer size limits (#20515), status-1001 fillets (#20516): many refusals depend on
  order or on how the same body was made (`solid.cylinder` against an extrude), on a 0.01 mm
  move, or on one side and not its mirror image ("Unable to Make Topology", "the trim leaks",
  "the trim at the creases", "Unable to Process Rollover", "Corner Geometry Computation
  Failure"). A fillet on the cone-to-plane edge of a revolved ring segment fails or builds by
  the revolve angle with no pattern, and the failure shows only at the next feature.
- `solid.chamfer` checks its size per feature (refused together, built as two); a chamfer whose
  contact line runs into a boss cuts the full wedge under the boss (by design, SolidCraft
  #4055); built after the chamfer, the boss gives Inventor's stopped chamfer.
- A fillet can leave its own body unmeasurable with no timeline error (#20531): `eval` then has
  `bodies[].error` and no `volume_mm3`, every later feature is refused with an error about the
  body (so the first refusal is not always the feature at fault), and `total` leaves the body out
  silently. `autodesk2sc` finds the fillet and leaves it out with a loss.
  `solid.mirror {"features": [...]}` replays a fillet on the reflected body and can leave such a
  copy; `solid.mirror {"bodies": [...]}` gives a measurable one.
- `sketch.create {"plane":{"face":pt}}` stores the face's plane as held at that moment, rounding
  noise included (up to 4e-11 rad after a flush join); a document's face sketch keeps its stored
  plane. The script's solver moves points by up to 1e-9 mm from 9-decimal inputs. A cut meeting a
  floor tilted 2e-11 to 1e-7 rad fails "would remove all of Body1"; a revolve and a cut from one
  sketch fail "resolve_proto_edge" when one arc end is 1e-9 mm off its circle (#20533). Read a
  face's plane: `sketch.create {"face": pt}` then `document.inspect {"sketch_counts": true}`.
- Sketch constraints are applied when a document is opened, so a document is not fully taken as
  drawn; one shared end point at a kink and two end points at the same place give different
  fillet results.
- An extruded cut followed by an overlapping revolved cut can fail in the boolean ("no single
  nearest point"); revolve first builds.
- **The two writers can disagree on one part**: features refused or left unmeasurable in the
  script and built in the document, with the bodies before them equal to 1e-8 mm³ (`bar.ipt`
  `Fillet1` once; `WA01.ipt` `Extrusion30`; `Cycloidal gear 02.ipt` `Fillet2`, where the
  script's own command on the document's body builds: the body, not the command). What differs
  in the bodies was not found. To make such a pair: `autodesk2sc PART -o DIR` leaves the script
  as the retry loop ran it; put the feature's command back and cut after it; cut the document of
  `--emit document` after the same feature; `solidcraft-cli eval` both, and both once more
  without the feature.
- **Refused fillets on a body equal to the file's**: of those, a few build by one command per
  edge in the file's order or with `tangent_chain: false`; most build nothing tried (`turn:
  swept`, reversed order). Causes: the round is wider than a face beside it and Inventor lets it
  run on over the next face; corners where rounds meet; the blend surface or its trim; the
  result fails SMLib's check. One command per edge is **not** the same body in general (where
  the rounds of two edges meet, the order decides), so the importer uses it only after measuring
  against the file's body (MAPPING.md "A fillet SolidCraft refuses, asked for another way").
  Repro scripts per reason in `~/.local/share/solidcraft-inventor-import-repro/fillet-refused/`.
  Refusals "is where N edges meet", "edge is smooth", "there is no body" and "no edge at" stood
  on a body already not the file's and say nothing about the fillet. `Exhaust.ipt` `Fillet1`
  ("no edge at" on an equal body) is ours: after an earlier loss rule 2 puts the point where the
  body has no circle. Not fixed.
- **`solidcraft-cli eval` silently ignores unknown parameter keys** (`solid.cylinder
  {"center": ...}` built at the origin); only `run --param-check strict` reports them.
- `solidcraft-cli run --results --allow-errors` still stops at the first failing step (exit 1,
  nothing on stdout). `solidcraft-cli eval` of a design with a failed feature exits 1 with the
  report on stdout (`--allow-errors` exits 0): a tool must not take status 1 for "no answer".
- A stall in the STEP reader against one in `mass_properties`: tell them apart with `run --in
  F.step --save x.sc --quiet` (import only) or `eval --profile`. `gdb` and `perf` cannot attach
  on this machine (ptrace_scope 1, perf_event_paranoid 4).
- Headless edge picks: `model.edges {"body": NAME}` in a script run with `run --results
  --json-out` lists each edge's midpoint and its two faces.
- A nightly's tag can predate a merge it is announced with: check `gh api
  repos/.../compare/MERGE...TAG` before taking a fix as released.

## Assemblies

### Assemblies: what SolidCraft and the plugin interface allow

**The limit first: an importer reads only below the folder of the file the user opens.**

- `source.read`, `source.size` and `source.resolve` take a path relative to the folder of the
  imported file, with `/` between names, sub-folders included (names with spaces and umlauts
  work). Refused: `..` anywhere, `.`, an absolute path, a symbolic link ("links are not
  followed"), a name that starts with a dot (below). `\` is not a separator (tested on Linux
  only).
- **A refused call ends the import even when the plugin catches the error** ("permission
  denied: input_folder: ../up.txt is not a plain path inside the folder"); the host keeps the
  first refusal of a run and fails the import with it when the plugin returns (`evaluate` errors
  are "for that call only"). The same for `source.read` of a file that is not there. So: never
  ask for a path with `..`, and ask `source.size` or `source.resolve` (they answer none for a
  missing file) before every `source.read`.
- **A file name that starts with a dot ends the whole import**: `source.read` of `.5 inch
  bearing.ipt` is refused as "not a plain path" (FRC robots name parts by inch sizes). Such a
  name is never asked (`finder::plain_path`, also in the command line's `DiskSource`): the part
  is `part-not-found` with the advice to rename it or use the command line.
- No way to list a folder or to search by name. `source.resolve` gives the path as the folder
  spells it: the path itself when it exists, else the one file in **that** folder whose name
  matches ignoring case; folder names must be spelled exactly (matters on Linux and macOS), two
  files that differ in case only → none, a name in another folder → none. `source.size` and
  `source.read` do not ignore case.
- An importer cannot have folder grants: `runtime.permissions.files` (and `command_groups`) in
  an importer is refused by `plugin check`, also with `commands@0.2`.
- A file SolidCraft opens through a plugin must be a regular file ("not a regular file" for a
  symbolic link); hard links in a scratch folder work for a measurement that needs a folder
  without one file.
- About 28 % of the corpus assemblies are complete on disk but keep some files outside their
  folder (a `Parts` folder beside `Assemblies`, a library): out of the plugin's reach.

**The permission.**

- Manifest: `"runtime": {"permissions": {"input_folder": true}}`. `plugin check` has no
  complaint; `plugin.install` (dry run too) shows `permissions.input_folder: true`; the approval
  hash changes. One approval for the plugin, not per folder or per import, bound to the package
  hash, so a new build needs `approve` again.
- Headless the approval is `plugin.install {path, approve: {input_folder: true}}` (with
  `--keep-plugin-approvals` it stays in `DIR/.grants`). Installing over an installed plugin
  needs `"replace": true`; the parameters are `path`, `approval`, `archive`, `replace`,
  `dry_run`, `approve`.
- **`solidcraft-cli run` uses the app's approvals only with `--keep-plugin-approvals`**:
  without it a plugin installed and approved earlier runs with nothing approved, so the importer
  fails on every part. The batch scripts pass it; a test installs with
  `--keep-plugin-approvals exec plugin.install {path, approve: {input_folder: true}}` and runs
  with the same flag.
- Without the approval every `source` call with a path other than `""` ends the import ("reading
  a.txt beside the imported file needs the input_folder permission"), even for the opened file's
  own name and even when the plugin handles the error. **The mapping file therefore makes every
  part import need the approval**: `source.size("inventor-import.json")` counts as reading beside
  the file. With `file_properties` = `none` (no mapping file is asked) a part imports without
  it; an assembly ends at its first part file.
- **An importer cannot know whether it has `input_folder` without losing the import**: options,
  `file-info`, `source.*("")` and the `evaluate` session are the same with and without it
  (`plugin.grants` in `evaluate` is refused softly); an importer has no `commands`, no
  environment, no manifest echo. No soft probe exists (feature request 22).
- Who lacks the approval (from SolidCraft's docs and Install dialog code, not tried in the app):
  the app's Install approves everything the plugin asks for, with no box to leave one out, and
  Preferences > Plugins has no approval controls; so only a plugin copied in by hand, one
  revoked, a headless install without `approve`, or `run` without `--keep-plugin-approvals` runs
  without it. The way back is Install plugin… with the zip again.

**Limits when reading.** A chunk is 1 byte to 1 MiB ("source.read chunk (1 byte to 1 MiB)").
All files of one import together: 1 GiB ("source: more than 1 GiB read in one import"; a
700 MiB file reads in 0.5 s, `source.size` of a 3 GiB file answers). No limit on the number of
files or calls seen (500 files read in 0.3 s, 20000 `resolve` calls pass). The loss report is at
most 1 MiB ("the importer's loss report is larger than 1 MiB") and has the fields `summary`,
`items`, `details` only. So the reading is not the limit; the budget is: 100 billion fuel, 600 s
and 128 MiB for the whole assembly. An assembly converts each part once, writes it out and frees
it, and decides per part how much it can afford. Of the assemblies a plugin can read whole, half
have at most 4 files, 90 % at most 18, a few more than 500 (largest 1485); none near 1 GiB.

**Components and occurrences in a design document** (beyond "A part as one component" above):

- `components: [{id, name, parent}]`: `parent` is the id of the component it belongs to (0: the
  design). A feature carries `component: id`.
- `occurrences: [{id, component, parent, name, transform, grounded}]`: `parent` is the
  **component** the occurrence is placed in (0: the design), not an occurrence. A part placed
  several times is one component with several occurrences; a sub-assembly is a component without
  features whose child occurrences have it as `parent`. A component's `parent` need not be the
  component an occurrence of it stands in.
- **`transform` is four rows that are the images of x, y, z and the translation**
  (`[[xx, xy, xz, 0], [yx, yy, yz, 0], [zx, zy, zz, 0], [tx, ty, tz, 1]]`, mm): the transpose of
  the row-major matrix that `occurrence.move {to_matrix}` takes and that the Inventor file stores
  (FORMAT "Occurrences"; cm there). Written the other way round every turned part is turned the
  wrong way and nothing is refused (the transpose of a rotation is a rotation). Transforms
  compose down the tree like `Placement::then`.
- A transform that is not a rigid motion is refused when the design is opened ("damaged design:
  an occurrence is not placed by a rigid motion within 1e9 mm"): a mirror and a scale both; 1e-7
  off orthonormal passes.
- `grounded: true` on several occurrences, also on one of a part placed elsewhere ungrounded, is
  kept.
- `inspect.measure` lists one body per placement in world coordinates and names the **first**
  placement of a component by the plain body name and every other one `BODY (top:1/sub:2/pin:2)`
  (the path of occurrence names from the top): match bodies by place, not by name alone.
- Commands: `component.create {name, parent?, grounded?}` (the first part of a design is
  grounded by default), `occurrence.copy`, `occurrence.move {occurrence, to_matrix | matrix |
  translate, axis, angle}`, `occurrence.ground`, `occurrence.reparent`, `component.list`,
  `assembly.mass_properties`, `occurrence.properties`, `assembly.bom`, `component.insert_design`
  (a linked `.sc` file; not usable from an importer, which returns one design).
- **How SolidCraft's own STEP import structures an assembly**: one component named after the
  file, grounded, holding **one** import feature for the whole file (`type: "import"`,
  `components`, `inserted`); below it the root product and one component per product (a
  repeated part one component with an occurrence per placement), none grounded; all placements
  held by one rigid group (`assembly.rigid_groups: [{id, name, component, members}]`); the
  document also gets `body_components`. A hand-written document of that shape with one import
  feature per part component opens and measures; it needs no `body_components`.
- **Linked designs** (measured on 0.49.1, design format 68): `links: {COMPONENT: {feature, path,
  file_sha256, inherited | step_names}}` and an `import` feature with `file`, `step_blob`; the
  path is stored relative to the design's folder. A `.sc` link saved with bodies holds a STEP
  that SolidCraft re-exports from the linked design, and that round trip changes bodies (area up
  to 1.2e-4, a part without volume, joints losing their face); saved without bodies each linked
  design is evaluated, exported and imported again on open (slower). A STEP link
  (`file.insert_step {link: true}`) keeps the file's own bytes and the bodies exact. A linked
  design is one component with all its bodies; a linked sub-assembly keeps none of its
  components, occurrences or joints. `component.extract` and `component.replace_with_link`
  refuse an import component. In an importer's document a relative link path is taken against
  the process's working folder, not the imported file's, and an importer knows no absolute path.
  On the 12 assemblies timed no link saved time or memory over the single design.
- **Where an opening's time goes for an import feature**: opening runs `step.import`; the first
  `inspect.measure` holds the imported parts' check (`import step.check`), the mass properties
  (once per placed body) and the bounds. A headless `file.save` of a design with an import never
  keeps the model cache (`cache_not_saved`: "an imported file's parts were still being
  checked"). Nothing is reused between two designs with the same STEP text, between runs, or in
  one session.
- **A STEP file's uncertainty** (`UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(u), ...)`) is
  SolidCraft's modelling tolerance for that import. An edge whose gap to its face is above u gets
  a tolerance of its own (the warning "N edges lie off their faces' surfaces by more than u mm
  ... (up to G mm)"), and such a body is slow at every later step and a bad partner for a
  boolean (a cut on such an imported body doubled the volume on 17 corpus parts). The gap is
  three times the distance of the edge from the face at a few even points of the edges as
  SolidCraft has split them (16 pieces gave its number to 10 digits on 6 of 7 parts), and the
  threshold is sharp. Its own export writes its largest gap as u. A u above the shortest edge is
  not taken ("read at ...": a quarter of that edge), and a u near the smallest edge can give
  another body. An exact body measures the same with any u; the area of a body with gaps moves in
  its 6th to 7th digit with u. MAPPING.md "The uncertainty written".
- A u at or above the size of one thin face reads the body open or with another volume (a band
  0.001 mm wide, a nearly flat cone, a degenerate torus); faces on a closed spline surface broke
  at u from 1.5E-4 to 0.01 ("seam edit left a trim crossing the base period"), yet a loft body
  with such faces needed its raised u for a later loft to build; no number found tells them
  apart (MAPPING.md "Thin faces"). Method: rewrite the one header line of our STEP with u stepped
  up and `eval` each; `model.faces {"body": NAME}` gives per-face areas to find the face that
  moved. Measure edge gaps after the bodies, only up to the u in sight, and from points, not
  spline distances (`distance_from_curve` of a spline samples the whole curve per call: 30x the
  reader's time). SolidCraft's mass properties can be off on their own: `14-20x0500_bhcs.ipt`'s
  25 faces sum to neither measure.
- No effect on an opening's time: `FILE_NAME` and `FILE_DESCRIPTION`, the AP242 schema name,
  `FACE_OUTER_BOUND`, numbers as `0.0`, pcurves with `SURFACE_CURVE` and `SEAM_CURVE`, seam edges
  written or left to SolidCraft. Its export writes a `DEGENERATE_TOROIDAL_SURFACE` as a spline
  surface (not the same area).
- SolidCraft keeps what it read of a STEP file, by the file's hash, in
  `$XDG_DATA_HOME/solidcraft/imports/*.sc`: a second `eval` of the same text shows no import
  spans. Time an import with data folders of its own (fresh `XDG_DATA_HOME`, `XDG_CACHE_HOME`,
  `XDG_CONFIG_HOME`, `XDG_STATE_HOME` per call), one process at a time: the mass properties run
  in parallel, so times taken beside other work do not compare.

**Joints and constraints.**

- In the document under `assembly.joints`: `{id, name, kind, a: {occurrence, snap}, b:
  {occurrence, snap}, values, limits, offset, offset_xy, angle, constraint?}`; a snap is a face by
  name and pick point (`{type: "face_center", pick, face: "F3:+z", x}`) or a datum (`{type:
  "plane", plane: {type: "datum", datum: "o:10/origin/XY"}}`).
- `joint.create` kinds: rigid, revolute, slider, cylindrical, pin_slot, planar, ball, and the
  relations parallel, perpendicular, angle, point_on_plane, point_on_line, line_on_plane.
  `joint.as_built {type, a, b}` ties two occurrences where they are. Motion links: `joint.gear`,
  `joint.rack_pinion`, `joint.screw`, `joint.cam`, `joint.motion_link`. `joint.rigid_group
  {occurrences}`.
- `assembly.constraint.create {type, a, b, offset?, angle?, flip?}`: mate, flush, distance,
  concentric, insert, parallel, perpendicular, angle, tangent, point_on_axis; each is kept as a
  joint of the kind the rule needs (a mate: `kind: "planar"`, `constraint: "mate"`). Insert needs
  two round edges and tangent a planar and a round face. **Creating a constraint moves `b`** to
  fulfil it, so the check of an assembly must run after the constraints.
- Inventor's kinds against SolidCraft's: mate (planes; axes; points) → `mate`; `concentric`;
  `point_on_axis` or relation `point_on_plane`; flush → `flush`; insert → `insert`; angle →
  `angle`; tangent → `tangent` (plane and round face only); symmetry → none (loss item); motion
  → `joint.gear`, `joint.rack_pinion` (between joints that turn; Inventor relates faces);
  transitional → `joint.cam` perhaps (loss item); the five joints → `revolute`, `slider`,
  `cylindrical`, `planar`, `ball`; grounded → `grounded: true`.
- **Tangent of two round faces: taken as `face`, but not a tangent**: `assembly.constraint.create
  {type: tangent}` with two cylinder walls (or a cylinder and a cone) as `face` is made as
  `line_on_plane` (one wall a plane through its face centre, the other its axis) and conflicts
  where the parts touch; as two `circle`s refused; a sphere: "joint origin: no planar face
  there". `distance` between two walls as `face` is a `planar` joint between face-centre frames.
  Never write either for a round pair (feature request 24 stands).

**Construction geometry in a component**:

- A construction plane, axis or point is a feature with `component`: `construction_plane`
  `{plane: PlaneRef}` (fixed: `{type: custom, plane: {origin, x_dir, y_dir}}`),
  `construction_axis` `{def: {type: two_points, a: {type: point, p}, b: ...}}` (also
  `through_face`, `normal_to_face`, `two_planes`, `edge`), `construction_point` `{def: {type: at,
  point: {type: point, p}}}`. Each placement of the component shows it moved by the placement.
- **`construct.plane {refs: [{plane: ...}]}` picks `construct.plane.offset` and wants an
  `offset`; with `offset: 0` the plane is saved as an offset of a custom plane with a new
  parameter `d1`.** Writing `custom` in the document makes no parameter.
- **Names**: a command refuses a construction plane whose name any feature of the design has;
  axes and points have no such rule. A hand-written document with two features of one name opens
  without a word, and then hiding by name is ambiguous: write unique names (`copy_name`'s rule:
  `X (2)`, `X (3)`, `X)` → `X)(2)`).
- **Hidden** construction items are the document's `visibility.hidden_origin` (by name,
  design-wide; the object may hold that key alone).
- To see where an item stands headless: `browser.find {kinds: ["construction"]}` (one match per
  placement, with its path), then `select.set {items: [{type: plane | axis | construction_point,
  name}]}` and `selection.get` (world geometry). `select.set` takes no `path`: it gives one
  placement, not always the first.

### Assemblies in the plugin: what the limits allow

Measured with the real plugin headless at the released limits (fuel by bisection over copies of
the zip, memory by a probe build's `memory_size(0)`); the rule and its error distribution are in
MAPPING.md "Assemblies: the plugin".

- **Fuel** is the plugin's own work plus 65 for each byte of design staged or written; the check
  (the whole design opened once, twice when a part is refused) adds about 7 %. **Time** is
  SolidCraft's: the import of the parts' STEP texts (the timeline's `ms` add up to the whole
  opening; placing 550 occurrences costs nothing that shows), 0.2 to 4.6 s for each megabyte of
  STEP text, once in the check and once when the returned design is opened.
- **The largest assembly the plugin can reach is at both limits** (113 of 128 MiB, about 70 of
  100 billion fuel, 160 s; 43 parts over budget). More would need a higher limit, which is an
  approval step for the user.
- **One part's STEP that SolidCraft does not finish importing costs the whole assembly, in every
  route**: neither its size nor the work counted for it tells it beforehand, the plugin cannot
  end an `evaluate`, and without the check the returned design does not open either
  (`Screw_M3x5mm_4.ipt`; since written in half turns, "Winding faces" above).
- **The estimate of the check's time** (`selfcheck::Budget::time_of_solid`, 3 ms for each KB of
  STEP text before the first opening; after it twice the timeline's `ms` plus 1 ms a KB) is on
  the safe side of the 400 s the check may use (349 s estimated where 160 s passed).
- **wasm and native write the same STEP text in most parts, not in all**: some import features
  differ in the last digits of some numbers (up to 2.8e-14 mm). Compare designs of the two by
  components, occurrences, transforms and the bodies SolidCraft counts, not by their bytes.
- **The plugin's memory is not what it uses**: `memory_size(0)` (the linear memory, never
  shrinking) was up to 1.5 times the most the allocator held at once: memory freed by a large
  part is not always used again by the next. A part grew it by up to 0.6 of what it took over the
  memory it already had. The plugin reads its own memory before each part.
- **A solid segment too large to unpack still costs memory**: it is unpacked up to its limit
  while its packed data is held (38 MiB for a file of 14.7 MB stopped at 7.6 MB).
- **With the budget off the parts are read in the plan's order**, not the smallest first: a
  measurement with the budget off attributes the probe's per-part rows by plan order.

### Assemblies: constraints in a design

- **How they are held**: `assembly.joints: [{id, name, kind, a, b, values, limits, offset,
  offset_xy, angle, flip?, constraint}]`, one joint per constraint: `kind` planar for mate and
  flush, revolute for insert, cylindrical for concentric; `constraint` the rule's word. A side is
  `{occurrence, inside?, snap}`; `snap` `{type: "face_center", pick, face?, x}` or `{type:
  "circle_center", pick, face, end, x}`, **`pick` in the component's own coordinates**;
  `face`/`end` are SolidCraft's face names, left out where an imported body's face has none (a
  pick alone resolves at open). `values` are the joint's free values (planar: x, y in a's frame
  and the turn; revolute: the turn; cylindrical: turn, slide).
- **Commands**: `a`, `b` as `{occurrence, path?, face | circle: [x, y, z] world}`. A part in a
  sub-assembly placed twice needs `path` (occurrence ids from the design's root, the last the
  occurrence itself): without it the first placement is taken. Saved as `occurrence` = the
  sub-assembly's occurrence and `inside: [the part's occurrence]` for a later placement, the
  part's occurrence alone for the first. `circle` takes a point on the wall or rim of a
  **cylindrical** face: a rim between a cone and a plane is refused ("joint origin: no
  cylindrical face there"), and `insert` on two planar faces is refused.
- **Signs**: mate and flush `offset` = the distance from a's plane to b's along a's outward
  normal (`dot(o_b − o_a, n_a)`), the same number Inventor stores; their orientation is strict
  (a mate on faces that look the same way conflicts by 180°). Insert `offset` is along a's end
  face's outward normal; `flip: false` takes the orientation the parts have, `flip: true` the
  other. Concentric (`flip` left out) also takes the orientation the parts have.
- **Opening a design re-solves its joints**: `values` decide where b stands; a transform that
  disagrees with a joint is moved to the joint's place. **A rigid group holding the occurrences
  wins**: nothing moves at open, a joint that disagrees is listed in `joint.list` `conflicts`
  ("off by 5.0000 mm and 0.000° from the placement the other joints give"), and the document
  opens without error. A grounded b behaves like the group; with both parts grounded the
  conflict reads "both its parts are grounded (a, b), so it can move neither" (0.52.0).
- **Creating a constraint where the parts already are moves nothing when they are held**: the
  joint gets SolidCraft's own `values` for that placement, and one that does not hold is still
  made, with a conflict naming it. So the importer makes each constraint on the design as
  written (group in place), keeps the joints without a conflict as SolidCraft saved them, and
  nothing moves at open.
- **Trap: the rigid group does not hold a part inside a sub-assembly while constraints are
  made**: a mate on a part of a sub-assembly's second placement moved that part, with the group
  in place; the conflict was reported against the group. Grounding the part holds it. So every
  occurrence is grounded while the constraints are made, and the design keeps its own flags.
- **Trap: a `face` pick snaps to the nearest face**, so a point on an edge or off the face takes
  the face beside it: pick inside the face.
- **Trap: a joint made without a conflict can conflict when the saved design is opened** (a pick
  half way between two rims). A concentric whose side b is on a body whose faces have no names
  is saved as `{type: circle_center, pick, x}` without `face`/`end`, and at open SolidCraft takes
  the rim nearest to the pick. A pick half way along the wall is a tie that SolidCraft broke
  otherwise at open than when it made the joint (the other rim: the wall's length and 180° off).
  `doc.open` of the document just saved in the same run did **not** show the conflict; `run --in`
  of the design as written did. So the importer picks a quarter of the way between the rims and
  proves the joints by opening the design as written once more (MAPPING "the proof at open").
- **A refusal repeats on every placement of the same part** (a round face SolidCraft does not
  take as a cylinder: no `cylinder` in `model.faces`); the importer does not ask again a
  constraint with a round side on the same spot of a part it was refused on.
- **A refused command ends the whole run** (`error: step N (assembly.constraint.create): …`,
  nothing written, no partial `--json-out`). A refusal costs one more opening without that
  constraint.
- **Ids**: SolidCraft gave a new joint the id of the existing rigid group; the importer
  renumbers the joints it copies above every id of its document.
- **Time**: making N constraints grows with N² (each re-solves the rest): 100 mates in a chain
  0.36 s, 1000 in 53 s. Opening a document with 1000 joints held by the rigid group: 0.2 s. So
  the cost is in making them, not in opening.

### Assemblies: angle and tangent constraints

- **Angle**: saved as a joint of kind `angle` with `angle` in radians: the angle between the two
  sides' frame z, b's reversed unless `flip: true` (a planar face's z is its outward normal, a
  `circle`'s the way out of the round end nearer the pick, an `edge` pick's the `z` given;
  `joint.inspect` shows `frame`). Faces 30° apart: 150 and 210 hold with `flip` false, 30, −30
  and 330 with `flip` true. So the angle has **no sense**: v, −v and 360° − v are the same
  constraint. The same on two axes, a face and an axis, two straight edges. Several angle joints
  between the same two parts add up without trouble.
- **Tangent**: saved as `line_on_plane` (`constraint` tangent); only a planar face and a round
  face given as `circle`, in either order. Refused: two round faces as `circle`, a sphere's wall;
  `distance` between two axes ("distance needs two planar faces, or a planar face and a point").
  Two round faces given as `face` are made but are no tangent ("Tangent of two round faces"
  above). `offset` is the gap; the joint keeps `offset` = gap + radius and `exprs.offset` the
  gap. It holds when the axis lies gap + radius from the face along its outward normal; `flip`
  changes nothing. An inside tangent holds with the gap −(2r + Inventor's gap).
- The importer asks both senses of each (flip false and true; the two gaps) and keeps the first
  without a conflict, as for an insert's offset.

### Assemblies: joints

- **`joint.create`**: `type` rigid, revolute, slider, cylindrical, pin_slot, planar, ball (and
  the relations), `a` and `b` origins, `flip?`, `offset?`, `offset_x?`, `offset_y?`, `angle?`,
  `values?`, `limits?`, `name?`, `quiet?`. Beside it `joint.as_built`, `joint.limits`,
  `joint.edit`, `joint.inspect` (each side's `frame`: origin, z, x in design coordinates),
  `joint.list` (conflicts).
- **An origin can be a bare frame**: `{occurrence, path?, point: [x, y, z], z: [..], x: [..]}` in
  design coordinates takes the frame exactly as given; nothing has to lie on a face or an edge.
  Saved as `snap: {type: "point", point, z, x}` in the component's coordinates. A part inside a
  sub-assembly is given with its `path` from the design's root.
- **Frames**: without `flip` b's z is set **against** a's and b's x on a's at angle 0; with
  `flip: true` the two frames are equal. `offset` is b's origin from a's along a's z, `offset_x`
  and `offset_y` across it in a's frame (saved as `offset_xy`); a rigid joint has `angle` (b's x
  from a's about a's z) and no values.
- **Values** (saved in radians and mm): revolute `[angle]` from a's x to b's x about a's z;
  slider `[distance]` along a's z; cylindrical `[angle, distance]`; planar `[x, y, angle]` of b's
  origin in a's frame; ball three angles. With both occurrences held the values asked for are
  ignored and **solved where the parts stand**; a joint whose fixed freedoms do not fit is made
  all the same and listed in `conflicts`.
- **Limits**: `limits: [[min, max] | null, ...]`, one per value, in degrees and mm (saved in
  radians and mm). **A joint limit has two ends, on every route**: an end left out or `null`
  inside a pair is refused ("a joint value must be a number or an expression"); `limits:
  [{"min": -10}]` is taken without a word and saved as `[null]` (an unknown form is dropped
  silently: never pass one); `joint.limits {joint, min}` alone: "give both `min` and `max`, or
  neither to clear"; a document with `[[-0.17, null]]` does not open. Min above max and a number
  beyond ±1e9 are refused. A pair is obeyed (`joint.drive` past it is `held`). A value outside
  its limits is moved to the nearer limit (warning) and the joint conflicts when the part is
  held: the importer passes limits only when the joint stands inside them. **Feature request
  28 (not sent):** a limit with only a minimum or only a maximum, as Inventor's joints have it;
  today such a limit is left out and named.
- **Refused**: both origins on one occurrence ("a joint needs two different occurrences ...").
  The step is named as for a constraint.
- **Replies**: `joint` (its id), `name`, `conflicts` (of every joint made so far: match by id),
  `warnings`.
- Joints beside the importer's rigid group, made where the parts stand and opened again: no
  conflict, no occurrence moves; several joints between the same two occurrences are fine.

### Assemblies: what `evaluate` allows for joints

- **`evaluate` runs five commands** (above); `assembly.constraint.create`, `joint.create`,
  `joint.list`, `joint.inspect` and `file.save` are PermissionDenied. **Unlike a refused
  `source` call this is soft**: the next call answers and the import ends normally, but there is
  nothing to ask for. `document.inspect` says nothing of joints, rigid groups or conflicts.
- **A staged design's joints are not solved when it is opened**: the bodies stand at the
  document's transforms; after `timeline.roll_to {}` they are solved. With the rigid group
  nothing moves either way. `roll_to {}` cost 3 s on the 7 s opening of `Engine.iam` (nothing
  imported again).
- **Unknown fields are ignored** by these commands; `inspect.measure` takes `bodies` (names),
  `names_only` or `items` (one or two faces or edges by `body` and `index`: lengths, centres,
  distances; 6 ms on a 508-face body, where measuring that body takes 1.7 s and `model.edges`
  4 ms but 346 KB of answer).
- **Body names**: a feature's `body_names` given in the document are kept, so a stand-in design
  of boxes measures by names of its own.
- **The tie case** (the pick half way between two rims): with the rigid group or with both sides
  grounded `joint.list` lists the conflict and nothing moves; only with no rigid group **and**
  nothing grounded does a part move. In `evaluate` the same: staged with nothing held,
  `roll_to {}`, measured, the part moves. So a staging of the design as handed over (group in,
  file's flags) would **not** catch the tie; a staging with nothing held does.
- **Joints made from frames are saved as the frames**, so a plugin can write them itself
  (MAPPING "Assemblies: joints in the plugin"). A side in a sub-assembly: two levels placed twice
  (`top > S:1, S:2 > T:1, T:2 > bar:1`), `joint.create` with each `path`: `[S:1, T:1, bar]` →
  `{occurrence: bar}`, `[S:1, T:2, bar]` → `{occurrence: T:2, inside: [bar]}`, `[S:2, T:1, bar]`
  → `{occurrence: S:2, inside: [T:1, bar]}`, `[S:2, T:2, bar]` → `{occurrence: S:2, inside:
  [T:2, bar]}`.
- **A ball joint's values** are z-y-z turns of b's frame in a's; with the two z axes on one line
  SolidCraft saves half the turn as the first value and half as the third (25°, 0, 25° for 50°).
- **A joint's free values are no part of whether it holds**: with the rigid group a changed
  first value is no conflict and is saved back as the true value; a changed rigid offset moves
  the part. So a stand-in design proves the fixed freedoms only, as `joint.list` does.

### Assemblies: several parts' histories in one design

- **Parameters are the design's, not a component's.** `params` is one list. A document that
  holds a name twice is accepted without a word and one definition holds for every feature that
  names it (seitenteil's `d1`, an angle, against verbinder's `d1`, a length: every feature of one
  part fails). SolidCraft's own feature parameters (`d1`, `d2`, ...) are in the same list. With
  every parameter of a part named with a prefix of its own, both parts build exactly.
- **Ids are one space** (features, components, occurrences, the rigid group): each part's
  features take a block of their own, and whatever names a feature by id moves with it (a
  feature's `sketch`, `path_sketch`, a loft's `sections[].sketch`, a hole's `points.sketch`, the
  `features` of a mirror or pattern, a projected curve's `source.sketch`). Feature and sketch
  names may repeat from part to part.
- **A component's features are built in the component's own coordinates**: a placed part
  measures as the part alone moved by its placement; origin planes, mirrors about them, sketches
  on faces and edges picked by a point all resolve in the component.
- **Body names are the design's**: `Body1`, `Body2`, ... in the timeline's order over all
  components; an imported body has its STEP product's name. With `names_only` each world body
  comes with its `definition`. Neither `document.inspect` nor `inspect.measure` says which
  component or feature a body belongs to.
- **A feature is not confined to its component** (the trap):
  - a sketch's projected edge (`{"type": "edge", "body": "", "at": P}`) is looked for on every
    body built earlier in the timeline: where two parts' first placements stand at the same place,
    the other part's edge is taken and the cut fails. Naming the body (`body` in the link,
    `participants` on the cut, `body_names`) avoids it;
  - a mirror that repeats features with edge picks (bar's `Mirror3`) changes the body of another
    component built before it where the two overlap in their own coordinates, although they stand
    5000 mm apart; `participants` on the mirror does not help;
  - a body brought in whole (an import feature) is touched by neither.
  So histories that each give their part alone need not give it side by side. What holds: the
  histories' features first, the import features after them, parts with a mirror or pattern
  before the others, and the proof on the assembled design.
- **Rolling back is cheap, and measures the histories alone.** `timeline.roll_to {"feature":
  ID}` to the last feature of the histories, `inspect.measure {}`, `timeline.roll_to {}`: the
  import features after the marker are not built while measuring, and rolling to the end again
  builds nothing anew. All three are among the five commands `evaluate` runs.
- **A design cannot be opened unbuilt.** A design saved rolled back holds `"marker": N`, and a
  document with `"marker": 0` opens showing no body, every feature `rolled_back: true` and 0 ms
  in `document.inspect`; but SolidCraft builds the whole timeline when it opens the document and
  rolls it back afterwards (a stapler part takes 258 s to open with `"marker": 0`, as long as
  whole), and rolling forward builds the features a second time. The time shown per feature
  hides it. So a plugin cannot build a design in steps inside one staged design, nor stop
  SolidCraft inside a command: it can only stage a shorter document (the features after some
  place left out) before the whole one. What follows a slow feature is rarely faster (on 507
  corpus parts, cutting off after the slow kinds and giving up at 15 s saved little).
- **Joints** are untouched by it: a joint names occurrences and frames in the component's
  coordinates, the same whether the component holds an import feature or a history.
- Measured on 60 corpus assemblies through `autodesk2sc --as-plugin`: SolidCraft's time as the
  import counts it is a median of 3.7 s as solids and 30 s with the histories (13 times, most
  349 s of the 400 s); the real plugin's wall time is about two thirds of the counted time. The
  plugin keeps the same parts as the command line's stand-in except where memory decides (its
  own measure against the stand-in's estimate).

### Assemblies: features across components

- **No command of its own** for an assembly cut, a hole across parts or a weld bead
  (`assembly.*` is constraints, the bill of materials and mass; `frame.*` makes frame members,
  no welds). A feature of the root that names bodies of other components is the only way.
- **A cut or a hole of the root with `targets`** naming bodies of components changes those
  bodies (`solid.box {operation: "cut", targets: ["Plate", "Other"]}`); the design stores it as
  a root feature with `"participants"` (body names). Without `targets` a cut at the root is
  refused ("there is no body to cut or intersect in component ..."); a hole drills only the body
  it starts on.
- **The body is the component's, not the placement's**: with `A` placed twice, the cut shows in
  both placements; a target named by its placement (`"Plate (A:2)"`) is refused. Inventor's
  feature changes only the occurrences it names, so such an occurrence needs a component of its
  own (`component.paste_new` makes an independent copy) or its changed solid as its own import.
- Whether a root feature with `participants` cuts an imported body in a document was not tried.
- `solid.combine {target, tools, operation: "intersect"}` of a part's stored solid and the solid
  an assembly stores for it is refused by the kernel in some cases (13 of 53 pairs; one more not
  finished in 300 s): not a tool to rely on for a proof.

### Assemblies: changed solids and weld beads placed

- **A copy of a sub-assembly's component** (same name, its occurrences with ids of their own)
  opens and measures like any component; two components of one name are no trouble for the
  check, which finds a body by its definition's name and the path of occurrence names.
- **A body is named after its import's product name**: a changed solid written with its
  occurrence's name as the product's comes in as `bar:3`, beside `bar` of the part's component.
- **A constraint picked where its face is cut away**: SolidCraft takes the face around the
  point; where the face is gone whole it takes the nearest other face, the proof says "off by",
  and the importer leaves it out (`assembly-constraint-refused`).
- **Making test solids from the fixtures**: `solidcraft-cli run SCRIPT --in PART.step --out
  CUT.step` with one `solid.cylinder {operation: "cut", targets: [body]}`; `bar.ipt` has little
  material at most spots of its top face: check the volume taken against πr²h
  (`tests/test_assembly_changed.py`).
- **`inspect.clearance {bodies, against, nearest: 2}` proves where a body stands** cheaply: the
  distance of each body to its two nearest in `against` on the exact faces (0 for contact), and
  `overlaps` above `min_volume` (0.01 mm³). A pair can list the asked body as `a` or as `b`: read
  both.
- **The lumps of one import are bodies of their own**: STEP solids without a name in a product
  `Welds` come in as `Welds`, `Welds (2)`, ... SolidCraft's own STEP export names its solids
  (`Body1`, `Body2`), and a design importing such a file names the bodies so: a test that makes a
  solid with `solidcraft-cli run SCRIPT --out X.step` and feeds it as a stored solid blanks the
  `MANIFOLD_SOLID_BREP` names and sets the product (`tests/test_assembly_beads.py`).
- **A weldment's occurrence without a document** carries the presumed grounded flag in most
  files: placed as the beads, it counts in `occurrence-grounded-presumed`.

### Assemblies: joints and constraints inside a placed sub-assembly

- **A joint between two occurrences of one component is held once, in that component**: saved in
  the one list `assembly.joints` with each side's `occurrence` the occurrence's id inside the
  component and no `inside`; no placement is named, and the joint has no `component` field (a
  rigid group has one). The joint holds or fails in all the component's placements alike;
  `joint.list` names **one** conflict for it.
- **It can only be made through the component's first placement**: `path` must run from the
  root through occurrences that are each the first of their component in the document's order of
  `occurrences` (not the tree's order). Through any later placement both sides resolve to the
  placement's occurrence and the command is refused ("a joint needs two different occurrences:
  both origins are on one component ..."). A path that does not start at the root is refused
  ("occurrence path has a missing or mismatched parent").
- **A joint of the middle assembly to a part one level further down** is saved as `{occurrence:
  block:w}` and `{occurrence: S:1 of W, inside: [block:a]}` through `W`'s first placement, and
  refused through its second: the saved side's rule stays the one of "Assemblies: joints".
- **`component.activate` does not help**: picks stay design coordinates with a component active.
  Picks and frames are design coordinates of the first placement, saved in the part's own.
- So a sub-assembly file's constraints are asked once per component of the design (the shared
  component and each copy holding a changed occurrence), never once per placement, and one proof
  covers every placement. Making them costs 1.5 to 2.6 times a plain opening plus one more to
  prove them, so they are made only in a design whose opening is estimated within 50 s
  (`budget::NESTED_CONSTRAINTS_OPEN_MS`). **A refusal in a sub-assembly must not end the asking
  for the opened assembly**: the opened assembly's constraints are asked by their own refusals
  alone.

## Fusion in the plugin

Measured with the real plugin installed headless (`tools/check_fusion.py --plugin`, and single
imports with `file.import` in a script); the rules are `docs/fusion/MAPPING.md` "The plugin's
loop".

- **A manifest may hold several importer entries**, each with its extensions and its own
  `input_schema`: `plugin check` and Install accept it, File > Open chooses the entry by the
  extension, and an entry with empty `properties` shows no options. The one exported `import`
  gets every file, so the code chooses by the name again.
- **`file.import` in a `solidcraft-cli run` script** answers `{bodies, errors, features, format,
  loss_report: {summary, items, details}}`: the plugin's report can be read without the app.
  A plugin that runs out of fuel ends the step with "This plugin used all N fuel allowed";
  nothing is imported.
- **Nothing ties a measured body to its import feature.** `inspect.measure` gives bodies with
  `name` and `definition` only, and a body is named after the STEP's product name (equal
  names get ` (2)`, ` (3)`). So the check writes each body's text under a product name of its
  own (`step::renamed`) and finds its bodies by that name; the warning of the import is
  found by the feature's name in `document.inspect`.
- **One staged design for many bodies**: SolidCraft's time to open it and answer is 0.25 to
  1.8 ms for a kilobyte of STEP text (`solidcraft-cli` on eight designs of 12 to 54 MB staged
  whole). 32 MiB and 500 bodies a design keep the answer small (about 700 bytes a body).
- **`brep::read_bodies` copies the stream's list of records for each call.** For a blob with
  thousands of bodies that was most of the reading (3163 bodies in one blob of 36 MB: 7.6 s
  native, 3.6 s without the copies). A blob's bodies are read through `Parsed::into_bodies`.
- **A plugin that traps is told its fuel**: the step's error then holds `fuel_consumed=N,
  fuel_remaining=..., fuel_limit=...` (a `panic!` is a trap; its message is lost). So the
  fuel of any part of the import is read exactly from a build that panics at that point (a
  temporary `option_env!` switch, never committed), in a copy of the zip with
  `runtime.limits.fuel` raised and `--plugin-limits FILE` (`{"max_fuel": N}`) so that the
  limit does not end it first. No bisection.
- **Fuel is the limit that bites, and it is estimated** (`budget::Design`: 150 a byte of
  blob, 800 a byte of STEP text written and 200 more at the end, 500 a unit of counted
  spline work; the estimate may fill 70 %, `DESIGN_FILL`). Measured exactly on 88 designs
  (every one the limits bite in, the 25 with the highest estimates, 20 others; the whole
  import on the 51 heaviest): the reading takes 0.5 to 1.31 times its estimate (the highest
  `z_carriage_front.f3d`, `Rover_Full.f3d`, `OOM-B03_Main_Assembly.f3d`: bodies with
  threads), the check and the handing over 46 to 91 a byte of STEP; the whole import at most
  83 billion (`OOM-B03_Main_Assembly.f3d`, estimated 69). The spread is the work the count
  does not see (the writer's on spline curves, `winding`); a design near the limit therefore
  loses bodies it would have had fuel for (`VORON_Legacy_Assembly.f3d`: one thread counts
  124 million units, the import takes 44 billion and 77 blobs are left out). What would give
  them back: counting that work, then weights fitted to these numbers.
- **A thread's spline surface has thousands of knots.** Work that looks at each of them
  for every point (a linear search for the knot span in `brep::basis`, a sample's distance
  taken twice in `winding::spline_parameter`, a search grid built only to evaluate points
  in `measure::net_area`) is not seen by the count and was most of the fuel of such a body:
  with it the reading of `z_carriage_front.f3d` took 130 to 170 billion at an estimate of
  48, without it 57. `tools`: none; sample the reader under `gdb` (a build with
  `CARGO_PROFILE_RELEASE_DEBUG=1`, `SIGINT` every few ms, `bt`): `perf` is not allowed here.
- **The plugin's numbers are not the command line's to the last bit** (WebAssembly's
  rounding of the same code): a decision that hangs on rounding noise can fall the other way
  there. `Life Fitness IC7.f3d`: the angle of a point on a torus's axis
  (docs/inventor/MAPPING.md "Torus faces that keep the handle"); SolidCraft read both
  bodies as closed, and only `check_fusion.py --plugin` (the plugin's bodies against the
  command line's) showed it.
- **A design's `BulkStream.dat` can unpack to 150 times its size in the file**
  (`Panther.f3d`: 0.5 MB to 75 MB, in a file of 95 MB): the structure's reader holds it
  whole, so the plugin asks its memory first and refuses the file by name.
- **Memory** follows the largest blob: a blob is unpacked whole, a wide one copied narrow,
  and its records listed (4 bytes for each byte of blob reckoned, `ASSEMBLY_MEMORY_PER_SOLID_BYTE`).
  Refused for it: two blobs of 14.6 MB when 56 MB were left (`Jumbo Laser v11.f3d`), and the
  blob of 36 MB that holds 3139 of the 3163 bodies of `5036 RGB Matrix.f3d` (all left out,
  named). The memory read at the end was at most 110 of 128 MiB.
- **Time**: an import takes SolidCraft's opening twice (the check, then the design handed
  over) and the reading; the 10 percent sample's median is 4 s for import and measure
  together, its most 114 s; nothing came near the 600 s.
- **The 10 percent sample** (67 files, 2026-12-03): the plugin's verdict is the command
  line's for every file (54 exact, 11 incomplete, 2 with nothing placed), every body of every
  design equal to the command line's; 3 files lose bodies to the fuel estimate (88, 3 and
  1), none is refused, none unchecked.

## Process traps

### Tools, cache and reports

- **A change to what every script says asks SolidCraft again for those parts, the slow ones
  too.** Parameter formulas written as formulas changed the script of about one part in three
  (284 of the 869 of a 5 percent sample: 20 minutes at 3 jobs). A part whose kept answer came from a long
  `--only-timeouts` pass is TIMEOUT again at 300 s (`MountPlates.MASTER.ipt`: 1086 s, the same
  numbers): compare such a part only after that pass.

- `tools/check.py` takes the importer from `AUTODESK2SC`: copy `target/release/autodesk2sc` to
  scratch and point `AUTODESK2SC` at the copy for a background run, then the next `cargo build`
  cannot change the program under a run. Do not rebuild `target/release` while a corpus run or
  another agent's measurement uses it.
- The Python tests and `tools/check.py` use `target/release/autodesk2sc` as it is. After a merge
  or a rebase run `cargo build --release` first: `cargo test` does not rebuild it, and with a
  stale binary the starter tests fail (or a corpus run measures the old code). A worktree has its
  own `target/`.
- `python3 tools/run_tests.py` runs the Python tests six at a time (under two minutes); one
  after another (`python3 -m unittest discover tests`) they take longer. The time is
  SolidCraft's, so a starter part must be quick to rebuild: one whose first body took
  SolidCraft 89 s to read ("Reading our STEP") was half of a 16-minute run.
- The starter tests read and fill `out/cache/` as the check does. A test that calls a stand-in
  for `solidcraft-cli` must never be given that folder: its made-up answers would be kept as
  SolidCraft's.
- Scratch check runs use `tools/check.py --out DIR`; without it they overwrite the full run's
  report and per-part folders. `check.py` holds `out/check.lock`, so a second run on the same
  output folder stops.
- `tools/check.py` keeps what `solidcraft-cli` answers in `out/cache/` (by SolidCraft build; a
  new build starts a new folder and the folders of other builds are deleted at the start). A run
  asks SolidCraft only for scripts and STEP files the importer now writes differently; the
  importer still runs on every part. `--no-cache` asks everything again; `rm -rf out/cache` is
  always safe. The cache is 1.9 GB for the corpus (2026-12-02; the assemblies' answers are
  1.3 GB of it). There is no option for the cache folder: `--out` moves the reports only; to
  measure without touching it, run check.py from a small script that sets `check.cache_folder`
  to a copy. A worktree keeps its own answers (`out/cache` below the checkout it runs from).
- The cache key leaves out the file properties (`KEY_IGNORES_PARAMS_OF`,
  `KEY_IGNORES_DOCUMENT_KEYS`, `KEY_IGNORES_COMPONENT_KEYS` in `autodesk2sc-cli`; the commands,
  the component's name and the structure stay in the key; `tests/test_check.py` `CacheKey`). An
  answer that names `(document.metadata.set)` (a refused value) is not kept. A change to what
  every script and document holds otherwise makes the cache miss on every part, and a part near
  `--timeout` that came from the cache before can now be TIMEOUT.
- A before/after pair of `tools/check.py` runs (`AUTODESK2SC=` the old build, then the new one)
  in one tree shares its cache: an input both builds write the same that timed out in the first
  run is "not tried again" in the second. Run the second with `--retry-timeouts` or `--no-cache`
  for the parts that time out.
- Copies of corpus parts under other file names are other inputs: the STEP header and the
  document carry the part's name. A test set of symlinks keeps each original file name (one
  folder per part) and the corpus' folders, or the cache misses.
- `--only-timeouts` needs `check-report.run.json` (importer sha256, SolidCraft build, plugin
  column on or off) and refuses a rebuilt importer binary: it works only right after a full run
  with the same binary.
- Keep a copy of `out/check-report.json` before a full run: the before/after comparison needs it.
- With the cache a part's design `NAME.sc` in `out/check/parts/` is missing when its answer was
  kept. To look at one part run `autodesk2sc part.ipt -o DIR` (no `--cache`).
- `tools/check.py` turns pictures on and the cache off for a small set; `--no-pictures` keeps the
  cache in use. The report's `file` is relative when the set was given as a relative path.
- `tools/starter.py` has no `--help`: any call runs the starter parts and writes `out/starter`.
  `--record` lowers `max_losses` for every part that improved, not only the agent's own; that is
  intended.
- A script with `file.insert_step` runs only where its `imported/N.step` files lie: `autodesk2sc
  -o` writes them, and the check's cache key holds their text. The Python helper
  `autodesk2sc.rebuild(commands)` does not write them.
- `autodesk2sc --depart-all` fails on a feature whose name ends in a space and takes more than 20
  minutes on a part of 1500 commands; `solidcraft-cli run SCRIPT --results` (bodies per step) on
  the script cut before the feature in question is the quicker way there.
- A watcher that reads `solidcraft-cli eval` output from a pipe only at the end stalls it once
  the pipe is full (more than 64 KB): send the output to files (`--json-out FILE`).
- `file.import` through the plugin refuses a symlink ("not a regular file"); give the script the
  absolute path of the corpus file instead of copying the part.
- Several corpus parts share a file name (`Spur Gear21.ipt`: 715 KB and 4.8 MB): a tool that
  takes the first match measures the wrong one. Take the path from the report's `file`.
- A survey that runs `solidcraft-cli` many times per part must write each part's result as it
  finishes and take one part per file name.
- `solidcraft-cli` itself can take many GB on a part (7.4 GB staging `3DMM Demo.ipt`). A
  measurement over the corpus needs a watch that kills a process above a few GB, or the
  machine's memory guard ends the session.
- Native time does not tell fuel: 25 to 35 billion fuel per second of native time on most parts,
  about 100 billion on sketch-heavy ones (`hypot`, `atan2`, `sin`, `cos` are library code in the
  plugin), and size does not tell either. Fuel is found by bisection only: copies of the plugin
  with other `runtime.limits.fuel`, each installed in a plugins folder of its own, the import
  tried in each; a part that runs out of fuel fails within a second.
- **What a plugin's memory was at its peak** can be read by the plugin itself:
  `core::arch::wasm32::memory_size(0)` pages of 64 KiB; the linear memory never shrinks, so the
  size at the end is the peak, and the size before each part shows which part made it grow. A
  probe build (cargo feature `probe` of `autodesk-plugin`) puts it into the report's `details`.
  A probe build declares its probe options in a copy of the manifest (never the released one).
- **Neither fuel nor memory follows the size of a part file**: springs of 0.3 to 1.6 MB spend
  hundreds of millions of counted units (`budget::spend`) testing their faces against their
  spline nets, and their search grids (`SplineSurface::grid`) can hold over 100 MiB. A part alone
  is still read to the end (`budget::allow`); in an assembly the work is ended
  (`budget::allow_at_most`).
- **A stop of counted work must sit where the work is spent**: `budget::stopped` is asked in
  `SplineSurface::at`, `nearest` and `grid` themselves, since one face of a spring spends more
  than the whole allowance.
- The helps of the plugin's check stage a design several times. After a body was staged to be
  measured, the history is no longer the staged design: stage what is rolled or looked at next,
  and keep the order "stored solid first, history second" in `selfcheck::check`.
- Where the time goes natively: `perf` is not allowed and `gdb`/`perf` cannot attach
  (`perf_event_paranoid` 4, ptrace_scope 1); `gdb -batch` on a native build with debug info
  started by gdb, interrupted from outside (`kill -INT`) every 30 to 400 ms, `bt` each time, the
  frames counted.

- **The Fusion check's second stage logs its lines as `opened: VERDICT file`**: a line of
  `check-fusion.log` that starts with a verdict word is counted by `tools/progress.py` as a
  design of the first stage (NO REFERENCE, NO SOLID, TIMEOUT and ERROR are words of both).
- **A Fusion design that runs out of time is not marked as a whole**: the importer measures
  the bodies one after the other and each answer is kept, so the next run (`--only-timeouts`)
  gets further; only a single body that ran most of the limit is marked.

### Shell, git and the machine

- `pgrep -f PATTERN` and `pkill -f PATTERN` match every shell whose command line holds the
  pattern, the calling one included (also inside a heredoc): a waiter never ends, and a kill
  takes the calling shell with it (exit 144, the rest never runs). Wait on a pid, kill by pid or
  by the exact program name (`pgrep -x autodesk2sc-a`, children with `pgrep -P`), or put the wait
  into a script file. Never stop `solidcraft-cli` by name alone: the owner's other session runs
  it too.
- `tail -3` is refused on this machine: write `tail -n 3`.
- An agent in an isolated worktree may get compound shell commands (loops, heredocs, `&&` chains
  with redirections) refused: put the steps into a script in the scratch and run that.
- Never `cargo fmt` or `rustfmt` `convert.rs`: it is not formatted, and the diff buries the
  change.
- Commit with explicit paths or hunks; no `git add -A`, no `commit -a`, no `git stash`: another
  agent's uncommitted work is usually in the tree.
- Two agents on `convert.rs` at once: one works in a git worktree and rebases onto main at the
  end. Rebases so far conflicted only in `tests/starter.json`.
- A worktree has no git-ignored data: it needs an untracked symlink `corpus/inventor/files` to the main
  corpus, removed again before the worktree is removed. A before/after measurement of
  uncommitted work: `git worktree add` at HEAD in the scratch, build it there, run
  `AUTODESK2SC=<that>/target/release/autodesk2sc python3 tools/check.py SET --out DIR`, then
  `git worktree remove` it. For a "before" of another commit: `git archive COMMIT crates
  Cargo.toml Cargo.lock`, built in scratch.
- A session can end while its agent's branch is finished but not merged: look at `git worktree
  list` before starting a task or a full run.
- Another session can add parts to `corpus/inventor/files` while a task runs: a `--sample` then holds
  parts the last full run has no row for.
- The session scratch is a 15 GB tmpfs, so every file in it is memory: check runs with per-part
  folders and copies of `out/cache` fill it ("Disk quota exceeded" shows up as REBUILD FAILED),
  and too much of it once pushed the machine into memory pressure until systemd-oomd stopped the
  whole session. Large scratch goes on disk in `out/scratch/<task>/`; an agent deletes its cache
  copy and per-part folders before it reports and keeps only reports and scripts.
- Do not leave synthetic or deliberately mismatched test output where the owner opens reports.
- An agent stopped by a usage limit is resumed with SendMessage; a new agent would repeat its
  work. Agents drift into long corpus runs; the brief must forbid full runs and name the sets to
  measure. An agent asked "how far are you" cannot answer; look at `git log`, `git status` and
  its scratch.

### The corpus

- GitHub code search does not index binary files: `extension:ipt` finds text files of other
  tools. Inventor parts are found by searching repositories (`gh search repos`) and listing their
  trees. Skip `OldVersions/` (backups), blobs under 1 KB (Git LFS pointers) and repos of
  programs that read the format. GitHub FRC repos repeat vendor parts: dedupe by stored bbox and
  feature mix, not only by hash.
- GitHub repositories copy each other whole (VEX and FRC libraries): before downloading, drop a
  repository whose files are more than half blobs of another one. A whole project is fetched for
  its assemblies and drawings (`project` in `corpus/inventor/github.json`); the check measures only
  `files`, which is `check.parts()` of the manifest with the `project` lists in it.
- autodesk.com and forums.autodesk.com refuse scripted reads of their pages too (403), not only
  downloads: the sample-file list and the datasets are read in a browser. Do not fetch them with
  a browser user agent.

### Reading the results

- More reported losses can be progress: a feature that was one dropped loss may come back as
  several degraded ones, and an honest order can reveal a loss that was hidden (dish-shaped).
- **A loss can hide a later one.** A feature that is carried over shows what was behind it
  (fillets on its edges that are not located, sketch curves that are not carried over). Rank the
  reasons of the set again after the change, not before.
- Carrying over a feature that was lost before can make a part worse: while a feature is lost
  the later sketches are drawn on free planes with their projected curves in place, and once it
  is built they use face picks and edge projections again, with those rules' weak spots
  (`GA06.ipt`: exact while `Chamfer2` was lost). Measure the parts that were exact *with* the
  loss too.
- WITHIN TOLERANCE does not mean no loss: `Engine Sleve Rear.ipt` had five fillet edges dropped
  and was within tolerance.
- More projections that follow the model can turn a lossy part from DIFFERS into REBUILD FAILED:
  `autodesk2sc` gives up after 50 steps SolidCraft refuses (`MAX_REFUSED`), and a sketch that now
  follows a wrongly built body gets more refusals than one drawn in place.
- A feature that used to be dropped and is now carried over by a rule SolidCraft answers
  differently than the file turns a "dropped" loss into a "degraded" one on a body that is still
  wrong; the loss list alone no longer shows which feature is to blame. `tools/depart.py`
  compares the body after each feature with the stored history to find it.
- "This extent kind differs in N parts" was not a reason to suspect its rule: measure the
  feature's own step against the stored history before reworking a rule.
- A `dropped` loss on a feature is not always a lost feature: a mirror or pattern whose missing
  source is an entry the converter itself sets aside as leaving the body alone (a suppressed
  feature, a work plane, a thread) is `degraded` and built from the other sources (MAPPING
  *Mirror*).
- A sample of 300 holds only a few parts that a change to one refusal touches. Take narrow sets
  from `out/check-report.json` as link folders: every good part the change can reach and every
  part with the refusal in its losses. A set for a change to the sketch reader has three parts:
  the parts that name the loss in a feature, a sample of 300, and **every other part that has
  the curve at all** (where a curve now drawn can change a part that was good).
- The check's verdicts are the command script's; what the plugin would give stands beside them
  (MAPPING.md "Checking a rebuild"). Read "Routes disagree" before calling a gain in EXACT a gain
  for users: a part exact through a retry of the script route is an exact body in the plugin.
- To learn what SolidCraft does with a choice the importer cannot make yet, write it both ways
  (an environment switch in a scratch build) and check the narrow set twice: the parts exact with
  one way and not the other give the rule's truth table.

### Reading the file

- **The blocks after an assembly's list of references are not all occurrences** (`UFRxDoc`,
  2026-11-22): between the list and the blocks stands a second list (other linked files:
  images, spreadsheets); a block of kind 1 is the document's own link (to its factory) and
  the block of a factory behind a member has no placement; a block may name reference 0 (no
  document). Counting blocks as occurrences, or finding them by a pattern, goes wrong on
  exactly these.
- **A node's field is not at a fixed place from its end when later releases append to it**
  (2026-11-22): the box of `cb072b3b` was documented at −113 and is there only in 2015 to
  2021 (the tail is 0, 64, 65, 97 or 113 bytes by release). Read such a node from the
  front. The same for the class in a browser entry (7 or 11 bytes before the id).
- **A stored bounding box is not the box of the stored solid's edge points** (2026-11-22):
  an assembly's box of a part equals the points on the part's edges in 4 of 5 parts only; a
  sphere, a torus or a spline face reaches beyond its edges, and some boxes include bodies
  that are not solids or are older than the part's file. A check on such a box needs a bound
  from both sides and a third verdict ("within bounds"); a wrong link shows as a box that is
  smaller than the solid or crosses it (0.3 %), not as one that is larger.
- **An occurrence's name is in four places that can disagree** (2026-11-22): browser entry,
  label, the block in `UFRxDoc`, and the default rule. The label is empty in 3 of 4
  occurrences; the default rule misses the display name the placed file itself carries
  (Content Center parts). Take the browser's.
- **An assembly's `.ipj` is no bound for finding its files** (2026-11-22, `finder`): taking
  the nearest folder with a project file as the search root loses 102 corpus references that
  lie in a library or Content Center folder beside it; `--root` (the folder the user names)
  wins. The project file's own workspace and library paths are not decoded.
- **A guid can read as a version stamp** (`UFRxDoc`, 2026-11-22): checking only the u16
  `0x40NN` takes the first bytes of the own record's guid for one more stamp in a few files;
  check N against the file's release and the time's top byte (FORMAT.md "Reading it").
- **A zero count is no empty list**: `u32 0, text16 "", u32 0` stands in many places of a
  `UFRxDoc`; an empty list is accepted only at its anchor. The investigation's "27 lists not
  parsed" were empty lists.
- In the stored solid a face that a later cut or join carries on smoothly keeps its old name
  (`Rear Turbine Hub.ipt`: the bore cut on through a later boss is still named by the first
  bore). "No face of a later feature beside it" therefore does not prove an edge is old.
- A feature's step in the stored solid's history is found by the faces it names: a feature that
  makes no face (or whose faces all have two makers) has no step, and its sketch's projections
  get no answer from the history (675 of 20484 links).
- A reason of the stored-solid reader can hide another: faces whose edge curve is not read
  never reach the check that edges lie on their spline surface. Of the 68 helix parts 6 came
  out with `VBL_SURF` or "edge off the surface" once helices were read, so the count of a
  reason in the report is not the number of parts a task on it brings in.
- The nearest-point search on a spline surface starts from grid points; where a net's turns
  lie closer together than its knot spans are long (a thread flank: pitch 1 mm, span 2.6 mm)
  it lands on the next turn and reports the pitch as the distance. Nets made for helix
  surfaces carry a finer grid (`SplineSurface::search`); stored nets of long helical sweeps
  do not (`sharpener-concept-oneill.ipt`).
- A loss with the subject of one entry can hide what the entry is: "Driven Length is of a kind
  that is not carried over" was a folder of an add-in around two sketches that were carried
  over all along. Before working on a "kind" loss, list the node type, its class and what its
  label holds over the whole corpus (a few seconds with a node dump): 655 client features,
  one kind without a feature inside.
- No longer losing an entry changes more than its own loss item: features after a lost entry
  are told the body is not the file's (chamfers and fillets are then lost too, sketches drawn
  in place). Setting `Driven Length` aside brought `Faza1` and others back and turned 5 parts
  from DIFFERS to EXACT; it could as well have gone the other way (see `GA06.ipt` above), so
  measure every part that has the entry, not only those where it was the only loss.
- A header flag seen on the one parameter you look at is not its meaning: bit 0x1000000 sits
  on the measured length of every frame member, and on 16435 parameters of 1590 files with
  formulas of every kind. Count a bit over the corpus before naming it.
- "Changed" in the stored history is not "changed shape": a step can touch a face only to
  hang a name or a link on it (`NMx_Matched_Entity`; the split of a frame member, a derived
  surface). Compare the body before and after the step (faces, volume, area, box), not the
  list of changed records.
- Whether a lost feature changed the solid is asked of the stored history once per part
  (`brep::effects_on_solids`). The first version read every solid before and after every
  step in question: right, and the check (native) showed nothing, but `Spur Gear21.ipt`
  (4.8 MB, 18 lost features) went from 0.11 s to 0.61 s of importer time and ran out of
  fuel in the real plugin. Ask the step's own records first (which records it made,
  changed, removed, and whether a solid of the part reaches them) and read bodies only when
  they do not answer. Importer time of `autodesk2sc part.ipt --json --no-run`, before against
  after, is a usable stand-in for fuel (this part: between 3.5 and 4 billion at 0.109 s,
  more than 5 at 0.61 s, between 4 and 5 at 0.123 s, under 4 again at 0.116 s); a fuel
  limit lowered in a copy of `plugin.json` brackets what a part needs.
- That part is within a fifth of the plugin's fuel limit, with or without this rule: any
  further work per feature in the importer can push it over. Run the real plugin on it
  after a change to the stored-history readers.
- A feature the browser does not list (a flat pattern's `Definition1`) has no place in the
  history: the rule lets it answer for every step that is no feature's own, so one later
  step of another feature (a pattern that only copies names) makes it count
  (`SD.00.00.00.01.ipt`). Narrowing that needs to know whose such a step is.
- A hand-built `Solid` for a test keeps its curves when points are moved afterwards: the
  outline of a surface is told by curves and run ends, so such a "moved" body compares as
  equal. Build the changed body from its points anew.
- **Where a part departs (2026-11-21).** `python3 tools/depart.py PART...` compares the
  rebuilt body after each feature with the body the file kept after that feature's step
  (MAPPING.md "Where a rebuild departs"). Traps met while building it:
  - A command that fails in `solidcraft-cli run --results` (a `timeline.roll_to` to a name
    that is not a feature) gives exit 1 and no JSON at all, not a list with an error in it.
  - Two timeline entries with one name (a sketch and a feature, a feature and an import)
    cannot be rolled to by name: the walk says "not known" for such a part.
  - A feature owns the steps `NAME`, `NAME_2`, ... and `NAME edge N`; rolling to `NAME`
    alone stops before the feature is whole.
  - The bodies "after a step" of the stored solid's history include surface and
    construction bodies that are still there at the end; only bodies that are solids of
    the part at the end, or that a later step took away, belong to the part then.
  - The file's body at a feature can be unsound for SolidCraft where the final body is
    not, and the other way round: each moment is its own STEP.
- **`Solid::reach()` is not on the body**: it holds the corners of the rectangles around
  ellipses too. To ask on which side of a plane a stored body lies, take `points` and
  `inner`; with `reach()` a trimmed body seemed to cross its trim plane by 0.4 mm and to
  grow by 2.54 mm (2026-11-21, the side of a Split).
- **An entity reference holds entity-attribute numbers**, not node numbers (`entity`,
  `start`, `end`): read as node numbers they give nodes of any type. Go through the
  converter's `attributes` map (`profile_loop`).
- **Assembly constraints (tasks b1, b2; 2026-11-23).**
  - A constraint node has header A and then always four bytes `FFFFFFFF`, whatever the
    release: reading it as header B (with "H") fails from 2019 on with a list count in the
    hundreds of millions.
  - The node type does not say the kind and the first survey's list of types was wrong:
    `723ba8b3` is a proxy, five more types are constraints. Find the types of a family from
    the list that owns them (here the group `572dbc7c`), not from counts that happen to fit.
  - The geometry a constraint keeps is in the coordinates of the document that owns it (the
    part, also three sub-assemblies down), not of the assembly. Placing it needs the whole
    path of occurrence ids, which stands as text in the copy's context node.
  - A geometry copy and a proxy both get four more bytes from release 2018 (not 2019 or
    2021 as "C" and "H" do): a third table in `layouts.rs`.
  - A face name is not (entity, 0, kind): the number in the middle is 1 to 18 on faces cut
    in several, and a name looked up with 0 misses them (a third of the names not found at
    first). `brep.rs` still drops such names for the part route (`Face::made` asks for 0).
  - A swept face names its start and end edge only through the cap of the same feature. A
    hole drilled into another feature's face has no such cap: the name gives the face, the
    copy must tell which of its edges. Count such picks apart (`picked_by_copy`).
  - A derived part's name entries start with the maker (−256, −1); the names in its stored
    solid do not have it.
  - Constraints made from iMates are not in the browser as ordinary entries and their sides
    name no face: the proxy holds the iMate's id and name, the entity is in the part's file.
  - About 1.5 % of the constraints do not hold in the file itself (not on the assembly's own
    copies either): unsolved, conflicting or suppressed. They are not reading errors, and a
    writer must not assert them.
  - `time` in front of a pipeline printed fractions of a second for runs of minutes here; do
    not read durations from it.
- **Where the plugin's fuel went on large parts** (billion fuel to the written design, before
  → after): the solid segment
  was unpacked four times, split for every question to its history and its final solid
  read twice (`breadboard_350_pos_asm.ipt` 15.5 → 9.9, `V5 GPS Sensor.ipt` 8.4 → 4.5,
  `White Knight.ipt` 7.2 → 3.8, `Spur Gear21.ipt` 3.9 → 2.0); the point for a face pick
  looked at every ring pair (`Teensyboard.ipt` 14.8 s → 0.2 s natively; 7.3 now, about 400 by its time before);
  every two curves of a sketch were set against each other (`enclosure.ipt` 108 → 23).
  What is left on the heavy parts is the stored-solid reader testing vertices and edges
  against spline nets (`SplineSurface::nearest` looks at the whole grid for every point):
  the next thing to make cheaper, with the reader's own tests.
- **Without the adaptive budget** the inkjet printer needs 553 to 602 billion fuel and
  167 MiB (no design at the limits); the largest 158 MiB. Three causes were not the parts'
  sizes: three spring parts (their work, "Process traps"), every stream of a file copied
  when it was opened (102 MiB before the first part of the largest assembly: its top file is
  33 MB, and only three of its segments are read; `PartFile::open_segments`), and `json!`
  copying the list of features with every STEP text when the document was put together
  (45 MiB).

## Method

- A reason "malformed stream" for a whole release need not mean another format: the solid of
  2008 to 2013 was the known stream under another text with one field less in one record.
  Before decoding anything, print the tag sequence of every record name per stream version
  beside that of a known version (2026-11-27, task "old solid"; 731 parts, three small
  differences).
- The stored solid is the ground truth, for the history and for single features: its faces tell
  diameters, depths, blend radii, and which feature made them.
- Start from the smallest part where the blocker is the only feature-level loss; cover releases
  ≤2018, 2019, 2022 and newer.
- Measure a narrow set (only this blocker) and a wide set (any part with it), before and after,
  plus `--sample 300` for regressions. Count distinct file names too: the corpus holds most parts
  in five releases.
- A task converts only 10–50 % of the parts it touches, because losses stack: the rest fail on the
  next blocker. Rank what is left after every task instead of planning far ahead.
- Knock-on losses dominate: one lost feature takes the cuts, chamfers, fillets, mirrors and
  patterns after it. Early features (base extrude, revolve, profile) pay most.
- Prefer rules that cannot be wrong over rules that are usually right: emit a pick only when it
  provably holds, else a named loss. The check finds a wrong body only afterwards.
- Statistics over the corpus (N of N without exception) settled most byte questions; state the
  count with the rule, and say when evidence is thin.
- When a new verdict or bound is added, test that it does not let a part with a lost feature pass
  (the first tolerance bound did).
- Things that looked like one blocker were often two: a "hole" loss count included suppressed
  features; "profile" losses included sketches that land in the wrong place.
- Name table keys are per table, and most parts have several tables with the same keys: a
  tool that merges them reads wrong names without any error (FORMAT.md section 5).
- A degraded `extrude-extent` does not mark the body as differing, so picks taken from the
  final body are still emitted after it and then miss ("no edge at …").
- Of the fillets SolidCraft refuses ("larger than …", "blend failed") nearly all sit behind an
  earlier loss that changed the body; judge the refusal itself only on parts without one
  (`Front Lower Arm Brace.ipt`, `PT RemoteHead.ipt`, `Pressure transmitter 1.5in.ipt`).
- A feature kind can be surveyed in seconds over the whole corpus: a small program that
  prints every node of a segment as hex (the crate's own `container` reader), read by
  Python scripts run with `-I`. Property lists by position and their value counts over all
  files settle most of a new feature kind before any part is opened by hand.
- A geometric condition that may decide whether SolidCraft builds the same body (where the
  path meets the profile's plane, at what angle) is best printed by the importer for every
  feature and tabulated against the check's verdicts: classes with exact parts are safe,
  a class with none is looked at by hand.
- **The edges a fillet or chamfer was given** are in the stored history: the model before the
  feature's step has them with the edge id as an attribute (FORMAT.md "Edges that a feature
  refers to"). Any rule that needs an edge or face "as it was then" should look there first,
  not at the final body.
- **What a feature did** is in its own step of the stored history: `brep::read_around`
  gives the bodies before and after it. The faces named by the feature, the faces they end
  on and how far they reach settled two unknown extent kinds in one survey over all 17492
  extrudes (FORMAT.md "What an extrude's step shows"); the same works for any feature that
  makes faces.
- **Where a part first departs.** The stored solid keeps its history, so the body after each
  feature can be read back and measured; the rebuilt script is cut after each feature and
  measured the same way. The first feature where volume, area or body count change by
  different amounts is the one to look at. This located all 98 names of the "differs with no
  feature lost" set of run 11; reading the stored states needs a reader of the history
  (`brep.rs` `split(node, true)` has the states, nothing exports the body of each yet).

## Model choice

- Worked well on the larger model only: decoding a new record family from bytes (stored solid,
  spline surfaces, name tags on faces), and rules that span sketch, feature and stored solid
  (profile regions, edge location, history tree).
- Suitable for a smaller model: one feature kind that follows a decoded pattern (a new extent
  kind, one more pattern flag), tools and reports, tests, docs, plugin plumbing, a single named
  refusal from SolidCraft on one part.
- For a smaller model, cut tasks to one question with the evidence file named, one narrow set to
  measure, and no choice of approach left open.

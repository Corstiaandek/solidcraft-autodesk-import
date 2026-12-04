# Autodesk Import: user guide

The details behind the [README](../README.md): what an import gives you, the options, the
iProperties mapping, importing many files at once, and what is supported.

## What you get

Every Inventor part file stores its finished solid. The plugin rebuilds the feature history,
compares the result with that solid, and gives you the best of the two:

| Result | You get |
|---|---|
| History matches the stored solid | The full editable history |
| History does not match, or a feature is not supported yet | The exact solid as one body, plus the part's parameters and sketches |
| Stored solid cannot be read yet (some curved surfaces) | The history, unchecked |

An import report lists everything that could not be carried over. Nothing is left out without a
note in the report.

An assembly (`.iam`) opens with every part in its place, sub-assemblies followed. Each part keeps
its feature history when that gives the part's stored solid, otherwise it is its exact solid.
The parts must lie in the assembly's folder or below it.

## The permission

At Install the plugin asks for one permission: to read files in the folder of the file you open.
For a part it reads only `inventor-import.json` there, your [iProperties mapping](#which-iproperty-fills-what);
for an assembly also the parts and sub-assemblies it refers to, in that folder and below.
Allow it, since without it every import stops. To remove the plugin, use **Preferences › Plugins**.

## Options

To set them, click **Autodesk Import** on the toolbar's **Plugins** panel: its dialog shows the
options before you choose the file.

| Option | What it does |
|---|---|
| Feature history | Keep if shape is correct (default): the features are rebuilt and checked against the stored solid; when they do not give it, you get the exact solid instead. Always keep: you get the features also when they do not match, to repair them yourself; the body is then not the part as it was in Inventor, and the report says what differs. Leave out (faster): you get the exact solid at once, with the parameters and sketches but no features; for a large part whose import takes too long or fails. For an assembly the option holds for every part. |
| iProperties | Map to design properties (default): Part Number, Description, Revision Number, Project, Author and Company fill in the design properties of the same meaning (or what your [mapping file](#which-iproperty-fills-what) says), and every iProperty, custom ones included, is kept in the design under its Inventor name. Inventor names only: the same without filling in the design properties. Don't import: none. |
| Colour by import result | Off by default. When ticked, each part is coloured by how it was imported, in place of its Inventor appearance: green, the history matches the part; yellow, the history could not be checked; orange, the exact solid without history; red, the history differs from the part. |

To keep your choices, tick **Remember these options** in that dialog: the next time it opens
with the values you last imported with, and **File › Open** and drag-and-drop then show it too,
filled in, for the file you chose. **Restore defaults** puts the options back. Without the tick
the dialog opens with the defaults, and File › Open imports at once with them. Batch import and
the command line never use remembered options: they take the defaults and what you give them.

## Which iProperty fills what

To fill SolidCraft's properties (part number, description, revision, project, author,
organization, license, material) from other iProperties, a custom property included, put a file
`inventor-import.json` in the folder of your `.ipt` parts. Make it with
`inventor-import-mapping.html`, from the same release as the zip: open it in your browser (it
works offline), choose an iProperty for each property, **Save**, and move the file into the
parts' folder. It applies to every part in that folder, not to subfolders. To go back to the
defaults, delete the file. The import report says when the file was used, and when it could not
be used (then the defaults apply). The file beside an assembly holds for all its parts.

## Many parts at once

SolidCraft opens one file at a time, and a plugin cannot change that. Until SolidCraft can, a
small script imports a whole folder. It needs only SolidCraft with the plugin installed.

1. Download `batch-import.cmd` (Windows) or `batch-import.sh` (Linux, macOS) from the same
   release as the zip.
2. Windows: drag a folder with Inventor parts, or the parts themselves, onto `batch-import.cmd`.
   Linux and macOS: `sh batch-import.sh FOLDER`.

Every `NAME.ipt` in the folder and its subfolders gets these files beside it:

| File | What it holds |
|---|---|
| `NAME.sc` | What **File › Open** gives: the history, or the exact solid |
| `NAME (history).sc` | Only when `NAME.sc` is the exact solid: the rebuilt history. It does not match the part; it is there for you to repair. |

`import-summary.html` in the folder lists every part with its result, and `import-reports` holds
the full import report of each. A part that already has its `NAME.sc` is skipped, so a second
run continues where the first one stopped; nothing is overwritten. `OldVersions` folders are
left out.

If the script does not find SolidCraft, set `SOLIDCRAFT_CLI` to the path of `solidcraft-cli`.
The Linux script is tested with SolidCraft. The Windows and macOS scripts have so far only run
against a stand-in for SolidCraft in the automatic tests.

## How the numbers are measured

The chart in the README comes from the last full test run on real files from Inventor 2009 to
2027 (Autodesk's public sample sets and public hardware projects). Each part's rebuilt history
is compared with the solid stored in the file: body count, volume, surface area, bounding box and
centre of mass. Parts and assemblies are counted apart.

- **Opens correctly**: for a part, the rebuilt history gives the same solid as the one stored in
  the file. This includes parts whose body was imported or derived in Inventor and so has no
  history there, and parts that hold no solid at all (only sketches, a skeleton or surfaces).
  For an assembly, every part is placed and every placed body matches.
- **Exact solid without history, or parts left out**: a feature is not supported yet, so the part
  is the exact solid as one body, plus its parameters and sketches; an assembly with some of its
  parts left out (each named in the report).
- **Not yet**: the stored solid cannot be read yet, so the history is not checked, or the test
  failed.

Every run, with the detailed counts, is recorded in [RESULTS.md](RESULTS.md); the current
priorities are in [STATUS.md](STATUS.md).

## Supported

- **Inventor releases:** 2008 to 2027; in releases 2008 to 2013 fewer parts can be checked against the solid stored in the file
- **Parameters:** names and values; formulas that are a number or another parameter
- **Sketches:** lines, arcs, circles, points, construction geometry, projected edges, constraints and dimensions
- **Features:** extrude, revolve, hole, fillet, chamfer, shell, mirror, rectangular and circular pattern, imported and derived bodies; sheet metal: a first Plate that makes a flat sheet lives as a sheet-metal base when the file's solid confirms it, everything else of sheet metal is a named loss
- **Assemblies:** every part in its place, sub-assemblies followed; joints; cuts and other
  features made in the assembly as the solid they give; weld beads as one solid
- **Appearance:** each part has the colour and opacity of its Inventor appearance, read from
  the part's file, under the appearance's name; the report names it. No option: change or
  remove it in SolidCraft like any other appearance

## Not yet

Sweep, loft, surface features, bends and flanges of sheet metal, emboss, face draft; features made in an assembly as
editable features; assembly constraints in the plugin (the command-line tool writes them);
drawings. Of an appearance: its image (wood grain, textures), an appearance given to single
faces or bodies, and one given to a part in an assembly only.

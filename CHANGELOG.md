# Changelog

All notable changes to RedForge are written here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the versions
[Semantic Versioning](https://semver.org/spec/v2.0.0.html): the major number
for changes that break projects or files, the minor for new features, the
patch for fixes. Each version's section pastes as is into its GitHub release.

## [Unreleased]

## [2.12.3] - 2026-12-21

### Added
- **Where new objects go, over the map**: while you edit the Objects layer,
  the bar over the map ends with **Into**, whatever the tool. It shows the
  ymap new objects go into, or the interior and the ymap it's placed in.
  A click lists the interiors placed in the project's ymaps, then the
  ymaps. The list scrolls, cuts long names short, and has a search when
  there are many ymaps (Enter takes the first match). Placed, pasted and painted
  objects go there.
- When you place an object in an interior, the note by the mouse also
  names the room it goes in.

### Fixed
- Into, in the status bar, opens the same list. With many ymaps it was as
  tall as the screen, couldn't scroll, and long names spilled out of it.
- The rows of every list (Project, Go to and the others) cut long names
  short at their end instead of drawing past it.
- The pin beside a ymap in Project says what it does. Its tooltip explains
  it, and the row of the ymap new objects go into says "new objects". When
  they go into an interior placed in that ymap, the pin is dimmer and the
  row names the interior.

## [2.12.2] - 2026-12-19

### Added
- **Assets in categories**: the Assets panel sorts the game's objects into
  sections (Props, Interiors, Map, and the project's own) and categories,
  such as Furniture › Chairs, Lighting › Lanterns, Decoration › Curtains or
  Containers › Barrels. Furnishing a room means opening Furniture or
  Decoration, not scrolling through 120,000 objects. When the panel is wide,
  the categories are a tree beside the previews. When it's narrow, they're a
  list with chips for the subcategories. Each category shows how many of its
  objects match the search. 97% of the props get a category, from the words
  in their names and from the game's own ytyps. The rules are in a text file
  anyone can improve (`categories.txt`).
- **A search that knows what you mean**: "seat" also finds chairs, stools,
  benches and sofas. Italian words work too ("sedia", "botte", "sacco a
  pelo"), plurals as well, and so do small typos ("lantren"). Naming a
  category ("furniture") finds what's in it. What the search also looks for
  is shown under it. Objects whose names have the word come first.
- **Indoors or outdoors, and the most used first**: RedForge counts where the
  game itself places each object, in its interiors and in its maps. The
  Indoors and Outdoors filters use these counts, so a crate the game puts in
  rooms shows indoors. Sorting by Most used puts the objects the game places
  the most first. The details under the previews say how many times and
  where the game places the chosen object.
- The Map section hides the terrain tiles, the low-detail (LOD) models and
  the pieces whose names aren't known unless you turn them on in the panel's
  settings.

## [2.12.1] - 2026-12-18

### Fixed
- **Doors that scripts can lock**: doors in maps made with RedForge
  (placed in a ymap, in an interior or in an entity set) are real doors to
  the game, as its own doors are. Saving and exporting give each door the two
  extensions the game's doors have: `CExtensionDefDoor`, with the values the
  game uses for that door (its swing limits and sounds), and
  `CExtensionDefScriptEntityId`, with a door hash of its own. Without them a
  door wasn't in the game's door system, so a doorlock script couldn't lock
  it with `DoorSystemSetDoorState` and had to fall back on freezing the
  object on each player's side, which players saw differently. A door
  keeps its hash from one export to the next. A copied door gets a new
  one, since two doors with one hash are one door to scripts.

## [2.12.0] - 2026-12-12

### Changed
- **The map looks closer to the game**:
  - The image is encoded for the screen as the game's is. It was darker and
    more saturated than the game's.
  - The sky is about half as bright, so the shadows under it aren't grey.
  - The grading follows the game's curve and middle grey.
  - The exposure is measured as the game's: the image's average without its
    darkest and brightest parts (the shares the weather's timecycle gives).
    A dark room at night keeps its pools of lamplight bright and the rest
    dark, instead of being brightened all over.
- **Grass and trees as in the game**: grass takes the colour each ymap gives
  its instances (olive, yellow, dry...) and casts no shadow on itself. Leaves
  are lit through as the game's material maps say. Distant canopies stay full
  instead of thinning out to their branches.
- **Lights fade as the game's do**, smoothly out to their range. Before, a
  street lamp's pool ended in a hard ring. Night is darker between them, and
  lamp-lit ground keeps its warm colour instead of turning blue-grey. The
  small glows inside lamps (falloff exponent under 256) fade on the game's
  other curve, which tops out at the light: they no longer flare up into an
  orange halo around every shade.
- **Light shadows**: the 8 nearest lights that cast shadows in the game
  (street lamps, interior lamps...) cast them in the map too, out to the
  distance the game's data gives for each. Each light's shadows are drawn
  again only when something in its reach changes.
- **Coronas**: lights that have a corona in the game's data (the globes of
  many street lamps, chandeliers...) glow as they do in the game.

### Fixed
- **Wires and cables**: power lines, telegraph wires and other cables
  (the "cable" shader) are drawn, at least a pixel wide at any distance.
  Most of them were missing.
- Terrain was lit through from behind, as if it were leaves.

## [2.11.3] - 2026-12-11

### Fixed
- **Interiors baked again at every export**: each export drew the reflection
  probes and baked the ambient mask volumes of every interior again, minutes
  for a big project, even when nothing about them had changed. What an export
  bakes is now kept (in RedForge's cache folder, for 30 days from its last
  use), and the next export takes it from there while the interior, its
  models and textures, where it stands and the ground around it are the
  same; the export's message says how many were. A new version of RedForge
  bakes them once again.

## [2.11.2] - 2026-12-10

### Fixed

- **Painted trees with low LODs**: trees, bushes and rocks painted with the
  brush (or put with Place) showed their low LODs from near and vanished a
  short way off in game. Their batch got the model's own draw distance and
  one set of flags for all, where the game's batches have their own for each
  model (an apple tree is drawn to 600 m, not 240). New ones are now made as
  the game's; those already in a project are put right when it's opened,
  which leaves their ymaps to save and export again.

## [2.11.1] - 2026-12-09

### Added
- **Vertical sync** in Preferences › Viewport, from the next start. It is off
  by default on Linux, where frames go out without waiting for the screen, at
  twice its refresh rate at most.

### Fixed
- On Linux, RedForge stuttered while its window was shared or recorded (a
  Discord stream, OBS), and only RedForge: each frame waited for the screen's
  refresh, and the wait grew long while capturing (seen with KWin on NVIDIA).

## [2.11.0] - 2026-12-08

### Changed
- **A new interface.** Every panel has moved, into one layout that the Map
  editor, the Pause map and Animation share:
  - the title bar has the menus (File, Edit, Selection, View, Help), the
    workspace switch in the middle, and Search (Ctrl+K), Undo, Redo, Save all
    and Export at the right;
  - **Project**, **Assets** (the old Objects) and **Game Files** are on the
    left, the **Outliner** (the old Hierarchy) over the **Inspector** (the old
    Properties) on the right. They're tabs of the dock, as before: drag one
    anywhere, or right-click its tab for **Open in its own window**, a window
    that can go to another screen (closing it docks the panel again). The bar
    on the far left shows and hides them, and a right click there moves them
    too. View › Reset layout puts them back;
  - the status bar has what's selected, the layer and the tool, where new
    things go, the snaps, Blender, the camera and the messages (the bell).
- **Layers and tools.** The helper modes are now layers, as tabs over the map
  (1 to 0: Objects, Lights, Navmesh, Collisions, Interiors…; those the map
  has no room for are under More). Each layer's tools are on a rail over the map, and the tool's
  options on a bar under the tabs. Go to, the hour and View are at the map's
  bottom left, and what the tool does at its bottom right.
- **The Inspector** has one shape for everything: a header with what's
  selected, its actions (Look at, Place more, Drop, Edit in Blender, and the
  layer's own), notices, a filter, then sections.
  - Fields have readable names with the game's under them (Preferences ›
    Editing chooses), a dot and a reset button when they differ from the
    game's, and "—" where the selected objects differ.
  - Position, rotation and scale sit side by side, or one under another
    when the Inspector is too narrow for the numbers.
  - Flags are chips in groups, and the fields rarely needed are under
    **Advanced**, folded.
- **Preferences** (File › Preferences…, Ctrl+,) has every setting in one
  window, by category, with a search over them all. The toolbar's gear,
  Project's More menu and Help's update checkbox are gone into it. The
  settings file is the same one.
- **Export settings** (File › Export settings…) has the resource's name,
  folder, author, version and description, the interiors' ambient zone and
  fog, and Export on save, with what the export will write. Project keeps a
  card with the resource, Settings… and Export. Exporting before a resources
  folder is chosen opens this window, which asks for it.
- **Search** (Ctrl+K) finds commands, layers, places (`@`), coordinates
  (`:`), Preferences and archetypes in Assets.
- **The Pause map** has the same shape:
  - its tools are on a rail;
  - its layers (Labels, Roads and lines, Water, Relief and buildings, and the
    tiles' seams) are tabs that show or hide them;
  - the tool's options, Import and Export are on a bar;
  - the drawing's layers are in the Outliner, and the selected one in the
    Inspector.
- **Animation**: the bones are listed in the Outliner and the selected bone
  is in the Inspector (Gizmo, Location, Rotation, Active keyframe). Turn and
  Reach are on a rail over the ped, and the title bar's Undo and Redo work on
  the animation in its workspace.
- The viewers (models, textures, clips, text, hex) have the same bars and
  lists. Every control, box and panel has one corner radius per kind.

### Fixed
- Ctrl+Z in the animation editor undid the map's last change, not the
  animation's.

## [2.10.4] - 2026-12-06

### Added
- **The hours an object's lights are on** can be changed in Properties, under
  **Lights on**: a button an hour, **Always**, and **As its archetype** to go
  back. It shows for a selected object whose archetype has lights, and for a
  light selected in the Light mode. Torches, candles and many of the game's
  lamps are on by night only, which leaves a crypt or a cave dark by day. The
  object gets its own copy of its archetype's lights, as the game's interiors
  have them: each names the light it replaces (`overrideHash`) and has a
  `lightId` of its own. A copy that names nothing, as one made by hand often
  is, is put right at the first change: in the game such a light on a bone (a
  bulkhead light's, a floor lamp's, a chandelier's) stayed dark.
- The map and the Light mode show an object's own lights in place of those of
  its archetype they replace: a lamp the game's interiors keep on by day is
  on by day.

### Changed
- An export draws **a reflection probe for each room** of an interior that
  has none, instead of one for the whole of it: one probe showed every room
  what only one of them has around it (a church's nave reflected its crypt,
  and its metals were black). Each room's is its box, drawn from where one
  stands in it: over the floor its doors are at, as near the middle as there
  is room. `rf probe-bake` does the same, and says where each was drawn from.
  Exporting takes a few seconds more for each room, and the resource some 6 MB
  (eleven rooms: 85 seconds, 71 MB of probes).

### Fixed
- The reflection probes an export draws have the colours of the models whose
  textures are in a texture dictionary (ytd) of the project, as the map shows
  them: they were flat grey there, as a church's altar in its nave's probe.
  `rf probe-bake` finds them in the ytd files next to the ytyp and the ymap,
  or among the files it is given.

## [2.10.3] - 2026-12-03

### Added
- **Navmesh vertices and polygons can be moved**, in the Navmesh selection
  mode. **Vertices** in Properties (or N) selects single vertices instead of
  polygons: the dots around the mouse, several with Ctrl+click or a Ctrl+drag
  box. The gizmo (Q) moves them, or the selected polygons with all their
  corners, and the arrows and Page Up / Down nudge them; E turns several
  around their middle, and one vertex's position can be typed in Properties.
  The polygons around stretch along, shown while you drag.
  - **Put on the ground** (End) puts each on the collision nearest under or
    over it: the ground, the buildings, the interiors and the big objects
    around (crates and the like don't count). **Follow the ground** keeps them
    on it while they're moved.
  - A move stops where a polygon would fold over, turn concave or leave the
    cell: the game's paths need them convex. The vertices on the cell's sides
    (hollow dots) stay, since the next cell joins this one there.
  - The polygons' boxes, slopes, steep and small flags, the distances from
    walls and the lookup tree are made again, and the special links (climbs,
    drops, ladders) stay on their polygons, the next cells' too.

- **Navmesh polygons can be cut, split, deleted and added**, in the Navmesh
  selection mode:
  - **Cut out** (Draw, in Properties) takes the navmesh inside an outline away:
    click its corners, then the first again, or Enter. The polygons it crosses
    are cut to fit.
  - **Split** cuts the polygons a line crosses in two: two clicks.
  - **Add** puts a polygon in, drawn corner by corner. Corners go on the
    vertices and edges near the mouse, so that it's joined to what's there;
    the navmesh under it is cut away, and one that isn't convex is put in as
    convex parts. It takes the flags of the navmesh beside it.
  - **Delete** (or Del) takes the selected polygons away.
  - A right click or Backspace takes the last corner back. Outlines and lines
    may cross navmesh cells: each gets its part.
- **Cut the navmesh under it**, in the Edit menu and in an object's Properties,
  takes the navmesh away where a ped would bump into the selected objects, and
  a ped's width around, so that peds and horses find their way around a crate,
  a wagon or a wall you placed.
- What's cut joins as the game's navmeshes do: every polygon stays convex, has
  the same two corners on an edge as the one across it, and the special links,
  the next cells' too, go on the polygon now under their end.

- **Fill the gaps** (Project pane, RedM resource, under Ambient zone) writes
  `000_redforge_amv_zones`, a resource with an empty ambient zone for each
  number from 183 to 250. The game loads the zones only up to the first number
  missing, so one map stopped, or not on the server, left every map with a
  higher number lit as outdoors by day. The maps' own zones replace the empty
  ones, as long as the resource keeps its name (of two streamed files named the
  same, RedM uses the one of the resource last in the alphabet). `rf amv-zones`
  does the same, and lists the numbers the server's maps have.
- `rf amv-project` bakes the ambient mask volumes of a project's interiors as
  its export does.

- **Keep the fog out of the interiors** (Project pane, RedM resource): the
  weather's fog and New Austin's dust go through walls, and no flag of an
  interior stops them. With this on, the export gives each room a time cycle of
  the resource's own, its usual one with the fog starting past the interior, in
  a `redforge_timecycle.xml` that the manifest loads. The fog still shows
  outdoors, through the windows. The project's files stay as they are, and
  turned off it all goes at the next export.

### Changed
- **Exporting no longer freezes the app**: a window says what's being made and
  how far it is (the light of an interior takes a while), and Cancel stops it,
  with the resource left as it was. Closing RedForge or opening another project
  meanwhile waits for it.
- **Ambient zone** is in the RedM resource section only when the project has an
  interior that one of its ymaps places.
- The export says when the project's ambient zone has the number of another
  resource there, or a number before it is missing. A project not exported yet
  gets the first number free in the resources folder, instead of 183.
- Navmesh made from collisions has the polygons' slope as the game writes it
  (it was copied from the polygon there before), and making it again nearby
  is faster: the collisions read are kept. It changes fewer of the next cells:
  polygons keep their numbers where they can.

### Fixed
- **Caves, crypts and cellars are dark by day**: the ambient mask volumes the
  export bakes for them let the sky in. The rock between two chambers counted
  as a room, and neither the terrain over a cave nor the interiors beside it
  (the church over a crypt) were in the light's way. Light off the walls also
  reached the whole interior, and now stays in the rooms near where it comes
  in. Small interiors with windows hardly change, large ones can be darker far
  from them. Export again the maps with something underground.
- The export writes the ytyps' portals as the game has them for interiors made
  in Blender and converted by `rf from-xml`, as opening them in RedForge did.
- Navmesh made from collisions up to a cell's side joins all of the cell's
  border polygons: one in eight, with a corner a few centimetres in, was left
  out. A special link of the next cell whose polygon went without
  another under its end is taken out, instead of leading to a polygon that's
  somewhere else.

## [2.10.0] - 2026-12-02

### Added
- **Ambient mask volumes** can be edited: in the Ambient Mask Volume mode,
  select the game's volumes (the boxes that darken the ambient light inside
  its buildings) to switch them off, which takes away the dark patch a
  removed or moved building leaves, delete them, or edit their falloffs,
  blending and flags in Properties, for every one selected. The gizmo and
  Properties' Box move, turn (about Z, as the game reads them) and resize
  them, with a warning that a volume's textures were baked for the building
  it was on; Duplicate makes a copy with a new uuid and copies of its
  textures. A zone changed goes in the project as `amv_zone_<n>.ymt` with
  its textures in `amv_zone_<n>.ytd` (the Project pane's Ambient zones), is
  autosaved, and exported replaces the game's zone of that number (tested in
  RedM, which numbers the zones as the game's update_4 does). Switched off
  volumes are drawn darker.

- **Trees and rocks keep their collision right** when they're deleted, moved
  or placed. The game bakes a tree's or a rock's collision into its map
  cell's static collision, so a deleted one left an invisible wall behind and
  a placed one had none (tested in RedM). Exporting, RedForge now cuts the
  deleted ones' collision out of the game's files it was baked into (they go
  in the resource under their own names) and bakes the placed ones' into
  `<ymap>_props_col.ybn`, with the detail weapons hit in `hi@<ymap>_props_col.ybn`.
  Bushes, saplings and small rocks, which the game doesn't bake, are left as
  they are. The export says what it cut and baked.

- **Grass brush** (B, in the map's toolbar): drag on the ground to paint
  grass, or to erase it (Erase, or Shift). Erasing takes the grass under the
  brush out of every ymap around (the game's grass ymaps it touches join the
  project); painting fills it up to a density with the types chosen (the
  commonest around to start with; any of the game's 181 grass, weed and
  flower types), into the ymap chosen in Place in, on the ground the
  collision has there, leaning with it, at random sizes and turns, and only
  on the ground's own materials (not on boardwalks, floors or roofs) unless
  told otherwise. Size, strength, falloff and density are in Properties, [
  and ] change the size; the brush shows on the ground, and each stroke is
  one undo step.
- The brush paints **trees, bushes, plants and rocks** too (Trees and plants,
  in its options): any of the game's 971 prop batch types, each as often as
  its weight says (the commonest tree around to start with), no two nearer
  than the spacing nor near what's there, at a random size in a range and a
  random turn, upright or leaning with the ground, into the ymap chosen in
  Place in. Erasing takes them out of the ymaps around, all of them or only
  the chosen types; the game's tree ymaps it touches join the project.
  Exported, their collision follows them.

### Changed
- An edited game zone (0 to 182) in a project no longer stops the export
  from baking ambient mask volumes for the project's own interiors: only a
  zone numbered after the game's does.

### Fixed
- A ymap with only instanced trees or grass (no entities) placed or painted
  far from where it had them didn't show them there: its streaming box now
  takes in its batches.

## [2.9.3] - 2026-11-30

### Added
- **Updates**: a few seconds after it starts (and every six hours while it
  runs), RedForge asks GitHub whether there's a newer version. If there is, a
  window shows what changed in every version since yours, with **Update and
  restart**: the new version is downloaded, checked against the release's
  signed checksums and installed, and RedForge starts again. It works for
  the Windows installer (Windows asks for permission to install), the
  AppImage (replaced where it is) and the .deb (apt, asking for your
  password); from the AUR it shows the command to run, and anything else
  gets the release's page. **Later** leaves a badge in the menu bar, **Skip
  this version** leaves that version out. Help has **Check for updates…**,
  **What's new** and the check at start (on by default) to turn off.
- **What's new**: after an update, RedForge shows once what changed since
  the version you ran before.
- **Freehand** buildings on the pause map: with the Building tool's
  Freehand shape a footprint's outline is drawn as the Pen draws a line (a
  click for a corner, a drag for a curve, Shift for 45° steps; the first
  anchor or Enter finishes it, Backspace takes the last anchor back), and
  it's filled and outlined like the game's. Direct select moves its anchors
  and handles, Alt+click adds an anchor or turns one smooth or a corner, and
  Properties' Shape turns a block, L, U or T into a freehand one to reshape
  (or a freehand one back into a preset filling its bounds).
- The Building tool's shape and the Pen's style are on the pause map's
  toolbar while the tool is chosen, not only in Properties.

## [2.9.2] - 2026-11-30

### Added
- **Place in** is on the map's toolbar, outlined while placing, and at the
  top of Objects: the ymap or interior that placed and pasted objects go in,
  in the accent. While placing, a note by the mouse says where a click puts
  the object, and warns when the point is in the rooms of one of the
  project's interiors and Place in is a ymap (or another interior), and when
  it's outside the rooms of the interior chosen. Ctrl+V says where it
  pasted.
- Objects placed, pasted or moved into an interior, and copies made in one,
  get the flags nearly all of the game's interior objects have (0x180000),
  their other flags kept. For the objects already in one of the project's
  interiors, Properties says how many lack them, with **Add the flags** to
  give them all at once (one undo step).

### Fixed
- The map's toolbar goes on a second row when the map is too narrow for it,
  instead of cutting off what's at its end.

## [2.9.1] - 2026-11-29

### Added
- **Move into interior**, in an object's right click menu in Hierarchy,
  moves the selection into an interior: one placed in the project's ymaps or
  one of the game's around, nearest first. The objects leave their ymap (or
  another interior) and become the interior's own where they are, each in
  the room it's in, in one undo step; every placed copy of that interior gets
  them. Trees and bushes of the map's batches become objects of their own.
- With an interior chosen under **Place in** (Objects), Ctrl+V pastes into
  it, each object in the room it lands in: Ctrl+X, choose the interior,
  Ctrl+V moves objects into it too.

## [2.9.0] - 2026-11-27

### Added
- The **Pause map** tab (View > Pause map) edits the game's pause map and
  minimap, the Map Editor web app brought into RedForge: roads, trails,
  railroads and lines with curves, building footprints, labels, picture
  stamps, and an eraser for the game's own marks, drawn into the game's tiles
  the way the game draws its own, with undo. Labels can use the game's own
  fonts (RDR Lino, Hapna Slab Serif and the others, read from the game), the
  bundled Zilla Slab, or font files added, each shown lettered in itself to
  choose it. **Map layers** lists the layers (groups, showing, locking,
  dragging into order), Properties edits the one selected with sliders, and
  the map shows where the world map's camera is.
- The middle of the menu bar switches between RedForge's editors: the
  **Map editor** (the world map), the **Pause map** and the **Animation**
  editor.
- The drawing is kept in the project, and the RedM export writes the tiles it
  changed. Map Editor (`map-project.json`) and Aether Cartography projects
  import, and the drawing saves as a `map-project.json` too.
- `rf pausemap-export <project> -o <resource>` writes the tiles of a project's
  drawing (or a Map Editor or Aether project's) as a RedM resource.

## [2.8.0] - 2026-11-27

### Added
- The Navmesh selection mode **makes navmesh from collisions**: **Make from
  collisions** in Properties makes the navmesh of the box around the
  selected polygons again, from the collisions there: the ground, the
  buildings, the interiors (custom ones too) and the objects around (doors
  and gates left out). The polygons around are cut to fit and joined to it,
  special links (ladders, climbs, drops) follow, and the flags the collision
  doesn't say (pavement, road, boardwalk...) come from the polygons that were
  there; interiors' floors are flagged as such, and their doorways as doors.
  The box may cross navmesh cells: each gets its part, and the polygons along
  their border that join them in game are made again. The result is shown
  in place of the navmesh first, with what it does, to **Apply** (one undo
  step) or **Cancel**. For a custom interior or a new building: select the
  ground around it, then Make. The settings (distance from walls, headroom,
  step, slope, detail) are under Making settings, with the ones closest to
  the game's navmeshes by default.
- `rf navmesh-make --box=minx,miny,maxx,maxy [--project folder] -o out` does
  the same from the command line, and writes the navmeshes that changed (the
  box's cells, and the next cells' whose links lead into them).

## [2.7.0] - 2026-11-27

### Added
- The map's **Navmesh** selection mode edits the navigation meshes, the
  game's own included: what's hovered and selected is a polygon now. A click
  selects one, Ctrl+click adds or takes one, Shift+click adds, Ctrl+drag adds
  the polygons in a box, and Shift+drag paints polygons into the selection
  (Shift+Ctrl+drag out); **Grow** adds the polygons around it.
- **Show** draws over the navmeshes every polygon's edges, the open edges
  (walls, the navmesh's edge, blocked areas, in red; the polygons that join
  the next cell in cyan), lines from the selected polygons to their
  neighbours, and the special links (ladders, jumps, climbs and drops, in
  yellow).
- Properties has the selected polygons' flags (surface, peds, shelter),
  audio and water depth, for all of them at once, with undo and redo. **Colour
  by flag** shows where a flag is set, and selects every polygon with it.
- **Block** keeps everyone out of the selected polygons: no path goes in or
  out, for ambient peds, horses and scripted walks alike, over their edges or
  their special links. For the ground
  under a new building, or a street closed off. **Unblock** puts back the
  game's edges and links. Blocked polygons show in magenta.
- A changed navmesh goes in the project (as `navmesh[x][y].ynv`), and
  exported it replaces the game's in RedM. Tested in game: a path that went
  straight down Valentine's main street went around the blocked stretch.
  RedM loads a changed navmesh when you connect, not when the resource is
  restarted.

## [2.6.1] - 2026-11-26

### Added
- An interior's object can be put in another **room**: Properties has a Room
  list for it (it changes the rest of the selection that's in the same
  interior too), and in the Hierarchy objects are dragged onto a room's header
  or onto an object in it. Every room of the interior is listed there, the
  empty ones too.

### Changed
- An interior's object moved into another room's box is that room's from then
  on. It stays in its room while it's still inside its box, and outside every
  room; the shell and whatever else is in limbo, and a door or window in its
  portal, aren't touched.

## [2.6.0] - 2026-11-24

### Added
- The map's **Occlusion** selection mode edits what it shows, the game's own
  occluders included: the gizmo moves, rotates and scales the selected box
  occluders and occlude models (a box turns about Z only; a model's vertices
  follow), the arrows nudge them, **Delete** removes them, and Properties has
  a box's centre, size and angle and a model's position. Undo and redo work as
  for entities. A changed ymap of the game goes in the project, and exported
  it replaces the game's: an occluder that hid a new interior can be moved
  away or deleted.

### Fixed
- Box occluders showed turned the wrong way (at 90° less their angle).
- RedForge for Blender, the Guide's Interior (MLO): **Add All Models** (and
  **Add Selected**) no longer crashes Blender when many models are added at
  once, nor does making several portals from several selected planes.
- RedForge for Blender, the Guide's Interior (MLO): collision just outside a
  portal to the outside (a porch, a doorstep, the walkway into a cave: up to
  6 m in front of the portal, 1 m to its sides) is exported as the outside's.
  It was the room's, so standing on it the game took you to be inside, and
  drew the world only through the door.

## [2.5.1] - 2026-11-22

### Added
- Game Files has **My folders**: folders of your own on disk (a RedM
  resource, the models you exported...), added with the + next to the search
  or on the section. They are kept in the settings, so they are still there
  the next time RedForge opens. Their files open in the viewers, show as XML
  or hex and export like the game's, the search finds them (first, before the
  game's), and they are read again when the window gets the focus back or
  with **Read again**. A folder's right click also shows it in the file
  manager, copies its path, or removes it from Game Files (nothing is deleted
  on disk); one that isn't there (a disk not plugged in) stays listed as not
  found.
- A model opened from one of My folders finds its textures around it, as it
  would streamed by RedM: in the texture dictionary of its name, in the ones
  the ytyps of its resource name for it (its `stream` folder, with the
  folders in it; else its own folder), and last in the other dictionaries of
  its folder.
- Game Files: a filter next to the search shows one kind of file only
  (models, textures, maps and archetypes, collisions, animations), in the
  tree and in the search.

### Changed
- Game Files has a new look. The tree is in two sections, My folders and
  Game, that fold; each folder says how many files it holds and each file
  has its kind's icon; the chosen file's whole path is at the bottom (a click
  copies it). A search says where each result is (its archive and its
  folder), and has a button to clear it. A folder lists all its files now,
  not the first 3000.

### Fixed
- Guide, **Interior (MLO)**: an interior made with it no longer disappears,
  shell and all, when it's walked into. Its collision said nothing of which
  room is stood in, so the game took whoever was inside to be outside. On
  export each face of the collision now carries its room's number (the room
  its centre is in; with one room, that one), and the collision has what the
  game's interior collisions have besides (64 in a bound's unnamed field, a
  mass of 1).
- RedForge for Blender on Linux: a model imported from XML has its textures
  again. The folder next to the XML was looked for with a Windows path, so
  none was found: every texture came in as a blank image, and the model went
  back out with no texture names and nothing in its texture dictionary.

## [2.5.0] - 2026-11-21

### Added
- RedForge for Blender has a **Guide**: the sidebar's RedForge tab asks what
  you want to make and takes you there in steps, each with a sentence on what
  it is for and the few controls it needs. A step reads where it stands from
  the scene (done, to do, to fix, optional), so a model that was imported or
  made by hand shows its steps as done, any step can be opened at any time,
  and the last one lists what is left to fix with a button to the step that
  fixes it, then exports to a folder or sends to RedForge. With something of
  that kind selected, the Guide's home offers to carry on with it from the
  first step that is left.
- Guide, **Model (YDR)**: from plain meshes to the `.ydr` and its archetype in
  seven steps. The meshes are checked (rotation and scale not applied, no
  faces, no UV map), become one model with a name the game takes, get their
  materials made game shaders (each can be given any of the game's shaders
  from a list to search in, keeping the textures and values the two shaders
  share), their textures chosen per material and put in the model's file or in
  a `.ytd`, their levels of detail made from the High one, a collision from
  the model's own shape or from meshes made for it, and an archetype in a new
  or existing ytyp.
- Guide, **Interior (MLO)**: from plain meshes to every file of an interior in
  seven steps, each saying what the piece is and how it is made. The shell
  (one static model, with no collision in it), the collision (an object of its
  own, a `.ybn`), the interior made on the collision, which takes its name,
  the rooms (a box around the selected objects), the portals (from a plane
  placed in the opening, or four selected vertices), and the entities, each
  put in the room its centre is in. Export and Send write every model, the
  collision, the textures and the ytyps.
- Guide, **Collision (YBN)**: a collision of its own in five steps. Meshes
  become one collision named after its file, simple shapes (box, sphere,
  capsule, cylinder) are added at the 3D cursor, a material goes on the whole
  of it, on the selected meshes, or next to another one to give to some faces.
- The Guide's **Flags** step gives each part of a collision one of the seven
  kinds the game's own interior collisions have (46 files, 179 parts looked
  at: no other combination of flags is in them), each explained under its
  button with how many of the 179 have it: solid for everything, movement
  only, bullets only (the game pairs a simple mesh to walk on with a detailed
  one to shoot at), cover only, camera only, stair slope, and movement only
  that horses avoid. Every part is listed with its kind, and Flag by Flag
  shows the single flags of a part under plain names, in what it is and what
  is checked against it.
- The Guide's Portals step says what **From and To** are, as the game's
  interiors have them (25 looked at, 315 portals): From is the room the
  opening is in, To what is on its other side, limbo for the outside; limbo is
  always To, never From; the portal's arrow points from From to To. A new
  portal is turned to face To, and its rooms swapped when limbo was chosen as
  From; one that is wrong is marked in the list, with Set It Right.
- An interior made with the Guide has what the game's own have where the add-
  on's defaults differed: the shell in limbo, flags 32 on limbo and on every
  room, flags 1572864 on its entities, limbo's box around the whole collision
  and every room, and a room's lighting set to a timecycle modifier that is in
  RDR2. The last step tells an interior made before from these, and gives it
  the game's values with one button.
- A model's textures that are not in its own file go out as a **texture
  dictionary**: Export and Send write `<name>.ytd.xml` with the textures next
  to it, which RedForge makes a `.ytd` of, and the model's archetype names it.
  Before, choosing textures outside the model's file left them nowhere, and
  the model came out white.
- **Expert Tools**, in the Guide and in the add-on's preferences, brings back
  the panels by kind of file (Files, View, Models, Collisions, Fragments,
  Animations, Map, Archetypes & Interiors, Tools) under the Guide.

### Changed
- The sidebar's RedForge tab shows the link with RedForge, closed, and the
  Guide. The panels by kind of file are hidden until Expert Tools is ticked.
- A model's textures are written as `.dds`, the only thing RedForge reads them
  from: a picture that is not a DDS (a `.png`, a `.jpg`) is made one when the
  model is exported or sent, uncompressed, with its smaller levels when its
  sizes are powers of two; a `.dds` is copied as it is. Before, the file was
  copied whatever it was and RedForge found no texture.
- A new room's lighting is `val_genstore_int` instead of `int_gasstation`, GTA
  V's, which is not among RDR2's timecycle modifiers.
- While the Guide is on an interior, selecting one of its models no longer
  selects that model's own archetype in the ytyp list in place of the
  interior.

### Fixed
- Auto Convert never converted a material: it asked for GTA V's shaders
  (`default.sps`) and texture names (`DiffuseSampler`). It picks among
  `default`, `normal`, `spec` and `normal_spec`, and carries the colour,
  normal and specular pictures over to `diffusetex`, `bumptex` and
  `speculartex`.
- On Blender 5.3 (Python 3.14) changing a preference of the add-on raised an
  error and nothing was saved, and setting the flags of a room, portal,
  entity, archetype or collision by their total left the single flags as they
  were. The same error is gone from the fragments' panels and from copying an
  extension.
- A mesh with an empty material slot raised an error wherever a model's
  materials are listed, exporting it included. The slot is skipped, and the
  Guide removes it.
- Exporting with warnings from a Blender with no window raised an error after
  the files were written.

## [2.4.1] - 2026-11-20

### Added
- Exporting a project to a RedM resource draws a **reflection probe** for each
  of its interiors that has none in any room: what its metals and glass
  reflect, which the game lights again as the hour changes. The interior is
  drawn from the middle of it, at the height of the eyes, in the six
  directions of a cube, with its models' own textures: the colour of what is
  seen and how open to the light it is, which way it faces and where the
  windows are, and how far it is, in the four sizes the game picks from
  (`<name>_lo`, `<name>`, `<name>_hi`, `<name>_ul`.ytd, named as the game
  looks for them from the probe and the interior's name). The ytyp that goes
  out has the probe in the interior's room; the project's own file stays as
  it is. `rf probe-bake` does the same from the command line.
- Exporting a project to a RedM resource bakes an **ambient mask volume** for
  each of its interiors (those its ytyps have and its ymaps place), into an
  `amv_zone_<n>.ymt` and `.ytd` in the resource's stream folder: nothing to
  do by hand, and they follow the interior when it changes. The zone's number
  is the project's **Ambient zone** (Project pane, RedM resource): 183 unless
  changed. The game's own zones are 0 to 182 and it loads the ones after them
  only with none missing, so a second resource on the same server takes 184.
  A project with an `amv_zone` file of its own is left alone. The export also says what else an
  interior's lighting lacks next to the game's own (below).
- `rf amv-bake` bakes an **ambient mask volume** for an interior that has
  none. Without one the game lights an interior as if it stood in the open,
  and its metals (lamps, pitchers, window frames) come out black by day. From
  the interior's ytyp, the ymap that places it and the ydr models next to
  them, it casts rays from every cell of a box around the interior and writes
  how much of the sky each cell sees in six directions, as the game's own
  volumes have it: an `amv_zone_<n>.ymt` and `.ytd` to put in the resource's
  stream folder, numbered after the game's own zones (183 unless `--zone`
  says otherwise) so that none of those is replaced. Glass and decals let the light through; the models drawn
  only into shadows or reflections are left out. The cells of the box that
  aren't in the interior (over its roof, under its floor, beyond its walls)
  take what the cells indoors next to them have, so that the sky they see
  doesn't light the ceiling and the walls in bands; and a part of the light
  comes back off the walls from every side, as in the game's own volumes, so
  that nothing indoors is quite black.
  It also says what else the interior's lighting lacks next to the game's
  own interiors: rooms with no time cycle, rooms with no reflection probe,
  and entities with neither of the flags the game's interior entities have.

## [2.4.0] - 2026-11-20

### Added
- The animation editor keys the way Blender does. Every number of a bone
  (its location's X, Y, Z, its rotation's W, X, Y, Z or Euler angles, counted
  from the rest pose) has an F-curve of keyframes with Bézier handles:
  Constant, Linear or Bézier to the next key, and Free, Aligned, Vector,
  Automatic or Auto Clamped handles, worked out as Blender works them out.
  Below the view, a **Dope Sheet** (a row a bone, opened into its channels,
  under a Summary) and a **Graph Editor** (the curves, with the selected
  keys' handles to drag): click and Shift+click select, a drag from a key
  moves the selected keys and one from nothing selects in a box, G grabs,
  Shift+D duplicates, X deletes, A and Alt+A select all and none, T sets the
  interpolation and V the handles, the ruler scrubs, the wheel zooms, the
  middle button pans and Home shows everything. On the right, the bone's
  **Item** panel: Location and Rotation fields, green when animated, yellow
  on a key and orange when changed and not keyed, with the keyframe menu on
  a right click, the rotation mode, and the **Active Keyframe**'s
  interpolation, frame, value and handles. **Auto Key** (the record button)
  keys every change; off, I keys the bone and a change not keyed goes when
  the frame changes. Alt+I deletes the bone's keys at the frame, Alt+G and
  Alt+R put it back at rest, the arrows step frames and jump between keys.
  In the view, **G** moves the selected bone (with Reach, its limb to where
  it's pulled) and **R** turns it, following the mouse until a click or Enter
  keeps it and a right click or Esc puts it back; X, Y and Z keep to an axis
  of the model, pressed again to the bone's own. There's no scale: the game
  takes none from a clip.
  Animations saved before open as they were, their keys turned into curves.
- Animations in a project: **Add to project** in the animation editor (or
  Add files…, or dropping the `.rfanim.json` on the window) lists the
  animation under Animations in the Project pane, where a double click opens
  it. **Export RedM resource** then bakes each one into the resource's `stream`
  folder as the ycd the game plays, named after its dictionary; an animation
  that can't be baked stops the export, saying why, and one open with
  changes not saved is baked as last saved, the export saying so. An
  animation saved into a folder of the project joins it by itself.
- **File > New animation**: the animation editor, the first of an animation
  creator. A ped stands with its joints showing; click one (or pick the bone
  from the list), turn it with the gizmo, and that's a key at the frame
  shown. Go to another frame, turn it again: RedForge works out what is
  between the keys (smoothly, evenly or held, for each key). The timeline
  shows the keys, Space plays, K keys the bone as it is, and Undo takes back
  a turn. With **Reach** (R) the gizmo moves the bone instead and the two
  above it follow: pull a hand and its arm bends to get there, a foot and
  its leg, the hand or foot staying turned as it was unless **Keep its turn**
  is off (T turns again). **Save** keeps the keys (`.rfanim.json`, opened
  again with **File > Open animation…**) and **Export ycd** writes the
  dictionary the game plays, for a resource's `stream` folder. Only the bones
  with keys are animated: in game the rest of the ped stays as it was.
  **Base pose** stands the ped in a moment of one of the game's clips
  (search the clip dictionaries by name, choose the clip and the time), to
  see the animation as it will look over what the ped is doing; **Key this
  pose** makes it part of the animation, a key for every bone the clip
  moves, for an animation of the whole body.
- `rf anim-bake` makes the ycd the game plays from an animation written as
  keys: for each bone, rotations and positions at frames (JSON), with the
  values between them worked out (smooth, linear or held). Only the bones
  with keys are animated, the rest of the ped staying as it is: a gesture
  takes a few lines. The first piece of the animation creator; the files it
  makes play in RedM.
- `rf skeleton` lists a ped's bones from the game's files (`rf skeleton
  player`, `male`, `female`, or a yft): each one's tag, parent and rest pose,
  in the units and axes an animation's keys are written in; `--json` for
  tools.

### Fixed
- The animation viewer showed a ped playing one of the game's clips from
  behind: the clip's root is given from the ped's own place in it, which is
  turned half way round, and that wasn't applied.


## [2.3.6] - 2026-11-16

### Added
- The version installed is shown at the right end of the status bar.
- Objects can be placed in an interior placed in one of the edited ymaps:
  the new object goes in the interior's archetype, in the room it's placed
  in.
- Trees and bushes (what the game places in prop batches) are added as
  instances of their ymap's batch, made if there's none.
- A new interior placed on the map gets what the game's interior ymaps
  have: their flags and its archetype's exit portals. A ytyp from Sollumz
  RDR added to a project gets what the game's interiors have and Sollumz
  has no fields for.
- RedForge for Blender makes breakable props, doors and gates: **As**, next
  to Create Archetype, gives the archetype what the game's own have (a
  breakable prop, a swinging door, a sliding one), and a game fragment
  comes back from Blender as the game made it.

### Changed
- The Blender add-on is now **RedForge for Blender**, one add-on in place of
  RedForge Bridge and Sollumz RDR (disable those): install
  `blender/redforge_blender.zip` with Preferences > Get Extensions > Install
  from Disk, in Blender 5.3 or newer. A fork of Sollumz RDR for Red Dead
  Redemption 2 only, with one RedForge tab: the link with RedForge, files and
  view on top, the tools by kind of file under them.

### Fixed
- The game crashed loading a ymap that was saved empty and given objects
  later (a new ymap, saved, then filled): it was written without the enums of
  its entities. Saving such a ymap again puts them back.
- Blender 5.3 crashed drawing a building brought in with Edit in Blender (a
  tint attribute per material: the materials with the same palette share one
  now).
- A model's collision material came back from Blender as DEFAULT (and showed
  pink there): RedForge writes it as its hash, which the add-on now reads.
- Fragments came back from Blender with GTA V's collision materials.
- A collision material written to XML as its hash number was another
  material when read back.

## [2.3.5] - 2026-11-04

### Added
- Game Files' right click exports a file, or a folder's files: **Export as
  XML** (textures as DDS files next to it), **Extract** (as a RedM resource
  streams it) or **Extract uncompressed**, as in RedForge 1.x.
- **Edit > Export selection** writes the selected objects' models as XML,
  with the textures they use, as in 1.x.
- A **Blender** button in the map's toolbar, its dot lit while a Blender is
  connected; Ctrl+B and Hierarchy's right click send the selection to Blender
  too.

### Fixed
- The gizmo works right up close to an object: within half a metre of it,
  it couldn't be grabbed.
- With the selection's position out of view (a big model seen from close
  by), the Move gizmo is where the object was clicked.
- Edit in Blender works with Blender 5.2 (update the RedForge Bridge
  add-on in Blender): Sollumz RDR stopped halfway through importing tinted
  models, most props, and models with textures named like hexadecimal
  numbers (`d_93_c`); the add-on works around both. A model Sollumz can't
  import leaves nothing half made, and the other objects still come in.

## [2.3.0] - 2026-11-04

### Added
- Projects open from the file manager: double-click an `.rfproj` (the
  packages and the Windows installer make RedForge open them), or drop it on
  RedForge's window. A RedForge already running opens it, and asks before
  closing the project open, with **Save and open** when files have unsaved
  changes.
- `.rfproj` files have an icon of their own in the file manager: a page with
  "PROJ" and RedForge's anvil.
- Game files dropped on the window, or chosen with **Add files…**, join the
  project: ydr, ytd, ybn, ymap, ytyp… and their XML from Sollumz,
  converted to the game's file next to the XML (as in RedForge 1.x), and
  folders. Files from another folder are copied into the project's, so the
  project keeps them (Project pane, More).
- Autosave: every two minutes, the files with unsaved changes are written
  aside; if RedForge closes before they're saved (a crash, a power cut),
  opening the project asks to restore them.
- Saving keeps the file it replaces as `<name>.bak`, and writes the new one
  whole or not at all: a crash while saving no longer leaves half a file.
- The RedM export takes out of the resource's `stream` the files an earlier
  export wrote that have left the project (and their ytyps' requests in
  `fxmanifest.lua`), so they don't load in game any more; other files there
  stay. It makes the project's `_manifest.ymf` again first.
- Files of the project that aren't on disk any more show with a warning,
  and a right click locates them; the export says which it left out.
- A File menu with the project's commands: New project, Open project
  (Ctrl+O), Open recent, Save all, Export RedM resource (Ctrl+E), Close
  project; and Quit with Ctrl+Q.
- RedForge remembers the window's size, the panes' layout, the world map
  (camera, hour, weather, speed, statistics, scripted maps) and the tools
  (selection mode, snaps, axes). The world map opens again where it was if
  it was open when quitting; with another project open, it looks at the
  project's ymaps.
- The welcome page has **Continue where you left off** (with the project
  and the nearest town), and the projects: New, Open and the recent ones.
- **Drop to ground** (End, or Edit > Drop to ground): the selection goes
  straight down, or up, onto the terrain, building or interior floor under
  its middle, as in RedForge 1.x.
- **Ctrl+Shift+D** copies the selection as far again as the last drag, for
  rows of fences and posts.
- Gizmo drags show how far they went by the mouse (metres, degrees or
  scale), and go ten times slower while Alt is held. With a move snap, the
  object lands on the world's grid along the axes it's dragged on.
- The arrows move the selection a step of the move snap, or 10 cm (Page Up
  and Down: up and down; Shift: ten steps).
- **Go to** takes coordinates (`x, y, z` or `vector3(...)`), and copies the
  camera's position as `vector3(...)`.
- Properties: **Place more** next to the archetype (the Place tool with
  it), and Copy, Paste, Reset rotation and Reset scale for the placement;
  Copy also puts the position on the clipboard as `vector3(...)`.
- Hierarchy: the object selected on the map is scrolled to, with its group
  opened; Shift selects a range; a right click looks at, hides, duplicates
  or deletes.
- New ymap: Enter makes it, and with no name it's named after the project
  (`<project>_01`).
- Cut (Ctrl+X); T for the Scale tool and P for Place.
- Messages over the bottom of the window, errors in red, wherever the focus
  is: saving and exporting say what they did, copying, pasting, duplicating
  and deleting say how many objects.
- The window's title shows the project, with a dot while files have
  unsaved changes.
- Help > Keyboard shortcuts (F1), and About RedForge with the version.
- View > Reset layout.
- The game folder is found by itself when Steam, the Rockstar Games Launcher,
  the Epic Games Launcher or Heroic on Linux installed the game.

### Changed
- The game folder's dialog, redone in the new look: centred, with the
  installs found, and **Cancel** when it's opened from File > Game folder….
- Over the map, only the camera's position shows; the statistics are in the
  gear menu (**Statistics**).
- A world map with nothing moving or loading draws a few frames a second
  instead of all the time, so the GPU and its fans rest.
- Game Files' search runs aside (typing no longer stutters over half a
  million paths), finds the files with all the words typed (`coffin ydr`),
  and shows the archive each one is in.
- Opening another map no longer loads the sky's and the water's textures
  again.
- The Project pane's list of files takes the pane's height (it had room for
  two or three), and the Hierarchy under it starts a little shorter.
- A notch of the wheel changes the speed by about 30% (it took 30 notches
  to go from 500 to 10 m/s), and the speed shows for a moment.

### Fixed
- Quitting with unsaved changes (File > Quit, the window's close button,
  Alt+F4) asks first, listing the files, with **Save and quit**; so does
  changing the game folder. The project open goes on in the new game folder,
  and choosing the same folder again doesn't load the game again.
- **Export when saving** works as soon as a project opens; it used to wait
  until the RedM resource section had been opened once.
- **New…** with a project open makes a new, empty project in place of it,
  asking about unsaved changes first; it used to copy the open project, its
  RedM resource included.
- The ymap new things go in ("Place in") is kept in the project and chosen
  again when it opens; a project with one ymap has it chosen. Placing or
  pasting without one says where to choose it.
- Game Files' **Copy path** copies the whole path, not only the file's name.
- Typing a value in Properties is one undo step when it's done (Enter, or a
  click elsewhere); it used to be one per key, moving the object at each.
  Hash and 64-bit fields (the entity's `id`) can be typed in, and whole
  numbers stay in their range (dragging below 0 gave 255).
- Dragging copies (Shift) is one undo step, **Copy and move**; when the
  copies can't be made the originals don't move. Esc during a drag puts
  everything back.
- Q and E turn what's placed at the same speed at any frame rate (45° a
  second, 180° with Shift), or by the angle snap's step a press.
- Opening the world map or a file that's open already brings its tab to the
  front, instead of opening it again (two world maps streamed twice).
- The towns on the welcome page open the map there.
- Ctrl+C and Ctrl+V copy and paste objects; they only worked from the Edit
  menu. Undo, redo, duplicate, delete and Home work wherever the focus is,
  not only with the mouse over the map (but while typing in a field).
- Esc clears selected helpers too, and an archetype error in Properties goes
  when the selection changes.
- **Remove from project** asks first when the file has unsaved changes.
- Props no longer show a plain shell over themselves (white, or another flat
  colour): the models a drawable has only for shadows (`cpv_only` shells,
  whose render mask leaves out the main view) are left out of the view, as
  in RedForge 1.x.
- Props show their HD textures: textures come from the model's texture
  dictionaries first, the HD ones (`+hi`, `+hifr`, `+hidr`) before the
  smaller copies inside the model, as in 1.x.
- Decals on walls and floors no longer flicker as the camera moves:
  positions are worked out relative to the camera, as in 1.x (far from the
  world's origin they lost a tenth of a millimetre), and the map draws its
  objects in the same order every frame.
- The window opens at least 800×500; one the compositor remembered tiny gets
  a usable size.
- The weather can be chosen again: its list closed the hour's menu instead
  of opening. It's a submenu now.
- Properties' flags stay open while ticking them; each tick closed the list.
- View's Project, Hierarchy and Game Files bring the pane to the front; one
  that was closed goes back beside the others, instead of in a new column
  every time.

## [2.1.0] - 2026-11-03

### Added
- A new look, **Islands**: the panels as rounded islands over a darker
  background, neutral greys with an orange accent, the Fira Sans font built
  in, and icons throughout.
- A welcome page with an **Open the world map** button and the towns to start
  at.
- A short tour of the panels the first time RedForge opens (**Help > Tour of
  the panels** shows it again).
- Linux packages for every distro: a `.deb` (Debian, Ubuntu), an AppImage and
  a Flatpak, built to run on glibc 2.31 and newer. The AUR packages
  (`redforge-bin`, `redforge-git`) are ready for when the AUR takes new
  accounts again.
- A code of conduct and issue forms for bugs, file format problems and
  feature requests.

### Changed
- The map's toolbar is compact groups of icons, their names on hover; the hour
  and the weather are one button, the speed, exposure and scripted maps a
  settings menu.
- Project and Hierarchy list their files and objects with icons, the selected
  one marked in the accent, under headers that say how many.
- The menus are in the usual order: File, Edit, View, Help.
- The README, rewritten: installing, getting started, the controls, the
  selection modes.

### Fixed
- Arrows in some labels showed as boxes.

## [2.0.0] - 2026-11-03

RedForge rewritten from scratch in Rust: one app for **Windows and Linux**,
compatible with 1.x projects, settings and the Blender add-on.

### Added
- **Linux**, native (Vulkan), with an Arch package; on Windows, an MSI
  installer.
- **Graphics closer to the game**: rivers and lakes with flow, foam and depth,
  the sun, moon and stars in the sky, glows only at their hours, fire, glass,
  translucent leaves and grass, peds' skin.
- **Instanced trees, bushes, rocks and grass** shown, and selectable and
  editable like entities.
- **Selection modes** in the toolbar: Light, Physics, Navmesh, Skeleton,
  Occlusion, Interior Instance, Time Cycle Modifier, Ambient Mask Volume,
  Scenario, each with its helpers to hover, select and inspect.
- **Placing**: the object's model shows under the mouse where it will go.
- **Project pane** grouped by file type, with search; a ymap picked there opens
  in the Hierarchy; the last project reopens at start.
- `rf`, a command-line tool: extract the archives, check them, and convert game
  files to and from XML.

### Kept from 1.x
- Every file format read, written and converted to XML exactly as 1.x does
  (Sollumz XML).
- World streaming, entities and interiors editing with undo, the Objects pane
  with thumbnails, `.rfproj` projects, the RedM resource export, the Blender
  bridge, the model, texture, animation and hex viewers.
- Shape outlines on hover and selection, the hovered name under the mouse, the
  loading screen.

### Known issues
- Helpers (occluders, rooms, collisions…) can be seen and selected but not
  moved or edited yet.
- Tree impostors past the last LOD are missing.
- The Windows installer still has to be tried on Windows.

[Unreleased]: https://github.com/Simomagy/RedForge/compare/v2.12.3...HEAD
[2.12.3]: https://github.com/Simomagy/RedForge/compare/v2.12.2...v2.12.3
[2.12.2]: https://github.com/Simomagy/RedForge/compare/v2.12.1...v2.12.2
[2.12.1]: https://github.com/Simomagy/RedForge/compare/v2.12.0...v2.12.1
[2.12.0]: https://github.com/Simomagy/RedForge/compare/v2.11.3...v2.12.0
[2.11.3]: https://github.com/Simomagy/RedForge/compare/v2.11.2...v2.11.3
[2.11.2]: https://github.com/Simomagy/RedForge/compare/v2.11.1...v2.11.2
[2.11.1]: https://github.com/Simomagy/RedForge/compare/v2.11.0...v2.11.1
[2.11.0]: https://github.com/Simomagy/RedForge/compare/v2.10.4...v2.11.0
[2.10.4]: https://github.com/Simomagy/RedForge/compare/v2.10.3...v2.10.4
[2.10.3]: https://github.com/Simomagy/RedForge/compare/v2.10.0...v2.10.3
[2.10.0]: https://github.com/Simomagy/RedForge/compare/v2.9.3...v2.10.0
[2.9.3]: https://github.com/Simomagy/RedForge/compare/v2.9.2...v2.9.3
[2.9.2]: https://github.com/Simomagy/RedForge/compare/v2.9.1...v2.9.2
[2.9.1]: https://github.com/Simomagy/RedForge/compare/v2.9.0...v2.9.1
[2.9.0]: https://github.com/Simomagy/RedForge/compare/v2.8.0...v2.9.0
[2.8.0]: https://github.com/Simomagy/RedForge/compare/v2.7.0...v2.8.0
[2.7.0]: https://github.com/Simomagy/RedForge/compare/v2.6.1...v2.7.0
[2.6.1]: https://github.com/Simomagy/RedForge/compare/v2.6.0...v2.6.1
[2.6.0]: https://github.com/Simomagy/RedForge/compare/v2.5.1...v2.6.0
[2.5.1]: https://github.com/Simomagy/RedForge/compare/v2.5.0...v2.5.1
[2.5.0]: https://github.com/Simomagy/RedForge/compare/v2.4.1...v2.5.0
[2.4.1]: https://github.com/Simomagy/RedForge/compare/v2.4.0...v2.4.1
[2.4.0]: https://github.com/Simomagy/RedForge/compare/v2.3.6...v2.4.0
[2.3.6]: https://github.com/Simomagy/RedForge/compare/v2.3.5...v2.3.6
[2.3.5]: https://github.com/Simomagy/RedForge/compare/v2.3.0...v2.3.5
[2.3.0]: https://github.com/Simomagy/RedForge/compare/v2.1.0...v2.3.0
[2.1.0]: https://github.com/Simomagy/RedForge/compare/v2.0.0...v2.1.0
[2.0.0]: https://github.com/Simomagy/RedForge/releases/tag/v2.0.0

# RedForge for AI agents

This page is for an AI agent (a coding assistant with a shell) that helps
someone mod Red Dead Redemption 2 for RedM with RedForge: finding the game's
files, making new ones, and handing the user something that works in game. It
says what RedForge does, which of its files an agent can write by hand, the
commands that turn them into game files, and the rules the game enforces that
aren't written anywhere else.

Everything here was checked against RedForge 2.9 and the game's files. When
it says "verified in game", it was tried in RedM (game build 1491).

## Ground rules

- **The game's files are read-only.** RedForge reads RDR2's archives and
  never writes them. A mod is a **RedM resource**: a folder with an
  `fxmanifest.lua` and a `stream` folder of game files that replace or add to
  the game's by name. Never write into the game folder.
- **Work in the user's project or in a folder of your own.** Don't overwrite
  a file the user made without asking. RedForge keeps a `.bak` when it saves,
  but `rf` doesn't.
- **Show the user what changed, and say what you couldn't check.** The real
  test is the game, which only the user can run. When you hand over a
  resource, say what to look at in game and where.
- **Prefer the user's RedForge for anything visual.** Placing objects,
  painting navmesh, drawing on the pause map and posing animations are much
  easier in the app. Agents shine at the repetitive and the precise: many
  entities from a list, exact coordinates, batch conversions, checks.

## Setting up

- **`rf`** is RedForge's command-line tool, installed with it: `rf.exe` next
  to `redforge.exe` on Windows, `/usr/bin/rf` on Linux (`/app/bin/rf` in the
  Flatpak). From a clone, `cargo build --release -p rf-cli` makes
  `target/release/rf`. `rf --help` lists the commands, and `rf <command>
  --help` explains one.
- **The game folder** is the one with `RDR2.exe`. Every command that reads
  the game needs it: set `REDFORGE_GAME_DIR`, or pass `--game <folder>`. Ask
  the user where it is if you don't know; RedForge's own settings have it too.
- **Names**: the archives store hashes, and RedForge names them with its
  strings dictionary (`data/rdr2/strings.txt`, found by itself; `--strings`
  points elsewhere). A name nobody knows shows as a hash like `0x8471928B` or
  `awOyxCA_0x8471928B`. `rf hash <name>` gives a name's hash (joaat,
  lowercase).
- Commands print a few `INFO` lines and one `WARN` about
  `fallen_foliage_coverage_txds.rpf`: that archive uses a key RedForge
  doesn't know, and it's harmless.

## What's what

### The world

- **Metres, z up.** x goes east and y goes north. The map spans about x
  −7168 to 5120 and y −5632 to 4096. Valentine's main street is about
  (−280, 790, 115). The app's **Go to…** and its status bar give places.
- **Archive paths** start from the game folder, with `/`:
  `levels_3.rpf/levels/rdr3/interiors/van_farmhouse01_int.rpf/van_03_monster.ydr`.
  Updates and DLC packs hold newer copies of some files (`update_4.rpf/...`,
  `x64/dlcpacks/patchpackNNN/...`): when `rf ls` lists several, the latest
  update's is the one the game uses.

### File kinds

| File | What | As XML |
|---|---|---|
| `.ymap` | A map: placed entities, LOD lights, occluders, time cycle boxes, instanced grass and props | `name.ymap.rsc.xml` |
| `.ytyp` | Archetypes: what an entity is (its model, texture dictionary, physics, LOD distance), and interiors (MLOs: rooms, portals, entity sets) | `name.ytyp.rsc.xml` |
| `.ydr` / `.ydd` / `.yft` | A model / a dictionary of models / a fragment (breakable, skinned: peds, vehicles) | `name.ydr.xml` and a folder of DDS textures |
| `.ytd` | Textures | `name.ytd.xml` and a folder of DDS files |
| `.ybn` | Collision (bounds) | `name.ybn.xml` |
| `.ycd` | Animations (a clip dictionary) | `name.ycd.xml` |
| `.ynv` | A navmesh cell (150 m square) | `name.ynv.xml` |
| `.ymt` | Data: PSO or RBF meta (scenario points, ambient mask volumes, many settings) | `name.ymt.pso.xml` or `.rbf.xml` |
| `.yld`, `.yed`, `.yfd`, `.ypmd`, `.yldb`, `.yad`, `.yvr`, `.ywr`, effect databases, `slodindexlist.dat`, `imposterextents.dat` | Cloth, expressions, frame filters, pose matchers, text, anim dictionaries, vehicle and waypoint records... | likewise |

The XML is **Sollumz's**, so files go back and forth with Blender's Sollumz
and with RedForge 1.x, whose conversions RedForge's were checked against.
Turning a file into XML and back is the check to use on what you write (see
[Checking your work](#checking-your-work)).

### Projects and resources

- A **project** (`.rfproj`, JSON) lists the user's files:

  ```json
  {
    "game": "RDR2",
    "folders": ["maps"],
    "files": ["../other/thing.ymap"],
    "excluded": ["maps/old.ymap"],
    "export": { "author": "...", "resource": "my_map", "folder": "C:/redm/resources" },
    "pauseMap": { "app": "rdr-map-editor", "version": 3, "objects": [] }
  }
  ```

  Paths are relative to the `.rfproj`. A folder brings in every game file in
  it and its subfolders. Files of the project replace the game's of the same
  name, in the app and in the export. Leave `export` and `pauseMap` to the
  app unless you mean to change them. Don't edit a `.rfproj` while RedForge
  has it open: it writes the file back when it saves.
- A **RedM resource**, as RedForge exports it:

  ```
  my_map/
    fxmanifest.lua
    stream/      the game files
  ```

  ```lua
  fx_version 'cerulean'
  game 'rdr3'
  rdr3_warning 'I acknowledge that this is a prerelease build of RedM, and I am aware my resources *will* become incompatible once RedM ships.'

  this_is_a_map 'yes'

  files {
      'stream/my_props.ytyp',
  }
  data_file 'DLC_ITYP_REQUEST' 'stream/my_props.ytyp'
  ```

  Custom archetypes only load with `this_is_a_map` and a `DLC_ITYP_REQUEST`
  for each ytyp. The user enables the resource with `ensure my_map` in
  `server.cfg`. The app's export (Project pane, **RedM resource**) writes all
  of this, and also bakes what interiors need (see below). Prefer it to
  writing a manifest by hand.

## Recipes

### Find and read the game's files

```sh
rf ls val_03                    # every path containing "val_03"
rf ls -l val_03_default_jail    # with sizes, compression and encryption
rf extract --loose -o out <path>          # as RedM would stream it
rf extract --loose --filter val_03_ -o out
rf xml out/val_03_default_jail.ymap       # -> out/val_03_default_jail.ymap.rsc.xml
```

**Use `--loose` before `rf xml`.** `rf xml` reads files as they are on disk
(with their RSC8 header). A plain `rf extract` writes the decompressed data
without it, and `rf xml` then says "no XML conversion for this file".
`--tree` keeps the archives' folders under `-o`.

### Edit a game file through XML

1. Extract it with `--loose` and convert it: `rf xml file.ymap`.
2. Edit the XML.
3. Convert it back: `rf from-xml file.ymap.rsc.xml -o stream/`. The file is
   named after the XML, without `.rsc.xml`.
4. Check it: convert the new file to XML again and compare it with what you
   wrote. Fields that didn't survive are the ones the format doesn't have.

A ymap's entity looks like this (from `val_03_default_jail.ymap`):

```xml
<Item type="CEntityDef">
 <archetypeName>val_03_default_jail</archetypeName>
 <flags value="1572864" />
 <id value="0x4E7E86906A60A705" />
 <position x="-279.7559" y="804.91473" z="114.95477" />
 <rotation x="0" y="0" z="0" w="1" />
 <scaleXY value="1" />
 <scaleZ value="1" />
 <parentIndex value="-1" />
 <lodDist value="20" />
 <childLodDist value="0" />
 <lodLevel>LODTYPES_DEPTH_ORPHANHD</lodLevel>
 <numChildren value="0" />
 <priorityLevel>PRI_REQUIRED</priorityLevel>
 <extensions />
 <powerGridId value="0" />
 <tintValue value="0" />
 <blendAgeLayer value="255" />
 <blendAgeDirt value="255" />
</Item>
```

Things to get right in a ymap you write:

- **`rotation` is the inverse of the entity's orientation**: world = R(q)ᵀ ·
  local + position. For a heading of θ about z, write the quaternion of −θ.
- **`flags` 1572864** (0x180000: casts static and dynamic shadows) is what
  the game's props have. RedForge gives it to what it puts in an interior,
  and Properties offers to add it to an interior's entities that lack it.
- **`id`** (the guid) must be unique: make a random 64-bit one for each new
  entity.
- **`lodDist`** is how far it draws (metres). A standalone prop is
  `LODTYPES_DEPTH_ORPHANHD`, `parentIndex` −1, `numChildren` 0.
- **The extents** (`entitiesExtentsMin/Max`, `streamingExtentsMin/Max`)
  must hold the entities (streaming: grown by their `lodDist`). `rf from-xml`
  writes what the XML says; the app recomputes them when it saves. If unsure,
  have the user open the file in RedForge (drop it on the window, or add it to
  the project) and save.
- **`archetypeName`** must exist: the game's (find it with `rf ls` or the
  app's Objects pane) or the project's own ytyp. A map building's archetype
  isn't usable elsewhere: see the rules below.

### Place many props from a list

This is a good job for an agent. Build the ymap's XML from the user's list:
archetype, position, heading. Use a game ymap's XML as the template for the
rest of the file, then `rf from-xml` it into the project's folder. Tell the
user to open the project: the entities show on the world map, where they can
check and fix them (Properties edits every field; End drops a selection onto
the ground). The app's own way is the Objects pane and the Place tool (P).

### Models, textures, collisions

- **Blender** is where models are made. The **RedForge for Blender** add-on
  (`blender/redforge_blender.zip`, in Blender 5.3+) is a fork of Sollumz for
  RDR2. It has a step-by-step Guide for a model (YDR) and an interior (MLO).
  The app's **Blender** button (Ctrl+B) sends the selection there and takes
  it back.
- **A model's XML** comes with a folder of its textures as DDS. Edit the
  textures (keep their format: BC1 for opaque, BC3 for cut-outs and alpha),
  then `rf from-xml name.ydr.xml` puts them back in. For textures alone, a
  `.ytd.xml` does the same.
- **A collision** is a `.ybn`. `rf from-xml` doesn't recompute a composite's
  own box and sphere, so set them. A geometry's vertices in the XML are
  relative to the midpoint of its BoxMin/BoxMax.

### Interiors (MLOs)

An interior is a ytyp with a `CMloArchetypeDef` (rooms, portals, entity
sets), placed by a ymap with a `CMloInstanceDef`. The game's rules, all
verified:

- **The shell and its collision are separate.** The shell is a plain static
  ydr with no collision in it. The collision is its own composite (a `.ybn`),
  and the MLO archetype is made on the collision: it's the archetype's asset,
  named like the interior.
- **Every collision material carries its room's number** (`RoomID`, the
  room's index in the list, limbo 0), or the interior stops drawing when
  walked into. Collision just outside a portal to limbo is room 0.
- **An opening in rock** gets a plain rectangular portal around its outline,
  a little into the rock. Pieces that cross the portal or are seen from
  outside go in limbo.
- **Lamps dark by day**: a prop's lights have the hours they're on
  (`timeFlags` of its archetype's `CLightAttrDef`s, a bit an hour), and
  torches, candles and many lamps are on by night only. To keep one on in a
  crypt or a cave, give the entity its own hours: Properties, **Lights on**
  (the entity selected, or one of its lights in the Light mode). It writes
  what the game's interiors have: a copy of the archetype's
  `CExtensionDefLightEffect` in the entity's `extensions`, each light with
  `overrideHash` set to the `lightId` of the light it replaces, a `lightId`
  of its own, and no name. A copy with `overrideHash` 0 is a second light,
  and one on a bone (`boneTag`) then stays dark in the game.
- **Light**: an interior without an ambient mask volume (AMV) is lit as if
  outdoors, and its metals are black by day. One without a reflection probe
  reflects nothing of its own. The app's export bakes both for every interior
  of the project that has none: one volume, and a probe for each room (a
  single probe would show every room what one of them has around it). By hand:

  ```sh
  rf amv-bake my_int.ytyp --ymap my_int_placement.ymap -o stream/   # amv_zone_183.ymt + .ytd
  rf probe-bake my_int.ytyp --ymap my_int_placement.ymap -o stream/ # four ytd a room, and the ytyp with the probes
  ```

  The ydr models next to the ytyp and the ymap are found by themselves, and
  for the probes the textures of the ytd files there that the models have
  only the names of; others go after the ytyp. AMV zones: the game's own are
  0 to 182, and a streamed `amv_zone_N` replaces the whole zone N. The game
  loads them up to the first number missing: 183 (the default), then 184 for
  a second resource on the same server... With one missing, every interior
  after it is lit as outdoors by day, whatever its time cycle. `rf amv-zones
  <resources folder>` lists the numbers in use and writes
  `000_redforge_amv_zones`, a resource with an empty zone for each of 183 to
  250, which the maps' own replace.
  **Two streamed files of the same name**: RedM uses the one of the resource
  whose name comes last in the alphabet, whatever the order in `server.cfg`
  (seen with these zones, and in its source). So keep that resource's name.
  **Underground** use `rf amv-project <project.rfproj or stream folder> --zone
  N -o stream/`, what the app's export does: it counts the other interiors of
  the project and the game's terrain as in the light's way, which `amv-bake`
  doesn't. A time cycle can't darken a cave: the interiors' only set the
  artificial ambient, and what's seen of the sky comes on top.
  **Fog and dust inside** (New Austin above all): they're volumetric and go
  through walls; no room, portal or interior flag stops them. The room's time
  cycle does, with `fog_start`, the metres from the camera where the fog begins
  (`30.000 5000.000`, or the interior's size if larger). Thinner fog
  (`local_atmosphere_*_density*`) and `no_weather_fx` don't. The app's export
  does it ("Keep the fog out of the interiors"). By hand: copy the room's
  modifier from the game's `timecycle_mods_*.xml` under a new name, set
  `fog_start`, load the XML with `files {}` and `data_file
  'TIMECYCLEMOD_FILE'`, and give the room that name.
  `amv-bake` also reports rooms without a time cycle or probe, and entities
  without flags 0x180000.
- **Trees and rocks' collision**: the game's trees, big rocks and logs are
  prop batch instances (`<cell>__trees_<n>.ymap`, in
  `terrain/instance_placement`) with no collision of their own: their
  archetype's collision is baked, placed, into the cell's
  `<cell>__static_instance_<n>.ybn` (and the detailed mesh weapons hit,
  `CF_MAP_TYPE_WEAPON` alone, into `hi@<cell>__static_instance_<n>.ybn`).
  A deleted one leaves an invisible wall, a placed one has none, whatever
  `PreBakeCollision` says (tested in RedM). The app's export fixes both
  (`rf-editor/src/prebake.rs`): it cuts the deleted ones' polygons out of
  copies of those files and bakes the placed ones into
  `<ymap>_props_col.ybn` and `hi@<ymap>_props_col.ybn`. Archetypes with flag
  `0x20000` (bushes, saplings) are never baked by the game, those with
  `0xC00000` (scree rocks) only sometimes: placed, they're left alone.
- **A game building's dark patch**: a removed or moved game building leaves
  its ambient mask volumes behind, which darken what's there now. Edit the
  game's zone of them (the app's Ambient Mask Volume mode, or the zone's
  `.ymt.pso.xml`): set the items' `enabled` to false, or delete them, and
  stream `amv_zone_N.ymt` with its `.ytd` (tested in RedM). Zone numbers are
  update_4's, which RedM uses: Valentine's saloon is zone 13, Tumbleweed's
  zone 94 (89 in the base game). A moved or resized item still lights as
  its textures were baked; a copy needs a new `uuid` and copies of its two
  textures, `<uuid>_0` and `<uuid>_1`.
- **A prop inside an interior** belongs to the interior, not to a ymap: its
  `CEntityDef` goes in the `CMloArchetypeDef`'s `entities`, in the
  interior's own coordinates, and its index in that list goes in the
  `attachedObjects` of the room it's in. In the app, **Move into interior**
  (Hierarchy's right click menu) does all of it for props already placed,
  and Objects' Place in, set to the interior, for new ones.
- `rf from-xml` doesn't fix what Sollumz leaves out of interiors (MLO asset
  type −1, the portals' four unnamed floats). Adding the ytyp to a RedForge
  project does.

### Move a game building elsewhere

A map building's archetype lives in an area ytyp that the game loads only for
that area's ymaps, so a ymap elsewhere that names it draws nothing. Its
collision isn't in its ydr but in the area's shared static ybn, mixed with
its neighbours'. To use one elsewhere:

- give it its own archetype in its own ytyp, under a new name (the user's
  convention is a `pry_` prefix);
- give it its own ydr with every texture embedded (they come from the area's
  texture dictionaries, HD ones from `+hidr` and `+hi`);
- give it its own static ybn and `hi@` ybn, cut from the area's and placed in
  world space. A static ybn doesn't follow the entity: moving the building
  means making the collision again.

When cutting collision out of an area's ybn, check for primitives collapsed
to a point and for mangled capsules: early tools left both.

### Navmeshes (where peds and horses can walk)

The world map's **Navmesh** mode selects polygons:

- **Block** keeps everyone out of them (it cuts their edges and links);
- **Make from collisions** makes the navmesh of a box again from the
  collision there, custom interiors included. Do this after placing a
  building or an interior.
- The gizmo (Q) and the arrows move the selected polygons, or single
  **Vertices** (N), as far as the polygons around stay convex; End puts them
  on the ground. The vertices on a cell's sides can't be moved.
- **Draw** in Properties splits polygons along a line, cuts an outline out, or
  adds a polygon; Del deletes the selected ones.
- **Cut the navmesh under it** (Edit menu, or an object's Properties) makes
  peds go around objects you placed. For a building to walk into, use Make
  from collisions instead.

From the command line:

```sh
rf navmesh-make --box=-5627,-3058,-5599,-2990 --project my_project.rfproj -o stream/
```

The box is min x, min y, max x, max y in metres, and may cross 150 m cells.
`--project` (an `.rfproj`, or a resource's `stream` folder) adds the mod's
collision on top of the game's. It writes the cells that changed and the
next cells whose links lead into them. All of them go in `stream`.

Verified in game: cut edges are respected by script paths (`TASK_FOLLOW_NAV_MESH_TO_COORD`),
while the `SwitchedOffForPeds` flag alone isn't. A changed navmesh needs the
client to reconnect: restarting the resource while connected crashes RedM.

### Animations

An animation is made as **its keys** (`.rfanim.json`) and baked into the ycd
the game plays. The app's Animation editor (the menu bar's middle, or File >
New animation) poses bones on a timeline, with IK for arms and legs. An agent
can also write the JSON directly:

```json
{
  "dictionary": "myanims@wave",
  "clip": "wave",
  "frames": 31,
  "bones": [
    {
      "bone": 54187,
      "name": "SKEL_R_Forearm",
      "rest_rotation": [0.009859, 0.026925, 0.244865, 0.969133],
      "rest_position": [0.299524, 0.0, 0.0],
      "rotation_mode": "xyz",
      "channels": [
        { "path": "rotation_euler", "index": 2, "keys": [
          { "frame": 0, "value": 0.0 },
          { "frame": 15, "value": -1.2 },
          { "frame": 30, "value": 0.0 }
        ] }
      ]
    }
  ]
}
```

```sh
rf skeleton male --filter Forearm     # tags, parents, rest poses (male, female, player, or a yft)
rf skeleton male --json > male.json   # every bone: tag, name, parent, rotation, position
rf anim-bake wave.rfanim.json -o stream/     # -> stream/myanims@wave.ycd
```

- **`bone`** is the bone's tag from `rf skeleton`. Copy its `rotation` and
  `position` into `rest_rotation` (x, y, z, w) and `rest_position`.
- **Keys count from the rest pose, as in Blender.** Each channel is one
  number of the bone:
  - `location`: index 0 to 2, metres along the rest pose's axes;
  - `rotation_quaternion`: index 0 to 3 for W, X, Y, Z;
  - `rotation_euler`: index 0 to 2, radians in the bone's `rotation_mode`
    (`quaternion`, `xyz`, `xzy`, `yxz`, `yzx`, `zxy` or `zyx`).

  A key needs only `frame` and `value`. `interpolation` is `bezier` (the
  default), `linear` or `constant`, and the handles are made by themselves.
- **Time** is 30 frames a second. `frames` counts the first and the last, so
  31 frames last a second. The most is 1800 frames.
- **Only the bones that are keyed move.** The game leaves the others as the
  ped has them, which is what a gesture wants. Scale does nothing on a ped,
  so there are no scale channels. The bake always writes the root's rotation
  and the ped's own place (the mover), without which the game plays it
  turned half round.
- **Scripts play it** with `RequestAnimDict('myanims@wave')`, then
  `TaskPlayAnim(ped, 'myanims@wave', 'wave', ...)`. The game keeps a loaded
  dictionary until the client restarts: give each test round new names.
- **Check the pose in the app** (File > Open animation) before the user tests
  it: a sign or an axis is easy to get wrong.

### The pause map and minimap

The Pause map editor (the menu bar's middle) draws roads, trails, railroads,
buildings, labels (in the game's own fonts) and picture stamps into the
game's map tiles, and an eraser takes the game's own marks away. The drawing
is kept in the project (`pauseMap`) and the export writes the tiles it
changed. An agent can write the drawing as a Map Editor project
(`map-project.json`):

```json
{
  "app": "rdr-map-editor",
  "version": 3,
  "objects": [
    { "id": "a1b2c3d4", "type": "label", "text": "Forge Hollow", "font": "RDR Lino",
      "size": 29, "x": 2800, "y": 1300, "rotation": 0, "tracking": 0.14,
      "curve": 0, "weight": 0.9, "caps": true },
    { "id": "a1b2c3d5", "type": "line", "style": "road", "width": 1.2, "spacing": 0,
      "closed": false, "nodes": [
        { "p": [2740, 1345], "in": null, "out": [20, -10] },
        { "p": [2860, 1350], "in": [-20, -10], "out": null } ] },
    { "id": "a1b2c3d6", "type": "building", "shape": "l", "x": 2800, "y": 1360,
      "w": 16, "h": 10, "rotation": 10, "outline": 0.8 }
  ]
}
```

```sh
rf pausemap-export map-project.json -o my_map_tiles   # a RedM resource with the tiles
```

- **Map units, not metres**: the stitched text atlas, 5102 × 4082, y going
  down. From the world:

  ```
  map_x = (world_x + 7168) / 12288 * 5102
  map_y = (4096 - world_y) / 9728 * 4082
  ```

  This comes from the game's `data/ui/map_data.ymt`. Valentine (−280, 790)
  is about (2860, 1387). The app's status bar shows both under the pointer.
- **The kinds**:
  - `line`: style `road`, `trail`, `railroad`, `boundary` or `solid`;
    Bézier `nodes` whose handles are relative to their point.
  - `label`: `size` is the em in map units. The presets are region 52, town
    29, place 18.
  - `building`: `shape` is `rect`, `l`, `u`, `t`, `courtyard` or `station`,
    placed by `x`, `y` (the centre), `w`, `h` and `rotation`; or
    `freehand`, whose outline is Bézier `nodes` like a line's, always
    closed, in map units (`x`, `y`, `w`, `h` are then its bounds, kept by
    RedForge). The Map Editor web app doesn't know `freehand`.
  - `stamp`: a picture, kept inline in `images` as a data URL.
  - `erase`: `target` is `text`, `lines` or `relief`; `points`; `radius`.
  - `group`: members name it in `group`.

  Every object needs a unique `id`.
- **Fonts**: the game's (RDR Lino, Hapna Slab Serif DemiBold, Redemption,
  RDR Chalk Hand and the others), the bundled Zilla Slab Bold and Italic, or
  a TTF/OTF named after its file (`--font` for `rf`). A font that isn't there
  is replaced by Zilla Slab Bold.
- Over the sea the line and relief families have no tile, so nothing drawn
  there shows. The export lists those tiles. To bring the drawing into the
  user's project, the Pause map tab's import button reads the file, and so
  does an Aether Cartography project.

### LOD lights

The game draws far lights (windows, lamps) from LOD light ymaps, also inside
interiors seen from outside. `rf lodlights-cut --centre x,y,z --radius 100
-o stream/` writes those ymaps without the lights around a point, for a
building that's been taken away or changed.

## Testing in game

- The user's server needs `ensure <resource>` in `server.cfg`, then a server
  restart.
- **Changed streamed files need a reconnect.** `restart <resource>` while
  connected crashed RedM with a changed navmesh, and a loaded animation
  dictionary stays the old one until the client restarts. Have the user
  disconnect, restart the resource or server, and connect again.
- Give the user something to look for: a place, a coordinate (the app's
  **Go to…**), and what should be different.
- When something doesn't show, check in this order:
  - the resource started (the server console);
  - the file names match what they replace (a ymap, ytd or ydr replaces the
    game's of the same name, anywhere);
  - the ytyps are requested in the manifest;
  - the archetypes exist;
  - the extents hold the entities.

## Checking your work

- **Round-trip what you write**: `rf from-xml`, then `rf xml` the result, and
  compare it with your XML.
- `rf check <filter>` decrypts and decompresses game files to see that they
  read.
- **Ask for the app**: anything opened in RedForge (dropped on the window,
  added to the project) shows on the world map or in a viewer. An error
  there is cheaper than one in game.

## More

- [HELPER_EDITING.md](HELPER_EDITING.md): what's known about navmeshes,
  navmesh generation, the pause map, scenario points, AMVs and occluders,
  with the facts behind each.
- [DEVELOPMENT.md](DEVELOPMENT.md): the code, for changing RedForge itself.
- The [changelog](../CHANGELOG.md): what each version added.

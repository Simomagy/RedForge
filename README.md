<p align="center">
  <img src="docs/images/icon.png" width="112" alt="">
</p>

<h1 align="center">RedForge</h1>

<p align="center">
  <b>A map editor for RedM</b>: Red Dead Redemption 2's world, models and textures, on Windows and Linux.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-blue?style=for-the-badge" alt="Badge">
  <img src="https://img.shields.io/badge/License-MIT%20or%20Apache--2.0-orange?style=for-the-badge" alt="Badge">
  <img src="https://img.shields.io/badge/Made%20with-Rust-fe3737?style=for-the-badge&logo=rust" alt="Badge">
  <img src="https://img.shields.io/badge/Tester-Fenixs-fe37f9?style=for-the-badge&link=https%3A%2F%2Fgithub.com%2FFenixsGame&link=https%3A%2F%2Fgithub.com%2FFenixsGame" alt="Badge">
</p>

![RedForge's world map at Valentine](docs/images/world.jpg)

RedForge streams the game's map around you and lets you change it: move, add
and remove entities, interiors, trees and grass, place any object of the game
or of your mod, and export the result as a RedM resource. It reads and writes
the game's file formats exactly as RedForge 1.x did, converts them to and from
the Sollumz XML, and works hand in hand with Blender.

This is RedForge 2, rewritten in Rust. What changed in each version is in the
[changelog](CHANGELOG.md); the versions follow [Semantic Versioning](https://semver.org).

## Features

- **The world as the game draws it**: the streamed map with its LODs,
  interiors, terrain, water, instanced trees and grass, lights, shadows, sky
  and weather, at any hour.
- **Editing with undo**: select, move, rotate, scale, duplicate, copy, delete,
  drop to the ground, edit every field in the Inspector; LOD links kept right.
  Shortcuts for everything (F1 lists them).
- **Placing**: every archetype of the game and of your mod, with 3D
  thumbnails; its model shows where a click will put it.
- **Layers**: collisions, navmeshes, occluders, interiors' rooms and
  portals, time cycle modifiers, ambient mask volumes, scenario points,
  lights and skeletons, to see and inspect.
- **Projects**: `.rfproj` files (compatible with RedForge 1.x) hold your
  ymaps, ytyps, models and textures (drop them, or their Sollumz XML, on the
  window), are autosaved, and export as a ready-to-stream RedM resource.
- **Trees, bushes and rocks** (the game's instanced props) placed, moved and
  deleted like any object; exported, their collision follows them (the
  game's baked collision of a deleted one is cut out, a placed one's baked).
- **Brush**: paint grass, trees, bushes and rocks on the ground, any of the
  game's types, or erase the game's.
- **Ambient mask volumes**: switch off the game's where a building was
  removed or moved (the dark patch it leaves), or edit, move, duplicate and
  delete them; edited zones are saved and exported with their textures.
- **Navmeshes**: edit the game's navigation meshes polygon by polygon: move
  their vertices, split, cut out, add and delete polygons, block areas off,
  cut them under the objects you place, or make them again from the collisions
  around a new building or interior.
- **Pause map editor**: draw roads, trails, railroads, building footprints
  (from shapes, or freehand with straight and curved sides), labels (in the
  game's own fonts) and pictures on the pause map and the minimap, or erase
  the game's own marks; the tiles it changes go in the RedM resource.
- **Animation editor**: pose a ped bone by bone and key it on a timeline, with
  a Dope Sheet and a Graph Editor that work like Blender's, over a moment of
  one of the game's clips if you like; it exports the ycd the game plays.
- **Blender**: send the selection to Blender, edit it, and see it back on the
  map immediately.
- **Viewers** for models, textures, animations (played on peds and animals),
  XML and hex; any game file exported as XML or extracted, and `rf`, a
  command-line tool for the game's archives.

## Install

| | |
|---|---|
| **Windows 10/11** | The `.msi` from the [releases](../../releases). Windows may warn about an unknown publisher: the installer isn't signed. |
| **Arch Linux** | `redforge-bin` or `redforge-git` from the AUR (as soon as it takes new accounts again), or `makepkg -si` in `packaging/arch` from a clone. |
| **Debian, Ubuntu** | The `.deb` from the releases: `sudo apt install ./redforge_*_amd64.deb` |
| **Any Linux** | The AppImage from the releases (`chmod +x`, then run it), or the Flatpak bundle: `flatpak install --user RedForge-*.flatpak` |
| **From source** | See [building](#building-from-source). |

You need **Red Dead Redemption 2** installed (Steam, Rockstar Games Launcher
or Epic): RedForge reads its files and never changes them. The GPU needs
Vulkan (Linux) or DirectX 12 / Vulkan (Windows).

**Updates**: when it starts, RedForge asks GitHub for its latest release
(nothing about you is sent). A new version shows what changed, and one click
installs it and restarts, from the Windows installer, the AppImage or the
.deb; the AUR packages update through the AUR, and the Flatpak and builds
from source from the release's page. Turn the check off in **File > Preferences >
Updates**.

## Getting started

1. Start RedForge and choose the game folder, the one with `RDR2.exe` (found
   by itself when Steam, Rockstar, Epic or Heroic installed it). The first
   time, a short tour shows what each panel does (Help > Tour of the panels
   shows it again).
2. Click **Open the world map**, or a town under it.
3. Look around by dragging the mouse; WASD moves, R and F go up and down,
   Shift goes faster, the wheel sets the speed. "Go to…" jumps to a town.
4. Right click (or click) to select; Q moves, E rotates; the Inspector edits.
5. **New…** on the start page (or File > New project…) saves your work as an
   `.rfproj`; Ctrl+S saves its files.
6. **Export** (Ctrl+E), at the top right or on the Project panel's card,
   exports the resource for your server; the first time, it asks for the
   resources folder (add `ensure <name>` to `server.cfg`).

The middle of the title bar switches between RedForge's editors: the **Map
editor** (the world map), the **Pause map** and the **Animation** editor
(File > New animation starts one). **Project**, **Assets** and **Game Files**
are on the left, the **Outliner** and the **Inspector** on the right: drag a
panel's tab anywhere, or right-click it to open the panel in a window of its
own (on another screen, say). View > Reset layout puts them back.

## Controls

| | |
|---|---|
| Drag, WASD, R / F, Shift, wheel | Look around, move, up / down, faster, speed |
| Right click (or click) | Select; with Ctrl, add or remove |
| Q, E, T, P | Move, rotate, scale, place; V back to selecting |
| B | Brush: drag to paint grass, or trees and plants, Shift to erase them; [ and ] change its size (its options are on the bar over the map) |
| `.` | Gizmo along the world's or the object's axes |
| 1 … 0 | The layers: objects, lights, navmesh, collisions, interiors… |
| Shift at the start of a gizmo drag | Drag copies (Alt during a drag: ten times slower) |
| Ctrl+Shift+D | Copy the selection as far again as the last drag (the next fence of a row) |
| Arrows, Page Up / Down | Move the selection a snap step, or 10 cm (Shift: ten) |
| Delete, Ctrl+D, Ctrl+X, Ctrl+C, Ctrl+V | Delete, duplicate, cut, copy, paste (where **Into …**, at the end of the bar over the map, says: a ymap, or an interior) |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+S, Ctrl+O, Ctrl+E | Save the project's files, open a project, export the RedM resource |
| Home | Look at the selection |
| End | Drop the selection onto the ground, building or interior floor under it |
| Ctrl+B | Edit the selection in Blender (also in the Inspector's header) |
| Esc | Cancel a drag; clear the selection; leave the Place tool or the brush |
| F1 | All the shortcuts |

## Layers

![The Collisions layer: the collisions, coloured by material](docs/images/physics.jpg)

The tabs over the map (keys 1 to 0) pick what you see and select; those the
map has no room for are under More. Every layer but Objects shows its
helpers over the map; hover one for its name, select it for its fields in
the Inspector. Each layer's tools are on the rail at the map's left.

| Layer | Shows |
|---|---|
| Objects | The map's entities (the default) |
| Lights | The entities' lights, picked by their reach |
| Navmesh | The navigation meshes around you: select polygons to edit their flags, or block them off so no path goes in or out; move them, or single vertices (N), with the gizmo, and draw on them to split, cut out and add |
| Collisions | The collisions around you, the world's and the entities', by material |
| Interiors | The interiors' rooms, portals and time cycle modifiers |
| Ambient volumes | The ambient mask volumes, which darken the ambient light inside buildings: switch them off, edit their falloffs, blending and flags, move, duplicate or delete them |
| Occluders | The ymaps' box occluders and occlude models |
| Time cycle boxes | The ymaps' time cycle modifier boxes |
| Scenario | The scenario points around you |
| Skeletons | The bones of the entities that have one |

Navmesh polygons, occluders and ambient mask volumes can be edited (see
their layers); the other helpers are there to see and inspect.

## Placing objects

![Placing a barrel from Assets](docs/images/place.jpg)

Find the object in **Assets** (a tab beside Project): the search matches names
and the ytyps they're in, and the list narrows to props, drawable
dictionaries, fragments or interiors. Click it, and its model follows the
mouse on the map; a click places it where **Into …** says, at the end of
the bar over the map (Q and E turn it, a right click stops). Into lists your
ymaps, with a search when there are many, and the interiors placed in them:
what's placed or pasted (Ctrl+V) there goes in the interior, in the room it
lands in, with the flags the game's interior objects have. Into in the
status bar and the pin beside a ymap in Project choose the same thing. The
note by the mouse says where a click puts the object (and the room, in an
interior), and warns when that's a ymap but the point is inside one of your
interiors. For objects already placed, **Move into interior** (in the
Selection menu, or the Outliner's right click menu) takes them out of their
ymap and into an interior around, where they are; the Inspector offers to add
the interior flags to the objects of your interiors that lack them.

## Projects and RedM resources

A project is your mod: the ymaps and ytyps you edit (editing anything of the
game puts its ymap in the project) and the models, textures, collisions and
ytyps you add, which replace the game's of the same name and show in Assets.
Project groups them by type; Save all (Ctrl+S) writes them next to
the `.rfproj` (keeping the previous version as `.bak`), and RedForge reopens
the last project, and the world map where you left it, when it starts.
Unsaved changes are autosaved every two minutes, and offered back if
RedForge closes before they're saved.
Double-clicking an `.rfproj`, or dropping it on the window, opens it too (in
the RedForge already open, if there's one); game files dropped on the window
join the project, and their XML from Sollumz is converted first.

**Export** writes the project to `<resources folder>/<name>/`, with a
`stream` folder and an `fxmanifest.lua` (an existing manifest keeps your
edits), on demand or on every save. **File > Export settings…** has the
resource's name, folder, author and version, and **Generate _manifest.ymf**,
which lists the ytyps your ymaps need.

## Blender

Install **RedForge for Blender** in Blender 5.3 or newer: Preferences > Get
Extensions > Install from Disk, `blender/redforge_blender.zip` (in the
installed RedForge's folder, or `/usr/share/redforge/blender` on Linux). It
replaces the RedForge Bridge add-on and Sollumz RDR: disable those. While both
run, **Edit in Blender** (Ctrl+B, in the Selection menu or the Inspector's
header; the status bar says Blender while one is connected) sends the
selection's models (as XML) and
their placements; the models Blender sends back go in the project's folder and
show on the map, and moving objects in Blender moves them in RedForge.

The add-on is a fork of Sollumz RDR for Red Dead Redemption 2 only, under the
GPL-3.0-or-later like it (RedForge itself isn't): see `blender/README.md`.

## Your own folders in Game Files

Game Files lists the game's archives, and under **My folders** the folders on
disk you add with the + (a RedM resource, the models you exported...). They
stay there between runs, and their files open, search and export like the
game's.

## Exporting game files

In Game Files, a file's or a folder's right click exports it into a folder of
your choice: **Export as XML** (as Sollumz reads it, textures as DDS
files next to it), **Extract** (as a RedM resource streams it) or **Extract
uncompressed**. **Selection > Export the models…** writes the selected
objects' models as XML, with the textures they use.

## Command-line tool

```sh
rf ls ymap                       # every path containing "ymap"
rf extract --filter twi_01_strm -o out          # decompressed files
rf extract --loose --filter twi_01_strm -o out  # as RedM loads them from stream/
rf xml out/foo.ydr               # foo.ydr.xml, and foo/ with the DDS textures
rf from-xml out/foo.ydr.xml      # and back
rf hash prop_name
```

It finds the game through `REDFORGE_GAME_DIR` (or `--game`). Paths start
from the game folder and are `/`-separated, like
`levels_3.rpf/levels/rdr3/interiors/van_farmhouse01_int.rpf/van_03_monster.ydr`.

## AI assistants

An AI agent with a shell can use RedForge too: [docs/AI_AGENTS.md](docs/AI_AGENTS.md)
tells it how to find the game's files, which of RedForge's files it can write
by hand (ymaps through XML, animations' keys, pause map drawings), the `rf`
commands that turn them into game files, and the rules the game enforces.
Point your assistant at it.

## Building from source

With a recent stable Rust and a Vulkan driver:

```sh
git clone https://github.com/Simomagy/RedForge.git
cd RedForge
cargo run --release -p rf-app
```

[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) has the crates, the tests and how
the packages (MSI, Arch, AUR, `.deb`, AppImage, Flatpak) are built.

## Roadmap

What's planned for the next versions is on the
[RedForge Roadmap](https://github.com/users/Simomagy/projects/3) board: one
milestone per version. Navmesh editing (2.7 and 2.8), the pause map and
minimap editor (2.9), ambient mask volumes and the brush for grass, trees and
plants (2.10) are done; next come navmesh geometry, animations in Blender,
vehicles, and scenario points. Each area is an epic issue with its parts as sub-issues.

## Contributing

Bug reports and ideas are welcome: open an issue with the bug, file format
or feature form. Please follow the [code of conduct](CODE_OF_CONDUCT.md).

## Credits

RedForge 2 is a rewrite of RedForge 1.x (C#). Its XML is Sollumz's, so files
go back and forth with it. Built with [egui](https://github.com/emilk/egui) and [wgpu](https://github.com/gfx-rs/wgpu).

Red Dead Redemption 2 is Rockstar Games'. RedForge is a fan-made tool, not
affiliated with or endorsed by Rockstar Games or Take-Two Interactive.

## License

MIT or Apache-2.0, at your option ([LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE)).

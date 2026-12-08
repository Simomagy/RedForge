# UI redesign — plan

Status: the mockup is approved (all "A" variants, plus one corner-radius scale everywhere).
No code has been written yet; each milestone below starts only on a go-ahead.

Mockup (clickable, with the variants and today's UI side by side):
https://claude.ai/artifact/PMYzRs2UPXWD14hBR514Qc

## Why

The 2.10 UI grew one feature at a time. The survey found:

- Three different widgets for three kinds of mode, and the helper mode (Entity, Light, Navmesh…) buried in a combo.
- Properties mixes tool options (brush, navmesh drawing), view options, the selection and an always-shown "Place"
  section. Fields are raw schema names in schema order; flags are a hex number.
- Objects and Properties share one dock leaf: choosing an object to place hides the selection.
- No settings window: settings live in a gear on the toolbar, a "More" menu in Project, a collapsed
  "RedM resource" header and the File menu.
- The RedM export is inside a collapsed header; Ctrl+E is in no menu.
- The map toolbar wraps to two lines at 1600 px; "Place in" shows even when nothing is being placed.
- Errors appear at the bottom of Properties; toasts have no history.

## The foundation (rules every pane follows)

1. **One place for each thing.**
   | What | Where |
   |---|---|
   | What is selected | Inspector (right, under the Outliner) |
   | The current tool's options | Tool options bar, over the map |
   | How the map is shown (hour, weather, statistics, scripted maps) | Overlays on the map |
   | Where new objects go | "Into <ymap>" in the status bar, and the pin on a ymap in Project |
   | App settings | Preferences window (Ctrl+,), saved in `RedForge.Settings.ini` |
   | Export settings | The project's Export window (Ctrl+E exports without it), saved in the `.rfproj` |
   | Messages | Toast, plus the notifications bell in the status bar with this session's history |
2. **The Inspector always has the same shape**:
   - a header (icon, name, where it is, an "edited" tag);
   - an actions row;
   - an optional banner;
   - a filter;
   - sections in a fixed order (Transform, Object, Appearance, Flags, Advanced). Advanced is closed by default.
   - Every field shows its readable name with the game's name below it in small mono type, and the filter matches both.
   - Enums show readable values.
   - Flags are named toggle chips in groups. The hex value is a badge, and the raw number is in Advanced.
   - A field changed from the game's value has a dot and a reset button.
3. **Every command has one definition**:
   - an id, a label, a shortcut, an enabled check and a run function;
   - the menus, the command palette (Ctrl+K) and the shortcut list are all built from that one list, so nothing is
     reachable only one way.
4. **One widget library, one set of tokens.** No pane styles its own buttons.
   - Corner radius has three values:
     - 6 px for every control: buttons, fields, chips and flags, tags, badges, switches, tool buttons, menu items;
     - 8 px for boxes: menus, popovers, cards, toolbars, the tool rail, toasts, banners;
     - 12 px for panels and windows.
     - Pieces inside a control (a segment, a switch knob) are 4 px.
     - Status dots stay round.
   - Heights: 26 px for fields and chips, 28 px for buttons, 40 px for bars.
   - Spacing steps: 4, 6, 8, 12.
   - Colours and fonts stay the Islands theme's.
5. **Layers and tools, one model for every workspace:**
   - a workspace (Map editor, Pause map, Animation) has layers;
   - a layer has tools on the rail;
   - a tool has options in the bar.

## Layout

- **Title bar:**
  - Menus: File, Edit, Selection, View, Help.
  - In the centre, the workspace switch.
  - On the right: Search (Ctrl+K), undo and redo, Save all with the unsaved count, and the primary Export button.
- **Activity bar** on the far left: Project, Assets (today's Objects) and Game Files, with Preferences at the bottom.
  - One side panel is open at a time. Clicking its icon again closes it, and the map takes the room.
- **Centre:** document tabs (the world map and viewers; `egui_dock` stays here only). Inside the map, top to bottom:
  - layer tabs;
  - the tool options bar;
  - the viewport, with:
    - the tool rail floating at its top left;
    - Go to, hour and weather, and View at its bottom left;
    - the tool hint at its bottom right.
- **Right column:**
  - the Outliner (today's Hierarchy, collapsible) over the Inspector (today's Properties), with a resizable split.
- **Status bar:**
  - the selection, then layer · tool;
  - "Into <ymap>" and snap;
  - export progress;
  - the Blender dot and the camera position;
  - the notifications bell and the version.

### Today's helper modes become layers

| Layer tab | 2.10 helper mode | Tools on the rail |
|---|---|---|
| Objects (1) | Entity | Select, Move, Rotate, Scale, Place, Brush |
| Lights (2) | Light | Select |
| Navmesh (3) | Navmesh | Select, Move, Cut out, Split, Add polygon, Make from collisions |
| Collisions (4) | Physics | Select |
| Interiors (5) | Interior Instance | Select |
| More › Ambient volumes (6) | Ambient Mask Volume | Select, Move, Rotate, Scale |
| More › Occluders (7) | Occlusion | Select, Move, Rotate, Scale |
| More › Time cycle boxes (8) | Time Cycle Modifier | Select |
| More › Scenario (9) | Scenario | Select |
| More › Skeletons (0) | Skeleton | Select |

### Settings: where each `RedForge.Settings.ini` key goes

No key is renamed or removed, so the C# app and older versions keep reading the file.

| Key | Shown in |
|---|---|
| RDR2.GameFolder, Project.ReopenLast, Project.CopyAdded, Onboarding.Done (the tour button) | Preferences › General |
| Map.Speed, Map.Statistics, Map.ScriptedMaps, Objects.TileSize | Preferences › Viewport (statistics and scripted maps also in the map's View popover) |
| Tools.SnapMove, Tools.SnapAngle, Tools.LocalAxes, Tools.Mode | Preferences › Editing, and the tool options bar |
| RedM.Author, RedM.ResourcesFolder | Preferences › RedM export (defaults; a project can override them in its Export window) |
| PauseMap.Fonts | Preferences › Pause map |
| Update.Check, Update.Skip, Update.LastRun | Preferences › Updates |
| Map.Camera, Map.CameraProject, Map.Hour, Map.Weather, Explorer.SelectedFolder, GameFiles.Folders, Project.Recent, Project.Last | Not shown: remembered state |

New keys:
- `UI.SidePanel`: which side panel is open, or none;
- `UI.OutlinerOpen`;
- `UI.LeftWidth`, `UI.RightWidth` and `UI.OutlinerHeight`;
- `UI.FieldNames`: both, readable or raw. The default is both, and it can be changed in Preferences › Editing.

The dock layout saved in the session (`session.rs`) is dropped on the first run of the new version: only the
document tabs are restored from it.

## Milestones

Work goes on a `ui-redesign` branch. Every milestone ends with:
- the app working and nothing lost: the function checklist from M0 is ticked;
- headless screenshots of the same states, compared with M0's;
- the tests passing.

Roadmap work (2.11 navmesh: #14, #15) waits until the branch is merged.

### M0 — Baseline (small)
- Write the function checklist: every button, menu item, setting and shortcut of 2.10, from the survey
  (`ui-survey.md`), and where each one goes in the new layout. Nothing may be left without a place.
- Take baseline screenshots with the `REDFORGE_SCREENSHOT` harness:
  - an entity selected, a light, navmesh (nothing selected, polygons, preview), collisions;
  - Project, Game Files, Objects;
  - the pause map, the animation editor.

### M1 — Tokens and widget library (medium)
- Split `theme.rs` into:
  - `ui/tokens.rs`: the colours, the radius scale (`R_CONTROL` 6, `R_BOX` 8, `R_PANEL` 12, `R_INNER` 4), heights,
    spacing and type;
  - `ui/widgets/`, with these widgets:
    - buttons: primary, secondary, ghost, icon;
    - fields: text, number, XYZ vector (coloured axis letters, drag to change), combo;
    - segmented control, switch;
    - chip toggle with an on / off / mixed state; tag, badge, key cap;
    - collapsible section header with a badge;
    - property row: label, raw name, modified dot, reset;
    - hours grid;
    - banner, empty state, popover, toast.
- Add a widget gallery, opened with `REDFORGE_GALLERY=1`. It is how the library is screenshot and checked against
  the mockup.
- Existing panes only swap their constants for the tokens. No layout changes yet.

### M2 — Shell and commands (large)
- Command registry, as foundation rule 3. Every current menu item and shortcut is moved into it. The Keyboard
  shortcuts list (F1, `help.rs`) is built from it.
- New title bar and menus, built from the registry:
  - **File:** project, files, Export…, _manifest.ymf, animation, Game folder…, Quit;
  - **Edit:** undo and redo with their labels, clipboard, Duplicate, Delete, Search, Preferences;
  - **Selection:** Look at it, Drop to ground, Move into interior, Cut the navmesh under it, Edit in Blender,
    Export the models;
  - **View:** the panels, Layers, Go to, Hour and weather, Statistics, Scripted maps, Reset layout;
  - **Help:** Search, Keyboard shortcuts, Tour, What's new, Check for updates, About.
- Move the panels into the new layout:
  - activity bar and side panel;
  - Outliner over the Inspector on the right;
  - `egui_dock` for documents only.
  - Panes move as they are: Objects becomes Assets, Hierarchy becomes Outliner, Properties becomes Inspector.
    Their content is reworked in M3–M5.
- Status bar as in the mockup. The notifications history replaces errors at the bottom of Properties.
- Files: `app.rs` (split the menu and layout code out of it), `session.rs`, `help.rs`, `tour.rs` (point the tour at the new places).
- Done: `commands.rs` (the registry), `app/commands.rs` (menus, keys, Ctrl+K command search, moved here from M5
  as the registry makes it small), `app/shell.rs` (title bar, activity bar, side panel, right column, status bar,
  messages bell). New setting `UI.InspectorOpen` (View › Inspector hides the right column).

### M3 — Map editor: layers, tool rail, tool options, overlays (large)
- Layer tabs (5 plus More, keys 1–0) replace the helper mode combo. The tool rail per layer replaces the tool
  group on the toolbar.
- The tool options bar, one component with these sets:
  - transform: axes, snap move, snap angle;
  - Place: archetype, into, snap, align to the ground;
  - Brush: grass or trees, paint or erase, size, density, types;
  - Navmesh Select: polygons or vertices, show edges / open edges / neighbours / links, colour by;
  - Navmesh Move: follow the ground, put on the ground, snap;
  - Cut, Split, Add: the hint;
  - Make from collisions: the button.
  - All of these leave Properties.
- Viewport overlays:
  - Go to: towns, coordinates, copy the camera;
  - hour and weather;
  - View: statistics, scripted maps, and a link to the Preferences defaults;
  - the tool hint.
- The "Place in" combo is removed. Its job moves to "Into <ymap>" in the status bar and the pin in Project.
- Files: `map/mod.rs` (the toolbar), `map/tools.rs`, `brush.rs`, `navmesh_props.rs` (its tool part),
  `map/navdraw.rs`, `map/helpers/mod.rs`.
- Done: `map/chrome.rs` holds the layer tabs, the rail, the tool options bar and the overlays (Go to, hour and
  weather, View, the hint, the statistics box). Layers have keys 1 to 0; a tool the layer lacks falls back to
  Select. The Navmesh rail has Cut out, Split, Add polygon and Make; Make's settings are in its bar. The bar
  wraps to a second row when the map is narrow. "Into" is in the status bar (Objects layer only) and in
  Project (the pin). The View-menu layer list is still to do (M5).

### M4 — Inspector (large)
- The generic structure of rule 2, with one builder used by every kind of selection.
- Entity:
  - Transform, with Copy, Paste, Reset rotation, Reset scale and Drop to ground;
  - Object: archetype as a link to Assets, LOD distances, LOD level, priority, LOD parent as a link, children;
  - Appearance;
  - Flags: the 24 named bits in Placement, Streaming and LOD, Shadows, Reflections and Other;
  - Advanced: id, parent index, raw flags, class.
  - The "game ymap copied into the project" banner.
- Multi-selection:
  - shared values are shown, and different ones show as "—";
  - an edit applies to all;
  - flags take the mixed state.
  - Today only the last item is shown.
- Navmesh polygons:
  - flag chips with the mixed state; Layout is read-only;
  - Block, Restore, Delete, Grow, Same flag;
  - audio and water depth;
  - the generated preview with Apply and Cancel.
- Light: the hours grid (with Always and As its archetype) and the light's fields, read-only.
- AMV, occluders, time cycle boxes, scenario points, skeletons, interiors and helper parts get the same
  structure. The raw key/value grid goes into Advanced.
- Files: `properties.rs`, `navmesh_props.rs`, `amv_props.rs`, `map/helpers/fields.rs`, `map/helpers/entities.rs`.
- Done: one shape (`ui::header`, actions, banners, `ui::search` filter, `ui::section`s) in `properties.rs`
  (entities, occluders, helper parts, lights), `navmesh_props.rs` (polygons, vertices, the preview) and
  `amv_props.rs`. Entity fields edit the whole selection: "—" where they differ, a drag moves all by as much,
  a typed number sets all. A field changed from the game's ymap has the dot and a reset
  (`Editor::original_entity_def`). Archetype has "Show in Assets"; LOD parent has a button that selects it.
  Same flag is a menu of the flags the selected polygons share. Helper parts keep their raw grid as Details,
  or in Advanced after the occluder's or the light's own sections.

### M5 — Search, Preferences, Export window, notifications (medium)
- Command palette (Ctrl+K):
  - groups: commands, layers, tools, places, archetypes, files, settings;
  - prefixes: `>` commands, `@` places, `#` files, `:` coordinates;
  - arrow keys and Enter.
- Preferences window:
  - categories: General, Viewport, Editing, RedM export, Blender, Pause map, Updates, Keyboard;
  - searchable;
  - it replaces the toolbar gear, Project's "More" preferences and File › Game folder.
- Export window:
  - holds the project's resource settings that today sit in the collapsed "RedM resource" header: name, version,
    description, author, resources folder, ambient zone and Fill the gaps, keep the fog out, export when saving,
    _manifest;
  - with a summary of what it writes;
  - Ctrl+E exports without opening it, and progress shows in the status bar.
- Files: `project_pane.rs` (the export part leaves it), `export.rs`, `exporting.rs`, `settings.rs`, `update/`.
- Done: `app/preferences.rs` (File › Preferences…, Ctrl+,): eight categories and a search over every row; the
  rows change the open views at once and write the same ini keys. Project's ⋯ menu lost its two switches and
  Help lost the updates checkbox (both in Preferences); the Assets gear stays as a shortcut for the tile size.
  File › Export settings… opens the Export window (`ProjectPane::export_window`); the pane keeps a card with
  the resource's name and folder, Settings and Export. Ctrl+K also finds layers, places (`@`), coordinates
  (`:`), Preferences categories and a search in Assets; `>` keeps it to commands. View › Layer lists the
  layers. `REDFORGE_SHOW_TAB` takes Preferences[:category], Export and Search:<text> for screenshots.

### M6 — Pause map and Animation on the same shell (large)
- **Pause map:** its tool group goes on the rail, its layers pane becomes layer tabs, and its inspector takes the
  Inspector structure (`pausemap/pane.rs`, `pausemap/inspector.rs`, `pausemap/layers.rs`).
- **Animation editor and viewers:** same treatment (`viewers/anim_editor.rs`, `viewers/anim_sheet.rs`, `viewers/anim.rs`).
- Done: the pause map has its tools on a rail over the map (Select, Direct | Pen, Label, Building, Eraser, Picture
  stamp | Hand), its four layers (Labels, Roads and lines, Water, Relief and buildings) and Seams as tabs that
  show or hide them, and a tool options bar (the tool's style, shape, preset or eraser, with Import and Export
  at its right). The whole map, the world camera and the zoom sit at the bottom left, where the pointer is at the
  bottom right. Its Inspector has a header, actions (Group, Ungroup, Hide, Lock, Picture…, Delete) and sections
  of property rows; with nothing selected, the tool's settings and the fonts. The Animation workspace keeps the
  right column: the bones in the Outliner slot ("Bones") and the selected bone in the Inspector (Gizmo,
  Location, Rotation, Active keyframe); the editor has two bars (names and saving; ped, base pose and
  messages), Turn and Reach on a rail, and the timeline's bar. The title bar's Undo and Redo act on the
  animation in its workspace. The clip viewer has the same bar, a clip list and the clip's info over the view.

### M7 — Polish and release (small)
- Tour, help, `docs/images` and the README screenshots.
- CHANGELOG under [Unreleased].
- Release. Proposal: **3.0.0**, since every panel moves and the release notes should say so loudly.
- Done: the viewers (model, texture, text, hex, clip) use the bars, sections and lists of the rest; the game folder
  dialog has the primary and secondary buttons and a banner for its error; the tour's Inspector and last steps
  name the Pause map and Animation workspaces and Preferences; the shortcuts window (F1) has Pause map and
  Animation groups in three columns; dead helpers are gone and clippy is clean. CHANGELOG [Unreleased] lists the
  changes. Still to do: the README screenshots (`docs/images/world.jpg`, `physics.jpg`, `place.jpg`), after the
  user's test, so they show the layout that ships; then the release.

## After the first test (2026-12-08)

The user's notes on the build, and what changed:

- **The panels move again.** Project, Assets, Game Files, the Outliner and the Inspector are tabs of the dock
  (`Tab::Panel`), as before the redesign, in the new style: dragged anywhere, closed from their tab. The
  activity bar shows and hides them (all five; a right click docks, detaches or closes one), and View › Reset
  layout puts them back. Their contents are drawn after the dock (`slots` in `app.rs`), so the Outliner and the
  Inspector can show the animation, another tab. The whole layout is kept (`session::LAYOUT`).
- **Windows of their own.** A panel's tab menu has "Open in its own window", and a panel dragged out of the dock
  goes to one too: an egui viewport (`app/shell.rs`, `panel_windows`), which can go to another screen.
  Closing it docks the panel again; the windows are kept (`UI.PanelWindows`). Documents stay in the dock.
- Layer tabs: as many as the map's width has room for, More only for the others.
- Export with no resources folder opens the Export window, which asks for it; Project's export card has
  Settings… and Export as buttons, and its message closes (✕).
- Preferences: Field names and Axes were drawn over their text (the segmented control was given a label as
  its icon); Keyboard and the shortcuts window (F1) wrap their lines instead of growing past the screen.

## Risks

- **Large files** (`app.rs` 2.2k lines, `map/mod.rs` 1.6k, `project_pane.rs` 1.5k, `pausemap/pane.rs` 1.9k).
  Each milestone moves code out of them into the new modules rather than editing in place.
- **Test hooks:** `REDFORGE_TEST_*` and `REDFORGE_SHOW_TAB` name panes and modes. They are updated with the
  milestone that renames them, so the headless checks keep working.
- **Things the mockup did not draw:** the viewer tabs (model, texture, text, hex) and the Welcome tab. They take
  the new widgets in M1–M2 and keep their layout.
- **Muscle memory:** keys stay the same: V Q E T P B, Ctrl+S/O/E, F1. Only new ones are added: 1–0 for the layers,
  Ctrl+K, Ctrl+, and Ctrl+G.

## Appendix — function checklist (M0)

Every control of 2.10 and where it goes. Each milestone ticks the rows it moves; nothing is left without a row.

| 2.10 | New place | Done in |
|---|---|---|
| Menu bar File: New / Open / Open recent / Save… / Close project | File menu (from the command registry) | M2 [x] |
| File: New animation, Open animation… | File menu | M2 [x] |
| File: Game folder… | Preferences › General (File menu keeps it) | M2 [x] / M5 [x] |
| File: Quit (Ctrl+Q) | File menu | M2 [x] |
| Edit: Undo / Redo with labels | Edit menu, title bar buttons | M2 [x] |
| Edit: Cut, Copy, Paste, Duplicate, Delete | Edit menu | M2 [x] |
| Edit: Drop to ground, Cut the navmesh under it, Edit in Blender, Export selection… | Selection menu, Inspector actions | M2 [x] / M4 [x] |
| View: World map, Project, Hierarchy, Game Files, Properties, Objects | View menu, activity bar, Outliner, Inspector | M2 [x] |
| View: Pause map, Map layers | Workspace switch; pause map layers in the Outliner slot | M2 [x] / M6 [x] |
| View: Reset layout | View menu | M2 [x] |
| Help: Keyboard shortcuts (F1), Tour, updates, About | Help menu; shortcuts list from the registry | M2 [x] |
| Update badge in the menu bar | Title bar, right | M2 [x] |
| Workspace switch | Title bar, centre | M2 [x] |
| Status bar: file count, game folder, version, Blender | Status bar (file count and folder in Preferences › General and a tooltip) | M2 [x] |
| Toasts | Toasts + notifications history | M2 [x] |
| Map toolbar: helper mode combo | Layer tabs | M3 [x] |
| Map toolbar: Select, Move, Rotate, Scale, Place, Brush | Tool rail | M3 [x] |
| Map toolbar: Place in combo | Status bar "Into", Project pin | M3 [x] |
| Map toolbar: local/world, snap move, snap angle | Tool options bar | M3 [x] |
| Map toolbar: undo, redo | Title bar | M3 [x] |
| Map toolbar: Blender | Inspector actions, Selection menu | M3 [x] |
| Map toolbar: Go to (coordinates, copy camera, towns) | Map overlay; palette `@` and `:` | M3 [x] |
| Map toolbar: hour, weather | Map overlay | M3 [x] |
| Map toolbar gear: speed, exposure, statistics, scripted maps | View overlay; defaults in Preferences › Viewport | M3 [x] / M5 [x] |
| Properties: brush options (kind, paint/erase, Into, size, strength, falloff, spacing, types) | Tool options bar (Brush) | M3 [x] |
| Properties: navmesh Select polygons/vertices, Draw split/cut/add, Show overlays, Colour by flag | Tool rail + tool options bar | M3 [x] |
| Properties: navmesh Making settings, preview Apply / Cancel | Inspector (preview), tool options (Make) | M3 [x] / M4 [x] |
| Properties: navmesh selection (Block, Restore, Delete, Grow, Clear, flags, unknown flags, audio, water) | Inspector | M4 [x] |
| Properties: AMV (Duplicate/Delete, box, falloff, flags, clip planes, cells, uuid) | Inspector | M4 [x] |
| Properties: helper parts grid, occluder centre/size/angle | Inspector (Advanced) | M4 [x] |
| Properties: entity ymap + edited, Entity N, archetype + Place more | Inspector header and actions | M4 [x] |
| Properties: Room combo, interior-flags warning + fix | Inspector › Object (Room), banner | M4 [x] |
| Properties: position / rotation / scale, Copy / Paste / Reset | Inspector › Transform | M4 [x] |
| Properties: Lights on hours | Inspector (Lights layer and entity) | M4 [x] |
| Properties: Cut the navmesh under it | Inspector actions (⋯), Selection menu | M4 [x] |
| Properties: raw CEntityDef fields, flags hex | Inspector sections, Flags chips, Advanced | M4 [x] |
| Properties: "Place" section at the bottom | Assets panel + Place tool options | M3 [x] |
| Properties: multi-selection (last item) | Shared values, mixed "—" | M4 [x] |
| Properties: errors at the bottom | Notifications | M2 [x] |
| Project: New…, Open…, Save all, Close | Project panel header ⋯ menu, File menu | M2 [x] |
| Project: More › Reopen last, Copy added files | Preferences › General | M5 [x] |
| Project: Add files…, Add folder…, New ymap | Project panel toolbar | M2 [x] |
| Project: file groups, rows, context menu (Open, Save, Save as, Locate, Remove) | Project panel | M2 [x] |
| Project: ymap radio "place into" | Pin on the row | M3 [x] |
| Project: RedM resource section (name, folder, author, version, description, zone, Fill the gaps, fog, export when saving, Export, _manifest) | Export window | M5 [x] |
| Hierarchy (Show all, search, tree, eyes, context menu) | Outliner | M2 [x] |
| Objects (filter, search, count, tile size gear, tiles, info) | Assets panel; tile size in Preferences | M2 [x] / M5 [x] |
| Game Files (my folders, archives, kind filter, search, context menu) | Game Files panel | M2 [x] |
| Pause map: tools, layer toggles, import/export, layers pane, inspector, fonts | Rail, layer tabs, Outliner, Inspector, Preferences › Pause map | M6 [x] |
| Animation editor: side controls, timeline | Same shell | M6 [x] |
| Viewers' toolbars | Kept, restyled | M7 [x] |
| Welcome page | Kept, restyled | M2 [x] |
| Tour | Pointed at the new panels | M7 [x] |
| Update window, What's new | Kept, restyled; Preferences › Updates | M5 [x] |
| Game folder dialog, loading screen | Kept, restyled | M7 [x] |

# Developing RedForge

## Building and running

```sh
cargo run --release -p rf-app      # the app
cargo build --release              # the app and the rf tool, in target/release/
```

The debug profile optimises the dependencies (the RPF cipher and the Kraken
decompressor are unusably slow without it), so `cargo run -p rf-app` is
usable too.

## Crates

| Crate | What it is |
|---|---|
| `rf-formats` | The game's file formats as plain data: RPF8 archives; RSC8 resources (ydr, ydd, yft, ytd, ybn, ycd, yad, yld, yed, ynv, yfd, ypmd, yldb, yvr, ywr); metadata (ymap, ytyp, ymt, PSO, RBF); fxdb; DDS. No rendering, no UI. |
| `rf-game` | The game's data layer: DLC packs, data files, stream entries, archetypes and their lights, materials, texture dictionary relationships (GTXD, HD bindings), peds put together from their metapeds, the timecycle; a project's files on top. |
| `rf-world` | The world: map nodes, ymaps and their entities, the LOD tree, interiors, instanced batches, cull boxes and map states, streamed around a camera; what the selection modes show of the ymaps. |
| `rf-editor` | The editor: projects, the ymaps and ytyps being edited, the selection, undo and redo, LOD-safe deletes, saving, the RedM export. No UI. |
| `rf-bridge` | The Blender add-on's link: its protocol (the C#'s) over TCP, the models to and from Sollumz XML. |
| `rf-render` | The renderer, on wgpu (Vulkan on Linux, Vulkan/DX12 on Windows) with WGSL shaders: textures, models, RDR2's materials; skinned models posed by clips; deferred lighting with cascaded shadows, SSAO, lights, the sky and the HDR post-processing; outlines and the editor's helpers. |
| `rf-app` | The `redforge` app: egui, with Game Files, the viewers, the map, Project, Hierarchy, Properties, Objects, the loading screen and the tour. |
| `rf-cli` | The `rf` command: list, extract, check and convert game files. |

## Porting from the C# RedForge

The C# RedForge is the reference: formats are ported to match it byte for
byte. `rf compare <ext>` checks the port against it on game files (see
[PORTING.md](PORTING.md)); [CSHARP_BUGS.md](CSHARP_BUGS.md) lists the C#'s bugs
the port keeps for compatibility.

## Data files

- `data/rdr2/strings.txt`: the names the hashes in the game files stand for.
  RPF8 stores no names, only hashes, so a path is only readable if its name is in
  here; unknown ones show up as `0x<HASH>.<ext>`. The app looks for it next to
  its executable (`data/`), in `../share/redforge/data` from it (the Linux
  packages), or in the source tree; `REDFORGE_DATA` overrides.
- `data/rdr2/schemas.txt`, `data/rdr2/mapstates.txt`: built into the binaries.
- `crates/rf-formats/data/magic.dat`: the RPF8 cipher keys and tables, obfuscated
  and encrypted. They are only usable with the AES key found in the user's own
  `RDR2.exe`, which is why the game folder is needed.

## Tests

```sh
cargo test                                                      # unit tests
REDFORGE_GAME_DIR="/path/to/Red Dead Redemption 2" cargo test   # plus tests on the real game files
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

## Screenshots without a screen

The app can open something, take a screenshot of its window and quit:

```sh
REDFORGE_OPEN="world:Valentine" REDFORGE_SCREENSHOT=shot.png REDFORGE_SCREENSHOT_DELAY=25 \
    target/release/redforge
```

| Variable | What it does |
|---|---|
| `REDFORGE_GAME_DIR` | The game folder (instead of the saved one) |
| `REDFORGE_OPEN` | `welcome` (nothing), `folder` (the game folder's dialog), a game path or a file on disk (a model, texture, clip dictionary or ymap; `hex:<path>` for the hex viewer), `world`, `world:<place>` or `world:x,y,z[,yaw,pitch]` |
| `REDFORGE_SCREENSHOT`, `REDFORGE_SCREENSHOT_DELAY` | Where the screenshot goes, and how many seconds after opening (6 by default) |
| `REDFORGE_SCREENSHOT_AGAIN` | A second screenshot half a second later, to compare frames of a still view (flickering) |
| `REDFORGE_HOUR` | The map's hour |
| `REDFORGE_MODE` | A selection mode to start in (`Physics`, `Navmesh`...) |
| `REDFORGE_NAVMESH_OVERLAYS` | What's drawn over the navmeshes, as bits: 1 edges, 2 open edges, 4 neighbours of the selection, 8 special links |
| `REDFORGE_SELECT_CENTRE=1` | Selects what's in the middle of the map (the helper, in a selection mode) |
| `REDFORGE_TEST_DRAG=1` | Then drags the gizmo with made-up mouse events and logs what happened (`=copy`: with Shift, dragging copies; `=grab`: from where the middle of the view hit the entity) |
| `REDFORGE_TEST_BLENDER` | Then Edit in Blender, and that many seconds more before the screenshot |
| `REDFORGE_TEST_EXPORT` | The folder exports go to, without asking; with `REDFORGE_SELECT_CENTRE`, Export selection |
| `REDFORGE_TEST_EXPORT_FILES` | `xml:`, `loose:` or `unc:` and the start of game paths: those files exported as Game Files' menus do |
| `REDFORGE_TEST_QUIT=1` | Closes the window 1.5 s before the screenshot (to see the question about unsaved changes) |
| `REDFORGE_TEST_KEY` | Presses a key a second before the screenshot: `F1`, `ctrl+d`... |
| `REDFORGE_SESSION=1` | Keeps the layout, the world map and the tools between runs, as without a screenshot (they're left alone while testing) |
| `REDFORGE_OBJECTS_SEARCH` | Shows Objects with that search and chooses the first object (the Place tool) |
| `REDFORGE_OBJECTS_SECTION`, `REDFORGE_OBJECTS_CATEGORY`, `REDFORGE_OBJECTS_WHERE` | Assets' section (`props`, `interiors`, `map`, `project`), category (`Furniture` or `Furniture/Chairs`) and place (`indoors`, `outdoors`) to start with; any of them shows Assets when the world map opens |
| `REDFORGE_SHOW_TAB` | Brings a pane to the front (Project, Hierarchy...) |
| `REDFORGE_FILES_SEARCH` | Starts Game Files with that search |
| `REDFORGE_TEST_ADD_FOLDER` | A folder added to Game Files' My folders as its button adds it (kept in the settings: use it with a `XDG_CONFIG_HOME` of its own) |
| `REDFORGE_PROJECT` | A project to open instead of the last one (not remembered) |
| `REDFORGE_HOLD_LOADING` | Keeps the loading screen up that many seconds |
| `REDFORGE_DROP_HOVER=1` | Shows the card files dragged over the window get |
| `REDFORGE_TEST_DROP` | Files (`;`-separated) as if dropped on the window: added to the project |
| `REDFORGE_TOUR` | Shows the tour at that step (0-7), when it hasn't been seen |
| `REDFORGE_ANIM_PED`, `REDFORGE_ANIM_TIME` | For a clip dictionary: the ped, and the time to stop the clip at |

## Packages

Everything builds from Linux, into `target/` (`target/dist/` for the
releases):

| Package | Command | Needs |
|---|---|---|
| Arch (this checkout) | `makepkg -si` in `packaging/arch` | `base-devel` |
| AUR `redforge-git`, `redforge-bin` | `packaging/aur/*/PKGBUILD` | an AUR account |
| Tarball, `.deb`, AppImage | `packaging/linux/build.sh [tarball\|deb\|appimage\|all]` | `zig`, `cargo-zigbuild`, `cargo-deb`, `appimagetool` |
| Flatpak bundle | `packaging/flatpak/build.sh` | `flatpak-builder` (the SDK and Rust extension come from Flathub) |
| Windows MSI | `packaging/windows/build-msi.sh` | `cargo-xwin`, `wixl` (msitools) |

The Linux binaries of `build.sh` are built for glibc 2.31 (Ubuntu 20.04,
Debian 11 and newer); a plain `cargo build` on Arch needs the newest glibc.

The packages point to the repository, `github.com/Simomagy/RedForge`: the AUR
packages' sources, the Flatpak's id (`io.github.Simomagy.RedForge`) and its
metainfo.

The projects' icon is drawn in `packaging/linux/icons/redforge-project.svg`;
`packaging/linux/icons/project-icon.sh` renders its PNGs and the Windows
`crates/rf-app/assets/redforge-project.ico` (`rsvg-convert`, `magick`).

## Versions and releases

The versions follow [Semantic Versioning](https://semver.org) from 2.0.0: the
major number for changes that break projects or files, the minor for new
features, the patch for fixes. `CHANGELOG.md` is in the
[Keep a Changelog](https://keepachangelog.com) form: what changes goes under
`[Unreleased]` as it's made, and at a release that section becomes the
version's, which pastes as is into the GitHub release.

The version lives in:

- `Cargo.toml` (`[workspace.package] version`): the app, `rf`, the MSI, the
  `.deb`, the AppImage and the tarball take it from there, and so does
  `packaging/arch/PKGBUILD` (its `pkgver()`);
- `packaging/aur/redforge-bin/PKGBUILD` (`pkgver`, then its `.SRCINFO`);
- `packaging/flatpak/redforge.metainfo.xml` (a `<release>` per version).

A release, then:

1. Move `[Unreleased]` to `[x.y.z] - <date>` in `CHANGELOG.md` (with its link
   at the bottom), bump the version in the places above, commit.
2. Tag it: `git tag vx.y.z && git push origin master vx.y.z`.
3. `packaging/release.sh --publish`: it builds the Linux packages and the
   MSI, lists their checksums in `SHA256SUMS` and signs it
   (`SHA256SUMS.sig`), takes the version's section of `CHANGELOG.md` as the
   notes and makes the GitHub release with all of them (`gh`). Without
   `--publish` it only prepares `target/release-x.y.z/`; `--skip-build` uses
   the packages already built. The Flatpak bundle (`packaging/flatpak/build.sh`)
   is apart, if wanted.
4. The AUR: put the tarball's checksum (the script prints it) in
   `packaging/aur/redforge-bin/PKGBUILD` (`updpkgsums`), regenerate both
   `.SRCINFO` files (`makepkg --printsrcinfo > .SRCINFO`) and push each package
   to its own AUR repository (`git clone ssh://aur@aur.archlinux.org/<name>.git`,
   copy the two files in, commit, push).

### Updates and the release key

RedForge checks GitHub's releases when it starts (`crates/rf-app/src/update/`)
and installs a new version only from files whose checksums are in a
`SHA256SUMS` signed by the release key (ed25519): the public half is in
`crates/rf-app/src/update/release.rs` (`PUBLIC_KEYS`), the secret half on the
maintainer's computer, by default `~/.config/redforge-release/update-signing.key`
(`REDFORGE_SIGNING_KEY` for another), and `release.sh` signs with it. Keep a
copy of it somewhere safe and never commit it: a lost key means the
RedForges out there can't take an update any more (they'd need installing
by hand). To change keys, add the new public half to `PUBLIC_KEYS` in a
release signed with the old key, then sign with the new one.

A release without `SHA256SUMS` and its signature (one made by hand, as they
were before the updater) is shown but can only be downloaded from its page. The versions before
the updater (2.9.2 and older) have to install the first one with it by hand.

To try the updater without GitHub: `REDFORGE_UPDATE_URL` (a releases list
like GitHub's, from a local server or `file:<json>`), `REDFORGE_UPDATE_METHOD`
(`appimage:<file>`, `deb`, `msi`, `pacman`, `page`) and
`REDFORGE_TEST_WHATS_NEW=<version>` (What's new as if that one ran last); the
`release_key` example (`cargo run -p rf-app --example release_key`) makes
keys, signs and verifies.

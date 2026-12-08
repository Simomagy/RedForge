//! Every command RedForge has, defined once: its label, its menu, its icon,
//! its keys and what it does. The title bar's menus, the command search
//! (Ctrl+K) and the keyboard shortcuts list (F1) are all built from
//! [`Cmd::ALL`], so nothing is reachable only one way. The app says whether a
//! command can run now and runs it (`app/commands.rs`).

use eframe::egui::{Key, KeyboardShortcut, Modifiers};

use crate::theme::icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cmd {
    // File
    NewProject,
    OpenProject,
    SaveAll,
    Export,
    ExportSettings,
    Manifest,
    CloseProject,
    NewAnimation,
    OpenAnimation,
    GameFolder,
    Preferences,
    Quit,
    // Edit
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    DuplicateAgain,
    Delete,
    Search,
    // Selection
    LookAt,
    DropToGround,
    CutNavmesh,
    EditInBlender,
    ExportModels,
    // View
    ShowProject,
    ShowAssets,
    ShowGameFiles,
    ShowOutliner,
    ShowInspector,
    MapEditor,
    PauseMap,
    Animation,
    ResetLayout,
    // Help
    Shortcuts,
    Tour,
    WhatsNew,
    CheckUpdates,
    About,
}

/// The title bar's menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Edit,
    Selection,
    View,
    Help,
}

impl Menu {
    pub const ALL: [Menu; 5] = [Menu::File, Menu::Edit, Menu::Selection, Menu::View, Menu::Help];

    pub fn label(self) -> &'static str {
        match self {
            Menu::File => "File",
            Menu::Edit => "Edit",
            Menu::Selection => "Selection",
            Menu::View => "View",
            Menu::Help => "Help",
        }
    }
}

/// What a command is.
pub struct Info {
    pub label: &'static str,
    pub menu: Menu,
    /// Its group in the menu: a line between one group and the next.
    pub group: u8,
    pub glyph: &'static str,
    /// Its keys as shown ("Ctrl+S"); empty when it has none.
    pub keys: &'static str,
    /// What it does, in the search and as the menu's tooltip.
    pub tip: &'static str,
}

const fn info(
    menu: Menu,
    group: u8,
    glyph: &'static str,
    label: &'static str,
    keys: &'static str,
    tip: &'static str,
) -> Info {
    Info { label, menu, group, glyph, keys, tip }
}

impl Cmd {
    /// In the menus' order.
    pub const ALL: [Cmd; 40] = [
        Cmd::NewProject,
        Cmd::OpenProject,
        Cmd::SaveAll,
        Cmd::Export,
        Cmd::ExportSettings,
        Cmd::Manifest,
        Cmd::CloseProject,
        Cmd::NewAnimation,
        Cmd::OpenAnimation,
        Cmd::GameFolder,
        Cmd::Preferences,
        Cmd::Quit,
        Cmd::Undo,
        Cmd::Redo,
        Cmd::Cut,
        Cmd::Copy,
        Cmd::Paste,
        Cmd::Duplicate,
        Cmd::DuplicateAgain,
        Cmd::Delete,
        Cmd::Search,
        Cmd::LookAt,
        Cmd::DropToGround,
        Cmd::CutNavmesh,
        Cmd::EditInBlender,
        Cmd::ExportModels,
        Cmd::ShowProject,
        Cmd::ShowAssets,
        Cmd::ShowGameFiles,
        Cmd::ShowOutliner,
        Cmd::ShowInspector,
        Cmd::MapEditor,
        Cmd::PauseMap,
        Cmd::Animation,
        Cmd::ResetLayout,
        Cmd::Shortcuts,
        Cmd::Tour,
        Cmd::WhatsNew,
        Cmd::CheckUpdates,
        Cmd::About,
    ];

    pub fn info(self) -> Info {
        use Menu::*;
        match self {
            Cmd::NewProject => info(
                File,
                0,
                icon::PLUS,
                "New project…",
                "",
                "A new project, saved as an .rfproj; what's edited now goes in it",
            ),
            Cmd::OpenProject => {
                info(File, 0, icon::FOLDER_OPEN, "Open project…", "Ctrl+O", "Open an .rfproj, in place of this one")
            }
            Cmd::SaveAll => info(
                File,
                1,
                icon::FLOPPY_DISK,
                "Save all",
                "Ctrl+S",
                "Save the project's files that have changes, and the .rfproj",
            ),
            Cmd::Export => info(
                File,
                1,
                icon::EXPORT,
                "Export RedM resource",
                "Ctrl+E",
                "The project's files as a RedM resource, ready to stream",
            ),
            Cmd::ExportSettings => info(
                File,
                1,
                icon::SLIDERS_HORIZONTAL,
                "Export settings…",
                "",
                "The resource's name, folder, author and version, its interiors' light and fog, export when saving",
            ),
            Cmd::Manifest => info(
                File,
                1,
                icon::FILE_TEXT,
                "Generate _manifest.ymf",
                "",
                "Which ytyps the project's ymaps need, in the project's folder",
            ),
            Cmd::CloseProject => info(File, 1, icon::X, "Close project", "", "Back to no project"),
            Cmd::NewAnimation => info(
                File,
                2,
                icon::PERSON_ARMS_SPREAD,
                "New animation",
                "",
                "Pose a ped's bones at frames, and export the ycd",
            ),
            Cmd::OpenAnimation => {
                info(File, 2, icon::FOLDER_OPEN, "Open animation…", "", "An animation made here (.rfanim.json)")
            }
            Cmd::GameFolder => info(
                File,
                3,
                icon::GAME_CONTROLLER,
                "Game folder…",
                "",
                "Where Red Dead Redemption 2 is installed",
            ),
            Cmd::Preferences => info(
                File,
                3,
                icon::GEAR_SIX,
                "Preferences…",
                "Ctrl+,",
                "Every setting: the game folder, the view, editing, export defaults, updates, the keys",
            ),
            Cmd::Quit => info(File, 4, icon::SIGN_OUT, "Quit", "Ctrl+Q", "Close RedForge (it asks about unsaved files)"),
            Cmd::Undo => info(Edit, 0, icon::ARROW_U_UP_LEFT, "Undo", "Ctrl+Z", "Take the last change back"),
            Cmd::Redo => info(Edit, 0, icon::ARROW_U_UP_RIGHT, "Redo", "Ctrl+Y", "Make the change taken back again"),
            Cmd::Cut => info(Edit, 1, icon::SCISSORS, "Cut", "Ctrl+X", "Copy the selection, then delete it"),
            Cmd::Copy => info(Edit, 1, icon::COPY, "Copy", "Ctrl+C", "Copy the selection"),
            Cmd::Paste => info(
                Edit,
                1,
                icon::CLIPBOARD,
                "Paste",
                "Ctrl+V",
                "Paste what was copied, into the ymap new things go in",
            ),
            Cmd::Duplicate => info(Edit, 1, icon::COPY_SIMPLE, "Duplicate", "Ctrl+D", "A copy of the selection, in place"),
            Cmd::DuplicateAgain => info(
                Edit,
                1,
                icon::COPY_SIMPLE,
                "Duplicate again",
                "Ctrl+Shift+D",
                "A copy moved and turned as far again as the last one",
            ),
            Cmd::Delete => info(Edit, 1, icon::TRASH, "Delete", "Del", "Delete the selection"),
            Cmd::Search => info(
                Edit,
                2,
                icon::MAGNIFYING_GLASS,
                "Search commands…",
                "Ctrl+K",
                "Find any command by its name, and run it",
            ),
            Cmd::LookAt => info(Selection, 0, icon::CROSSHAIR, "Look at it", "Home", "The map's camera on the selection"),
            Cmd::DropToGround => info(
                Selection,
                0,
                icon::ARROW_LINE_DOWN,
                "Drop to ground",
                "End",
                "Onto the terrain or the building under it",
            ),
            Cmd::CutNavmesh => {
                info(Selection, 1, icon::SCISSORS, "Cut the navmesh under it", "", crate::map::navdraw::CUT_UNDER)
            }
            Cmd::EditInBlender => info(
                Selection,
                2,
                icon::CUBE,
                "Edit in Blender",
                "Ctrl+B",
                "Send the selection to Blender (the RedForge for Blender add-on)",
            ),
            Cmd::ExportModels => info(
                Selection,
                2,
                icon::DOWNLOAD_SIMPLE,
                "Export the models…",
                "",
                "The selection's models as XML, with the textures they use as DDS files",
            ),
            Cmd::ShowProject => {
                info(View, 0, icon::FOLDER_OPEN, "Project", "", "The project's files, and where new things go")
            }
            Cmd::ShowAssets => info(
                View,
                0,
                icon::SHAPES,
                "Assets",
                "",
                "Every archetype of the game and of the project, to place on the map",
            ),
            Cmd::ShowGameFiles => info(View, 0, icon::PACKAGE, "Game Files", "", "The game's archives, and your folders"),
            Cmd::ShowOutliner => info(
                View,
                1,
                icon::TREE_STRUCTURE,
                "Outliner",
                "",
                "The objects of the selection's ymap or interior",
            ),
            Cmd::ShowInspector => {
                info(View, 1, icon::SLIDERS_HORIZONTAL, "Inspector", "", "What's selected, to edit, with the Outliner")
            }
            Cmd::MapEditor => info(
                View,
                2,
                icon::MAP_TRIFOLD,
                "Map editor",
                "",
                "The world map: entities, interiors, navmeshes",
            ),
            Cmd::PauseMap => {
                info(View, 2, icon::MAP_PIN_AREA, "Pause map", "", "The game's pause map and minimap, to draw on")
            }
            Cmd::Animation => info(
                View,
                2,
                icon::PERSON_ARMS_SPREAD,
                "Animation",
                "",
                "Pose a ped's bones at frames, and export the ycd",
            ),
            Cmd::ResetLayout => info(
                View,
                3,
                icon::LAYOUT,
                "Reset layout",
                "",
                "The panels where and as wide as they are at first",
            ),
            Cmd::Shortcuts => info(Help, 0, icon::KEYBOARD, "Keyboard shortcuts", "F1", "Every key, by what it's for"),
            Cmd::Tour => info(Help, 0, icon::INFO, "Tour of the panels", "", "A minute's look at what's where"),
            Cmd::WhatsNew => info(Help, 1, icon::SPARKLE, "What's new", "", "The last versions' changes"),
            Cmd::CheckUpdates => {
                info(Help, 1, icon::ARROW_CIRCLE_UP, "Check for updates…", "", "Whether there's a new version")
            }
            Cmd::About => info(Help, 2, icon::QUESTION, "About RedForge", "", "The version, the licence, the links"),
        }
    }

    /// The keys the app reads for it wherever the focus is. The editing
    /// keys (undo, the clipboard, Delete…) are read by the map and the
    /// pause map themselves, as what they work on is theirs.
    pub fn shortcut(self) -> Option<KeyboardShortcut> {
        let ctrl = |k| Some(KeyboardShortcut::new(Modifiers::COMMAND, k));
        match self {
            Cmd::OpenProject => ctrl(Key::O),
            Cmd::SaveAll => ctrl(Key::S),
            Cmd::Export => ctrl(Key::E),
            Cmd::Preferences => ctrl(Key::Comma),
            Cmd::Quit => ctrl(Key::Q),
            Cmd::Search => ctrl(Key::K),
            Cmd::Shortcuts => Some(KeyboardShortcut::new(Modifiers::NONE, Key::F1)),
            _ => None,
        }
    }

    /// The commands of a menu, in order.
    pub fn of(menu: Menu) -> impl Iterator<Item = Cmd> {
        Cmd::ALL.into_iter().filter(move |c| c.info().menu == menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_lists_every_command_once_in_menu_order() {
        let mut seen = std::collections::HashSet::new();
        let mut last = (0, 0);
        for c in Cmd::ALL {
            assert!(seen.insert(c), "{c:?} twice");
            let i = c.info();
            let at = (Menu::ALL.iter().position(|m| *m == i.menu).unwrap(), i.group as usize);
            assert!(at >= last, "{c:?} is out of its menu's order");
            last = at;
        }
    }

    #[test]
    fn keys_are_unique() {
        let mut seen = std::collections::HashMap::new();
        for c in Cmd::ALL {
            let keys = c.info().keys;
            if !keys.is_empty() {
                assert!(seen.insert(keys, c).is_none(), "{keys} is {c:?}'s and {:?}'s", seen[keys]);
            }
        }
    }
}

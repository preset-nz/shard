//! Shard's own commands, for app-kit's command table (epic 32, story 4).
//!
//! app-kit builds the menu bar around them: the App menu, Undo and Redo named
//! after what they would do, Cut, Copy, Paste, the Window menu. Every
//! activation reaches the webview as app-kit's `command` event carrying the
//! id, and what each command does lives in TypeScript (`src/App.tsx`), in the
//! same functions the keyboard fallback calls.
//!
//! **A menu accelerator is consumed by `NSMenu` before the key reaches the
//! webview,** so a command's shortcut is written here and nowhere else. The
//! ids and accelerators are the ones Shard had before app-kit.

use preset_app_kit::{ai_available, shortcut, Command, MenuName, Platform};
use shard_dsp::fx::Kind;

/// `fx-add:chorus` adds a chorus; the part after the colon is `Kind::name`.
pub const FX_ADD_PREFIX: &str = "fx-add:";

/// The Track menu's Add ▸ kinds, by the menu standard's `<collection>.add:<kind>`
/// scheme (epic 28): a melody track, or a drums track (story d).
pub const TRACK_ADD_MELODY: &str = "track.add:melody";
pub const TRACK_ADD_DRUMS: &str = "track.add:drums";

/// View > Agent: the agent panel, shown or hidden (roadmap row 24).
pub const VIEW_AGENT: &str = "view-agent";

/// File > Save Agent Session: dumps the session and the agent's log.
pub const SAVE_AGENT_SESSION: &str = "file-save-agent-session";

/// File > Record Take (epic 44). The title reads `STOP_TITLE` while a take runs.
pub const RECORD_TAKE: &str = "file-record-take";
const RECORD_TITLE: &str = "Record Take";
const STOP_TITLE: &str = "Stop Recording";
/// File > Arm Take (epic 44, triage #12): Record that waits for the first sound.
pub const ARM_TAKE: &str = "file-arm-take";
const ARM_TITLE: &str = "Arm Take";
const DISARM_TITLE: &str = "Disarm Take";

/// The menu item with this id, searched through every submenu.
fn find_item<R: tauri::Runtime>(
    items: Vec<tauri::menu::MenuItemKind<R>>,
    id: &str,
) -> Option<tauri::menu::MenuItem<R>> {
    use tauri::menu::MenuItemKind;
    for kind in items {
        match kind {
            MenuItemKind::MenuItem(i) if i.id().as_ref() == id => return Some(i),
            MenuItemKind::Submenu(s) => {
                if let Some(found) = s.items().ok().and_then(|inner| find_item(inner, id)) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

/// Retitles File > Record Take as the webview starts and stops a take. A
/// synchronous command, so it runs on the main thread where the setter must.
#[tauri::command]
pub fn set_record_menu<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    active: bool,
    armed: Option<bool>,
) {
    let armed = armed.unwrap_or(false);
    let Some(items) = app.menu().and_then(|m| m.items().ok()) else {
        return;
    };
    if let Some(item) = find_item(items.clone(), RECORD_TAKE) {
        let title = match (active, armed) {
            (false, _) => RECORD_TITLE,
            (true, true) => DISARM_TITLE,
            (true, false) => STOP_TITLE,
        };
        let _ = item.set_text(title);
    }
    // Arm Take is the same toggle: it disarms while armed, and has nothing to
    // do during a live take (Stop Recording is the Record item's).
    if let Some(item) = find_item(items, ARM_TAKE) {
        let _ = item.set_text(if armed { DISARM_TITLE } else { ARM_TITLE });
        let _ = item.set_enabled(!active || armed);
    }
}

/// The app's name, as the App menu and About show it.
pub const APP_NAME: &str = "Shard";

/// app-kit's switches for its built-in items: File's New, Open, Open Recent,
/// Close, Save, Save As and Revert run against the session.
pub const MENU_CONFIG: &str = include_str!("../menu.toml");

/// Every accelerator Shard binds, by command id: written here and nowhere
/// else, and held unique by a test.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("file-new-patch", "CmdOrCtrl+Shift+N"),
    // One Duplicate, on the selection: the clip with the timeline focused
    // (epic 64), the patch with a patch selected (epic 10, story d).
    ("edit.duplicate", "CmdOrCtrl+D"),
    ("file-reset-sound", "CmdOrCtrl+Shift+R"),
    ("file-add-material", "CmdOrCtrl+Shift+I"),
    ("file-record-take", "CmdOrCtrl+R"),
    (ARM_TAKE, "CmdOrCtrl+Alt+R"),
    ("file-extract-region", "CmdOrCtrl+E"),
    ("view-tracker", "CmdOrCtrl+1"),
    ("view-soundscape", "CmdOrCtrl+2"),
    // Safari's Web Inspector chord: the grain inspector is a debugger, and
    // the menu standard keeps Cmd+I free for Get Info (rule 2).
    ("view-inspector", "CmdOrCtrl+Alt+I"),
    // The agent panel (roadmap row 24): free in the menu standard, and A
    // for Agent.
    (VIEW_AGENT, "CmdOrCtrl+Alt+A"),
    // The menu standard's zoom chords (rule 4), on the timeline in the Track
    // view and the material waveform in the Patch view.
    ("view-zoom-in", "CmdOrCtrl+="),
    ("view-zoom-out", "CmdOrCtrl+-"),
    ("view-zoom-fit", "CmdOrCtrl+0"),
    // Logic's New Tracks chord. Remove Track has none: every Cmd+Backspace
    // is taken (Remove Effect, Clear Bar) or would be stolen from text fields.
    (TRACK_ADD_MELODY, "CmdOrCtrl+Alt+N"),
    // Logic's New Drummer Track chord.
    (TRACK_ADD_DRUMS, "CmdOrCtrl+Alt+U"),
    // Logic's Mute Track and Solo Track: Control, not Command, so Minimise
    // and Save keep theirs.
    ("track.mute", "Ctrl+M"),
    ("track.solo", "Ctrl+S"),
    ("fx-remove", "CmdOrCtrl+Shift+Backspace"),
    // Reorder is Opt+Up and Opt+Down (menu standard decision 3), app-kit's
    // `MOVE_EARLIER` and `MOVE_LATER`. Opt+arrows move the caret in a text
    // field, so the webview disables both while one has focus (`useTextFocus`,
    // as for Duplicate). There is no first/last move, so no Shift chords.
    ("fx-earlier", shortcut::MOVE_EARLIER),
    ("fx-later", shortcut::MOVE_LATER),
    ("pattern-copy", "CmdOrCtrl+Alt+C"),
    ("pattern-paste", "CmdOrCtrl+Alt+V"),
    ("pattern-repeat", "CmdOrCtrl+Alt+D"),
    ("pattern-clear", "CmdOrCtrl+Alt+Backspace"),
    ("pattern-up", "CmdOrCtrl+Ctrl+Up"),
    ("pattern-down", "CmdOrCtrl+Ctrl+Down"),
    ("pattern-octave-up", "CmdOrCtrl+Ctrl+Shift+Up"),
    ("pattern-octave-down", "CmdOrCtrl+Ctrl+Shift+Down"),
    ("pattern-rotate-back", "CmdOrCtrl+["),
    ("pattern-rotate-forward", "CmdOrCtrl+]"),
];

/// A command with its accelerator from `SHORTCUTS`, if it has one.
fn item(id: &str, label: &str) -> Command {
    with_shortcut(Command::item(id, label))
}

/// A check item, unchecked to start with, the same way.
fn toggle(id: &str, label: &str) -> Command {
    with_shortcut(Command::toggle(id, label).unchecked())
}

fn with_shortcut(c: Command) -> Command {
    match SHORTCUTS.iter().find(|(i, _)| *i == c.id()) {
        Some((_, accelerator)) => c.accelerator(accelerator),
        None => c,
    }
}

/// Every command Shard adds to app-kit's, for `platform`: the Agent items are
/// declared only where `ai_available` says so (never compiled out, so every
/// branch is tested everywhere).
pub fn commands(platform: Platform) -> Vec<Command> {
    let ai = ai_available(platform);
    let file = |id, label, section| item(id, label).menu(MenuName::File).section(section);
    let edit = |id, label| item(id, label).menu(MenuName::Edit).section(1);
    let view = |id, label, section| item(id, label).menu(MenuName::View).section(section);
    let effect = |id, label| item(id, label).domain("Effect").section(1);
    let track = |id, label, section| item(id, label).domain("Track").section(section);
    let clip = |id, label| item(id, label).domain("Clip").section(0);
    let pattern = |id, label, section| item(id, label).domain("Pattern").section(section);
    let mut all = vec![
        // First of Shard's File items, under app-kit's New, Open… and Open
        // Recent: app-kit places an app's items after its own, so "straight
        // after New" would take a change there.
        file("file-new-patch", "New Patch", 1),
        file("file-reset-sound", "Reset Sound", 1),
        file("file-add-material", "Import…", 1),
        file(RECORD_TAKE, RECORD_TITLE, 1),
        file(ARM_TAKE, ARM_TITLE, 1),
        // Regions in the patch view's waveform (row 49): Extract writes the
        // selected one to a new WAV in Materials; Detect marks the material's
        // transients. Shift+Cmd+E is the menu standard's Export.
        file("file-extract-region", "Extract Region", 1),
        file("file-detect-regions", "Detect Regions", 1),
        // The menu standard's Edit-level commands, ids reserved there (and
        // Rename beside them), on the selection. Delete has no key in the menu: a bare Backspace there
        // would be taken from every text field. The scene view's patch row
        // and the selected effect take Backspace themselves.
        edit("edit.rename", "Rename"),
        edit("edit.duplicate", "Duplicate"),
        edit("edit.delete", "Delete"),
        view("view-tracker", "Track", 0),
        view("view-soundscape", "Patch", 0),
        view("view-inspector", "Grain Inspector", 1),
        // Time zoom on the timeline or the material waveform, greyed when
        // neither is shown.
        view("view-zoom-in", "Zoom In", 2),
        view("view-zoom-out", "Zoom Out", 2),
        view("view-zoom-fit", "Fit in Window", 2),
        // How the timeline draws (epic 64), checked as chosen. Track view only.
        toggle("view-ruler-seconds", "Ruler in Seconds")
            .menu(MenuName::View)
            .section(3),
        toggle("view-repeat-marks", "Repeats as Marks")
            .menu(MenuName::View)
            .section(3),
        // The Track view's two halves: folded away, and swapped.
        toggle("view-collapse-song", "Collapse Song")
            .menu(MenuName::View)
            .section(4),
        toggle("view-collapse-editor", "Collapse Editor")
            .menu(MenuName::View)
            .section(4),
        toggle("view-swap-panes", "Swap Song and Editor")
            .menu(MenuName::View)
            .section(4),
    ];
    if ai {
        // The session and the agent's log, in a folder, for looking into a run.
        all.push(file(SAVE_AGENT_SESSION, "Save Agent Session", 1));
        // Shows and hides the agent panel, checked while it shows.
        all.push(toggle(VIEW_AGENT, "Agent").menu(MenuName::View).section(1));
    }
    // The process lane's palette (`design/effect-palette.md`).
    for kind in Kind::ALL {
        all.push(
            item(&format!("{FX_ADD_PREFIX}{}", kind.name()), kind.label())
                .domain("Effect")
                .section(0)
                .submenu("Add Effect"),
        );
    }
    all.extend([
        effect("fx-remove", "Remove Effect"),
        effect("fx-earlier", "Move Earlier"),
        effect("fx-later", "Move Later"),
        // The tracks (epic 28): one domain menu for the collection, Add ▸
        // first with its kinds, then Remove on the selected track, greyed for
        // the last one. Before Pattern, which edits the selected track.
        track(TRACK_ADD_MELODY, "Melody", 0).submenu("Add Track"),
        track(TRACK_ADD_DRUMS, "Drums", 0).submenu("Add Track"),
        track("track.remove", "Remove Track", 1),
        // Mute and solo the selected track, checked as it is pressed. They
        // land on the next bar, and are not edits (story c).
        toggle("track.mute", "Mute").domain("Track").section(2),
        toggle("track.solo", "Solo").domain("Track").section(2),
        // What the selected track's clips draw (epic 64): checked, their
        // notes; unchecked, the pattern's name alone.
        toggle("track.clip-contents", "Show Clip Contents")
            .domain("Track")
            .section(4),
        // The selected drums track's lanes (epic 49, story b2), on the lane
        // selected in its grid, all in one Kit submenu (Georg, 2026-10-30).
        // Edit > Rename and Delete take a selected lane as well. No chords:
        // the standard's Move Earlier/Later chord is Opt+Up/Down, which this
        // app has not adopted (Move Effect takes Cmd+Opt+Up/Down).
        track("lane.add", "Add Lane", 3).submenu("Kit"),
        track("lane.rename", "Rename Lane", 3).submenu("Kit"),
        track("lane.remove", "Remove Lane", 3).submenu("Kit"),
        track("lane.move-up", "Move Lane Up", 3).submenu("Kit"),
        track("lane.move-down", "Move Lane Down", 3).submenu("Kit"),
        // The timeline's clips (epic 64): Add Clip at the playhead on the
        // selected track, the others on the selected clip. No chords; Edit's
        // Duplicate and Delete take a clip too.
        clip("clip.add", "Add Clip"),
        clip("clip.make-unique", "Make Unique"),
        clip("clip.loop", "Loop Clip"),
        // The tracker's bar commands, on the step last focused.
        pattern("pattern-copy", "Copy Bar", 0),
        pattern("pattern-paste", "Paste Bar", 0),
        pattern("pattern-repeat", "Repeat Bar", 0),
        pattern("pattern-duplicate", "Double Pattern", 0),
        pattern("pattern-clear", "Clear Bar", 0),
        pattern("pattern-up", "Transpose Up", 1),
        pattern("pattern-down", "Transpose Down", 1),
        pattern("pattern-octave-up", "Transpose Up an Octave", 1),
        pattern("pattern-octave-down", "Transpose Down an Octave", 1),
        pattern("pattern-rotate-back", "Rotate Earlier", 2),
        pattern("pattern-rotate-forward", "Rotate Later", 2),
    ]);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_add_id_is_the_prefix_and_the_kinds_name() {
        // The webview strips the prefix and hands the rest to `fx_add`, which
        // reads it with `Kind::from_name`; the two must agree.
        for kind in Kind::ALL {
            let id = format!("{FX_ADD_PREFIX}{}", kind.name());
            assert_eq!(
                Kind::from_name(id.strip_prefix(FX_ADD_PREFIX).unwrap()),
                Some(kind)
            );
        }
    }

    #[test]
    fn the_menu_config_parses() {
        preset_app_kit::MenuConfig::parse(MENU_CONFIG).expect("menu.toml is valid");
    }

    /// What app-kit and macOS bind in the menu bar before Shard adds anything:
    /// New, Open, Save, Save As, Close, Undo, Redo, Settings, Quit, Hide, Hide
    /// Others, Minimise, Full Screen, Cut, Copy, Paste and Select All.
    const BUILT_IN: &[&str] = &[
        "CmdOrCtrl+N",
        "CmdOrCtrl+O",
        "CmdOrCtrl+S",
        "CmdOrCtrl+Shift+S",
        "CmdOrCtrl+Z",
        "CmdOrCtrl+Shift+Z",
        "CmdOrCtrl+,",
        "CmdOrCtrl+Q",
        "CmdOrCtrl+H",
        "CmdOrCtrl+Alt+H",
        "CmdOrCtrl+M",
        "CmdOrCtrl+W",
        "CmdOrCtrl+Ctrl+F",
        "CmdOrCtrl+X",
        "CmdOrCtrl+C",
        "CmdOrCtrl+V",
        "CmdOrCtrl+A",
    ];

    #[test]
    fn effect_order_is_opt_up_and_down() {
        let chord = |id: &str| SHORTCUTS.iter().find(|(i, _)| *i == id).map(|(_, a)| *a);
        assert_eq!(chord("fx-earlier"), Some("Alt+Up"));
        assert_eq!(chord("fx-later"), Some("Alt+Down"));
    }

    #[test]
    fn no_two_commands_share_an_accelerator_or_an_id() {
        let table = commands(Platform::MacOs);
        let ids: Vec<&str> = table.iter().map(|c| c.id()).collect();
        for (n, id) in ids.iter().enumerate() {
            assert!(!ids[n + 1..].contains(id), "{id} twice");
        }
        let mut taken: Vec<&str> = BUILT_IN.to_vec();
        for (id, accelerator) in SHORTCUTS {
            assert!(ids.contains(id), "{id} has a shortcut but no command");
            assert!(
                !taken.contains(accelerator),
                "{id} takes {accelerator}, which is taken"
            );
            taken.push(accelerator);
        }
    }

    fn ids(platform: Platform) -> Vec<String> {
        commands(platform)
            .iter()
            .map(|c| c.id().to_string())
            .collect()
    }

    #[test]
    fn windows_and_linux_menus_have_no_agent_items_and_keep_the_rest() {
        let mac = ids(Platform::MacOs);
        for platform in [Platform::Windows, Platform::Linux] {
            let ids = ids(platform);
            assert!(!ids.iter().any(|i| i == VIEW_AGENT));
            assert!(!ids.iter().any(|i| i == SAVE_AGENT_SESSION));
            // Everything else is still there, in the same order.
            let rest: Vec<_> = mac
                .iter()
                .filter(|i| *i != VIEW_AGENT && *i != SAVE_AGENT_SESSION)
                .cloned()
                .collect();
            assert_eq!(ids, rest);
            assert!(ids.iter().any(|i| i == "file-new-patch"));
            assert!(ids.iter().any(|i| i == "view-tracker"));
        }
    }

    #[test]
    fn the_macos_menu_has_the_agent_items() {
        let ids = ids(Platform::MacOs);
        assert!(ids.iter().any(|i| i == VIEW_AGENT));
        assert!(ids.iter().any(|i| i == SAVE_AGENT_SESSION));
    }
}

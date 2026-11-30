//! The Paragon family's finish: OBSIDIAN (dark) or AURORA (light), one choice for every Paragon app.
//!
//! The Python family apps (PR7-Z, PR7-W, ... `finish.py`) keep it in `HKEY_CURRENT_USER\Software\Paragon\Family`
//! ("Finish" = `obsidian` | `aurora`) on Windows and in `~/.config/paragon/family-finish` elsewhere;
//! `PARAGON_FAMILY_FILE` points it at a file instead (tests). Every app reads it at start-up and every couple of
//! seconds, and writes it when the user switches, so switching in one app switches them all, open ones included.
//!
//! Here the finish is the appearance mode: OBSIDIAN = the dark mode, AURORA = the light mode. The theme each
//! mode shows stays the user's choice (OBSIDIAN and AURORA by default), so a family switch never throws away a
//! theme picked in Preferences. Paragon Photo writes the family's finish only when it shows one of the two
//! finishes because the user switched to it here (the dark mode with OBSIDIAN, or the light one with AURORA).

use photocraft_engine::prefs::{AppearanceMode, Interface};

use crate::PhotocraftApp;

/// Seconds between looks at the family's finish (the Python apps' 2 s timer).
const CHECK_EVERY: f64 = 2.0;

/// One of the family's two finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Obsidian,
    Aurora,
}

impl Finish {
    /// The name the family saves.
    pub fn name(self) -> &'static str {
        match self {
            Finish::Obsidian => "obsidian",
            Finish::Aurora => "aurora",
        }
    }

    /// A saved name read back (case and surrounding space don't matter, as in `finish.py`).
    pub fn parse(text: &str) -> Option<Finish> {
        match text.trim().to_ascii_lowercase().as_str() {
            "obsidian" => Some(Finish::Obsidian),
            "aurora" => Some(Finish::Aurora),
            _ => None,
        }
    }

    fn mode(self) -> AppearanceMode {
        match self {
            Finish::Obsidian => AppearanceMode::Dark,
            Finish::Aurora => AppearanceMode::Light,
        }
    }
}

/// The finish the interface shows, if it is one of the family's: the dark mode with OBSIDIAN or the light mode
/// with AURORA. `None` for any other theme, and for the automatic mode (the system decides there).
pub fn shown(interface: &Interface) -> Option<Finish> {
    match interface.appearance_mode {
        AppearanceMode::Dark if interface.dark_theme == crate::theme::OBSIDIAN => Some(Finish::Obsidian),
        AppearanceMode::Light if interface.light_theme == crate::theme::AURORA => Some(Finish::Aurora),
        _ => None,
    }
}

/// Where the finish lives when it's a file: `PARAGON_FAMILY_FILE`, else `~/.config/paragon/family-finish` off
/// Windows. `None` on Windows (the registry) and where there is no home folder.
fn file() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("PARAGON_FAMILY_FILE").filter(|p| !p.is_empty()) {
        return Some(path.into());
    }
    if cfg!(target_os = "windows") {
        return None;
    }
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    Some(std::path::Path::new(&home).join(".config").join("paragon").join("family-finish"))
}

#[cfg(target_os = "windows")]
const KEY: &str = r"Software\Paragon\Family";

/// The family's finish, or `None` when no app has chosen one yet (or it can't be read).
pub fn get() -> Option<Finish> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    match file() {
        Some(path) => read_file(&path),
        None => registry_get(),
    }
}

fn read_file(path: &std::path::Path) -> Option<Finish> {
    std::fs::read_to_string(path).ok().and_then(|text| Finish::parse(&text))
}

fn write_file(path: &std::path::Path, finish: Finish) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, finish.name())
}

/// Saves the family's finish (every family app follows within a couple of seconds). A failure leaves the finish
/// this app's own: there is nothing the user could do about it, so it is only logged.
pub fn set(finish: Finish) {
    if cfg!(target_arch = "wasm32") || get() == Some(finish) {
        return;
    }
    let result = match file() {
        Some(path) => write_file(&path, finish),
        None => registry_set(finish),
    };
    if let Err(err) = result {
        log::warn!("Paragon family finish: could not save {}: {err}", finish.name());
    }
}

#[cfg(target_os = "windows")]
fn registry_get() -> Option<Finish> {
    use winsafe::{HKEY, RegistryValue, co};
    match HKEY::CURRENT_USER.RegGetValue(Some(KEY), Some("Finish"), co::RRF::RT_REG_SZ).ok()? {
        RegistryValue::Sz(text) => Finish::parse(&text),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
fn registry_get() -> Option<Finish> {
    None
}

#[cfg(target_os = "windows")]
fn registry_set(finish: Finish) -> std::io::Result<()> {
    use winsafe::{HKEY, RegistryValue};
    // RegSetKeyValue creates the key when no family app has made it yet.
    HKEY::CURRENT_USER
        .RegSetKeyValue(Some(KEY), Some("Finish"), RegistryValue::Sz(finish.name().to_owned()))
        .map_err(|e| std::io::Error::other(e.to_string()))
}

#[cfg(not(target_os = "windows"))]
fn registry_set(_finish: Finish) -> std::io::Result<()> {
    Ok(())
}

/// What a look decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing to do.
    Idle,
    /// Another app switched the family (or it's the start): show this finish.
    Apply(Finish),
    /// The user switched to this finish here: save it for the family.
    Save(Finish),
}

/// The follower's memory: when it last looked, the family's finish then, and the finish the app showed then.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    next_check: f64,
    started: bool,
    family: Option<Finish>,
    shown: Option<Finish>,
}

impl Watch {
    /// `true` when it is time to look again at `now` (seconds); then schedules the next look.
    fn due(&mut self, now: f64) -> bool {
        if self.started && now < self.next_check {
            return false;
        }
        self.next_check = now + CHECK_EVERY;
        true
    }

    /// Decides what to do, given the family's finish and the one the app shows now. The family wins at the start
    /// and whenever it changed since the last look; otherwise a change the user made here is saved.
    pub fn step(&mut self, family: Option<Finish>, shown: Option<Finish>) -> Step {
        let family_moved = !self.started || family != self.family;
        self.started = true;
        self.family = family;
        if family_moved {
            if let Some(finish) = family.filter(|f| shown != Some(*f)) {
                self.shown = Some(finish);
                return Step::Apply(finish);
            }
            self.shown = shown;
            return Step::Idle;
        }
        if shown == self.shown {
            return Step::Idle;
        }
        self.shown = shown;
        match shown {
            Some(finish) if family != Some(finish) => {
                self.family = Some(finish);
                Step::Save(finish)
            }
            _ => Step::Idle,
        }
    }
}

/// Whether the desktop app should follow the family (`Services::family_finish`): yes, unless it runs on a settings
/// folder of its own (`PHOTOCRAFT_CONFIG_DIR`: tests, agents) without `PARAGON_FAMILY_FILE` saying where the
/// family's finish is, so a test run never flips the user's real finish.
pub fn wanted() -> bool {
    std::env::var_os("PARAGON_FAMILY_FILE").is_some_and(|p| !p.is_empty())
        || std::env::var_os("PHOTOCRAFT_CONFIG_DIR").is_none_or(|p| p.is_empty())
}

/// Once per frame: every couple of seconds, follows the family's finish or saves the user's switch.
pub fn tick(app: &mut PhotocraftApp, now: f64) {
    if !app.services.family_finish || !app.family_finish.due(now) {
        return;
    }
    let family = get();
    let showing = shown(&app.session.prefs().interface);
    let step = app.family_finish.step(family, showing);
    act(app, step);
}

/// Carries out a look's decision: a family switch changes the appearance mode (the theme sync shows that mode's
/// theme in the same frame), a switch made here is saved.
fn act(app: &mut PhotocraftApp, step: Step) {
    match step {
        Step::Idle => {}
        Step::Apply(finish) => app.session.edit_prefs(|p| p.interface.appearance_mode = finish.mode()),
        Step::Save(finish) => set(finish),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface(mode: AppearanceMode, dark: &str, light: &str) -> Interface {
        Interface { appearance_mode: mode, dark_theme: dark.into(), light_theme: light.into(), ..Interface::default() }
    }

    #[test]
    fn names_read_back_as_the_python_apps_write_them() {
        assert_eq!(Finish::parse(" Aurora\n"), Some(Finish::Aurora));
        assert_eq!(Finish::parse("obsidian"), Some(Finish::Obsidian));
        assert_eq!(Finish::parse("breeze"), None);
        assert_eq!(Finish::parse(Finish::Aurora.name()), Some(Finish::Aurora));
    }

    #[test]
    fn only_the_family_themes_in_their_own_mode_count_as_a_finish() {
        use crate::theme::{AURORA, OBSIDIAN};
        assert_eq!(shown(&interface(AppearanceMode::Dark, OBSIDIAN, AURORA)), Some(Finish::Obsidian));
        assert_eq!(shown(&interface(AppearanceMode::Light, OBSIDIAN, AURORA)), Some(Finish::Aurora));
        assert_eq!(shown(&interface(AppearanceMode::Dark, "craft.breeze", AURORA)), None);
        assert_eq!(shown(&interface(AppearanceMode::Auto, OBSIDIAN, AURORA)), None);
    }

    #[test]
    fn the_family_wins_at_the_start_and_when_another_app_switches() {
        let mut w = Watch::default();
        assert_eq!(w.step(Some(Finish::Aurora), Some(Finish::Obsidian)), Step::Apply(Finish::Aurora));
        assert_eq!(w.step(Some(Finish::Aurora), Some(Finish::Aurora)), Step::Idle);
        assert_eq!(w.step(Some(Finish::Obsidian), Some(Finish::Aurora)), Step::Apply(Finish::Obsidian));
        // No family finish yet: nothing changes and nothing is written at the start.
        let mut fresh = Watch::default();
        assert_eq!(fresh.step(None, Some(Finish::Obsidian)), Step::Idle);
        assert_eq!(fresh.step(None, Some(Finish::Obsidian)), Step::Idle);
    }

    #[test]
    fn a_switch_made_here_is_saved_once_and_other_themes_never_are() {
        let mut w = Watch::default();
        assert_eq!(w.step(Some(Finish::Obsidian), Some(Finish::Obsidian)), Step::Idle);
        assert_eq!(w.step(Some(Finish::Obsidian), Some(Finish::Aurora)), Step::Save(Finish::Aurora));
        assert_eq!(w.step(Some(Finish::Aurora), Some(Finish::Aurora)), Step::Idle); // our own write read back
        assert_eq!(w.step(Some(Finish::Aurora), None), Step::Idle); // Breeze Light chosen: not a finish
        let mut none = Watch::default();
        assert_eq!(none.step(None, Some(Finish::Obsidian)), Step::Idle);
        assert_eq!(none.step(None, Some(Finish::Aurora)), Step::Save(Finish::Aurora)); // the first app to choose
    }

    #[test]
    fn a_family_switch_changes_the_mode_and_keeps_each_mode_theme() {
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::services::Services::default());
        assert!(!app.services.family_finish); // tests never follow the real finish
        assert_eq!(shown(&app.session.prefs().interface), Some(Finish::Obsidian)); // the defaults
        act(&mut app, Step::Apply(Finish::Aurora));
        assert_eq!(app.session.prefs().interface.appearance_mode, AppearanceMode::Light);
        assert_eq!(shown(&app.session.prefs().interface), Some(Finish::Aurora));
        app.session.edit_prefs(|p| p.interface.dark_theme = "craft.breeze".into()); // a theme picked here
        act(&mut app, Step::Apply(Finish::Obsidian));
        assert_eq!(app.session.prefs().interface.appearance_mode, AppearanceMode::Dark);
        assert_eq!(app.session.prefs().interface.dark_theme, "craft.breeze"); // kept
        // The service off: a tick does nothing, however long it runs.
        tick(&mut app, 0.0);
        tick(&mut app, 10.0);
        assert_eq!(app.session.prefs().interface.appearance_mode, AppearanceMode::Dark);
    }

    #[test]
    fn looks_every_two_seconds() {
        let mut w = Watch::default();
        assert!(w.due(0.0));
        w.step(None, None);
        assert!(!w.due(1.5));
        assert!(w.due(2.0));
    }

    #[test]
    fn the_file_is_read_and_written_as_finish_py_does() {
        let dir = std::env::temp_dir().join(format!("pp-family-finish-{}", std::process::id()));
        let path = dir.join("sub").join("family-finish");
        assert_eq!(read_file(&path), None);
        assert!(write_file(&path, Finish::Aurora).is_ok()); // makes the folder, as finish.py does
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some("aurora"));
        assert!(std::fs::write(&path, "OBSIDIAN\n").is_ok());
        assert_eq!(read_file(&path), Some(Finish::Obsidian));
        assert!(std::fs::remove_dir_all(&dir).is_ok());
    }
}

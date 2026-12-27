//! One app ID: the installed desktop file's name (spec LX-D8).
//!
//! On Wayland a window names its app with an ID, and docks, bars and the overview look for
//! `<id>.desktop` to find the icon and the name. GTK 3 takes the ID from the program name,
//! which is the binary's (`oxitide-app`), while the deb and the AUR package install
//! `OxiTide.desktop` (the AUR's was `oxitide.desktop` before 2.0). X11 has no such trouble: `StartupWMClass` in the desktop
//! file names the binary, so the program name stays as it is there.

use crate::identity::DESKTOP_ENTRIES;

/// The desktop file the deep-link plugin writes for `tidal://`. It has no icon, so a window
/// gains nothing from its name.
const HANDLER: &str = "oxitide-app-handler";

/// Whether GDK will open its window on Wayland: it tries Wayland before X11 unless
/// `GDK_BACKEND` puts X11 first (Tauri's AppImage does).
fn on_wayland(var: impl Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| var(name).filter(|value| !value.is_empty());
    let wayland_first = set("GDK_BACKEND").is_none_or(|backends| {
        let first = backends.split(',').next().unwrap_or_default().trim();
        first == "wayland" || first == "*"
    });
    wayland_first && super::session::wayland(&var)
}

/// The program name a Wayland window needs, or `None` to keep the binary's.
fn program_name(wayland: bool, installed: impl Fn(&str) -> bool) -> Option<&'static str> {
    if !wayland {
        return None;
    }
    DESKTOP_ENTRIES
        .iter()
        .copied()
        .find(|name| *name != HANDLER && installed(name))
}

/// The app ID to give the desktop portal: it takes only one with an installed desktop file.
pub fn installed() -> Option<&'static str> {
    program_name(true, desktop_file_installed)
}

/// Names the program after its desktop file in a Wayland session. Called once at the start
/// of `main`, before GTK starts.
pub fn set_program_name() {
    let wayland = on_wayland(|name| std::env::var(name).ok());
    if let Some(name) = program_name(wayland, desktop_file_installed) {
        glib::set_prgname(Some(name));
    }
}

/// Whether `<name>.desktop` is installed in an XDG `applications` directory
/// (`$XDG_DATA_HOME`, then `$XDG_DATA_DIRS`, with the spec's defaults).
pub fn desktop_file_installed(name: &str) -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".local/share"))
        });
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    home.into_iter()
        .chain(
            system
                .split(':')
                .filter(|dir| !dir.is_empty())
                .map(std::path::PathBuf::from),
        )
        .any(|dir| {
            dir.join("applications")
                .join(format!("{name}.desktop"))
                .is_file()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(vars: &[(&str, &str)]) -> bool {
        on_wayland(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn a_wayland_session_is_told_by_its_display_or_its_type() {
        assert!(session(&[("WAYLAND_DISPLAY", "wayland-1")]));
        assert!(session(&[("XDG_SESSION_TYPE", "wayland")]));
        assert!(!session(&[("XDG_SESSION_TYPE", "x11"), ("DISPLAY", ":0")]));
        assert!(!session(&[("WAYLAND_DISPLAY", "")]));
        assert!(!session(&[]));
    }

    /// The AppImage's window is an X11 one in a Wayland session too.
    #[test]
    fn gdk_s_own_choice_of_backend_wins() {
        let wayland = ("WAYLAND_DISPLAY", "wayland-0");
        assert!(!session(&[wayland, ("GDK_BACKEND", "x11")]));
        assert!(!session(&[wayland, ("GDK_BACKEND", "x11,wayland")]));
        assert!(session(&[wayland, ("GDK_BACKEND", "wayland,x11")]));
        assert!(session(&[wayland, ("GDK_BACKEND", "*")]));
        assert!(session(&[wayland, ("GDK_BACKEND", "")]));
    }

    #[test]
    fn the_name_is_the_installed_package_s_desktop_file() {
        let [bundle, package, handler] = DESKTOP_ENTRIES else {
            panic!("three names: the bundle's, the package's, the handler's");
        };
        assert_eq!(*handler, HANDLER);
        assert_eq!(program_name(true, |name| name == *bundle), Some(*bundle));
        assert_eq!(program_name(true, |name| name == *package), Some(*package));
        assert_eq!(program_name(true, |_| true), Some(*bundle));
        assert_eq!(program_name(true, |name| name == *handler), None);
        assert_eq!(program_name(true, |_| false), None);
        assert_eq!(program_name(false, |_| true), None);
    }
}

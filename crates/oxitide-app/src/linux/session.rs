//! Which kind of session the app runs in.

/// Whether the desktop session is a Wayland one, whatever GDK draws with: an X11 app (Tauri's
/// AppImage) in a Wayland session has the session's limits too, such as no global key grabs.
pub fn is_wayland() -> bool {
    wayland(|name| std::env::var(name).ok())
}

pub(super) fn wayland(var: impl Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| var(name).filter(|value| !value.is_empty());
    set("WAYLAND_DISPLAY").is_some()
        || set("XDG_SESSION_TYPE").is_some_and(|kind| kind == "wayland")
}

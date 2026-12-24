//! The desktop's accent colour (spec LX-D13, LX-D14, LX-D16), followed live.
//!
//! 1. **The portal's `accent-color`:** GNOME, KDE and Cinnamon report one.
//! 2. **GTK's named colours** where it does not (Hyprland, niri). That is also where matugen
//!    and its kind write theirs. A running GTK 3 app never reads its user files again (spec
//!    F5), so they are read here, into a provider of our own.
//!
//! Where `GTK_THEME` is set, GTK's colours are not the user's: Tauri's AppImage does that.

use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use futures_util::StreamExt;
use glib::translate::ToGlibPtr;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use tauri::AppHandle;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Proxy;

use super::portal::{connect, proxy, PORTAL_PATH};
use crate::system_accent::Rgb;

const SETTINGS: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "accent-color";
/// The theme tools write several files in a row.
const SETTLE: Duration = Duration::from_millis(150);
/// libadwaita's name first: adw-gtk3 and the matugen templates have it.
const NAMES: [&str; 2] = ["accent_bg_color", "theme_selected_bg_color"];

struct Found {
    portal: Option<Rgb>,
    gtk: Option<Rgb>,
}

static FOUND: Mutex<Found> = Mutex::new(Found {
    portal: None,
    gtk: None,
});

/// Keeps what one source says now, and passes on the first that has an accent.
fn found(app: &AppHandle, keep: impl FnOnce(&mut Found)) {
    let accent = {
        let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
        keep(&mut found);
        found.portal.or(found.gtk)
    };
    crate::system_accent::changed(app, accent);
}

/// Reads both sources and follows them from then on.
pub async fn start(app: &AppHandle) {
    let (done, answer) = tokio::sync::oneshot::channel();
    let main = app.clone();
    let _ = app.run_on_main_thread(move || {
        follow_gtk(&main);
        let _ = done.send(());
    });
    let _ = answer.await;
    let (done, answer) = tokio::sync::oneshot::channel();
    let task = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = follow_portal(&task, done).await {
            tracing::debug!(target: "accent", "no accent from the portal: {e}");
            found(&task, |found| found.portal = None);
        }
    });
    let _ = answer.await;
}

/// `done` hears of the first answer, or is dropped with the error.
async fn follow_portal(
    app: &AppHandle,
    done: tokio::sync::oneshot::Sender<()>,
) -> zbus::Result<()> {
    let connection = connect().await?;
    let settings = proxy(&connection, PORTAL_PATH, SETTINGS).await?;
    let mut changes = settings.receive_signal("SettingChanged").await?;
    let mut owner = settings.receive_owner_changed().await?;
    let accent = read_portal(&settings).await?;
    found(app, |found| found.portal = accent);
    let _ = done.send(());
    loop {
        tokio::select! {
            Some(message) = changes.next() => {
                let body = message.body();
                let Ok((namespace, key, value)) = body.deserialize::<(&str, &str, Value)>() else {
                    continue;
                };
                if namespace == NAMESPACE && key == KEY {
                    let accent = portal_color(&value);
                    found(app, |found| found.portal = accent);
                }
            }
            // The portal restarted, perhaps with another backend.
            Some(Some(_)) = owner.next() => {
                if let Ok(accent) = read_portal(&settings).await {
                    found(app, |found| found.portal = accent);
                }
            }
            else => return Ok(()),
        }
    }
}

/// `None` when the desktop has no accent; an error when there is no such portal.
async fn read_portal(settings: &Proxy<'_>) -> zbus::Result<Option<Rgb>> {
    let mut answer = settings.call_method("ReadOne", &(NAMESPACE, KEY)).await;
    if answer.is_err() {
        // Before version 2 of the interface; its value is wrapped twice.
        answer = settings.call_method("Read", &(NAMESPACE, KEY)).await;
    }
    match answer {
        Ok(message) => Ok(portal_color(&*message.body().deserialize::<OwnedValue>()?)),
        Err(zbus::Error::MethodError(name, _, _))
            if name.as_str() == "org.freedesktop.portal.Error.NotFound" =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Three numbers from 0 to 1. Anything outside means that no accent is set.
fn portal_color(value: &Value) -> Option<Rgb> {
    let mut value = value;
    while let Value::Value(inner) = value {
        value = inner;
    }
    let Value::Structure(parts) = value else {
        return None;
    };
    let [Value::F64(r), Value::F64(g), Value::F64(b)] = parts.fields() else {
        return None;
    };
    let channel = |v: f64| (0.0..=1.0).contains(&v).then(|| (v * 255.0).round() as u8);
    Some((channel(*r)?, channel(*g)?, channel(*b)?))
}

thread_local! {
    /// Watches the user's GTK files for the app's life.
    static WATCH: RefCell<Option<gio::FileMonitor>> = const { RefCell::new(None) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// Main thread only.
fn follow_gtk(app: &AppHandle) {
    if std::env::var_os("GTK_THEME").is_some_and(|theme| !theme.is_empty()) {
        return;
    }
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    let accent = read_gtk();
    found(app, |found| found.gtk = accent);
    for name in ["gtk-theme-name", "gtk-application-prefer-dark-theme"] {
        let app = app.clone();
        settings.connect_notify_local(Some(name), move |_, _| read_gtk_soon(&app));
    }
    // GLib looks for a folder that is not there every few seconds, so only for one that is.
    let folder = user_folder();
    if !folder.is_dir() {
        return;
    }
    let watch = gio::File::for_path(folder)
        .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE);
    match watch {
        Ok(watch) => {
            let app = app.clone();
            watch.connect_changed(move |_, _, _, _| read_gtk_soon(&app));
            WATCH.set(Some(watch));
        }
        Err(e) => tracing::debug!(target: "accent", "cannot watch the GTK folder: {e}"),
    }
}

fn read_gtk_soon(app: &AppHandle) {
    if PENDING.replace(true) {
        return;
    }
    let app = app.clone();
    glib::timeout_add_local_once(SETTLE, move || {
        PENDING.set(false);
        let accent = read_gtk();
        found(&app, |found| found.gtk = accent);
    });
}

fn user_folder() -> PathBuf {
    glib::user_config_dir().join("gtk-3.0")
}

/// A stylesheet with whatever GTK understands of it. The tools write for GTK 4 as well, and
/// asked for the error, as the safe call does, GTK 3 empties the provider at the first line it
/// does not know.
fn load(file: &Path) -> gtk::CssProvider {
    let provider = gtk::CssProvider::new();
    // Else GTK prints every such line, at every change.
    provider.connect_parsing_error(|_, _, _| {});
    if let Ok(path) = CString::new(file.as_os_str().as_bytes()) {
        // SAFETY: a live provider and a NUL-terminated path; no error is asked for.
        unsafe {
            gtk::ffi::gtk_css_provider_load_from_path(
                provider.to_glib_none().0,
                path.as_ptr(),
                std::ptr::null_mut(),
            );
        }
    }
    provider
}

fn read_gtk() -> Option<Rgb> {
    let path = gtk::WidgetPath::new();
    path.append_type(gtk::Window::static_type());
    let style = gtk::StyleContext::new();
    style.set_path(&path);
    let file = user_folder().join("gtk.css");
    if file.is_file() {
        style.add_provider(&load(&file), gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
    }
    NAMES
        .iter()
        .find_map(|name| style.lookup_color(name))
        .map(|color| rgb(&color))
}

fn rgb(color: &gdk::RGBA) -> Rgb {
    let channel = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (
        channel(color.red()),
        channel(color.green()),
        channel(color.blue()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portal_s_accent_is_three_numbers_from_0_to_1() {
        let color = |r: f64, g: f64, b: f64| portal_color(&Value::from((r, g, b)));
        assert_eq!(color(0.121569, 0.619608, 0.870588), Some((31, 158, 222)));
        assert_eq!(color(0.0, 1.0, 0.0), Some((0, 255, 0)));
        // Out of range is how a desktop says that none is set.
        assert_eq!(color(-1.0, -1.0, -1.0), None);
        assert_eq!(color(0.5, 1.2, 0.5), None);
        assert_eq!(portal_color(&Value::from(1u32)), None);
    }

    #[test]
    fn an_older_portal_wraps_the_value_twice() {
        let wrapped = Value::Value(Box::new(Value::from((1.0f64, 0.0f64, 0.0f64))));
        assert_eq!(portal_color(&wrapped), Some((255, 0, 0)));
    }
}

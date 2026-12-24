//! The desktop's colours (spec LX-D13 to LX-D16), followed live: its accent, and the set that
//! Studio's Desktop tone is made from (`desktop_tone.rs`). The first source that has a colour
//! gives it:
//!
//! 1. **The colour file,** `colors.toml` beside the config, for those who theme their desktop.
//! 2. **The portal's `accent-color`:** GNOME, KDE and Cinnamon report one. Only the accent.
//! 3. **KDE's `kdeglobals`,** in a Plasma session.
//! 4. **GTK's named colours,** where matugen and its kind write theirs too. A running GTK 3 app
//!    never reads its user files again (spec F5), so they are read here, into a provider of our
//!    own.
//!
//! Where `GTK_THEME` is set, GTK's colours are not the user's: Tauri's AppImage does that.
//!
//! Nothing is read or followed before something asks ([`start`]).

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
use tauri::{AppHandle, Emitter, Manager};
use zbus::zvariant::{OwnedValue, Value};
use zbus::Proxy;

use super::portal::{connect, proxy, PORTAL_PATH};
use crate::desktop_tone::{self, ColorSource, Colors, DesktopColors};
use crate::state::AppState;
use crate::system_accent::Rgb;

const SETTINGS: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const ACCENT: &str = "accent-color";
const SCHEME: &str = "color-scheme";
/// The theme tools write several files in a row.
const SETTLE: Duration = Duration::from_millis(150);
/// What each source says now.
struct Found {
    source: ColorSource,
    file: Colors,
    /// Why the file was not understood; `file` keeps what it said before.
    problem: Option<String>,
    portal_accent: Option<Rgb>,
    /// The portal's `color-scheme`, which picks the file's table.
    portal_dark: Option<bool>,
    kde: Colors,
    gtk: Colors,
    /// What the UI was told last.
    told: Option<DesktopColors>,
}

const NOTHING: Colors = Colors {
    background: None,
    surface: None,
    text: None,
    text_muted: None,
    line: None,
    accent: None,
    error: None,
    success: None,
    warning: None,
    dark: None,
};

static FOUND: Mutex<Found> = Mutex::new(Found {
    source: ColorSource::Auto,
    file: NOTHING,
    problem: None,
    portal_accent: None,
    portal_dark: None,
    kde: NOTHING,
    gtk: NOTHING,
    told: None,
});
static STARTED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

impl Found {
    /// The sources that count, the first one winning.
    fn chosen(&self) -> Vec<Colors> {
        match self.source {
            ColorSource::File => vec![self.file],
            ColorSource::Kde => vec![self.kde],
            ColorSource::Gtk => vec![self.gtk],
            ColorSource::Auto => {
                let portal = Colors {
                    accent: self.portal_accent,
                    ..NOTHING
                };
                let mut all = vec![self.file, portal];
                all.extend(in_plasma().then_some(self.kde));
                all.push(self.gtk);
                all
            }
        }
    }

    fn describe(&self) -> DesktopColors {
        let has = |source, colors: &Colors| colors.background.map(|_| source);
        DesktopColors {
            tone: desktop_tone::fit(&desktop_tone::merged(&self.chosen())),
            sources: [
                has(ColorSource::Gtk, &self.gtk),
                has(ColorSource::Kde, &self.kde),
                has(ColorSource::File, &self.file),
            ]
            .into_iter()
            .flatten()
            .collect(),
            chosen: self.source,
            file: shown_path(),
            problem: self.problem.clone(),
        }
    }
}

fn state() -> std::sync::MutexGuard<'static, Found> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner())
}

/// Keeps what a source says now, and tells the UI what comes of it.
fn found(app: &AppHandle, keep: impl FnOnce(&mut Found)) {
    let (accent, news) = {
        let mut found = state();
        keep(&mut found);
        let accent = desktop_tone::merged(&found.chosen()).accent;
        let now = found.describe();
        let news = (found.told.as_ref() != Some(&now)).then(|| now.clone());
        found.told = Some(now);
        (accent, news)
    };
    crate::system_accent::changed(app, accent);
    if let Some(news) = news {
        let _ = app.emit(desktop_tone::EVENT, news);
    }
}

pub async fn desktop_colors(app: &AppHandle) -> DesktopColors {
    start(app).await;
    state().describe()
}

pub fn set_source(app: &AppHandle, source: ColorSource) {
    found(app, |found| found.source = source);
}

/// The Desktop tone's background, for the window's first frames. Main thread only. It asks
/// everything but the portal, which has only the accent.
pub fn background(source: ColorSource, dark: bool) -> Option<Rgb> {
    let mut now = Found {
        source,
        file: NOTHING,
        problem: None,
        portal_accent: None,
        portal_dark: Some(dark),
        kde: NOTHING,
        gtk: NOTHING,
        told: None,
    };
    read(&mut now);
    desktop_tone::background(&now.describe().tone?)
}

/// Reads the sources and follows them from then on; once.
pub async fn start(app: &AppHandle) {
    STARTED.get_or_init(|| begin(app)).await;
}

async fn begin(app: &AppHandle) {
    let (done, answer) = tokio::sync::oneshot::channel();
    let main = app.clone();
    let _ = app.run_on_main_thread(move || {
        follow_files(&main);
        let _ = done.send(());
    });
    let _ = answer.await;
    let (done, answer) = tokio::sync::oneshot::channel();
    let task = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = follow_portal(&task, done).await {
            tracing::debug!(target: "colors", "no colours from the portal: {e}");
            found(&task, |found| found.portal_accent = None);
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
    ask_portal(app, &settings).await?;
    let _ = done.send(());
    loop {
        tokio::select! {
            Some(message) = changes.next() => {
                let body = message.body();
                let Ok((namespace, key, value)) = body.deserialize::<(&str, &str, Value)>() else {
                    continue;
                };
                if namespace == NAMESPACE && key == ACCENT {
                    let accent = portal_color(&value);
                    found(app, |found| found.portal_accent = accent);
                } else if namespace == NAMESPACE && key == SCHEME {
                    let dark = portal_scheme(&value);
                    found(app, |found| {
                        found.portal_dark = dark;
                        read_file(found);
                    });
                }
            }
            // The portal restarted, perhaps with another backend.
            Some(Some(_)) = owner.next() => {
                let _ = ask_portal(app, &settings).await;
            }
            else => return Ok(()),
        }
    }
}

async fn ask_portal(app: &AppHandle, settings: &Proxy<'_>) -> zbus::Result<()> {
    let accent = portal_value(settings, ACCENT).await?;
    let scheme = portal_value(settings, SCHEME).await?;
    found(app, |found| {
        found.portal_accent = accent.as_deref().and_then(portal_color);
        found.portal_dark = scheme.as_deref().and_then(portal_scheme);
        read_file(found);
    });
    Ok(())
}

/// `None` when the desktop has no such setting; an error when there is no such portal.
async fn portal_value(settings: &Proxy<'_>, key: &str) -> zbus::Result<Option<OwnedValue>> {
    let mut answer = settings.call_method("ReadOne", &(NAMESPACE, key)).await;
    if answer.is_err() {
        // Before version 2 of the interface; its value is wrapped twice.
        answer = settings.call_method("Read", &(NAMESPACE, key)).await;
    }
    match answer {
        Ok(message) => Ok(Some(message.body().deserialize::<OwnedValue>()?)),
        Err(zbus::Error::MethodError(name, _, _))
            if name.as_str() == "org.freedesktop.portal.Error.NotFound" =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn unwrapped<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
    match value {
        Value::Value(inner) => unwrapped(inner),
        value => value,
    }
}

/// 1 prefers dark, 2 light; anything else has no preference.
fn portal_scheme(value: &Value) -> Option<bool> {
    match unwrapped(value) {
        Value::U32(1) => Some(true),
        Value::U32(2) => Some(false),
        _ => None,
    }
}

/// Three numbers from 0 to 1. Anything outside means that no accent is set.
fn portal_color(value: &Value) -> Option<Rgb> {
    let Value::Structure(parts) = unwrapped(value) else {
        return None;
    };
    let [Value::F64(r), Value::F64(g), Value::F64(b)] = parts.fields() else {
        return None;
    };
    let channel = |v: f64| (0.0..=1.0).contains(&v).then(|| (v * 255.0).round() as u8);
    Some((channel(*r)?, channel(*g)?, channel(*b)?))
}

thread_local! {
    /// Watch the files for the app's life.
    static WATCHES: RefCell<Vec<gio::FileMonitor>> = const { RefCell::new(Vec::new()) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// Main thread only.
fn follow_files(app: &AppHandle) {
    let source = app.state::<AppState>().config().linux.color_source;
    found(app, |found| {
        found.source = source;
        read(found);
    });
    if let Some(settings) = gtk::Settings::default() {
        for name in ["gtk-theme-name", "gtk-application-prefer-dark-theme"] {
            let app = app.clone();
            settings.connect_notify_local(Some(name), move |_, _| read_soon(&app));
        }
    }
    // GLib looks for a folder that is not there every few seconds, so only what lies in one that
    // is gets watched.
    let watch = |file: &Path, folder: bool| {
        let there = if folder { Some(file) } else { file.parent() };
        if !there.is_some_and(Path::is_dir) {
            return;
        }
        let what = gio::File::for_path(file);
        let flags = gio::FileMonitorFlags::WATCH_MOVES;
        let watch = if folder {
            what.monitor_directory(flags, gio::Cancellable::NONE)
        } else {
            what.monitor_file(flags, gio::Cancellable::NONE)
        };
        match watch {
            Ok(watch) => {
                let app = app.clone();
                watch.connect_changed(move |_, _, _, _| read_soon(&app));
                WATCHES.with_borrow_mut(|all| all.push(watch));
            }
            Err(e) => tracing::debug!(target: "colors", "cannot watch the theme's files: {e}"),
        }
    };
    watch(&gtk_folder(), true);
    watch(&kde_file(), false);
    if let Some(file) = color_file() {
        watch(&file, false);
    }
}

fn read_soon(app: &AppHandle) {
    if PENDING.replace(true) {
        return;
    }
    let app = app.clone();
    glib::timeout_add_local_once(SETTLE, move || {
        PENDING.set(false);
        found(&app, read);
    });
}

/// Every source but the portal. Main thread only.
fn read(found: &mut Found) {
    read_file(found);
    found.kde = std::fs::read_to_string(kde_file())
        .map(|text| desktop_tone::parse_kde(&text))
        .unwrap_or(NOTHING);
    found.gtk = read_gtk();
}

fn read_file(found: &mut Found) {
    let Some(path) = color_file() else {
        return;
    };
    let text = match std::fs::metadata(&path) {
        Err(_) => {
            // No file, or no longer: its colours go with it.
            (found.file, found.problem) = (NOTHING, None);
            return;
        }
        Ok(meta) if meta.len() > desktop_tone::FILE_LIMIT => {
            Err("the file is too large".to_string())
        }
        Ok(_) => std::fs::read_to_string(&path).map_err(|e| e.to_string()),
    };
    let dark = found.portal_dark.unwrap_or(true);
    match text.and_then(|text| desktop_tone::parse_file(&text, dark)) {
        Ok(colors) => (found.file, found.problem) = (colors, None),
        // Also a file caught half written: what it said before stays.
        Err(problem) => found.problem = Some(problem),
    }
}

fn color_file() -> Option<PathBuf> {
    Some(crate::config::config_path()?.with_file_name("colors.toml"))
}

/// The colour file's path as a person writes it.
fn shown_path() -> String {
    let path = color_file().unwrap_or_default();
    match path.strip_prefix(glib::home_dir()) {
        Ok(inside) => format!("~/{}", inside.display()),
        Err(_) => path.display().to_string(),
    }
}

fn gtk_folder() -> PathBuf {
    glib::user_config_dir().join("gtk-3.0")
}

fn kde_file() -> PathBuf {
    glib::user_config_dir().join("kdeglobals")
}

fn in_plasma() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| {
        desktops
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    })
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

fn read_gtk() -> Colors {
    if std::env::var_os("GTK_THEME").is_some_and(|theme| !theme.is_empty()) {
        return NOTHING;
    }
    let path = gtk::WidgetPath::new();
    path.append_type(gtk::Window::static_type());
    let style = gtk::StyleContext::new();
    style.set_path(&path);
    let file = gtk_folder().join("gtk.css");
    if file.is_file() {
        style.add_provider(&load(&file), gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
    }
    // libadwaita's names first: adw-gtk3 and the matugen templates have them.
    let find = |names: &[&str]| names.iter().find_map(|name| style.lookup_color(name));
    let background =
        find(&["window_bg_color", "theme_bg_color"]).map(|color| rgb(&color, (0, 0, 0)));
    // Some are see-through, and lie on the background.
    let ground = background.unwrap_or_default();
    let color = |names: &[&str]| find(names).map(|color| rgb(&color, ground));
    Colors {
        background,
        surface: color(&["view_bg_color", "theme_base_color"]),
        text: color(&["window_fg_color", "theme_fg_color"]),
        text_muted: None,
        line: color(&["borders"]),
        accent: color(&["accent_bg_color", "theme_selected_bg_color"]),
        error: color(&["error_color"]),
        success: color(&["success_color"]),
        warning: color(&["warning_color"]),
        dark: None,
    }
}

fn rgb(color: &gdk::RGBA, ground: Rgb) -> Rgb {
    let channel = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let solid = (
        channel(color.red()),
        channel(color.green()),
        channel(color.blue()),
    );
    desktop_tone::mixed(solid, ground, color.alpha().clamp(0.0, 1.0) as f32)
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
    fn the_portal_s_scheme_is_dark_light_or_no_matter() {
        assert_eq!(portal_scheme(&Value::from(1u32)), Some(true));
        assert_eq!(portal_scheme(&Value::from(2u32)), Some(false));
        assert_eq!(portal_scheme(&Value::from(0u32)), None);
    }

    #[test]
    fn a_see_through_colour_is_laid_on_the_background() {
        // Mint-Y-Dark's text: white at 87 %.
        let white = gdk::RGBA::new(1.0, 1.0, 1.0, 0.87);
        assert_eq!(rgb(&white, (0x2e, 0x2e, 0x33)), (228, 228, 228));
    }

    #[test]
    fn a_chosen_source_is_the_only_one() {
        let one = |background, accent| Colors {
            background: Some(background),
            accent: Some(accent),
            ..NOTHING
        };
        let mut found = Found {
            source: ColorSource::Gtk,
            file: one((1, 1, 1), (10, 0, 0)),
            problem: None,
            portal_accent: Some((20, 0, 0)),
            portal_dark: None,
            kde: one((2, 2, 2), (30, 0, 0)),
            gtk: one((3, 3, 3), (40, 0, 0)),
            told: None,
        };
        let accent = |found: &Found| desktop_tone::merged(&found.chosen()).accent;
        assert_eq!(accent(&found), Some((40, 0, 0)));
        found.source = ColorSource::Kde;
        assert_eq!(accent(&found), Some((30, 0, 0)));
        found.source = ColorSource::Auto;
        assert_eq!(accent(&found), Some((10, 0, 0)), "the file goes first");
        found.file = NOTHING;
        assert_eq!(accent(&found), Some((20, 0, 0)), "then the portal");
    }

    #[test]
    fn an_older_portal_wraps_the_value_twice() {
        let wrapped = Value::Value(Box::new(Value::from((1.0f64, 0.0f64, 0.0f64))));
        assert_eq!(portal_color(&wrapped), Some((255, 0, 0)));
    }
}

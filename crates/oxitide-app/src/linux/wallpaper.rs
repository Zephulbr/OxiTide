//! Glass on Linux from the wallpaper (spec LX-D18, LX-D22, LX-D23), as Mica is on Windows: a
//! blurred copy of the wallpaper lies behind the page. The window stays opaque, so it works
//! without a compositor's help, and the page's own glass blurs it like any other content.
//!
//! - **Where it comes from:** the picture the user chose; on X11 the screen's own background, as
//!   the desktop drew it (`_XROOTPMAP_ID`: Cinnamon, MATE, Xfce, feh and others keep it), which
//!   then lines up with the desktop behind the window; else the file in the desktop's settings.
//! - **It is prepared once,** small: scaled down, blurred, and given a range of brightness, so
//!   the text has the same contrast on a white wallpaper as on a black one.
//! - **It is private.** Neither the picture nor its path goes into a log, the diagnostics or the
//!   phone remote. The page gets it from the `oxiart` protocol under a fixed name.
//!
//! Nothing is read or followed before Glass is on.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::material::{NoMaterial, WindowMaterial};
use crate::state::AppState;

/// Emitted with a [`Wallpaper`] when there is another one.
const EVENT: &str = "wallpaper";
/// Emitted with a [`Place`] while the window moves or changes its size.
const PLACE_EVENT: &str = "wallpaper_place";
/// The path the page asks for: `/wallpaper/<serial>-dark` or `-light`.
pub const PATH: &str = "/wallpaper/";
/// The desktops change it in steps.
const SETTLE: Duration = Duration::from_millis(400);
/// A file's width once it is loaded.
const FILE_WIDTH: i32 = 480;
/// The screen is taken at a sixth of its size.
const SHRINK: usize = 6;

/// What the page needs to draw it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Wallpaper {
    /// Another number for another picture, for its address.
    serial: u32,
    /// Where the window lies on it, or null: it covers the window.
    place: Option<Place>,
}

/// The screen's picture against the window, free of units (the page's zoom would change them).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Place {
    /// The window's corner, as shares of the picture.
    x: f64,
    y: f64,
    /// The picture's size, in windows.
    width: f64,
    height: f64,
}

struct State {
    on: bool,
    /// Asks the loading thread for the picture; none before Glass was first on.
    load: Option<Sender<Source>>,
    /// Something changed while Glass was off.
    stale: bool,
    /// Loading has ended at least once.
    known: bool,
    serial: u32,
    picture: Option<Arc<Picture>>,
}

static STATE: Mutex<State> = Mutex::new(State {
    on: false,
    load: None,
    stale: true,
    known: false,
    serial: 0,
    picture: None,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where to read it.
#[derive(Debug, PartialEq)]
enum Source {
    /// The X11 screen's background, else this file.
    Screen(Option<PathBuf>),
    File(PathBuf),
    None,
}

thread_local! {
    /// The page, for its place on the screen. Main thread.
    static PAGE: RefCell<Option<(AppHandle, webkit2gtk::WebView)>> = const { RefCell::new(None) };
    static MOVING: Cell<bool> = const { Cell::new(false) };
    /// The desktop's settings and files that say which wallpaper it is; they are followed while
    /// they are kept.
    static FOLLOWED: RefCell<Vec<glib::Object>> = const { RefCell::new(Vec::new()) };
}

/// Glass was turned on or off. Main thread only.
pub fn turn(window: &WebviewWindow, on: bool) {
    let first = {
        let mut state = state();
        state.on = on;
        on && state.load.is_none()
    };
    if first {
        begin(window);
    }
    if on && state().stale {
        reload(window.app_handle());
    }
}

/// Whether Glass has something to show. Until the first picture has loaded the answer is yes, so
/// the album art does not show for a moment.
pub fn material() -> WindowMaterial {
    let state = state();
    let available = !state.known || state.picture.is_some();
    WindowMaterial {
        supported: true,
        available,
        reason: (!available).then_some(NoMaterial::NoWallpaper),
    }
}

/// For the diagnostics: whether, never which.
pub fn summary() -> String {
    let state = state();
    match (&state.picture, state.on) {
        (_, false) => "none".into(),
        (None, _) => "none (no wallpaper)".into(),
        (Some(picture), _) if picture.screen.is_some() => "wallpaper, from the screen".into(),
        (Some(_), _) => "wallpaper, from a file".into(),
    }
}

/// The wallpaper now, for the page. Main thread only.
pub fn current() -> Option<Wallpaper> {
    let (serial, screen) = {
        let state = state();
        (state.serial, state.picture.as_ref()?.screen)
    };
    Some(Wallpaper {
        serial,
        place: screen.and_then(place),
    })
}

/// The desktop's, or the chosen picture, changed: reads it again. Main thread only.
pub fn reload(app: &AppHandle) {
    let source = source(app);
    let mut state = state();
    state.stale = !state.on;
    if let Some(load) = state.load.as_ref().filter(|_| state.on) {
        let _ = load.send(source);
    }
}

fn source(app: &AppHandle) -> Source {
    let chosen = app.state::<AppState>().config().linux.wallpaper;
    if !chosen.is_empty() {
        return Source::File(chosen.into());
    }
    let file = desktop_file();
    let on_x11 = gdk::Display::default().is_some_and(|d| d.type_().name() == "GdkX11Display");
    match file {
        file if on_x11 => Source::Screen(file),
        Some(file) => Source::File(file),
        None => Source::None,
    }
}

/// The first time: the loading thread, and everything that says when to load again.
fn begin(window: &WebviewWindow) {
    let app = window.app_handle().clone();
    let (load, sources) = channel();
    let thread = std::thread::Builder::new()
        .name("oxitide-wallpaper".into())
        .spawn({
            let app = app.clone();
            move || load_all(&app, &sources)
        });
    if let Err(e) = thread {
        tracing::warn!("no wallpaper: {e}");
        return;
    }
    state().load = Some(load);
    follow_desktop(&app);
    let watched = app.clone();
    let _ = std::thread::Builder::new()
        .name("oxitide-wallpaper-x11".into())
        .spawn(move || {
            // Ends at once where there is no X server.
            let _ = follow_screen(|| {
                let app = watched.clone();
                let _ = watched.run_on_main_thread(move || reload(&app));
            });
        });
    let _ = window.with_webview(move |webview| {
        let page = webview.inner();
        if let Some(top) = page.toplevel() {
            top.connect_configure_event(|_, _| {
                moved();
                false
            });
        }
        page.connect_size_allocate(|_, _| moved());
        PAGE.set(Some((app, page)));
    });
}

/// Reads each asked-for wallpaper, the last of several in a row.
fn load_all(app: &AppHandle, sources: &Receiver<Source>) {
    while let Ok(mut source) = sources.recv() {
        // The first one at once: the window is waiting for it.
        if state().known {
            while let Ok(later) = sources.recv_timeout(SETTLE) {
                source = later;
            }
        }
        let picture = match source {
            Source::Screen(file) => from_screen().or_else(|| from_file(&file?)),
            Source::File(file) => from_file(&file),
            Source::None => None,
        };
        let before = material();
        {
            let mut state = state();
            state.known = true;
            if state.picture.as_deref() == picture.as_ref() {
                continue;
            }
            state.serial += 1;
            state.picture = picture.map(Arc::new);
        }
        let after = material();
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if after != before {
                let _ = handle.emit(crate::material::EVENT, after);
            }
            let _ = handle.emit(EVENT, current());
        });
    }
}

/// The window moved, or has another size: tells the page once per frame.
fn moved() {
    let lined_up = {
        let state = state();
        state.on && state.picture.as_ref().is_some_and(|p| p.screen.is_some())
    };
    if !lined_up || MOVING.replace(true) {
        return;
    }
    PAGE.with_borrow(|page| {
        let Some((app, page)) = page else {
            MOVING.set(false);
            return;
        };
        let app = app.clone();
        page.add_tick_callback(move |_, _| {
            MOVING.set(false);
            let screen = state().picture.as_ref().and_then(|p| p.screen);
            if let Some(place) = screen.and_then(place) {
                let _ = app.emit(PLACE_EVENT, place);
            }
            glib::ControlFlow::Break
        });
    });
}

/// Where the page lies on a screen of this size (in GDK's pixels).
fn place(screen: (f64, f64)) -> Option<Place> {
    PAGE.with_borrow(|page| {
        let (_, page) = page.as_ref()?;
        let (_, x, y) = page.window()?.origin();
        let (width, height) = (page.allocated_width(), page.allocated_height());
        (width > 1 && height > 1).then(|| Place {
            x: f64::from(x) / screen.0,
            y: f64::from(y) / screen.1,
            width: screen.0 / f64::from(width),
            height: screen.1 / f64::from(height),
        })
    })
}

/// A small picture, blurred.
#[derive(Debug, Clone, PartialEq)]
struct Picture {
    width: usize,
    height: usize,
    /// Red, green and blue, 0 to 255.
    pixels: Vec<[f32; 3]>,
    /// The size of the screen it is a picture of, in GDK's pixels; `None` for a file.
    screen: Option<(f64, f64)>,
}

fn from_file(path: &std::path::Path) -> Option<Picture> {
    let loaded = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, FILE_WIDTH, -1, true).ok()?;
    let (width, height) = (loaded.width() as usize, loaded.height() as usize);
    let (stride, channels) = (loaded.rowstride() as usize, loaded.n_channels() as usize);
    let bytes = loaded.read_pixel_bytes();
    let pixels = (0..width * height)
        .map(|i| {
            let at = (i / width) * stride + (i % width) * channels;
            [0, 1, 2].map(|c| f32::from(bytes[at + c]))
        })
        .collect();
    Some(blurred(width, height, pixels, None))
}

/// The screen's background as the desktop keeps it for programs like this one.
fn from_screen() -> Option<Picture> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, ImageFormat};

    let (x, screen) = x11rb::connect(None).ok()?;
    let root = x.setup().roots.get(screen)?.root;
    let atom = x.intern_atom(true, ROOT_PIXMAP).ok()?.reply().ok()?.atom;
    let property = x
        .get_property(false, root, atom, AtomEnum::PIXMAP, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let pixmap = property.value32()?.next()?;
    let size = x.get_geometry(pixmap).ok()?.reply().ok()?;
    if !matches!(size.depth, 24 | 32) {
        return None;
    }
    let (full_w, full_h) = (usize::from(size.width), usize::from(size.height));
    let (width, height) = (full_w / SHRINK, full_h / SHRINK);
    if width < 2 || height < 2 {
        return None;
    }
    // A band at a time: two 4K screens are 66 MB.
    let mut pixels = Vec::with_capacity(width * height);
    for row in 0..height {
        let band = x
            .get_image(
                ImageFormat::Z_PIXMAP,
                pixmap,
                0,
                (row * SHRINK) as i16,
                size.width,
                SHRINK as u16,
                !0,
            )
            .ok()?
            .reply()
            .ok()?;
        if band.data.len() < full_w * SHRINK * 4 {
            return None;
        }
        pixels.extend((0..width).map(|column| {
            let mut sum = [0u32; 3];
            for line in 0..SHRINK {
                for across in 0..SHRINK {
                    let at = (line * full_w + column * SHRINK + across) * 4;
                    // Blue comes first.
                    for (c, sum) in sum.iter_mut().enumerate() {
                        *sum += u32::from(band.data[at + 2 - c]);
                    }
                }
            }
            sum.map(|sum| sum as f32 / (SHRINK * SHRINK) as f32)
        }));
    }
    let scale = f64::from(screen_scale());
    let screen = (full_w as f64 / scale, full_h as f64 / scale);
    Some(blurred(width, height, pixels, Some(screen)))
}

const ROOT_PIXMAP: &[u8] = b"_XROOTPMAP_ID";

/// GDK's scale factor on X11, which it reads from this setting or variable for every monitor
/// alike.
fn screen_scale() -> u32 {
    static SCALE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *SCALE.get_or_init(|| {
        let (reply, answer) = channel();
        glib::MainContext::default().invoke(move || {
            let scale = gdk::Display::default()
                .and_then(|display| display.primary_monitor().or_else(|| display.monitor(0)))
                .map_or(1, |monitor| monitor.scale_factor());
            let _ = reply.send(scale.max(1) as u32);
        });
        answer.recv_timeout(Duration::from_secs(5)).unwrap_or(1)
    })
}

/// Calls `changed` whenever the screen gets another background, for as long as the X server lives.
fn follow_screen(changed: impl Fn()) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt, EventMask};
    use x11rb::protocol::Event;

    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let atom = x.intern_atom(false, ROOT_PIXMAP)?.reply()?.atom;
    let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
    x.change_window_attributes(root, &watch)?.check()?;
    loop {
        if let Event::PropertyNotify(event) = x.wait_for_event()? {
            if event.atom == atom {
                changed();
            }
        }
    }
}

/// How much of the picture's width one pass of the blur reaches, each way. Three passes come close
/// to a Gaussian one.
const REACH: f32 = 0.022;

fn blurred(
    width: usize,
    height: usize,
    mut pixels: Vec<[f32; 3]>,
    screen: Option<(f64, f64)>,
) -> Picture {
    let reach = ((width as f32 * REACH).round() as usize).max(1);
    for _ in 0..3 {
        pixels = smeared(&pixels, width, height, reach);
        // Turned on its side, so the next pass does the other direction, and back.
        pixels = smeared(&pixels, height, width, reach);
    }
    Picture {
        width,
        height,
        pixels,
        screen,
    }
}

/// Averages each row over `reach` pixels to both sides, the edge pixels standing in for what lies
/// beyond, and returns the picture transposed.
fn smeared(pixels: &[[f32; 3]], width: usize, height: usize, reach: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0; 3]; pixels.len()];
    let share = 1.0 / (2 * reach + 1) as f32;
    for y in 0..height {
        let row = &pixels[y * width..(y + 1) * width];
        let at = |x: isize| row[x.clamp(0, width as isize - 1) as usize];
        let reach = reach as isize;
        let mut sum = [0.0f32; 3];
        for x in -reach..=reach {
            let pixel = at(x);
            (0..3).for_each(|c| sum[c] += pixel[c]);
        }
        for x in 0..width {
            out[x * height + y] = sum.map(|sum| sum * share);
            let (gone, next) = (at(x as isize - reach), at(x as isize + reach + 1));
            (0..3).for_each(|c| sum[c] += next[c] - gone[c]);
        }
    }
    out
}

/// The picture as a material (LX-D22). Its brightness is pressed into a range where the text
/// reads: dark from 18 to 92 of 255, about as bright on average as Windows' Acrylic, which the
/// accents under Glass are fitted to; light from 172 to 246. The colours are strengthened first,
/// because the pressing takes most of them.
fn as_material(pixel: [f32; 3], dark: bool) -> [u8; 3] {
    const STRENGTH: f32 = 1.6;
    const SPAN: f32 = 74.0 / 255.0;
    let floor = if dark { 18.0 } else { 172.0 };
    let grey = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
    pixel.map(|channel| {
        let strong = (grey + (channel - grey) * STRENGTH).clamp(0.0, 255.0);
        (floor + strong * SPAN).round() as u8
    })
}

fn png(picture: &Picture, dark: bool) -> Option<Vec<u8>> {
    let bytes = picture
        .pixels
        .iter()
        .flat_map(|pixel| as_material(*pixel, dark))
        .collect();
    let image = image::RgbImage::from_raw(picture.width as u32, picture.height as u32, bytes)?;
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// The `oxiart` protocol's answer to `/wallpaper/<serial>-<theme>`, or `None` without one.
pub fn answer(path: &str) -> Option<Vec<u8>> {
    let dark = !path.strip_prefix(PATH)?.ends_with("-light");
    let picture = state().picture.clone()?;
    png(&picture, dark)
}

/// The file in the desktop's own settings.
fn desktop_file() -> Option<PathBuf> {
    match desktop()? {
        Desktop::Settings(schema, key) => {
            let settings = settings(schema)?;
            let dark = settings.settings_schema()?.has_key("picture-uri-dark")
                && gtk::Settings::default()?.is_gtk_application_prefer_dark_theme();
            let key = if dark { "picture-uri-dark" } else { key };
            file_of(&settings.string(key))
        }
        Desktop::Plasma => plasma_file(&std::fs::read_to_string(plasma_config()).ok()?),
    }
}

enum Desktop {
    /// A GSettings schema, and the key with the picture.
    Settings(&'static str, &'static str),
    Plasma,
}

fn desktop() -> Option<Desktop> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").ok()?;
    desktops.split(':').find_map(|name| match name {
        "X-Cinnamon" => Some(Desktop::Settings(
            "org.cinnamon.desktop.background",
            "picture-uri",
        )),
        "MATE" => Some(Desktop::Settings("org.mate.background", "picture-filename")),
        "KDE" => Some(Desktop::Plasma),
        "GNOME" | "Unity" | "Budgie" | "Pantheon" => Some(Desktop::Settings(
            "org.gnome.desktop.background",
            "picture-uri",
        )),
        _ => None,
    })
}

/// GLib ends the program over a schema that is not installed, so it is looked for first.
fn settings(schema: &str) -> Option<gio::Settings> {
    gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    Some(gio::Settings::new(schema))
}

/// A `file://` address or a path.
fn file_of(value: &str) -> Option<PathBuf> {
    if value.is_empty() {
        return None;
    }
    if value.starts_with('/') {
        return Some(value.into());
    }
    gio::File::for_uri(value).path()
}

fn plasma_config() -> PathBuf {
    glib::user_config_dir().join("plasma-org.kde.plasma.desktop-appletsrc")
}

/// The first picture that Plasma's image wallpaper has. Each screen has a section of its own.
fn plasma_file(text: &str) -> Option<PathBuf> {
    let mut inside = false;
    text.lines().map(str::trim).find_map(|line| {
        if line.starts_with('[') {
            inside = line.ends_with("[Wallpaper][org.kde.image][General]");
            return None;
        }
        let value = line.strip_prefix("Image=").filter(|_| inside)?;
        file_of(value)
    })
}

fn follow_desktop(app: &AppHandle) {
    let app = app.clone();
    match desktop() {
        Some(Desktop::Settings(schema, _)) => {
            if let Some(settings) = settings(schema) {
                settings.connect_changed(None, move |_, _| reload(&app));
                FOLLOWED.with_borrow_mut(|all| all.push(settings.upcast()));
            }
        }
        Some(Desktop::Plasma) => {
            let watch = gio::File::for_path(plasma_config())
                .monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE);
            if let Ok(watch) = watch {
                watch.connect_changed(move |_, _, _, _| reload(&app));
                FOLLOWED.with_borrow_mut(|all| all.push(watch.upcast()));
            }
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: usize, height: usize, at: impl Fn(usize, usize) -> [f32; 3]) -> Picture {
        let pixels = (0..width * height)
            .map(|i| at(i % width, i / width))
            .collect();
        blurred(width, height, pixels, None)
    }

    #[test]
    fn the_blur_keeps_a_flat_colour_and_the_picture_s_shape() {
        let flat = picture(60, 40, |_, _| [200.0, 100.0, 50.0]);
        assert_eq!((flat.width, flat.height, flat.pixels.len()), (60, 40, 2400));
        for pixel in &flat.pixels {
            assert!((pixel[0] - 200.0).abs() < 0.1 && (pixel[2] - 50.0).abs() < 0.1);
        }
        // Black on the left, white on the right: still so, with a soft edge between.
        let edge = picture(120, 30, |x, _| [if x < 60 { 0.0 } else { 255.0 }; 3]);
        let row = |x: usize| edge.pixels[15 * 120 + x][0];
        assert!(row(0) < 1.0 && row(119) > 254.0, "{} {}", row(0), row(119));
        assert!((row(59) + row(60) - 255.0).abs() < 1.0);
        assert!((1..120).all(|x| row(x) >= row(x - 1) - 0.01 && row(x) - row(x - 1) < 40.0));
    }

    #[test]
    fn a_material_stays_in_its_range_and_keeps_its_hue() {
        for dark in [true, false] {
            let (low, high) = if dark { (18, 92) } else { (172, 246) };
            assert_eq!(as_material([0.0; 3], dark), [low; 3]);
            assert_eq!(as_material([255.0; 3], dark), [high; 3]);
            let sky = as_material([60.0, 120.0, 220.0], dark);
            assert!(sky.iter().all(|v| (low..=high).contains(v)), "{sky:?}");
            assert!(sky[2] > sky[1] && sky[1] > sky[0], "{sky:?}");
        }
    }

    #[test]
    fn the_page_gets_a_png_for_its_theme() {
        let flat = picture(12, 8, |_, _| [255.0; 3]);
        for (dark, white) in [(true, 92), (false, 246)] {
            let read = image::load_from_memory(&png(&flat, dark).unwrap()).unwrap();
            assert_eq!((read.width(), read.height()), (12, 8));
            assert_eq!(read.to_rgb8().get_pixel(5, 5).0, [white; 3]);
        }
    }

    #[test]
    fn a_picture_is_named_by_an_address_or_a_path() {
        let path = |text: &str| file_of(text).map(|p| p.display().to_string());
        assert_eq!(
            path("file:///home/me/My%20Pictures/a.jpg").as_deref(),
            Some("/home/me/My Pictures/a.jpg")
        );
        assert_eq!(
            path("/usr/share/backgrounds/b.png").as_deref(),
            Some("/usr/share/backgrounds/b.png")
        );
        assert_eq!(path(""), None);
        assert_eq!(path("https://example.org/c.jpg"), None);
    }

    #[test]
    fn plasma_s_picture_is_the_image_wallpaper_s() {
        let text = "[Containments][1]\nplugin=org.kde.plasma.folder\nImage=file:///wrong.png\n\n\
                    [Containments][1][Wallpaper][org.kde.color][General]\nColor=1,2,3\n\n\
                    [Containments][1][Wallpaper][org.kde.image][General]\n\
                    Image=file:///home/me/hills.jpg\nSlidePaths=/usr/share/wallpapers/\n";
        assert_eq!(plasma_file(text), Some("/home/me/hills.jpg".into()));
        assert_eq!(plasma_file("[General]\nImage=file:///x.png\n"), None);
    }
}

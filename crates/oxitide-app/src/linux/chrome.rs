//! OxiTide's own title bar on Linux (spec LX-D10 to LX-D12).
//!
//! - **The window keeps its decorations.** GTK gets an empty title bar instead of the
//!   system's, and goes on drawing the shadow and the edges to resize by. With decorations
//!   off, as on Windows, a window has no shadow (spec F6).
//! - **The corners** are cut out after the page has drawn, and the shadow behind them is put
//!   back. The page stays opaque and does not know. The radius is the theme's; many themes
//!   round only the top of the frame, so a style of ours rounds all of it.
//! - **Tiling compositors** get no bar at all, and there the window is created without
//!   decorations: on Wayland, turning them off later is too late.
//! - **Sizes include the shadow** in GDK, in the widget and in tao. Only GTK's own window size
//!   and position do not, so what is saved comes from [`content_size`] and [`position`].
//!
//! Decided once per start ([`init`]): GTK takes a title bar only before the window is shown.

use std::cell::RefCell;
use std::sync::{Mutex, OnceLock};

use gtk::cairo;
use gtk::gdk::WindowState;
use gtk::glib;
use gtk::prelude::*;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

use crate::config::TitleBar;
use crate::titlebar::{Bar, BarClick, CaptionButton, WindowChrome, CHROME_EVENT};

/// Desktops whose windows are tiled, without a title bar of any kind (LX-D11).
const TILING: [&str; 8] = [
    "hyprland", "niri", "sway", "river", "i3", "bspwm", "mango", "dwl",
];

static BAR: OnceLock<Bar> = OnceLock::new();

/// The bar for `setting` on a desktop (`XDG_CURRENT_DESKTOP`, a colon-separated list).
fn decide(setting: TitleBar, desktops: &str) -> Bar {
    let tiling = desktops
        .split(':')
        .any(|name| TILING.iter().any(|t| name.trim().eq_ignore_ascii_case(t)));
    match setting {
        TitleBar::System => Bar::System,
        TitleBar::Oxitide => Bar::Custom,
        TitleBar::Auto if tiling => Bar::None,
        TitleBar::Auto => Bar::Custom,
    }
}

/// Decides the bar, before the window is created.
pub fn init<R: Runtime>(context: &mut tauri::Context<R>, setting: TitleBar) {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let bar = *BAR.get_or_init(|| decide(setting, &desktops));
    if bar == Bar::None {
        for window in &mut context.config_mut().app.windows {
            window.decorations = false;
        }
    }
}

fn bar() -> Bar {
    BAR.get().copied().unwrap_or(Bar::System)
}

/// Puts our bar in place. Call before the window is first shown.
pub fn install(window: &WebviewWindow) {
    if bar() != Bar::Custom {
        return;
    }
    let (Ok(gtk_window), Ok(content)) = (window.gtk_window(), window.default_vbox()) else {
        tracing::warn!("no GTK window for the title bar");
        return;
    };
    let empty = gtk::EventBox::new();
    empty.set_visible(true);
    gtk_window.set_titlebar(Some(&empty));
    cut_corners(&gtk_window, &content);
    // The window menu wants the press it answers (its device, time and serial).
    let _ = window.with_webview(|webview| {
        webview.inner().connect_button_press_event(|_, event| {
            if event.button() == 3 {
                PRESS.set(Some(event.clone()));
            }
            glib::Propagation::Proceed
        });
    });
    follow_settings(window.app_handle());
}

/// The window's name in the styles, for the frame's own rule.
const STYLE_NAME: &str = "oxitide-window";

/// The frame as the theme has it now.
struct Frame {
    radius: f64,
    /// Our rule for the frame, replaced when the theme changes.
    rule: gtk::CssProvider,
    /// The shadow of a small window with and without the focus, by scale: what shows behind
    /// the corners.
    shadows: Vec<((bool, i32), cairo::ImageSurface)>,
}

/// The side of the window [`Frame::shadows`] is drawn for: wide enough that a corner's shadow
/// is not the other corners'.
const SAMPLE: i32 = 256;

thread_local! {
    static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
}

/// Reads the theme's frame and rounds all its corners alike.
fn style_frame() {
    let Some(screen) = gtk::gdk::Screen::default() else {
        return;
    };
    FRAME.with_borrow_mut(|frame| {
        if let Some(old) = frame.take() {
            gtk::StyleContext::remove_provider_for_screen(&screen, &old.rule);
        }
        let radius = decoration(false)
            .style_property_for_state("border-radius", gtk::StateFlags::NORMAL)
            .get::<i32>()
            .unwrap_or(0)
            .clamp(0, 24);
        let rule = gtk::CssProvider::new();
        let css = format!(
            "window#{STYLE_NAME}:not(.maximized):not(.fullscreen):not(.tiled) decoration \
             {{ border-radius: {radius}px; }}"
        );
        if let Err(e) = rule.load_from_data(css.as_bytes()) {
            tracing::warn!("the window frame's style was refused: {e}");
        }
        let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        gtk::StyleContext::add_provider_for_screen(&screen, &rule, priority);
        *frame = Some(Frame {
            radius: radius.into(),
            rule,
            shadows: Vec::new(),
        });
    });
}

/// The style of a window's frame: the theme's alone, or with our rule (`ours`).
fn decoration(ours: bool) -> gtk::StyleContext {
    let path = gtk::WidgetPath::new();
    path.append_type(gtk::Window::static_type());
    path.iter_set_object_name(-1, Some("window"));
    if ours {
        path.iter_set_name(-1, STYLE_NAME);
    }
    path.iter_add_class(-1, "background");
    path.iter_add_class(-1, "csd");
    path.append_type(gtk::Window::static_type());
    path.iter_set_object_name(-1, Some("decoration"));
    let style = gtk::StyleContext::new();
    style.set_path(&path);
    style
}

impl Frame {
    /// The frame of a [`SAMPLE`] square window, drawn once per look.
    fn shadow(&mut self, focused: bool, scale: i32) -> Option<&cairo::ImageSurface> {
        let key = (focused, scale);
        if !self.shadows.iter().any(|(have, _)| *have == key) {
            let side = SAMPLE * scale;
            let image = cairo::ImageSurface::create(cairo::Format::ARgb32, side, side).ok()?;
            image.set_device_scale(scale.into(), scale.into());
            let style = decoration(true);
            if !focused {
                style.set_state(gtk::StateFlags::BACKDROP);
            }
            let cr = cairo::Context::new(&image).ok()?;
            gtk::render_background(&style, &cr, 0.0, 0.0, SAMPLE.into(), SAMPLE.into());
            drop(cr);
            self.shadows.push((key, image));
        }
        let (_, image) = self.shadows.iter().find(|(have, _)| *have == key)?;
        Some(image)
    }
}

/// Rounds the window's corners once everything in it has drawn.
fn cut_corners(window: &gtk::ApplicationWindow, content: &gtk::Box) {
    window.set_widget_name(STYLE_NAME);
    style_frame();
    let window = window.downgrade();
    // After the default handler, which draws the page; `connect_draw` would run before it.
    content.connect_local("draw", true, move |values| {
        let proceed = Some(false.to_value());
        let (Ok(content), Ok(cr)) = (
            values[0].get::<gtk::Box>(),
            values[1].get::<cairo::Context>(),
        ) else {
            return proceed;
        };
        let Some(window) = window.upgrade().filter(floating) else {
            return proceed;
        };
        FRAME.with_borrow_mut(|frame| {
            let Some(frame) = frame.as_mut().filter(|frame| frame.radius > 0.0) else {
                return;
            };
            let (area, radius) = (content.allocation(), frame.radius);
            let (width, height) = (area.width().into(), area.height().into());
            let shadow = frame.shadow(window.is_active(), window.scale_factor());
            let _ = round_corners(&cr, width, height, radius, shadow);
        });
        proceed
    });
}

/// Whether the window stands free, so its corners show.
fn floating(window: &gtk::ApplicationWindow) -> bool {
    let filled = WindowState::MAXIMIZED
        | WindowState::FULLSCREEN
        | WindowState::TILED
        | WindowState::TOP_TILED
        | WindowState::RIGHT_TILED
        | WindowState::BOTTOM_TILED
        | WindowState::LEFT_TILED;
    window
        .window()
        .is_some_and(|surface| !surface.state().intersects(filled))
}

/// Clears the four corners outside `r`, and puts `shadow` behind them.
fn round_corners(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    r: f64,
    shadow: Option<&cairo::ImageSurface>,
) -> Result<(), cairo::Error> {
    use std::f64::consts::FRAC_PI_2 as QUARTER;
    cr.save()?;
    for (right, bottom, turn) in [
        (false, false, 2.0),
        (true, false, 3.0),
        (true, true, 0.0),
        (false, true, 1.0),
    ] {
        let end = |far: bool, length: f64| if far { length } else { 0.0 };
        let (x, y) = (end(right, width), end(bottom, height));
        let inward = |far: bool| if far { -r } else { r };
        // The square at the corner less the quarter disc inside.
        cr.set_operator(cairo::Operator::Clear);
        cr.new_path();
        cr.move_to(x, y);
        let (cx, cy) = (x + inward(right), y + inward(bottom));
        cr.arc(cx, cy, r, turn * QUARTER, (turn + 1.0) * QUARTER);
        cr.close_path();
        cr.fill()?;
        if let Some(shadow) = shadow {
            let sample = f64::from(SAMPLE);
            cr.set_operator(cairo::Operator::DestOver);
            cr.set_source_surface(shadow, x - end(right, sample), y - end(bottom, sample))?;
            cr.rectangle(x.min(cx), y.min(cy), r, r);
            cr.fill()?;
        }
    }
    cr.restore()
}

/// The page's size without the shadow, in logical pixels; `None` where tao's size is right.
/// Off the main thread, the size last seen on it.
pub fn content_size(window: &WebviewWindow) -> Option<(u32, u32)> {
    static LAST: Mutex<Option<(u32, u32)>> = Mutex::new(None);
    if bar() != Bar::Custom {
        return None;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if gtk::is_initialized_main_thread() {
        let (width, height) = window.gtk_window().ok()?.size();
        *last = Some((width.max(0) as u32, height.max(0) as u32));
    }
    *last
}

/// The window's position without the shadow, as `set_position` takes it. Main thread only.
pub fn position(window: &WebviewWindow) -> Option<(i32, i32)> {
    if bar() != Bar::Custom || !gtk::is_initialized_main_thread() {
        return None;
    }
    Some(window.gtk_window().ok()?.position())
}

thread_local! {
    /// The last press of the right button, on the main thread.
    static PRESS: RefCell<Option<gtk::gdk::EventButton>> = const { RefCell::new(None) };
}

/// Opens the window manager's menu for the last right press. Main thread only.
pub fn show_menu(window: &WebviewWindow) {
    let Some(press) = PRESS.take() else {
        return;
    };
    if let Some(surface) = window.gtk_window().ok().and_then(|w| w.window()) {
        let mut event: gtk::gdk::Event = (*press).clone();
        surface.show_window_menu(&mut event);
    }
}

/// What the UI draws and does (main thread).
pub fn chrome(setting: TitleBar) -> WindowChrome {
    let read = |name: &str| {
        gtk::Settings::default()
            .and_then(|settings| settings.property::<Option<String>>(name))
            .unwrap_or_default()
    };
    let (left, right) = buttons(&read("gtk-decoration-layout"));
    WindowChrome {
        bar: bar(),
        left,
        right,
        double_click: click(&read("gtk-titlebar-double-click")),
        right_click: click(&read("gtk-titlebar-right-click")),
        snap: false,
        setting: Some(setting),
    }
}

/// GTK's `menu:minimize,maximize,close`: the left side, a colon, the right side. The names
/// that are not buttons of ours (`menu`, `icon`, `appmenu`) are left out.
fn buttons(layout: &str) -> (Vec<CaptionButton>, Vec<CaptionButton>) {
    let side = |names: &str| {
        names
            .split(',')
            .filter_map(|name| match name.trim() {
                "minimize" => Some(CaptionButton::Minimize),
                "maximize" => Some(CaptionButton::Maximize),
                "close" => Some(CaptionButton::Close),
                _ => None,
            })
            .collect()
    };
    let (left, right) = layout.split_once(':').unwrap_or((layout, ""));
    (side(left), side(right))
}

fn click(action: &str) -> BarClick {
    match action {
        "minimize" => BarClick::Minimize,
        "menu" => BarClick::Menu,
        // Also the "-horizontally" and "-vertically" kinds, which few window managers have.
        action if action.starts_with("toggle-maximize") => BarClick::Maximize,
        _ => BarClick::None,
    }
}

/// Tells the UI when the desktop's layout or click settings change, and keeps the frame the
/// theme's.
fn follow_settings(app: &AppHandle) {
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    for name in ["gtk-theme-name", "gtk-application-prefer-dark-theme"] {
        settings.connect_notify_local(Some(name), |_, _| style_frame());
    }
    for name in [
        "gtk-decoration-layout",
        "gtk-titlebar-double-click",
        "gtk-titlebar-right-click",
    ] {
        let app = app.clone();
        settings.connect_notify_local(Some(name), move |_, _| {
            let setting = app.state::<crate::state::AppState>().config().ui.title_bar;
            let _ = app.emit(CHROME_EVENT, chrome(setting));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CaptionButton::*;

    #[test]
    fn a_tiling_desktop_has_no_bar_unless_the_user_wants_one() {
        for desktop in ["Hyprland", "niri", "sway:wlroots", "i3"] {
            assert_eq!(decide(TitleBar::Auto, desktop), Bar::None, "{desktop}");
            assert_eq!(decide(TitleBar::Oxitide, desktop), Bar::Custom);
        }
        for desktop in ["X-Cinnamon", "KDE", "ubuntu:GNOME", ""] {
            assert_eq!(decide(TitleBar::Auto, desktop), Bar::Custom, "{desktop}");
            assert_eq!(decide(TitleBar::System, desktop), Bar::System);
        }
    }

    #[test]
    fn the_buttons_follow_the_desktop_s_order_and_side() {
        assert_eq!(
            buttons("menu:minimize,maximize,close"),
            (vec![], vec![Minimize, Maximize, Close])
        );
        assert_eq!(
            buttons("close,minimize,maximize:"),
            (vec![Close, Minimize, Maximize], vec![])
        );
        assert_eq!(buttons("appmenu:close"), (vec![], vec![Close]));
        assert_eq!(buttons(" close : icon "), (vec![Close], vec![]));
        assert_eq!(buttons(""), (vec![], vec![]));
    }

    #[test]
    fn clicks_do_what_the_desktop_says() {
        assert_eq!(click("toggle-maximize"), BarClick::Maximize);
        assert_eq!(click("toggle-maximize-vertically"), BarClick::Maximize);
        assert_eq!(click("minimize"), BarClick::Minimize);
        assert_eq!(click("menu"), BarClick::Menu);
        assert_eq!(click("lower"), BarClick::None);
        assert_eq!(click("none"), BarClick::None);
    }

    fn image(width: i32, height: i32, rgba: (f64, f64, f64, f64)) -> cairo::ImageSurface {
        let image = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
        let cr = cairo::Context::new(&image).unwrap();
        cr.set_source_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        cr.paint().unwrap();
        drop(cr);
        image
    }

    /// The alpha and the blue of a white 100 x 60 page after its corners were rounded.
    fn rounded(shadow: Option<&cairo::ImageSurface>) -> impl Fn(usize, usize) -> (u8, u8) {
        let mut page = image(100, 60, (1.0, 1.0, 1.0, 1.0));
        let cr = cairo::Context::new(&page).unwrap();
        round_corners(&cr, 100.0, 60.0, 8.0, shadow).unwrap();
        drop(cr);
        let stride = page.stride() as usize;
        let pixels = page.data().unwrap().to_vec();
        move |x, y| (pixels[y * stride + x * 4 + 3], pixels[y * stride + x * 4])
    }

    const CORNERS: [(usize, usize); 4] = [(0, 0), (99, 0), (99, 59), (0, 59)];
    const INSIDE: [(usize, usize); 7] =
        [(8, 0), (0, 8), (91, 0), (99, 51), (8, 59), (50, 30), (4, 4)];

    #[test]
    fn only_the_corners_are_cleared() {
        let at = rounded(None);
        for (x, y) in CORNERS {
            assert_eq!(at(x, y).0, 0, "corner {x},{y}");
        }
        for (x, y) in INSIDE {
            assert_eq!(at(x, y), (255, 255), "inside {x},{y}");
        }
    }

    #[test]
    fn the_shadow_shows_in_the_corners_and_nowhere_else() {
        // Half black, as a shadow is; over the page it would darken it.
        let shadow = image(SAMPLE, SAMPLE, (0.0, 0.0, 0.0, 0.5));
        let at = rounded(Some(&shadow));
        for (x, y) in CORNERS {
            let (alpha, blue) = at(x, y);
            assert!((126..=129).contains(&alpha) && blue == 0, "corner {x},{y}");
        }
        for (x, y) in INSIDE {
            assert_eq!(at(x, y), (255, 255), "inside {x},{y}");
        }
    }
}

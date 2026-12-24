//! Glass's window material (spec `2026-12-17-oxitide-translucent-atmosphere-design.md`,
//! TA-D6): Acrylic or Mica, drawn by Windows behind the page while the mode is Glass.
//! The window is created opaque and turns see-through live, only then, so every other
//! mode keeps an ordinary window.
//!
//! [`apply`] makes the window match the config and what Windows allows right now. It runs
//! on the main thread: from setup (in place of the boot background), from the commands
//! that change the mode, the theme or the material, and when Windows reports a change.
//!
//! The dark or light side of the material is set with the DWM attribute, never with
//! `window.set_theme`: that also fixes the page's `prefers-color-scheme`, and the System
//! theme would stop following Windows. tao writes the system's side back on every
//! `WM_SETTINGCHANGE`, so ours is written again after it.

use serde::Serialize;
use tauri::{Manager, WebviewWindow};

use crate::config::{Config, GlassMaterial, UiMode};

/// The first Windows 11 build with `DWMWA_SYSTEMBACKDROP_TYPE`.
const FIRST_BUILD: u32 = 22523;

/// Emitted with a [`WindowMaterial`] when it changes.
pub const EVENT: &str = "window_material";

/// What Windows says about materials right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct System {
    /// 0 outside Windows.
    pub build: u32,
    /// Settings → Personalization → Colors → Transparency effects.
    pub transparency: bool,
    pub energy_saver: bool,
    pub contrast: bool,
}

/// Why no material can be drawn although this Windows has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoMaterial {
    Transparency,
    EnergySaver,
    Contrast,
    /// A call failed; the window is solid until the next start.
    Failed,
    /// Linux: no wallpaper was found, and none was chosen.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    NoWallpaper,
}

/// The UI's view, whatever the mode is: whether Glass can be offered, and whether it
/// would show a material now. Without one Glass shows the album art (plan P-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WindowMaterial {
    pub supported: bool,
    pub available: bool,
    pub reason: Option<NoMaterial>,
}

impl System {
    fn supported(&self) -> bool {
        self.build >= FIRST_BUILD
    }

    fn blocked(&self) -> Option<NoMaterial> {
        if self.contrast {
            Some(NoMaterial::Contrast)
        } else if !self.transparency {
            Some(NoMaterial::Transparency)
        } else if self.energy_saver {
            Some(NoMaterial::EnergySaver)
        } else {
            None
        }
    }
}

/// The view of `system`, with `failed` for a call that did not work.
fn describe(system: &System, failed: bool) -> WindowMaterial {
    if !system.supported() {
        return WindowMaterial {
            supported: false,
            available: false,
            reason: None,
        };
    }
    let reason = if failed {
        Some(NoMaterial::Failed)
    } else {
        system.blocked()
    };
    WindowMaterial {
        supported: true,
        available: reason.is_none(),
        reason,
    }
}

/// The material the window should have, and whether its dark side.
fn wanted(config: &Config, os_dark: bool, can: WindowMaterial) -> Option<(GlassMaterial, bool)> {
    (config.ui.mode == UiMode::Glass && can.available)
        .then(|| (config.glass.material, config.ui.theme.is_dark(os_dark)))
}

/// What the window has now: a material and its side, or the solid colour behind the page.
/// `Unset` until the first [`apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Applied {
    Unset,
    Solid(u8, u8, u8),
    Material(GlassMaterial, bool),
}

struct State {
    system: Option<System>,
    failed: bool,
    applied: Applied,
}

static STATE: std::sync::Mutex<State> = std::sync::Mutex::new(State {
    system: None,
    failed: false,
    applied: Applied::Unset,
});

/// Never held across a window call: those can run the window procedure, which reads it.
fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What Windows allows, read (and followed from then on) at the first question, so a
/// start in another mode does not pay for it.
pub fn current() -> WindowMaterial {
    #[cfg(target_os = "linux")]
    return crate::linux::wallpaper::material();
    #[cfg(not(target_os = "linux"))]
    ask()
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn ask() -> WindowMaterial {
    let known = state().system;
    let system = known.unwrap_or_else(|| {
        imp::watch();
        let read = imp::read();
        *state().system.get_or_insert(read)
    });
    describe(&system, state().failed)
}

/// One line for the diagnostics report.
pub fn summary() -> String {
    #[cfg(target_os = "linux")]
    return crate::linux::wallpaper::summary();
    #[cfg(not(target_os = "linux"))]
    described()
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn described() -> String {
    let applied = state().applied;
    match applied {
        Applied::Material(material, dark) => {
            format!("{material:?}, {} side", if dark { "dark" } else { "light" })
        }
        _ => match current() {
            WindowMaterial {
                supported: false, ..
            } => "none (not supported here)".into(),
            WindowMaterial {
                reason: Some(reason),
                ..
            } => format!("none ({reason:?})"),
            _ => "none".into(),
        },
    }
}

/// Prepares `window` for a material: call it once, before the first [`apply`].
pub fn install(window: &WebviewWindow) {
    imp::install(window);
}

/// Makes the window match `config`. Main thread only. A repeat does nothing.
pub fn apply(window: &WebviewWindow, config: &Config) {
    let os_dark = window
        .theme()
        .is_ok_and(|theme| theme == tauri::Theme::Dark);
    // The mode first: asking Windows costs a little, and only Glass needs the answer.
    #[cfg(target_os = "linux")]
    crate::linux::wallpaper::turn(window, config.ui.mode == UiMode::Glass);
    // On Linux the window stays as it is: the page draws the wallpaper.
    let want = if config.ui.mode == UiMode::Glass && cfg!(not(target_os = "linux")) {
        wanted(config, os_dark, current())
    } else {
        None
    };
    // The opaque colour of the saved look, so a frame the page has not painted yet (the
    // first one, a resize) is already the app's colour.
    let (r, g, b) = crate::window::boot_background(config, os_dark);
    let before = state().applied;
    let after = match want {
        Some((material, dark)) => Applied::Material(material, dark),
        None => Applied::Solid(r, g, b),
    };
    if before == after {
        return;
    }
    if let Some((material, dark)) = want {
        match imp::turn_on(window, material, dark) {
            Ok(()) => {
                tracing::info!(target: "material", "{material:?}, dark {dark}");
                state().applied = after;
                return;
            }
            Err(e) => {
                // Never a see-through window with nothing behind the page.
                tracing::warn!("window material unavailable: {e}");
                state().failed = true;
                let _ = tauri::Emitter::emit(window.app_handle(), EVENT, current());
            }
        }
    }
    if let Err(e) = window.set_background_color(Some(tauri::window::Color(r, g, b, 255))) {
        tracing::warn!("failed to set the window background: {e}");
    }
    if want.is_some() || matches!(before, Applied::Material(..)) {
        imp::turn_off(window, os_dark);
        tracing::info!(target: "material", "none");
    }
    state().applied = Applied::Solid(r, g, b);
}

/// Windows changed something materials depend on: reads it again, and tells the UI when
/// the answer is a different one. Main thread only.
#[cfg_attr(not(windows), allow(dead_code))]
fn refresh(app: &tauri::AppHandle) {
    // Nobody has asked yet, so nothing depends on it.
    if state().system.is_none() {
        return;
    }
    let before = current();
    let read = imp::read();
    state().system = Some(read);
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    apply(&window, &app.state::<crate::state::AppState>().config());
    let after = current();
    if after != before {
        tracing::info!(target: "material", "available {}, {:?}", after.available, after.reason);
        let _ = tauri::Emitter::emit(app, EVENT, after);
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn install(_window: &WebviewWindow) {}
    pub fn watch() {}
    pub fn read() -> System {
        System::default()
    }
    pub fn turn_on(_: &WebviewWindow, _: GlassMaterial, _: bool) -> Result<(), String> {
        Err("not supported on this system".into())
    }
    pub fn turn_off(_window: &WebviewWindow, _os_dark: bool) {}
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::OnceLock;

    use tauri::AppHandle;
    use windows::core::w;
    use windows::Foundation::{EventHandler, TypedEventHandler};
    use windows::System::Power::{EnergySaverStatus, PowerManager};
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmEnableBlurBehindWindow, DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE,
        DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWINDOWATTRIBUTE, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, HRGN};
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, GetForegroundWindow, PostMessageW, RegisterWindowMessageW,
        SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        WM_NCACTIVATE, WM_NCDESTROY, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_THEMECHANGED,
    };
    use windows::UI::ViewManagement::UISettings;

    use super::*;

    const SUBCLASS_ID: usize = 0x6f78_6d61_7465; // "oxmate"

    static APP: OnceLock<AppHandle> = OnceLock::new();
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    /// Our own message: "read the system state again", posted from any thread.
    static REFRESH: OnceLock<u32> = OnceLock::new();
    /// One posted at a time: a theme change sends dozens of `WM_SETTINGCHANGE`.
    static POSTED: AtomicBool = AtomicBool::new(false);
    /// Kept for the life of the app: dropping it would end its events.
    static SETTINGS: OnceLock<Option<UISettings>> = OnceLock::new();

    pub fn install(window: &WebviewWindow) {
        let hwnd = match window.hwnd() {
            Ok(hwnd) => hwnd.0 as isize,
            Err(e) => {
                tracing::warn!("cannot follow the window for its material: {e}");
                return;
            }
        };
        let _ = APP.set(window.app_handle().clone());
        // SAFETY: plain calls on our own live window, on the thread that owns it; the
        // subclass goes when the window is destroyed.
        let run = window.run_on_main_thread(move || unsafe {
            REFRESH.get_or_init(|| RegisterWindowMessageW(w!("OxiTideMaterialRefresh")));
            if SetWindowSubclass(HWND(hwnd as _), Some(window_proc), SUBCLASS_ID, 0).as_bool() {
                WINDOW.store(hwnd, Ordering::SeqCst);
            }
        });
        if let Err(e) = run {
            tracing::warn!("cannot follow the window for its material: {e}");
        }
    }

    /// Asks the main thread for a [`refresh`], one at a time however often it is called.
    fn request_refresh() {
        let hwnd = WINDOW.load(Ordering::SeqCst);
        let Some(message) = REFRESH.get().filter(|_| hwnd != 0) else {
            return;
        };
        if POSTED.swap(true, Ordering::SeqCst) {
            return;
        }
        // SAFETY: posts to our own window; for one that is gone the call only fails.
        let posted = unsafe { PostMessageW(Some(HWND(hwnd as _)), *message, WPARAM(0), LPARAM(0)) };
        if posted.is_err() {
            POSTED.store(false, Ordering::SeqCst);
        }
    }

    /// Follows the transparency switch and the energy saver. Contrast themes arrive as
    /// window messages.
    pub fn watch() {
        SETTINGS.get_or_init(|| {
            let energy = PowerManager::EnergySaverStatusChanged(&EventHandler::new(|_, _| {
                request_refresh();
                Ok(())
            }));
            if let Err(e) = energy {
                tracing::warn!("cannot follow the energy saver: {e}");
            }
            let settings = UISettings::new().and_then(|settings| {
                settings.AdvancedEffectsEnabledChanged(&TypedEventHandler::new(|_, _| {
                    request_refresh();
                    Ok(())
                }))?;
                Ok(settings)
            });
            settings
                .inspect_err(|e| tracing::warn!("cannot follow transparency effects: {e}"))
                .ok()
        });
    }

    /// An answer Windows does not give counts as "nothing in the way".
    pub fn read() -> System {
        System {
            build: build(),
            transparency: SETTINGS
                .get()
                .and_then(Option::as_ref)
                .and_then(|settings| settings.AdvancedEffectsEnabled().ok())
                .unwrap_or(true),
            energy_saver: PowerManager::EnergySaverStatus()
                .is_ok_and(|status| status == EnergySaverStatus::On),
            contrast: contrast_theme(),
        }
    }

    fn build() -> u32 {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: fills the struct it is given, whose size is set.
        let status = unsafe { RtlGetVersion(&mut version) };
        if status.is_ok() {
            version.dwBuildNumber
        } else {
            0
        }
    }

    fn contrast_theme() -> bool {
        let mut contrast = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        // SAFETY: fills the struct it is given, whose size is set and passed.
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some(&mut contrast as *mut _ as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        read.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
    }

    fn handle(window: &WebviewWindow) -> Result<HWND, String> {
        window
            .hwnd()
            .map(|hwnd| HWND(hwnd.0 as _))
            .map_err(|e| e.to_string())
    }

    pub fn turn_on(
        window: &WebviewWindow,
        material: GlassMaterial,
        dark: bool,
    ) -> Result<(), String> {
        let hwnd = handle(window)?;
        let kind = match material {
            GlassMaterial::Acrylic => DWMSBT_TRANSIENTWINDOW,
            GlassMaterial::Mica => DWMSBT_MAINWINDOW,
        };
        set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark))?;
        see_through(hwnd, true)?;
        window
            .set_background_color(Some(tauri::window::Color(0, 0, 0, 0)))
            .map_err(|e| e.to_string())?;
        set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, kind.0)?;
        paint_frame(hwnd, true);
        Ok(())
    }

    /// The solid background is painted already. What fails here is only logged: the page
    /// and that colour cover it.
    pub fn turn_off(window: &WebviewWindow, os_dark: bool) {
        let done = handle(window).and_then(|hwnd| {
            set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE.0)?;
            see_through(hwnd, false)?;
            set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(os_dark))?;
            paint_frame(hwnd, false);
            Ok(())
        });
        if let Err(e) = done {
            tracing::warn!("failed to clear the window material: {e}");
        }
    }

    fn set_attribute(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: i32) -> Result<(), String> {
        // SAFETY: both attributes take a 4-byte value, which outlives the call.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                &value as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            )
        }
        .map_err(|e| format!("DWM attribute {}: {e}", attribute.0))
    }

    /// What tao does for a window created with `transparent: true` (0.37.1,
    /// `InitData::on_create` in `platform_impl/windows/window.rs`; compare on a tao
    /// update), on an open one: DWM takes the window's own alpha, so what the page leaves
    /// clear shows the material.
    fn see_through(hwnd: HWND, on: bool) -> Result<(), String> {
        // SAFETY: plain DWM and GDI calls on our own live window; the region is freed
        // after use.
        unsafe {
            let region = if on {
                CreateRectRgn(0, 0, -1, -1)
            } else {
                HRGN::default()
            };
            let blur = DWM_BLURBEHIND {
                dwFlags: if on {
                    DWM_BB_ENABLE | DWM_BB_BLURREGION
                } else {
                    DWM_BB_ENABLE
                },
                fEnable: on.into(),
                hRgnBlur: region,
                fTransitionOnMaximized: false.into(),
            };
            let done = DwmEnableBlurBehindWindow(hwnd, &blur);
            if on {
                let _ = DeleteObject(region.into());
            }
            done.map_err(|e| format!("see-through {on}: {e}"))
        }
    }

    /// Without the focus Windows fills the material with one flat colour, so the frame is
    /// painted as active while there is one (plan P-10), and as it is otherwise.
    fn paint_frame(hwnd: HWND, material: bool) {
        // SAFETY: plain calls on our own live window, on its thread.
        unsafe {
            if GetForegroundWindow() != hwnd {
                DefWindowProcW(
                    hwnd,
                    WM_NCACTIVATE,
                    WPARAM(usize::from(material)),
                    LPARAM(0),
                );
            }
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if REFRESH.get() == Some(&msg) {
            POSTED.store(false, Ordering::SeqCst);
            if let Some(app) = APP.get() {
                refresh(app);
            }
            return LRESULT(0);
        }
        // Copied out: no lock is held while the window handles the message.
        let applied = state().applied;
        let result = DefSubclassProc(hwnd, msg, wparam, lparam);
        match (msg, applied) {
            // After tao, which reads the focus from this same message.
            (WM_NCACTIVATE, Applied::Material(..)) if wparam.0 == 0 => {
                DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(0));
            }
            (WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE, _) => {
                // tao has just written the system's side.
                if let Applied::Material(_, dark) = applied {
                    let _ = set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
                }
                request_refresh();
            }
            (WM_NCDESTROY, _) => {
                WINDOW.store(0, Ordering::SeqCst);
                let _ = RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID);
            }
            _ => {}
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Theme;

    const FINE: System = System {
        build: 26300,
        transparency: true,
        energy_saver: false,
        contrast: false,
    };

    fn glass() -> Config {
        let mut config = Config::default();
        config.ui.switch_mode(UiMode::Glass);
        config
    }

    #[test]
    fn only_glass_gets_a_material() {
        let can = describe(&FINE, false);
        let mut config = glass();
        assert_eq!(
            wanted(&config, false, can),
            Some((GlassMaterial::Acrylic, true))
        );
        config.glass.material = GlassMaterial::Mica;
        assert_eq!(
            wanted(&config, false, can),
            Some((GlassMaterial::Mica, true))
        );
        for mode in [UiMode::Atmosphere, UiMode::Instrument, UiMode::Rack] {
            config.ui.mode = mode;
            assert_eq!(wanted(&config, false, can), None, "{mode:?}");
        }
    }

    #[test]
    fn its_side_follows_the_theme() {
        let can = describe(&FINE, false);
        let mut config = glass();
        let side = |config: &Config, os_dark| wanted(config, os_dark, can).unwrap().1;
        config.ui.theme = Theme::Light;
        assert!(!side(&config, true));
        config.ui.theme = Theme::System;
        assert!(side(&config, true));
        assert!(!side(&config, false));
    }

    #[test]
    fn windows_can_say_no_and_the_ui_hears_why() {
        let config = glass();
        for (system, reason) in [
            (
                System {
                    transparency: false,
                    ..FINE
                },
                NoMaterial::Transparency,
            ),
            (
                System {
                    energy_saver: true,
                    ..FINE
                },
                NoMaterial::EnergySaver,
            ),
            // A contrast theme turns transparency off too; it is the reason to name.
            (
                System {
                    contrast: true,
                    transparency: false,
                    ..FINE
                },
                NoMaterial::Contrast,
            ),
        ] {
            let can = describe(&system, false);
            assert!(can.supported && !can.available);
            assert_eq!(can.reason, Some(reason));
            assert_eq!(wanted(&config, true, can), None);
        }
        let failed = describe(&FINE, true);
        assert_eq!(failed.reason, Some(NoMaterial::Failed));
        assert_eq!(wanted(&config, true, failed), None);
    }

    #[test]
    fn before_windows_11_22h2_it_is_not_offered() {
        for build in [0, 19045, 22000, 22522] {
            let can = describe(&System { build, ..FINE }, false);
            assert!(!can.supported && !can.available, "{build}");
            assert_eq!(can.reason, None);
        }
        assert!(
            describe(
                &System {
                    build: 22523,
                    ..FINE
                },
                false
            )
            .available
        );
    }

    /// The UI's wire format (`WindowMaterial` in `api.ts`).
    #[test]
    fn the_reason_is_sent_in_kebab_case() {
        let can = describe(
            &System {
                energy_saver: true,
                ..FINE
            },
            false,
        );
        assert_eq!(
            serde_json::to_value(can).unwrap(),
            serde_json::json!({"supported": true, "available": false, "reason": "energy-saver"})
        );
    }
}

//! Linux: the page draws at the monitor's refresh rate.
//!
//! WebKitGTK paces a page's frames (`requestAnimationFrame`, CSS transitions,
//! scrolling) by the monitor's vertical blank, which it reads from the kernel
//! (DRM). Two things kept that from happening on ordinary desktops
//! (`plans/notes/2026-12-24-linux-frame-pacing.md`):
//!
//! 1. **The monitor was not found.** WebKit looks for the kernel connector
//!    whose physical size equals GDK's to the millimetre. X11 reports the size
//!    of the EDID's detailed timing (597 x 336 mm) and the kernel its whole
//!    centimetres (600 x 340 mm), so for many monitors nothing matches and
//!    WebKit falls back to a free-running 60 Hz timer: 60 frames a second at
//!    uneven moments, on a 165 Hz screen too. GDK has no setter for the size,
//!    so this executable answers `gdk_monitor_get_width_mm` and `_height_mm`
//!    itself: the dynamic linker finds the executable's symbol before
//!    libgdk's. The answer is the kernel's size for that monitor, or GDK's own
//!    when no connector fits.
//! 2. **WebKit prefers about 60 fps.** On a faster monitor it divides the rate
//!    down (165 to 82, 144 to 72), where WebView2 draws every refresh.
//!    [`install`] turns that preference off.
//!
//! When any of this fails the page keeps the 60 Hz timer, as before.

/// What is compared of a monitor: GDK's view of it, or the kernel's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Output {
    size_mm: (u32, u32),
    mode_px: (u32, u32),
    refresh_mhz: u32,
}

/// How far the two sizes of one monitor may lie apart: the EDID's size in whole
/// centimetres is rounded or cut off.
const SIZE_SLACK_MM: u32 = 10;

/// Largest side first, so a rotated monitor compares like an upright one.
fn sides((a, b): (u32, u32)) -> (u32, u32) {
    (a.max(b), a.min(b))
}

fn near(a: (u32, u32), b: (u32, u32)) -> bool {
    let (a, b) = (sides(a), sides(b));
    a.0.abs_diff(b.0) <= SIZE_SLACK_MM && a.1.abs_diff(b.1) <= SIZE_SLACK_MM
}

/// The kernel's physical size for GDK's `monitor`, among the connected
/// `outputs`: an exact size first, then the nearest mode among the sizes within
/// the slack. A monitor whose size GDK does not know or makes up (0 mm, or one
/// derived from 96 dpi) is told by its mode, when only one output shows it.
fn kernel_size(monitor: Output, outputs: &[Output]) -> Option<(u32, u32)> {
    if outputs.iter().any(|o| o.size_mm == monitor.size_mm) {
        return Some(monitor.size_mm);
    }
    let same_mode = |o: &&Output| sides(o.mode_px) == sides(monitor.mode_px);
    let by_size = outputs
        .iter()
        .filter(|o| near(o.size_mm, monitor.size_mm))
        .min_by_key(|o| (!same_mode(o), o.refresh_mhz.abs_diff(monitor.refresh_mhz)));
    if let Some(output) = by_size {
        return Some(output.size_mm);
    }
    let mut by_mode = outputs.iter().filter(same_mode);
    match (by_mode.next(), by_mode.next()) {
        (Some(only), None) => Some(only.size_mm),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
pub use linux::install;

#[cfg(target_os = "linux")]
mod linux {
    use super::{kernel_size, Output};
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::os::fd::{AsFd, BorrowedFd};
    use std::sync::{Mutex, OnceLock};

    use drm::control::{connector, Device as _};
    use gdk_sys::GdkMonitor;
    use glib::translate::ToGlibPtr;

    /// One DRM node (`/dev/dri/card*`), opened to read its connectors.
    struct Card(std::fs::File);

    impl AsFd for Card {
        fn as_fd(&self) -> BorrowedFd<'_> {
            self.0.as_fd()
        }
    }
    impl drm::Device for Card {}
    impl drm::control::Device for Card {}

    impl Card {
        /// The outputs showing a picture. Reads what the kernel already knows:
        /// probing a connector takes tens of milliseconds.
        fn outputs(&self) -> Vec<Output> {
            let Ok(resources) = self.resource_handles() else {
                return Vec::new();
            };
            let shown = |handle: &connector::Handle| {
                let info = self.get_connector(*handle, false).ok()?;
                if info.state() != connector::State::Connected {
                    return None;
                }
                let encoder = self.get_encoder(info.current_encoder()?).ok()?;
                let mode = self.get_crtc(encoder.crtc()?).ok()?.mode()?;
                let (width, height) = mode.size();
                Some(Output {
                    size_mm: info.size()?,
                    mode_px: (width.into(), height.into()),
                    refresh_mhz: mode.vrefresh() * 1000,
                })
            };
            resources.connectors().iter().filter_map(shown).collect()
        }
    }

    fn kernel_outputs() -> Vec<Output> {
        let Ok(nodes) = std::fs::read_dir("/dev/dri") else {
            return Vec::new();
        };
        nodes
            .flatten()
            .filter(|node| node.file_name().to_string_lossy().starts_with("card"))
            .filter_map(|node| {
                // Read and write, as WebKit opens it; mode setting needs more.
                let file = std::fs::File::options()
                    .read(true)
                    .write(true)
                    .open(node.path())
                    .ok()?;
                Some(Card(file).outputs())
            })
            .flatten()
            .collect()
    }

    type SizeFn = unsafe extern "C" fn(*mut GdkMonitor) -> c_int;

    /// GDK's own `gdk_monitor_get_<side>_mm`, which this executable's hides.
    fn gdk_size_fn(cell: &'static OnceLock<Option<SizeFn>>, name: &CStr) -> Option<SizeFn> {
        *cell.get_or_init(|| {
            // SAFETY: the symbol has this signature in every GTK 3.22 and later.
            unsafe {
                let symbol = libc::dlsym(libc::RTLD_NEXT, name.as_ptr());
                (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, SizeFn>(symbol))
            }
        })
    }

    /// GDK's size of `monitor`.
    unsafe fn gdk_size(monitor: *mut GdkMonitor) -> (c_int, c_int) {
        static WIDTH: OnceLock<Option<SizeFn>> = OnceLock::new();
        static HEIGHT: OnceLock<Option<SizeFn>> = OnceLock::new();
        let read = |f: Option<SizeFn>| f.map_or(0, |f| unsafe { f(monitor) });
        (
            read(gdk_size_fn(&WIDTH, c"gdk_monitor_get_width_mm")),
            read(gdk_size_fn(&HEIGHT, c"gdk_monitor_get_height_mm")),
        )
    }

    /// The size WebKit is told. A found one is kept, so the width and the height
    /// of one question agree; a miss is asked again (a screen may be asleep).
    unsafe fn reported_size(monitor: *mut GdkMonitor) -> (c_int, c_int) {
        static FOUND: Mutex<Vec<(Output, (u32, u32))>> = Mutex::new(Vec::new());
        let (width, height) = unsafe { gdk_size(monitor) };
        if monitor.is_null() {
            return (width, height);
        }
        let mut area = gdk_sys::GdkRectangle {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        let (scale, refresh) = unsafe {
            gdk_sys::gdk_monitor_get_geometry(monitor, &mut area);
            (
                gdk_sys::gdk_monitor_get_scale_factor(monitor),
                gdk_sys::gdk_monitor_get_refresh_rate(monitor),
            )
        };
        let px = |side: c_int| (side * scale).max(0) as u32;
        let seen = Output {
            size_mm: (width.max(0) as u32, height.max(0) as u32),
            mode_px: (px(area.width), px(area.height)),
            refresh_mhz: refresh.max(0) as u32,
        };
        let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
        let known = found
            .iter()
            .find(|(o, _)| *o == seen)
            .map(|(_, size)| *size);
        let size = known.or_else(|| {
            let size = kernel_size(seen, &kernel_outputs())?;
            tracing::info!(gdk = ?seen, kernel_mm = ?size, "monitor matched to its connector");
            found.push((seen, size));
            Some(size)
        });
        size.map_or((width, height), |(w, h)| (w as c_int, h as c_int))
    }

    /// Stands in for GDK's function in the whole process (module docs, 1).
    ///
    /// # Safety
    /// `monitor` is a live `GdkMonitor`, as GDK's own function asks.
    #[no_mangle]
    pub unsafe extern "C" fn gdk_monitor_get_width_mm(monitor: *mut GdkMonitor) -> c_int {
        unsafe { reported_size(monitor).0 }
    }

    /// Stands in for GDK's function in the whole process (module docs, 1).
    ///
    /// # Safety
    /// `monitor` is a live `GdkMonitor`, as GDK's own function asks.
    #[no_mangle]
    pub unsafe extern "C" fn gdk_monitor_get_height_mm(monitor: *mut GdkMonitor) -> c_int {
        unsafe { reported_size(monitor).1 }
    }

    /// WebKit's feature list (2.42 and later). Looked up while running: linking
    /// to it would keep the app from starting on an older WebKitGTK.
    struct Features {
        all: unsafe extern "C" fn() -> *mut c_void,
        len: unsafe extern "C" fn(*mut c_void) -> usize,
        get: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
        id: unsafe extern "C" fn(*mut c_void) -> *const c_char,
        enable: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int),
        unref: unsafe extern "C" fn(*mut c_void),
    }

    impl Features {
        fn load() -> Option<Self> {
            fn symbol(name: &CStr) -> Option<*mut c_void> {
                let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
                (!symbol.is_null()).then_some(symbol)
            }
            // SAFETY: the signatures of WebKitFeature.h and WebKitSettings.h.
            unsafe {
                Some(Self {
                    all: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_void>(
                        symbol(c"webkit_settings_get_all_features")?,
                    ),
                    len: std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn(*mut c_void) -> usize,
                    >(symbol(c"webkit_feature_list_get_length")?),
                    get: std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
                    >(symbol(c"webkit_feature_list_get")?),
                    id: std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn(*mut c_void) -> *const c_char,
                    >(symbol(c"webkit_feature_get_identifier")?),
                    enable: std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn(*mut c_void, *mut c_void, c_int),
                    >(symbol(c"webkit_settings_set_feature_enabled")?),
                    unref: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(
                        symbol(c"webkit_feature_list_unref")?,
                    ),
                })
            }
        }

        /// Turns the feature `name` off; whether this WebKit has it.
        ///
        /// # Safety
        /// `settings` is a live `WebKitSettings`.
        unsafe fn disable(&self, settings: *mut c_void, name: &CStr) -> bool {
            unsafe {
                let list = (self.all)();
                let feature = (0..(self.len)(list))
                    .map(|i| (self.get)(list, i))
                    .find(|feature| CStr::from_ptr((self.id)(*feature)) == name);
                if let Some(feature) = feature {
                    (self.enable)(settings, feature, 0);
                }
                (self.unref)(list);
                feature.is_some()
            }
        }
    }

    /// Lets the page draw at the monitor's rate instead of near 60 fps.
    pub fn install(window: &tauri::WebviewWindow) {
        use webkit2gtk::WebViewExt;
        let result = window.with_webview(|webview| {
            let Some(settings) = webview.inner().settings() else {
                return;
            };
            let settings: *mut webkit2gtk::ffi::WebKitSettings = settings.to_glib_none().0;
            // SAFETY: `settings` outlives this call.
            let off = Features::load().is_some_and(|features| unsafe {
                features.disable(settings.cast(), c"PreferPageRenderingUpdatesNear60FPS")
            });
            if !off {
                tracing::info!("this WebKitGTK keeps pages near 60 fps");
            }
        });
        if let Err(e) = result {
            tracing::warn!("the page's frame rate was not set: {e}");
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// WebKit finds the function only among the executable's dynamic symbols.
        #[test]
        fn the_executable_answers_for_gdk() {
            for (name, ours) in [
                (
                    c"gdk_monitor_get_width_mm",
                    gdk_monitor_get_width_mm as SizeFn,
                ),
                (
                    c"gdk_monitor_get_height_mm",
                    gdk_monitor_get_height_mm as SizeFn,
                ),
            ] {
                let first = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
                assert_eq!(first, ours as *mut c_void, "{name:?}");
                let next = unsafe { libc::dlsym(libc::RTLD_NEXT, name.as_ptr()) };
                assert!(!next.is_null() && next != first, "{name:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn output(size_mm: (u32, u32), mode_px: (u32, u32), refresh_mhz: u32) -> Output {
        Output {
            size_mm,
            mode_px,
            refresh_mhz,
        }
    }

    #[test]
    fn a_monitor_whose_sizes_differ_by_rounding_is_found() {
        // X11's detailed timing against the kernel's whole centimetres.
        let monitor = output((597, 336), (2560, 1440), 164_833);
        let kernel = [output((600, 340), (2560, 1440), 165_000)];
        assert_eq!(kernel_size(monitor, &kernel), Some((600, 340)));
    }

    #[test]
    fn an_exact_size_is_kept() {
        let monitor = output((597, 336), (2560, 1440), 60_000);
        let kernel = [
            output((600, 340), (2560, 1440), 60_000),
            output((597, 336), (1920, 1080), 60_000),
        ];
        assert_eq!(kernel_size(monitor, &kernel), Some((597, 336)));
    }

    #[test]
    fn of_two_alike_the_nearest_mode_wins() {
        let kernel = [
            output((600, 340), (1920, 1080), 60_000),
            output((600, 330), (2560, 1440), 60_000),
            output((590, 340), (2560, 1440), 144_000),
        ];
        let monitor = output((597, 336), (2560, 1440), 143_912);
        assert_eq!(kernel_size(monitor, &kernel), Some((590, 340)));
    }

    #[test]
    fn a_rotated_monitor_gets_the_size_the_kernel_reports() {
        let monitor = output((336, 597), (1440, 2560), 60_000);
        let kernel = [output((600, 340), (2560, 1440), 60_000)];
        assert_eq!(kernel_size(monitor, &kernel), Some((600, 340)));
    }

    #[test]
    fn a_made_up_size_falls_back_to_the_only_output_with_the_mode() {
        let monitor = output((677, 381), (2560, 1440), 60_000);
        let one = output((600, 340), (2560, 1440), 60_000);
        let other = output((520, 290), (1920, 1080), 60_000);
        assert_eq!(kernel_size(monitor, &[other, one]), Some((600, 340)));
        // Two screens with that mode: a guess could pace by the wrong one.
        let twin = output((700, 390), (2560, 1440), 60_000);
        assert_eq!(
            kernel_size(output((0, 0), (2560, 1440), 60_000), &[one, twin]),
            None
        );
    }

    #[test]
    fn nothing_connected_keeps_gdks_size() {
        assert_eq!(
            kernel_size(output((597, 336), (2560, 1440), 60_000), &[]),
            None
        );
    }
}

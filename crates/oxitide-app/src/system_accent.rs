//! The desktop's own accent colour, followed live (TA-D4, LX-D14): Windows' personalization
//! accent, or on Linux what `linux/accent.rs` finds. Nothing is read or followed until
//! something asks: the accent row in Settings, or a look that uses it.

use std::sync::Mutex;

use tauri::{AppHandle, Emitter};

pub type Rgb = (u8, u8, u8);

/// Emitted with the new code (`#rrggbb`), or null, when the accent changes.
const EVENT: &str = "system_accent";

static ACCENT: Mutex<Option<Rgb>> = Mutex::new(None);
static STARTED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

fn accent() -> std::sync::MutexGuard<'static, Option<Rgb>> {
    ACCENT.lock().unwrap_or_else(|e| e.into_inner())
}

/// The accent now. The first call reads it and starts following it.
pub async fn get(app: &AppHandle) -> Option<String> {
    STARTED.get_or_init(|| imp::start(app)).await;
    accent().map(crate::palette::color_code)
}

/// The accent as the desktop just gave it. Tells the UI when it is a new one.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub fn changed(app: &AppHandle, new: Option<Rgb>) {
    if std::mem::replace(&mut *accent(), new) != new {
        let _ = app.emit(EVENT, new.map(crate::palette::color_code));
    }
}

#[cfg(target_os = "linux")]
use crate::linux::accent as imp;

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;

    use tauri::AppHandle;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::ViewManagement::{UIColorType, UISettings};

    /// Kept for the app's life: dropping it ends the events.
    static SETTINGS: OnceLock<Option<UISettings>> = OnceLock::new();

    pub async fn start(app: &AppHandle) {
        let app = app.clone();
        SETTINGS.get_or_init(|| {
            follow(&app)
                .inspect_err(|e| tracing::warn!("no accent colour from Windows: {e}"))
                .ok()
        });
    }

    fn follow(app: &AppHandle) -> windows::core::Result<UISettings> {
        let settings = UISettings::new()?;
        super::changed(app, Some(read(&settings)?));
        let app = app.clone();
        settings.ColorValuesChanged(&TypedEventHandler::new(
            move |settings: windows::core::Ref<UISettings>, _| {
                if let Some(settings) = settings.as_ref() {
                    super::changed(&app, Some(read(settings)?));
                }
                Ok(())
            },
        ))?;
        Ok(settings)
    }

    fn read(settings: &UISettings) -> windows::core::Result<super::Rgb> {
        let color = settings.GetColorValue(UIColorType::Accent)?;
        Ok((color.R, color.G, color.B))
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub async fn start(_app: &tauri::AppHandle) {}
}

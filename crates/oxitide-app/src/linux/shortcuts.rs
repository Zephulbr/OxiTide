//! Global hotkeys in a Wayland session, through the desktop's `GlobalShortcuts` portal
//! (spec LX-D6, LX-D7). An app cannot grab keys on Wayland: it tells the desktop which
//! shortcuts it has, the desktop's own dialog chooses the keys, and the desktop says when one
//! is pressed.
//!
//! - **It works only when it has answered.** niri 26.04 offers the interface and then fails or
//!   hangs. So the desktop is taken at its word only after `BindShortcuts` succeeded; a failure
//!   leaves the commands (`launch.rs`) for the rest of the run.
//! - **Every call has a limit but the wait for that answer:** the user may be reading the
//!   desktop's dialog. Settings shows the commands meanwhile.
//! - **Asked for only by the user,** or at a start after they set it up. Hotkeys from an X11
//!   session are asked for once, unless the answer is no.
//! - **A connection of its own.** The app ID has to be registered before any other portal call
//!   on a connection, and the file dialogs have theirs.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use futures_util::StreamExt;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{Modifiers, Shortcut};
use zbus::zvariant::{DeserializeDict, DynamicType, OwnedObjectPath, OwnedValue, Type, Value};
use zbus::{proxy::CacheProperties, Connection, Proxy};

use crate::config::HotkeysConfig;
use crate::hotkeys::{self, HotkeyPhase, HotkeyStatus, HotkeyWay};
use crate::shell_text::{self, ShellText};
use crate::state::AppState;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const LIMIT: Duration = Duration::from_secs(5);
/// A portal that restarts is given this long to come back, this many times in a row.
const RETRY_AFTER: Duration = Duration::from_secs(3);
const RETRIES: u32 = 3;

struct State {
    /// The interface's version, once the portal has said it has one.
    version: Option<u32>,
    /// Setting up failed; not tried again until the next start.
    failed: bool,
    phase: HotkeyPhase,
    keys: BTreeMap<String, String>,
    session: Option<(Connection, OwnedObjectPath)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    version: None,
    failed: false,
    phase: HotkeyPhase::Idle,
    keys: BTreeMap::new(),
    session: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn describe(&self) -> HotkeyStatus {
        let way = if self.version.is_some() && !self.failed {
            HotkeyWay::Portal
        } else {
            HotkeyWay::Commands
        };
        HotkeyStatus {
            way,
            phase: self.phase,
            keys: self.keys.clone(),
            can_change: self.phase == HotkeyPhase::Ready && self.version >= Some(2),
            commands: crate::launch::commands(&crate::launch::program()),
        }
    }
}

/// Why the shortcuts are not (or no longer) bound.
#[derive(Debug)]
enum Failure {
    /// The user closed the desktop's dialog.
    Cancelled,
    /// The portal went away, or closed the session.
    Gone,
    Unavailable(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("the desktop's dialog was closed"),
            Self::Gone => f.write_str("the portal went away"),
            Self::Unavailable(reason) => f.write_str(reason),
        }
    }
}

impl From<zbus::Error> for Failure {
    fn from(error: zbus::Error) -> Self {
        Self::Unavailable(error.to_string())
    }
}

/// What Settings shows. Asks the portal once, while its version is not known.
pub async fn status() -> HotkeyStatus {
    let ask = {
        let state = state();
        state.version.is_none() && !state.failed && state.phase == HotkeyPhase::Idle
    };
    if ask {
        match Portal::open().await {
            Ok(portal) => state().version = Some(portal.version),
            Err(e) => tracing::debug!(target: "hotkeys", "no shortcuts portal: {e}"),
        }
    }
    state().describe()
}

/// At startup: binds again what the user set up.
pub fn start(app: &AppHandle, config: &HotkeysConfig) {
    if !hotkeys::is_direct() && at_start(config) {
        set_up(app);
    }
}

/// Whether a start binds the hotkeys: the user's last answer decides, and until there is one,
/// whether they have hotkeys from an X11 session.
fn at_start(config: &HotkeysConfig) -> bool {
    config
        .portal
        .unwrap_or_else(|| !hotkeys::bindings(config).is_empty())
}

/// Asks the desktop to bind the shortcuts, and serves them from then on.
pub fn set_up(app: &AppHandle) {
    {
        let mut state = state();
        if state.phase != HotkeyPhase::Idle || state.failed {
            return;
        }
        state.phase = HotkeyPhase::Waiting;
    }
    announce(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut tries = 0;
        let failure = loop {
            let mut bound = false;
            let Err(failure) = serve(&app, &mut bound).await;
            tries = if bound { 1 } else { tries + 1 };
            if !matches!(failure, Failure::Gone) || tries > RETRIES {
                break failure;
            }
            tracing::info!(target: "hotkeys", "the desktop's portal went away; trying again");
            tokio::time::sleep(RETRY_AFTER).await;
        };
        {
            let mut state = state();
            state.phase = HotkeyPhase::Idle;
            state.keys.clear();
            state.session = None;
            state.failed = matches!(failure, Failure::Unavailable(_));
        }
        tracing::info!(target: "hotkeys", "the desktop holds no hotkeys for the app: {failure}");
        announce(&app);
        if matches!(failure, Failure::Cancelled) {
            remember(&app, false);
        }
    });
}

/// Opens the desktop's own dialog for the bound shortcuts.
pub async fn change() -> Result<(), String> {
    let Some((connection, session)) = state().session.clone() else {
        return Err("no hotkeys are set up".into());
    };
    let options: HashMap<&str, Value> = HashMap::new();
    shortcuts_proxy(&connection)
        .await
        .map_err(|e| e.to_string())?
        .call_method("ConfigureShortcuts", &(&session, "", options))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn announce(app: &AppHandle) {
    let status = state().describe();
    let _ = app.emit(hotkeys::STATUS_EVENT, status);
}

/// Binds the shortcuts and runs their actions until something ends it.
async fn serve(app: &AppHandle, bound: &mut bool) -> Result<std::convert::Infallible, Failure> {
    let portal = Portal::open().await?;
    state().version = Some(portal.version);
    let session = portal.create_session().await?;
    // Listening starts before the binding, so no press right after it is lost.
    let mut activated = portal.shortcuts.receive_signal("Activated").await?;
    let mut changed = portal.shortcuts.receive_signal("ShortcutsChanged").await?;
    let mut owner = portal.shortcuts.receive_owner_changed().await?;
    let session_proxy = proxy(
        &portal.connection,
        session.as_str(),
        "org.freedesktop.portal.Session",
    )
    .await?;
    let mut closed = session_proxy.receive_signal("Closed").await?;

    let config = app.state::<AppState>().config().hotkeys;
    let keys = portal.bind(&session, &wanted(&config)).await?;
    *bound = true;
    {
        let mut state = state();
        state.phase = HotkeyPhase::Ready;
        state.keys = keys;
        state.session = Some((portal.connection.clone(), session.clone()));
    }
    announce(app);
    remember(app, true);
    loop {
        tokio::select! {
            Some(message) = activated.next() => {
                type Pressed = (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>);
                let Ok((from, id, _, _)) = message.body().deserialize::<Pressed>() else {
                    continue;
                };
                if let Some(action) = hotkeys::action_from_name(&id).filter(|_| from == session) {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || hotkeys::run(&handle, action));
                }
            }
            Some(message) = changed.next() => {
                let body = message.body();
                let Ok((from, shortcuts)) =
                    body.deserialize::<(OwnedObjectPath, Vec<(String, Info)>)>()
                else {
                    continue;
                };
                if from == session {
                    state().keys = keys_of(shortcuts);
                    announce(app);
                }
            }
            _ = closed.next() => return Err(Failure::Gone),
            new = owner.next() => {
                if !matches!(new, Some(Some(_))) {
                    return Err(Failure::Gone);
                }
            }
        }
    }
}

/// Keeps the user's answer in the config, on the main thread like every other config writer.
fn remember(app: &AppHandle, answer: bool) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let state = handle.state::<AppState>();
        let mut config = state.config();
        if config.hotkeys.portal == Some(answer) {
            return;
        }
        config.hotkeys.portal = Some(answer);
        if let Err(e) = config.save() {
            tracing::warn!("failed to save the hotkeys' setup: {e}");
        }
        state.set_config(config);
    });
}

/// A shortcut as `BindShortcuts` takes it: its ID, and what the desktop's dialog shows.
type Wanted = (&'static str, HashMap<&'static str, Value<'static>>);

/// Every action, whether it has a key or not: the desktop's dialog is where they get one.
fn wanted(config: &HotkeysConfig) -> Vec<Wanted> {
    let (parsed, _) = hotkeys::parsed_bindings(config);
    hotkeys::ACTIONS
        .into_iter()
        .map(|action| {
            let label = shell_text::text(match action {
                "play_pause" => ShellText::TrayPlayPause,
                "next" => ShellText::TrayNext,
                "prev" => ShellText::TrayPrevious,
                "volume_up" => ShellText::HotkeyVolumeUp,
                "volume_down" => ShellText::HotkeyVolumeDown,
                _ => ShellText::TrayShowHide,
            });
            let mut info = HashMap::from([("description", Value::from(label))]);
            let key = parsed.iter().find(|(name, _)| *name == action);
            if let Some(trigger) = key.and_then(|(_, shortcut)| trigger(shortcut)) {
                info.insert("preferred_trigger", Value::from(trigger));
            }
            (action, info)
        })
        .collect()
}

/// One of our keys in the portal's own notation (the XDG shortcuts specification): modifiers
/// in capitals and an xkb key name, `CTRL+ALT+p`. `None` for a key without a name there.
fn trigger(shortcut: &Shortcut) -> Option<String> {
    let modifiers = [
        (Modifiers::CONTROL, "CTRL"),
        (Modifiers::ALT, "ALT"),
        (Modifiers::SHIFT, "SHIFT"),
        (Modifiers::SUPER, "LOGO"),
    ];
    let mut parts: Vec<String> = modifiers
        .iter()
        .filter(|(modifier, _)| shortcut.mods.contains(*modifier))
        .map(|(_, name)| name.to_string())
        .collect();
    parts.push(key_name(&shortcut.key.to_string())?);
    Some(parts.join("+"))
}

/// The xkb name of a key, from its W3C `code`.
fn key_name(code: &str) -> Option<String> {
    let single = |rest: &str| rest.len() == 1;
    if let Some(letter) = code.strip_prefix("Key").filter(|rest| single(rest)) {
        return Some(letter.to_ascii_lowercase());
    }
    if let Some(digit) = code.strip_prefix("Digit").filter(|rest| single(rest)) {
        return Some(digit.to_string());
    }
    if let Some(digit) = code.strip_prefix("Numpad").filter(|rest| single(rest)) {
        return Some(format!("KP_{digit}"));
    }
    if code
        .strip_prefix('F')
        .is_some_and(|number| number.parse::<u8>().is_ok())
    {
        return Some(code.to_string());
    }
    let name = match code {
        "Space" => "space",
        "Enter" => "Return",
        "Backspace" => "BackSpace",
        "Tab" | "Escape" | "Insert" | "Delete" | "Home" | "End" => code,
        "PageUp" => "Page_Up",
        "PageDown" => "Page_Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "Minus" => "minus",
        "Equal" => "equal",
        "Comma" => "comma",
        "Period" => "period",
        "Slash" => "slash",
        "Backslash" => "backslash",
        "Semicolon" => "semicolon",
        "Quote" => "apostrophe",
        "Backquote" => "grave",
        "BracketLeft" => "bracketleft",
        "BracketRight" => "bracketright",
        "MediaPlayPause" => "XF86AudioPlay",
        "MediaStop" => "XF86AudioStop",
        "MediaTrackNext" => "XF86AudioNext",
        "MediaTrackPrevious" => "XF86AudioPrev",
        "AudioVolumeUp" => "XF86AudioRaiseVolume",
        "AudioVolumeDown" => "XF86AudioLowerVolume",
        "AudioVolumeMute" => "XF86AudioMute",
        _ => return None,
    };
    Some(name.to_string())
}

#[derive(DeserializeDict, Type, Debug, Default)]
#[zvariant(signature = "dict")]
struct Info {
    trigger_description: Option<String>,
}

#[derive(DeserializeDict, Type, Debug, Default)]
#[zvariant(signature = "dict")]
struct Bound {
    shortcuts: Option<Vec<(String, Info)>>,
}

#[derive(DeserializeDict, Type, Debug, Default)]
#[zvariant(signature = "dict")]
struct Created {
    session_handle: Option<String>,
}

/// The keys by action, without the actions that have none.
fn keys_of(shortcuts: Vec<(String, Info)>) -> BTreeMap<String, String> {
    shortcuts
        .into_iter()
        .filter_map(|(id, info)| Some((id, info.trigger_description?.trim().to_string())))
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}

async fn proxy<'a>(
    connection: &Connection,
    path: &'a str,
    interface: &'a str,
) -> zbus::Result<Proxy<'a>> {
    zbus::proxy::Builder::new(connection)
        .destination(PORTAL)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn shortcuts_proxy(connection: &Connection) -> zbus::Result<Proxy<'static>> {
    proxy(connection, PORTAL_PATH, SHORTCUTS).await
}

struct Portal {
    connection: Connection,
    shortcuts: Proxy<'static>,
    version: u32,
}

impl Portal {
    /// Connects, says who the app is, and asks for the interface's version: an error means
    /// this desktop has none.
    async fn open() -> Result<Self, Failure> {
        let connection = zbus::connection::Builder::session()?
            .method_timeout(LIMIT)
            .build()
            .await?;
        if let Some(id) = super::app_id::installed() {
            let options: HashMap<&str, Value> = HashMap::new();
            let registry = proxy(
                &connection,
                PORTAL_PATH,
                "org.freedesktop.host.portal.Registry",
            )
            .await?;
            // Older portals have no registry; the launcher may have told them already.
            if let Err(e) = registry.call_method("Register", &(id, options)).await {
                tracing::debug!(target: "hotkeys", "the portal did not take the app ID: {e}");
            }
        }
        let shortcuts = shortcuts_proxy(&connection).await?;
        let version = shortcuts.get_property("version").await?;
        Ok(Self {
            connection,
            shortcuts,
            version,
        })
    }

    async fn create_session(&self) -> Result<OwnedObjectPath, Failure> {
        let options = HashMap::from([
            ("handle_token", Value::from("oxitide_session")),
            ("session_handle_token", Value::from("oxitide")),
        ]);
        let body = (options,);
        let answer = self.request::<_, Created>("CreateSession", "oxitide_session", &body);
        let created = tokio::time::timeout(LIMIT, answer)
            .await
            .map_err(|_| Failure::Unavailable("no session within the limit".into()))??;
        created
            .session_handle
            .and_then(|path| OwnedObjectPath::try_from(path).ok())
            .ok_or_else(|| Failure::Unavailable("no session in the answer".into()))
    }

    /// Waits for the desktop's answer for as long as it takes.
    async fn bind(
        &self,
        session: &OwnedObjectPath,
        wanted: &[Wanted],
    ) -> Result<BTreeMap<String, String>, Failure> {
        let options = HashMap::from([("handle_token", Value::from("oxitide_bind"))]);
        let body = (session, wanted, "", options);
        let bound: Bound = self.request("BindShortcuts", "oxitide_bind", &body).await?;
        Ok(keys_of(bound.shortcuts.unwrap_or_default()))
    }

    /// One portal request: the call returns at once, the answer is a signal on an object
    /// whose path follows from our bus name and the token. Listening starts before the call.
    async fn request<B, T>(&self, method: &str, token: &str, body: &B) -> Result<T, Failure>
    where
        B: serde::Serialize + DynamicType,
        T: serde::de::DeserializeOwned + Type,
    {
        let sender = self
            .connection
            .unique_name()
            .map(|name| name.trim_start_matches(':').replace('.', "_"))
            .unwrap_or_default();
        let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
        let request = proxy(&self.connection, &path, "org.freedesktop.portal.Request").await?;
        let mut answers = request.receive_signal("Response").await?;
        let mut owner = self.shortcuts.receive_owner_changed().await?;
        self.shortcuts.call_method(method, body).await?;
        let message = tokio::select! {
            answer = answers.next() => answer.ok_or(Failure::Gone)?,
            _ = owner.next() => return Err(Failure::Gone),
        };
        let body = message.body();
        let (code, answer): (u32, T) = body.deserialize()?;
        match code {
            0 => Ok(answer),
            1 => Err(Failure::Cancelled),
            _ => Err(Failure::Unavailable(format!(
                "{method} was turned down ({code})"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_state(version: Option<u32>, failed: bool, phase: HotkeyPhase) -> HotkeyStatus {
        State {
            version,
            failed,
            phase,
            keys: BTreeMap::new(),
            session: None,
        }
        .describe()
    }

    #[test]
    fn the_portal_counts_only_while_it_has_not_failed() {
        use HotkeyPhase::*;
        assert_eq!(in_state(None, false, Idle).way, HotkeyWay::Commands);
        assert_eq!(in_state(Some(1), false, Idle).way, HotkeyWay::Portal);
        assert_eq!(in_state(Some(1), false, Waiting).way, HotkeyWay::Portal);
        assert_eq!(in_state(Some(1), true, Idle).way, HotkeyWay::Commands);
    }

    #[test]
    fn the_desktop_s_dialog_needs_version_2_and_bound_keys() {
        use HotkeyPhase::*;
        assert!(in_state(Some(2), false, Ready).can_change);
        assert!(!in_state(Some(1), false, Ready).can_change);
        assert!(!in_state(Some(2), false, Idle).can_change);
    }

    #[test]
    fn a_no_is_remembered_and_x11_hotkeys_are_asked_for_once() {
        let mut config = HotkeysConfig::default();
        assert!(!at_start(&config), "a first start asks for nothing");
        config.portal = Some(true);
        assert!(at_start(&config));
        config = HotkeysConfig {
            next: "F9".into(),
            ..HotkeysConfig::default()
        };
        assert!(at_start(&config));
        config.portal = Some(false);
        assert!(!at_start(&config));
    }

    #[test]
    fn every_action_is_offered_and_known_keys_are_asked_for() {
        let config = HotkeysConfig {
            play_pause: "Ctrl+Alt+KeyP".into(),
            next: "MediaTrackNext".into(),
            ..HotkeysConfig::default()
        };
        let wanted = wanted(&config);
        let ids: Vec<&str> = wanted.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, hotkeys::ACTIONS);
        let asked = |id: &str| {
            let (_, info) = wanted.iter().find(|(name, _)| *name == id).unwrap();
            assert!(info.contains_key("description"), "{id}");
            info.get("preferred_trigger")
                .map(|value| String::try_from(value.clone()).unwrap())
        };
        assert_eq!(asked("play_pause").as_deref(), Some("CTRL+ALT+p"));
        assert_eq!(asked("next").as_deref(), Some("XF86AudioNext"));
        assert_eq!(asked("volume_up"), None);
    }

    #[test]
    fn keys_are_written_the_portal_s_way() {
        for (ours, theirs) in [
            ("Super+Shift+F9", Some("SHIFT+LOGO+F9")),
            ("Ctrl+Digit1", Some("CTRL+1")),
            ("Alt+ArrowLeft", Some("ALT+Left")),
            ("Ctrl+Space", Some("CTRL+space")),
            ("Ctrl+Numpad5", Some("CTRL+KP_5")),
            ("AudioVolumeDown", Some("XF86AudioLowerVolume")),
            // A key without a name there is left for the desktop's dialog.
            ("Ctrl+ScrollLock", None),
        ] {
            let shortcut = hotkeys::parse(ours).unwrap();
            assert_eq!(trigger(&shortcut).as_deref(), theirs, "{ours}");
        }
    }

    #[test]
    fn an_action_without_a_key_is_not_among_the_keys() {
        let info = |keys: Option<&str>| Info {
            trigger_description: keys.map(str::to_string),
        };
        let keys = keys_of(vec![
            ("next".into(), info(Some("Meta+N"))),
            ("prev".into(), info(Some(" "))),
            ("show_hide".into(), info(None)),
        ]);
        assert_eq!(
            keys,
            BTreeMap::from([("next".to_string(), "Meta+N".to_string())])
        );
    }
}

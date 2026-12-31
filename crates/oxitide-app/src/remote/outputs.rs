//! Where the PC plays, for a phone (v2.1, RM2-D27): the outputs it may pick
//! from, the pick itself, and the output in use for `RemoteState.output`.
//!
//! A phone picks an output and nothing more. Modes, names, icons, pins and
//! hidden devices stay the PC's, and a pick is checked against the same list the
//! phone was given, so a hidden device or a made-up id is refused.

use oxitide_audio::devices::DeviceKind;
use oxitide_audio::engine::PlaybackState;
use oxitide_audio::output::OutputMode;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::config::AudioConfig;
use crate::player::{device_list_dto, enumerate_devices, OutputDeviceDto, OutputDeviceListDto};
use crate::state::AppState;

/// `RemoteState.output`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputNow {
    /// `None` is the system default.
    pub name: Option<String>,
    pub exclusive: bool,
}

/// One row of `remote_outputs`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOutput {
    /// `""` is the system default.
    pub id: String,
    /// `None` for the system default, which the phone words itself.
    pub name: Option<String>,
    /// The device the system default is right now, when it is known.
    pub now: Option<String>,
    pub kind: DeviceKind,
    /// The icon chosen on the PC: `""` from the kind, `"none"`, or a name.
    pub icon: String,
    pub selected: bool,
    pub exclusive: bool,
    pub connected: bool,
}

/// The output `audio` names, as the phone shows it.
pub fn now(audio: &AudioConfig) -> OutputNow {
    let id = audio.output_device.as_str();
    let name = (!id.is_empty()).then(|| {
        audio
            .devices
            .get(id)
            .and_then(|saved| {
                [saved.nickname.trim(), saved.name.as_str()]
                    .into_iter()
                    .find(|name| !name.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| id.to_owned())
    });
    OutputNow {
        name,
        exclusive: audio.mode_for(id) == OutputMode::Exclusive,
    }
}

/// What a phone may pick from: the system default, then the devices that are
/// there and not hidden, pinned ones first and in the PC's order. The one in use
/// is always on it, unplugged or hidden too.
pub fn choices(list: &OutputDeviceListDto) -> Vec<RemoteOutput> {
    let mut devices: Vec<&OutputDeviceDto> = list
        .devices
        .iter()
        .filter(|device| {
            device.id == list.selected
                || (device.connected && device.present && !device.prefs.hidden)
        })
        .collect();
    devices.sort_by_key(|device| {
        list.pinned
            .iter()
            .position(|id| *id == device.id)
            .unwrap_or(usize::MAX)
    });
    let default = RemoteOutput {
        id: String::new(),
        name: None,
        now: list.system_default.now.clone(),
        kind: DeviceKind::Unknown,
        icon: String::new(),
        selected: list.selected.is_empty(),
        exclusive: list.system_default.mode == OutputMode::Exclusive,
        connected: true,
    };
    std::iter::once(default)
        .chain(devices.into_iter().map(|device| {
            RemoteOutput {
                id: device.id.clone(),
                name: Some(
                    [device.prefs.nickname.trim(), device.name.as_str()]
                        .into_iter()
                        .find(|name| !name.is_empty())
                        .unwrap_or(&device.id)
                        .to_owned(),
                ),
                now: None,
                // An ASIO wrapper is no device of its own (`deviceIcon`).
                kind: if device.wrapper {
                    DeviceKind::Virtual
                } else {
                    device.kind
                },
                icon: device.prefs.icon.clone(),
                selected: device.id == list.selected,
                exclusive: device.prefs.mode == OutputMode::Exclusive,
                connected: device.connected,
            }
        }))
        .collect()
}

/// Whether turning exclusive plays louder than now: an exclusive output plays at
/// 100 % and leaves the level to the device. `warn` is the PC's own setting ("Don't
/// show again" turns it off). `raisesVolume` in `ui/src/lib/outputDevices.ts` is the
/// same rule, for the PC's question; both tests hold the same cases.
pub fn louder(becomes_exclusive: bool, volume_fixed: bool, volume: f32, warn: bool) -> bool {
    becomes_exclusive && warn && !volume_fixed && volume < 1.0
}

/// Whether the phone may switch to `id` now. `full_volume`: it asked, and the
/// answer was yes.
pub fn check(
    choices: &[RemoteOutput],
    id: &str,
    full_volume: bool,
    warn: bool,
    playback: &PlaybackState,
) -> Result<(), String> {
    let Some(output) = choices.iter().find(|output| output.id == id) else {
        return Err("forbidden: not an output of this PC".into());
    };
    let exclusive_now = choices.iter().any(|now| now.selected && now.exclusive);
    if !full_volume
        && louder(
            output.exclusive && !exclusive_now,
            playback.volume_fixed,
            playback.volume,
            warn,
        )
    {
        return Err("louder: this output plays at full volume".into());
    }
    Ok(())
}

/// The outputs, read off the main thread. Starts no capability check: the phone
/// shows no formats.
async fn read<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<RemoteOutput>, String> {
    let devices = tokio::task::spawn_blocking(enumerate_devices)
        .await
        .map_err(|error| error.to_string())?;
    let state = app.state::<AppState>();
    *state.last_devices.lock().unwrap() = devices.clone();
    let config = state.config();
    Ok(choices(&device_list_dto(devices, &config.audio, |_| None)))
}

pub async fn list<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<RemoteOutput>, String> {
    read(app).await
}

/// Switch to `id` as the PC's picker does: at the position, and back to the PC
/// while it casts.
pub async fn pick<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
    full_volume: bool,
) -> Result<(), String> {
    let choices = read(app).await?;
    // On the main thread, where the config is written.
    crate::commands::on_main_thread(app, move |app| {
        let state = app.state::<AppState>();
        let playback = state
            .player()
            .ok_or_else(|| "playback is not ready".to_owned())?
            .engine
            .state();
        let warn = state.config().audio.exclusive_volume_warning;
        check(&choices, &id, full_volume, warn, &playback)?;
        crate::commands::set_output_device(app.state::<AppState>(), id)?;
        // An open picker on the PC reads its list again.
        let _ = app.emit("output_devices_changed", ());
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DevicePrefs;
    use crate::remote::events::tests::{item, playback};
    use oxitide_audio::devices::DeviceGroup;
    use oxitide_audio::output::OutputDevice;

    fn device(id: &str, name: &str, group: DeviceGroup) -> OutputDevice {
        OutputDevice::new(id, name, group)
    }

    /// Speakers (the default), a DAC that plays exclusive and is pinned, a hidden
    /// monitor, an HDMI port with nothing on it, and an ASIO driver.
    fn audio() -> AudioConfig {
        let mut audio = AudioConfig {
            pinned: vec!["dac".into()],
            ..AudioConfig::default()
        };
        let prefs = |change: fn(&mut DevicePrefs)| {
            let mut prefs = DevicePrefs::default();
            change(&mut prefs);
            prefs
        };
        audio.devices.insert(
            "dac".into(),
            prefs(|p| {
                p.name = "DX5".into();
                p.nickname = "Desk DAC".into();
                p.icon = "radio-receiver".into();
                p.mode = OutputMode::Exclusive;
            }),
        );
        audio
            .devices
            .insert("monitor".into(), prefs(|p| p.hidden = true));
        audio
    }

    fn listed(audio: &AudioConfig) -> Vec<RemoteOutput> {
        let mut speakers = device("speakers", "Speakers", DeviceGroup::Wasapi);
        speakers.is_default = true;
        speakers.kind = DeviceKind::Speakers;
        let mut port = device("port", "HDMI", DeviceGroup::Wasapi);
        port.present = false;
        let devices = vec![
            speakers,
            device("monitor", "Monitor", DeviceGroup::Wasapi),
            port,
            device("dac", "DX5", DeviceGroup::Wasapi),
            device("asio:Focusrite", "Focusrite USB ASIO", DeviceGroup::Asio),
        ];
        choices(&device_list_dto(devices, audio, |_| None))
    }

    fn ids(outputs: &[RemoteOutput]) -> Vec<&str> {
        outputs.iter().map(|output| output.id.as_str()).collect()
    }

    /// At 80 %, on an output that follows the app's volume.
    fn at_80() -> PlaybackState {
        playback(vec![item(1)], Some(0))
    }

    #[test]
    fn a_phone_sees_what_is_there_and_not_hidden() {
        let outputs = listed(&audio());
        assert_eq!(ids(&outputs), ["", "dac", "speakers", "asio:Focusrite"]);
        assert!(outputs[0].selected);
        assert_eq!(outputs[0].name, None);
        assert_eq!(outputs[0].now.as_deref(), Some("Speakers"));
        let dac = &outputs[1];
        assert_eq!(dac.name.as_deref(), Some("Desk DAC"));
        assert_eq!(dac.icon, "radio-receiver");
        assert!(dac.exclusive && dac.connected && !dac.selected);
        assert!(outputs[3].exclusive, "ASIO always is");
        assert_eq!(
            serde_json::to_value(&outputs[2]).unwrap(),
            serde_json::json!({
                "id": "speakers", "name": "Speakers", "now": null, "kind": "speakers",
                "icon": "", "selected": false, "exclusive": false, "connected": true
            })
        );
    }

    #[test]
    fn the_one_in_use_is_always_there() {
        let hidden = AudioConfig {
            output_device: "monitor".into(),
            ..audio()
        };
        let outputs = listed(&hidden);
        assert!(outputs.iter().any(|o| o.id == "monitor" && o.selected));
        // Unplugged since.
        let mut gone = AudioConfig {
            output_device: "headphones".into(),
            ..audio()
        };
        gone.devices.insert(
            "headphones".into(),
            DevicePrefs {
                name: "HD 650".into(),
                ..DevicePrefs::default()
            },
        );
        let outputs = listed(&gone);
        let headphones = outputs.iter().find(|o| o.id == "headphones").unwrap();
        assert_eq!(headphones.name.as_deref(), Some("HD 650"));
        assert!(headphones.selected && !headphones.connected);
    }

    #[test]
    fn an_id_that_is_not_on_the_list_is_refused() {
        // A pin that is unplugged is on the PC's list, not on the phone's.
        let mut audio = audio();
        audio.pinned.push("gone".into());
        let outputs = listed(&audio);
        for id in ["made up", "monitor", "port", "gone"] {
            let error = check(&outputs, id, true, false, &at_80()).unwrap_err();
            assert!(error.starts_with("forbidden: "), "{id}: {error}");
        }
        for id in ["", "speakers"] {
            assert_eq!(check(&outputs, id, false, true, &at_80()), Ok(()), "{id}");
        }
    }

    #[test]
    fn an_exclusive_output_is_asked_about_before_it_plays_louder() {
        let outputs = listed(&audio());
        for id in ["dac", "asio:Focusrite"] {
            let error = check(&outputs, id, false, true, &at_80()).unwrap_err();
            assert!(error.starts_with("louder: "), "{id}: {error}");
            assert_eq!(check(&outputs, id, true, true, &at_80()), Ok(()), "asked");
            assert_eq!(
                check(&outputs, id, false, false, &at_80()),
                Ok(()),
                "the PC's warning is off"
            );
            let full = PlaybackState {
                volume: 1.0,
                ..at_80()
            };
            assert_eq!(check(&outputs, id, false, true, &full), Ok(()));
        }
        // From one exclusive output to another it plays at 100 % already.
        let on_dac = listed(&AudioConfig {
            output_device: "dac".into(),
            ..audio()
        });
        assert_eq!(
            check(&on_dac, "asio:Focusrite", false, true, &at_80()),
            Ok(())
        );
    }

    /// The cases of `raisesVolume` in `ui/src/lib/outputDevices.test.ts`.
    #[test]
    fn louder_is_the_pcs_own_rule() {
        for (becomes_exclusive, volume_fixed, volume, warn, expected) in [
            (true, false, 0.8, true, true),
            (true, false, 0.0, true, true),
            (true, false, 1.0, true, false),
            (true, true, 0.8, true, false),
            (true, false, 0.8, false, false),
            (false, false, 0.8, true, false),
        ] {
            assert_eq!(
                louder(becomes_exclusive, volume_fixed, volume, warn),
                expected,
                "{becomes_exclusive} {volume_fixed} {volume} {warn}"
            );
        }
    }

    #[test]
    fn the_state_names_the_output_in_use() {
        assert_eq!(now(&audio()), OutputNow::default(), "the system default");
        let on = |id: &str| {
            now(&AudioConfig {
                output_device: id.into(),
                ..audio()
            })
        };
        assert_eq!(
            on("dac"),
            OutputNow {
                name: Some("Desk DAC".into()),
                exclusive: true
            }
        );
        assert_eq!(on("never seen").name.as_deref(), Some("never seen"));
        assert!(on("asio:Focusrite").exclusive);
    }
}

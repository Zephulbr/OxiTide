//! Commands for the desktop's own shortcuts on Linux (spec
//! `2026-12-24-oxitide-linux-desktop-design.md`, LX-D5): `oxitide-app --play-pause`,
//! bound to a key in any desktop or compositor, acts on the running app. They run the
//! same [`HotkeyAction`]s as the global hotkeys, which need an X11 session.
//!
//! [`run_command`] is the first thing `main` does. A command never starts the app's own
//! startup (config, keyring, logs, field log): it gives its arguments to the running app
//! over D-Bus, the way the single-instance plugin does it for a second launch, and ends.
//! The app gets them in that plugin's callback.

use crate::hotkeys::HotkeyAction;

const COMMANDS: [(&str, HotkeyAction); 6] = [
    ("--toggle-window", HotkeyAction::ShowHide),
    ("--play-pause", HotkeyAction::PlayPause),
    ("--next", HotkeyAction::Next),
    ("--previous", HotkeyAction::Prev),
    ("--volume-up", HotkeyAction::VolumeUp),
    ("--volume-down", HotkeyAction::VolumeDown),
];

/// The command in a process's arguments (the program's name first). Only one argument that
/// matches exactly is a command, so a `tidal://` link or a stray flag never is.
pub fn command<S: AsRef<str>>(argv: &[S]) -> Option<HotkeyAction> {
    let [_program, argument] = argv else {
        return None;
    };
    COMMANDS
        .iter()
        .find(|(flag, _)| *flag == argument.as_ref())
        .map(|(_, action)| *action)
}

/// The command for each hotkey action, as the user types it into the desktop's settings.
#[cfg(any(target_os = "linux", test))]
pub fn commands(program: &str) -> std::collections::BTreeMap<String, String> {
    crate::hotkeys::ACTIONS
        .into_iter()
        .filter_map(|name| {
            let action = crate::hotkeys::action_from_name(name)?;
            let (flag, _) = COMMANDS.iter().find(|(_, a)| *a == action)?;
            Some((name.to_string(), format!("{program} {flag}")))
        })
        .collect()
}

/// What starts this app from a shell: the AppImage's file, the binary's name when its folder
/// is in `PATH`, else its full path.
#[cfg(target_os = "linux")]
pub fn program() -> String {
    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let exe = std::env::current_exe().unwrap_or_else(|_| "oxitide-app".into());
    program_in(set("APPIMAGE"), &exe, &set("PATH").unwrap_or_default())
}

#[cfg(any(target_os = "linux", test))]
fn program_in(appimage: Option<String>, exe: &std::path::Path, path: &str) -> String {
    let program = match (appimage, exe.parent(), exe.file_name()) {
        (Some(file), _, _) => file,
        (None, Some(dir), Some(name))
            if path.split(':').any(|p| dir == std::path::Path::new(p)) =>
        {
            name.to_string_lossy().into_owned()
        }
        _ => exe.to_string_lossy().into_owned(),
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if program.chars().all(plain) {
        program
    } else {
        format!("'{}'", program.replace('\'', "'\\''"))
    }
}

/// What came of giving a command to the running app.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum HandOver {
    Done,
    NotRunning,
    Failed(String),
}

/// What the process does next: end with a status and a line for stderr, or start the app.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Next {
    Exit(i32, Option<String>),
    Start,
}

/// Showing the window of an app that does not run means starting it. The other commands have
/// nothing to act on then.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn next(action: HotkeyAction, outcome: HandOver) -> Next {
    let name = crate::identity::PRODUCT_NAME;
    match outcome {
        HandOver::Done => Next::Exit(0, None),
        HandOver::NotRunning if action == HotkeyAction::ShowHide => Next::Start,
        HandOver::NotRunning => Next::Exit(1, Some(format!("{name} is not running."))),
        HandOver::Failed(error) => {
            Next::Exit(1, Some(format!("{name} did not take the command: {error}")))
        }
    }
}

/// Runs the command this process was started with. Returns when there is none, and when the
/// app should start.
#[cfg(target_os = "linux")]
pub fn run_command() {
    let argv: Vec<String> = std::env::args_os()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let Some(action) = command(&argv) else {
        return;
    };
    match next(action, hand_over(&argv)) {
        Next::Start => {}
        Next::Exit(status, line) => {
            if let Some(line) = line {
                eprintln!("{line}");
            }
            std::process::exit(status);
        }
    }
}

/// Calls the running app the way tauri-plugin-single-instance 2 does (its
/// `platform_impl/linux.rs`: the bus name, path, interface and method are the plugin's own;
/// compare them when it is updated). The plugin itself would only do it after the whole
/// startup, and would wait for a hung app without a limit.
#[cfg(target_os = "linux")]
fn hand_over(argv: &[String]) -> HandOver {
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(5);
    let name = format!("{}.SingleInstance", crate::identity::IDENTIFIER);
    let path = format!("/{}", name.replace('.', "/").replace('-', "_"));
    let sent = zbus::blocking::connection::Builder::session()
        .and_then(|builder| builder.method_timeout(LIMIT).build())
        .and_then(|connection| {
            connection.call_method(
                Some(name.as_str()),
                path.as_str(),
                Some("org.SingleInstance.DBus"),
                "ExecuteCallback",
                &(argv, ""),
            )
        });
    match sent {
        Ok(_) => HandOver::Done,
        Err(zbus::Error::MethodError(error, _, _))
            if error.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown" =>
        {
            HandOver::NotRunning
        }
        Err(error) => HandOver::Failed(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_names_its_action() {
        for (flag, action) in COMMANDS {
            assert_eq!(command(&["/usr/bin/oxitide-app", flag]), Some(action));
        }
    }

    /// A hotkey the user can set in Settings must have a command too.
    #[test]
    fn every_hotkey_action_has_one_command() {
        for name in crate::hotkeys::ACTIONS {
            let action = crate::hotkeys::action_from_name(name).unwrap();
            let commands = COMMANDS.iter().filter(|(_, a)| *a == action).count();
            assert_eq!(commands, 1, "{name}");
        }
    }

    #[test]
    fn anything_else_is_an_ordinary_launch() {
        let launches: [&[&str]; 8] = [
            &[],
            &["oxitide-app"],
            &["--next"],
            &["oxitide-app", "tidal://login/auth?code=--next"],
            &["oxitide-app", "--nex"],
            &["oxitide-app", "--NEXT"],
            &["oxitide-app", "--next", "tidal://album/1"],
            &["oxitide-app", "--volume-up", "--volume-up"],
        ];
        for argv in launches {
            assert_eq!(command(argv), None, "{argv:?}");
        }
    }

    #[test]
    fn the_commands_shown_are_the_ones_understood() {
        let shown = commands("oxitide-app");
        assert_eq!(shown["prev"], "oxitide-app --previous");
        for (name, line) in shown {
            let argv: Vec<&str> = line.split(' ').collect();
            assert_eq!(command(&argv), crate::hotkeys::action_from_name(&name));
        }
    }

    #[test]
    fn the_program_is_named_as_a_shell_finds_it() {
        let deb = std::path::Path::new("/usr/bin/oxitide-app");
        let path = "/usr/local/bin:/usr/bin";
        assert_eq!(program_in(None, deb, path), "oxitide-app");
        assert_eq!(program_in(None, deb, "/bin"), "/usr/bin/oxitide-app");
        let image = Some("/home/me/My Apps/OxiTide_2.0.0_amd64.AppImage".to_string());
        assert_eq!(
            program_in(image, deb, path),
            "'/home/me/My Apps/OxiTide_2.0.0_amd64.AppImage'"
        );
    }

    #[test]
    fn only_showing_the_window_starts_the_app() {
        for (flag, action) in COMMANDS {
            let started = next(action, HandOver::NotRunning) == Next::Start;
            assert_eq!(started, flag == "--toggle-window", "{flag}");
        }
    }

    #[test]
    fn a_command_that_did_nothing_says_so_and_fails() {
        for outcome in [HandOver::NotRunning, HandOver::Failed("timed out".into())] {
            let Next::Exit(status, Some(line)) = next(HotkeyAction::Next, outcome) else {
                panic!("not an exit with a line");
            };
            assert_eq!(status, 1);
            assert!(line.starts_with(crate::identity::PRODUCT_NAME), "{line}");
        }
        assert_eq!(
            next(HotkeyAction::Next, HandOver::Done),
            Next::Exit(0, None)
        );
        // An app that hangs is not started a second time.
        assert_ne!(
            next(HotkeyAction::ShowHide, HandOver::Failed("timed out".into())),
            Next::Start
        );
    }
}

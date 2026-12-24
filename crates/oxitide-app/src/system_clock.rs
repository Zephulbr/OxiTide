//! The operating system's 12- or 24-hour choice, which the UI's clock times follow (M6 T50).
//! The webview only knows the app's language, and a language's default is not what the user
//! picked in the system settings.
//!
//! Windows: the user's short time format (`LOCALE_SSHORTTIME`, what the taskbar clock
//! shows). Linux: in a GNOME session (`XDG_CURRENT_DESKTOP` names GNOME, M6 T51), GNOME's
//! `clock-format` when the user has set it; in a Cinnamon session its `clock-use-24h`,
//! which its panel clock follows whatever the locale; else, and on every other desktop, the
//! time format of the `LC_TIME` locale. Elsewhere, and whenever the OS cannot say, the answer
//! is `None` and the UI keeps the language's default.
//!
//! The parsers are pure and run on every platform's tests; only the reads are per OS.

use serde::Serialize;

/// The clock the user chose, as the UI reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum HourClock {
    #[serde(rename = "h12")]
    Twelve,
    #[serde(rename = "h24")]
    TwentyFour,
}

/// Asks the OS. Off the async runtime's workers: Linux starts a process and waits for it.
pub async fn read() -> Option<HourClock> {
    tauri::async_runtime::spawn_blocking(platform::read)
        .await
        .ok()
        .flatten()
}

/// A Windows time format (`HH:mm`, `h:mm tt`): its first hour field, `H` for 24 hours and
/// `h` for 12. Text between apostrophes is literal.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_clock(format: &str) -> Option<HourClock> {
    let mut quoted = false;
    for c in format.chars() {
        match c {
            '\'' => quoted = !quoted,
            'H' if !quoted => return Some(HourClock::TwentyFour),
            'h' if !quoted => return Some(HourClock::Twelve),
            _ => {}
        }
    }
    None
}

/// A `strftime` time format (`%T`, `%I:%M:%S %p`): its first hour conversion. An AM/PM
/// field with no hour conversion also means 12 hours.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn posix_clock(format: &str) -> Option<HourClock> {
    let mut chars = format.chars();
    let mut day_period = false;
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        // Flags, a field width and the `E` / `O` modifiers come before the conversion.
        let conversion =
            chars.find(|c| !matches!(c, '-' | '_' | '^' | '#' | '0'..='9' | 'E' | 'O'));
        match conversion {
            Some('H' | 'k' | 'R' | 'T') => return Some(HourClock::TwentyFour),
            Some('I' | 'l' | 'r') => return Some(HourClock::Twelve),
            Some('p' | 'P') => day_period = true,
            _ => {}
        }
    }
    day_period.then_some(HourClock::Twelve)
}

/// What `dconf read` prints for GNOME's `clock-format`: a quoted value, or nothing while
/// the key is at its default.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn gnome_clock(answer: &str) -> Option<HourClock> {
    match answer.trim() {
        "'12h'" => Some(HourClock::Twelve),
        "'24h'" => Some(HourClock::TwentyFour),
        _ => None,
    }
}

/// What `gsettings get` prints for Cinnamon's `clock-use-24h`: the value in force, whether
/// the user set it or it is the key's default.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn cinnamon_clock(answer: &str) -> Option<HourClock> {
    match answer.trim() {
        "false" => Some(HourClock::Twelve),
        "true" => Some(HourClock::TwentyFour),
        _ => None,
    }
}

/// Whether `XDG_CURRENT_DESKTOP` (a colon-separated list, `ubuntu:GNOME`) has one of
/// `names`, in any case.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn in_desktop(current_desktop: Option<&str>, names: &[&str]) -> bool {
    current_desktop.is_some_and(|desktops| {
        desktops
            .split(':')
            .any(|desktop| names.iter().any(|n| desktop.trim().eq_ignore_ascii_case(n)))
    })
}

/// GNOME's `clock-format` is asked only in GNOME (owner, 2026-11-27): a value left from an
/// old GNOME install must not override KDE's Region settings or another desktop's locale.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn in_gnome(current_desktop: Option<&str>) -> bool {
    in_desktop(current_desktop, &["GNOME"])
}

/// The same for Cinnamon's switch (owner, 2026-12-24).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn in_cinnamon(current_desktop: Option<&str>) -> bool {
    in_desktop(current_desktop, &["X-Cinnamon", "Cinnamon"])
}

/// Whether the environment names a locale for times: the first of `LC_ALL`, `LC_TIME` and
/// `LANG` that is set, unless it is the C locale. C is what a process gets when nobody chose
/// one, and its 24-hour format is no one's choice.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn chose_a_time_locale(lc_all: Option<&str>, lc_time: Option<&str>, lang: Option<&str>) -> bool {
    [lc_all, lc_time, lang]
        .into_iter()
        .flatten()
        .find(|name| !name.is_empty())
        .is_some_and(|name| name != "C" && name != "POSIX" && !name.starts_with("C."))
}

/// The standard output of `command`, or `None` when it cannot start, fails, or has not
/// ended after `limit` (it is then killed). For answers far smaller than a pipe's buffer:
/// the output is read after the process has ended.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn answer_within(
    command: &mut std::process::Command,
    limit: std::time::Duration,
) -> Option<String> {
    use std::process::Stdio;

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            // Too slow, or the wait itself failed: end it, and reap it.
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(windows)]
mod platform {
    use windows::core::PCWSTR;
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};

    use super::{windows_clock, HourClock};

    pub fn read() -> Option<HourClock> {
        // The documented limit of a time format is 80 characters.
        let mut buffer = [0u16; 80];
        // SAFETY: a null name is `LOCALE_NAME_USER_DEFAULT`, and the buffer is a live local
        // whose length the binding passes with it.
        let written =
            unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut buffer)) };
        // The count includes the terminating NUL; 0 is a failure.
        let length = usize::try_from(written).ok()?.checked_sub(1)?;
        windows_clock(&String::from_utf16_lossy(buffer.get(..length)?))
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::ffi::CStr;
    use std::process::Command;
    use std::time::Duration;

    use super::{
        answer_within, chose_a_time_locale, cinnamon_clock, gnome_clock, in_cinnamon, in_gnome,
        posix_clock, HourClock,
    };

    const ANSWER_LIMIT: Duration = Duration::from_secs(1);

    pub fn read() -> Option<HourClock> {
        // The desktop's own setting wins where it has one that we know; the locale says
        // otherwise, and on every other desktop.
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
        let own = if in_gnome(desktop.as_deref()) {
            gnome()
        } else if in_cinnamon(desktop.as_deref()) {
            cinnamon()
        } else {
            None
        };
        own.or_else(locale)
    }

    /// One of the system's own programs, run on the system's libraries. An AppImage points
    /// these at what it bundles: another GLib, and a module folder that may lack dconf's, with
    /// which `gsettings` answers the key's default whatever the user set.
    fn system_command(program: &str) -> Command {
        let mut command = Command::new(program);
        for bundled in ["LD_LIBRARY_PATH", "GIO_MODULE_DIR", "GSETTINGS_SCHEMA_DIR"] {
            command.env_remove(bundled);
        }
        command
    }

    /// `None` without `dconf`, at the key's default, and past [`ANSWER_LIMIT`].
    fn gnome() -> Option<HourClock> {
        let mut command = system_command("dconf");
        command.args(["read", "/org/gnome/desktop/interface/clock-format"]);
        gnome_clock(&answer_within(&mut command, ANSWER_LIMIT)?)
    }

    /// `gsettings`, not `dconf`: Cinnamon's default is 24 hours, which its panel clock shows
    /// in every locale, and `dconf` prints nothing for a default. `None` without `gsettings`
    /// or the key, and past [`ANSWER_LIMIT`].
    fn cinnamon() -> Option<HourClock> {
        let mut command = system_command("gsettings");
        command.args(["get", "org.cinnamon.desktop.interface", "clock-use-24h"]);
        cinnamon_clock(&answer_within(&mut command, ANSWER_LIMIT)?)
    }

    /// The time format of the locale the environment names for `LC_TIME`. A locale object
    /// of its own: `setlocale` would change the whole threaded process under other threads.
    fn locale() -> Option<HourClock> {
        let named = |key: &str| std::env::var(key).ok();
        if !chose_a_time_locale(
            named("LC_ALL").as_deref(),
            named("LC_TIME").as_deref(),
            named("LANG").as_deref(),
        ) {
            return None;
        }
        // SAFETY: the name is a NUL-terminated literal ("" takes it from the environment)
        // and a null base asks for a new object.
        let locale =
            unsafe { libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut()) };
        if locale.is_null() {
            return None;
        }
        // SAFETY: `locale` is the live object made above. The string belongs to it, so it
        // is copied before the object is freed.
        let format = unsafe {
            let text = libc::nl_langinfo_l(libc::T_FMT, locale);
            (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
        };
        // SAFETY: made by `newlocale` above, and not used after this.
        unsafe { libc::freelocale(locale) };
        posix_clock(&format?)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    pub fn read() -> Option<super::HourClock> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::HourClock::{Twelve, TwentyFour};
    use super::*;

    #[test]
    fn a_windows_format_is_read_by_its_hour_field() {
        for (format, clock) in [
            ("HH:mm", Some(TwentyFour)),
            ("H:mm", Some(TwentyFour)),
            ("h:mm tt", Some(Twelve)),
            ("tt h:mm", Some(Twelve)),
            // Literal text is not a field.
            ("'h' HH:mm", Some(TwentyFour)),
            ("'Heure' h:mm tt", Some(Twelve)),
            ("HH 'h' mm", Some(TwentyFour)),
            ("'h'", None),
            ("mm:ss", None),
            ("", None),
        ] {
            assert_eq!(windows_clock(format), clock, "{format:?}");
        }
    }

    #[test]
    fn a_posix_format_is_read_by_its_hour_conversion() {
        for (format, clock) in [
            ("%r", Some(Twelve)),
            ("%T", Some(TwentyFour)),
            ("%R", Some(TwentyFour)),
            ("%H:%M:%S", Some(TwentyFour)),
            ("%k:%M", Some(TwentyFour)),
            ("%I:%M:%S %p", Some(Twelve)),
            ("%l:%M", Some(Twelve)),
            ("%p %I:%M", Some(Twelve)),
            ("%OH:%OM", Some(TwentyFour)),
            ("%-l:%M", Some(Twelve)),
            ("%H時%M分%S秒", Some(TwentyFour)),
            // The hour conversion decides, not a day period beside it.
            ("%p %H:%M", Some(TwentyFour)),
            ("%p", Some(Twelve)),
            // An escaped percent starts no conversion.
            ("%%H %I", Some(Twelve)),
            ("%M:%S", None),
            ("%", None),
            ("", None),
        ] {
            assert_eq!(posix_clock(format), clock, "{format:?}");
        }
    }

    #[test]
    fn gnomes_setting_counts_only_when_it_is_set() {
        for (answer, clock) in [
            ("'12h'\n", Some(Twelve)),
            ("'24h'\n", Some(TwentyFour)),
            ("'24h'", Some(TwentyFour)),
            ("", None),
            ("\n", None),
            ("24h", None),
            ("'36h'", None),
            ("error: Key path must begin with '/'", None),
        ] {
            assert_eq!(gnome_clock(answer), clock, "{answer:?}");
        }
    }

    #[test]
    fn gnomes_setting_is_asked_only_in_a_gnome_session() {
        for (desktop, gnome) in [
            (Some("GNOME"), true),
            (Some("ubuntu:GNOME"), true),
            (Some("gnome"), true),
            (Some("GNOME-Classic:GNOME"), true),
            (Some("Pop:GNOME"), true),
            (Some("KDE"), false),
            (Some("X-Cinnamon"), false),
            // A desktop whose name only contains GNOME's is not GNOME.
            (Some("GNOME-Flashback"), false),
            (Some(""), false),
            (None, false),
        ] {
            assert_eq!(in_gnome(desktop), gnome, "{desktop:?}");
        }
    }

    #[test]
    fn cinnamons_switch_is_read_either_way() {
        for (answer, clock) in [
            ("true\n", Some(TwentyFour)),
            ("false\n", Some(Twelve)),
            ("", None),
            ("'24h'", None),
            ("No such key", None),
        ] {
            assert_eq!(cinnamon_clock(answer), clock, "{answer:?}");
        }
    }

    #[test]
    fn cinnamons_switch_is_asked_only_in_a_cinnamon_session() {
        for (desktop, cinnamon) in [
            (Some("X-Cinnamon"), true),
            (Some("x-cinnamon"), true),
            (Some("Cinnamon"), true),
            (Some("GNOME"), false),
            (Some("KDE"), false),
            (Some(""), false),
            (None, false),
        ] {
            assert_eq!(in_cinnamon(desktop), cinnamon, "{desktop:?}");
        }
    }

    #[test]
    fn the_c_locale_is_nobodys_choice() {
        let chose = chose_a_time_locale;
        assert!(chose(None, None, Some("en_US.UTF-8")));
        assert!(chose(None, Some("de_DE.UTF-8"), Some("C")));
        assert!(chose(Some(""), Some(""), Some("nb_NO.UTF-8")));
        assert!(!chose(None, None, None));
        assert!(!chose(None, None, Some("C")));
        assert!(!chose(None, None, Some("POSIX")));
        assert!(!chose(None, None, Some("C.UTF-8")));
        // `LC_ALL` overrides the others, as it does for `newlocale`.
        assert!(!chose(Some("C"), Some("de_DE.UTF-8"), Some("en_US.UTF-8")));
        assert!(chose(Some("en_GB.UTF-8"), Some("C"), None));
    }

    /// A shell that prints `text`, then waits `seconds`, then ends with `code`.
    fn shell(text: &str, seconds: u32, code: u32) -> Command {
        #[cfg(windows)]
        {
            let mut command = Command::new("powershell");
            command.args(["-NoProfile", "-NonInteractive", "-Command"]);
            command.arg(format!(
                "Write-Output '{text}'; Start-Sleep -Seconds {seconds}; exit {code}"
            ));
            command
        }
        #[cfg(not(windows))]
        {
            let mut command = Command::new("sh");
            command
                .arg("-c")
                .arg(format!("echo '{text}'; sleep {seconds}; exit {code}"));
            command
        }
    }

    #[test]
    fn a_command_is_answered_only_when_it_succeeds_in_time() {
        let generous = Duration::from_secs(60);
        let answer = answer_within(&mut shell("24h", 0, 0), generous);
        assert_eq!(answer.as_deref().map(str::trim), Some("24h"));
        assert_eq!(answer_within(&mut shell("24h", 0, 1), generous), None);
        let missing = &mut Command::new("oxitide-no-such-program");
        assert_eq!(answer_within(missing, generous), None);

        let started = Instant::now();
        let slow = answer_within(&mut shell("24h", 120, 0), Duration::from_millis(200));
        assert_eq!(slow, None);
        // Given up and killed, not waited for.
        assert!(started.elapsed() < Duration::from_secs(60));
    }

    #[test]
    fn the_wire_names_are_the_uis() {
        assert_eq!(serde_json::to_string(&Some(Twelve)).unwrap(), "\"h12\"");
        assert_eq!(serde_json::to_string(&Some(TwentyFour)).unwrap(), "\"h24\"");
        assert_eq!(serde_json::to_string(&None::<HourClock>).unwrap(), "null");
    }
}

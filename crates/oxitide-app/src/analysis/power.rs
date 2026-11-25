//! Whether the computer runs on battery (V2-D28: a laptop pauses the analysis). Unknown is
//! mains: a desktop, a VM or an OS that cannot say never pauses.

/// `Some(true)` on battery, `Some(false)` on mains, `None` when the OS cannot say.
pub fn on_battery() -> Option<bool> {
    #[cfg(windows)]
    {
        windows_state()
    }
    #[cfg(target_os = "linux")]
    {
        linux_state()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

#[cfg(windows)]
fn windows_state() -> Option<bool> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the call fills the struct it is given and keeps no pointer to it.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    ac_line(status.ACLineStatus)
}

/// `SYSTEM_POWER_STATUS.ACLineStatus`: 0 offline (battery), 1 online, 255 unknown.
#[cfg_attr(not(windows), allow(dead_code))]
fn ac_line(status: u8) -> Option<bool> {
    match status {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn linux_state() -> Option<bool> {
    let entries = std::fs::read_dir("/sys/class/power_supply").ok()?;
    let mut supplies = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
        let online = std::fs::read_to_string(path.join("online")).unwrap_or_default();
        supplies.push((kind, online));
    }
    mains_state(&supplies)
}

/// From `/sys/class/power_supply/*/{type,online}`: on battery when there is a `Mains`
/// supply and none of them is online; on mains when one is; unknown without one (a
/// desktop often lists no supply at all).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mains_state(supplies: &[(String, String)]) -> Option<bool> {
    let mut mains = supplies
        .iter()
        .filter(|(kind, _)| kind.trim() == "Mains")
        .peekable();
    mains.peek()?;
    Some(!mains.any(|(_, online)| online.trim() == "1"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(kind: &str, online: &str) -> (String, String) {
        (format!("{kind}\n"), format!("{online}\n"))
    }

    #[test]
    fn linux_reads_the_mains_supply_and_treats_none_as_unknown() {
        assert_eq!(
            mains_state(&[supply("Mains", "1"), supply("Battery", "")]),
            Some(false)
        );
        assert_eq!(
            mains_state(&[supply("Mains", "0"), supply("Battery", "")]),
            Some(true)
        );
        // Two adapters, one plugged in.
        assert_eq!(
            mains_state(&[supply("Mains", "0"), supply("Mains", "1")]),
            Some(false)
        );
        // A desktop, or a battery with no adapter listed: unknown.
        assert_eq!(mains_state(&[]), None);
        assert_eq!(mains_state(&[supply("Battery", "")]), None);
        assert_eq!(mains_state(&[supply("USB", "1")]), None);
    }

    #[test]
    fn windows_reads_the_ac_line_status() {
        assert_eq!(ac_line(0), Some(true));
        assert_eq!(ac_line(1), Some(false));
        assert_eq!(ac_line(255), None);
    }

    #[test]
    fn the_os_answer_is_readable_here() {
        // Whatever this machine says, asking does not fail or block.
        let _ = on_battery();
    }
}

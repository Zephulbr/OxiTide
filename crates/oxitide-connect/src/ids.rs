//! Identifiers that must not reach a log as they are (spec §5.7). Their
//! `Debug` (and, for [`DeviceId`], `Display`) never print the raw value, so a
//! stray `{:?}` cannot leak one; code that stores or sends the value asks for
//! it with `as_str`.

use std::fmt;

use sha2::{Digest, Sha256};

/// A device's TXT `id`, the key it is remembered by (TC-D8). Logged only as
/// [`DeviceId::hashed`].
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(String);

impl DeviceId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The raw id, for `cast_devices.json` / `cast.json` and comparisons.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The form logs use: `dev-` and the first 8 hex digits of the id's
    /// SHA-256. Stable across runs, so a cast log can follow one device.
    pub fn hashed(&self) -> String {
        let digest = Sha256::digest(self.0.as_bytes());
        let mut out = String::from("dev-");
        for byte in &digest[..4] {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId({})", self.hashed())
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hashed())
    }
}

/// The device's session id (`notifySessionStarted`), needed for `endSession`
/// and kept in `cast.json`. Never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionId(String);

impl SessionId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionId(<redacted>)")
    }
}

/// A `Debug` stand-in for an optional id: says whether there is one.
pub(crate) struct Present<'a>(pub &'a Option<String>);

impl fmt::Debug for Present<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(_) => f.write_str("Some(<redacted>)"),
            None => f.write_str("None"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_id_prints_only_its_hash() {
        let id = DeviceId::new("fake-device-0001");
        let hashed = id.hashed();
        assert!(hashed.starts_with("dev-") && hashed.len() == 12, "{hashed}");
        assert_eq!(hashed, DeviceId::new("fake-device-0001").hashed(), "stable");
        assert_ne!(hashed, DeviceId::new("fake-device-0002").hashed());
        for shown in [format!("{id}"), format!("{id:?}")] {
            assert!(!shown.contains("fake-device-0001"), "{shown}");
            assert!(shown.contains(&hashed), "{shown}");
        }
        assert_eq!(id.as_str(), "fake-device-0001");
    }

    #[test]
    fn a_session_id_is_redacted() {
        let id = SessionId::new("00000000-0000-4000-8000-00000000c0de");
        assert!(!format!("{id:?}").contains("c0de"));
        assert_eq!(id.as_str(), "00000000-0000-4000-8000-00000000c0de");
        assert_eq!(
            format!("{:?}", Present(&Some("x".into()))),
            "Some(<redacted>)"
        );
    }
}

//! Volume identity and library roots (V2-D7, V2 spec §8).
//!
//! A library folder is stored as the identity of the volume it lives on plus
//! the path inside that volume, never as a drive letter or mount point. A USB
//! drive that comes back as `F:` instead of `E:`, or a disk whose Linux mount
//! point moved, still holds the same library.
//!
//! Everything above the OS calls is tested with a fake [`VolumeLookup`]; the
//! platform modules only answer "which volume contains this path" and "where is
//! this volume mounted now".

use std::fmt;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod unsupported {
    use std::path::Path;

    use super::{DriveClass, VolumeError, VolumeId, VolumeInfo, VolumeLocation};

    pub(crate) fn drive_class(_id: &VolumeId) -> DriveClass {
        DriveClass::Unknown
    }

    pub(crate) fn volumes() -> Result<Vec<VolumeInfo>, VolumeError> {
        Ok(Vec::new())
    }

    pub(crate) fn locate(_path: &Path) -> Result<VolumeLocation, VolumeError> {
        Err(VolumeError::Unsupported)
    }

    pub(crate) fn find(_id: &VolumeId) -> Result<Option<VolumeInfo>, VolumeError> {
        Ok(None)
    }
}

#[cfg(target_os = "linux")]
use self::linux as platform;
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
use self::unsupported as platform;
#[cfg(target_os = "windows")]
use self::windows as platform;

/// Opaque identity of a filesystem volume that survives drive-letter and
/// mount-point changes (V2-D7).
///
/// The stored form is `<scheme>:<value>`. The schemes are platform-specific:
///
/// | Stored form | Platform | Stable across | Limit |
/// |---|---|---|---|
/// | `win-guid:Volume{GUID}` | Windows | drive letters, unplug/replug | — |
/// | `win-serial:XXXXXXXX` | Windows | drive letters | cloned volumes can share a serial |
/// | `linux-uuid:<uuid>` | Linux | device names, ports, mount points | — |
/// | `linux-label:<label>` | Linux | device names, ports, mount points | two volumes with one label collide |
/// | `linux-dev:<device>` | Linux | nothing | last resort for filesystems with no UUID or label |
///
/// A mount that exposes a subtree instead of the filesystem root (a btrfs
/// subvolume, a bind mount) appends that path to the value, e.g.
/// `linux-uuid:1b4e…/@home`, so two subvolumes of one filesystem stay apart.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VolumeId(String);

impl VolumeId {
    /// An id from its stored form. Only OS lookups and stored configuration
    /// should build these; a value this crate did not write will not resolve.
    pub fn from_stored(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The stored form, `<scheme>:<value>`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VolumeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What kind of volume this is, for the "USB drive" / "This PC" badge (V2-D37).
///
/// `Removable` means the volume can be unplugged: removable media, or a disk on
/// a USB, SD, MMC or FireWire bus. The bus is queried directly because Windows
/// reports most USB hard drives and SSDs as fixed disks and Linux's sysfs
/// `removable` flag is 0 for them. When the bus cannot be read, the older
/// signal decides: `GetDriveTypeW` on Windows, the sysfs `removable` flag on
/// Linux (or `Unknown` when sysfs has no entry for the device).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VolumeKind {
    Internal,
    Removable,
    Network,
    Unknown,
}

impl VolumeKind {
    /// Network shares have no library-root identity in 2.0 (V2-D7).
    pub fn is_network(self) -> bool {
        self == Self::Network
    }
}

/// What the disk under a volume is, as far as reading it beside playback goes (V2 M6 T47,
/// T49: the analysis reads an internal drive, and an external disk with no seek penalty,
/// while a file on it plays).
///
/// Stricter than [`VolumeKind`], which words a badge and may guess: every answer comes from
/// the storage stack. A query that fails, an unrecognised bus or a virtual disk whose
/// backing disks cannot be followed is `Unknown`, which callers treat as the slowest kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DriveClass {
    /// A fixed disk on a bus built into the computer (ATA, SATA, SCSI, SAS, RAID, NVMe).
    /// Thunderbolt and eSATA enclosures report such a bus and land here.
    Internal,
    /// A disk on USB or FireWire (1394) whose media is not removable: an external hard disk
    /// or SSD in its enclosure, with what it says about its seek penalty. The seek penalty
    /// is asked for this class only: it is the one whose yield depends on it.
    ExternalDisk(SeekPenalty),
    /// Removable media, a memory card (SD, MMC, also in a USB reader), an optical drive or a
    /// removable drive type. Cards report no seek penalty and are still slow at a second
    /// reader, so none is asked.
    Removable,
    Network,
    Unknown,
}

/// Whether a disk says it incurs a seek penalty (a spinning disk) or not (an SSD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeekPenalty {
    /// The disk says reads in different places cost no seek: solid state.
    None,
    /// The disk says it seeks: a spinning disk.
    Incurs,
    /// The question failed, the answer was malformed, or the bridge does not pass it on.
    Unknown,
}

impl From<VolumeKind> for DriveClass {
    fn from(kind: VolumeKind) -> Self {
        match kind {
            VolumeKind::Internal => Self::Internal,
            // The badge's kind does not say which bus or what seek penalty.
            VolumeKind::Removable => Self::Removable,
            VolumeKind::Network => Self::Network,
            VolumeKind::Unknown => Self::Unknown,
        }
    }
}

/// A mounted volume as the OS reports it today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    /// `None` for a network volume: 2.0 never stores a root on one, so it gets
    /// no identity that could later resolve.
    pub id: Option<VolumeId>,
    /// The mount point the OS currently uses for the volume.
    pub mount_point: PathBuf,
    pub label: Option<String>,
    pub kind: VolumeKind,
}

/// Where a path sits: its volume and the path inside that volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeLocation {
    pub volume: VolumeInfo,
    /// Forward slashes, no leading or trailing separator.
    pub path_in_volume: String,
}

/// The OS calls behind library roots.
///
/// The trait exists so roots can be exercised without a real USB drive; the
/// app uses [`OsVolumeLookup`].
pub trait VolumeLookup {
    /// Every volume the OS can report.
    fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError>;

    /// The volume holding `path`, and `path` inside it.
    fn locate(&self, path: &Path) -> Result<VolumeLocation, VolumeError>;

    /// The volume with `id`, when it is mounted.
    fn find(&self, id: &VolumeId) -> Result<Option<VolumeInfo>, VolumeError> {
        Ok(self
            .volumes()?
            .into_iter()
            .find(|volume| volume.id.as_ref() == Some(id)))
    }

    /// What the disk under a mounted volume is; `Unknown` when it is not mounted or
    /// cannot be asked. Asks the OS: never on the main thread or under a lock.
    fn drive_class(&self, id: &VolumeId) -> DriveClass {
        match self.find(id) {
            Ok(Some(volume)) => volume.kind.into(),
            Ok(None) | Err(_) => DriveClass::Unknown,
        }
    }
}

/// The real operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsVolumeLookup;

impl VolumeLookup for OsVolumeLookup {
    fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
        platform::volumes()
    }

    fn locate(&self, path: &Path) -> Result<VolumeLocation, VolumeError> {
        platform::locate(path)
    }

    fn find(&self, id: &VolumeId) -> Result<Option<VolumeInfo>, VolumeError> {
        platform::find(id)
    }

    fn drive_class(&self, id: &VolumeId) -> DriveClass {
        platform::drive_class(id)
    }
}

/// Every mounted volume. A failed OS query yields what could be read, possibly
/// nothing; callers that need the error use [`OsVolumeLookup::volumes`].
pub fn list_volumes() -> Vec<VolumeInfo> {
    OsVolumeLookup.volumes().unwrap_or_default()
}

/// A library folder, stored in `config.toml` as its volume identity plus the
/// path inside the volume (V2-D7).
///
/// `path_in_volume` is forward-slash separated, keeps the folder's case, has no
/// leading or trailing separator, and is the empty string when the root is the
/// volume itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryRoot {
    pub volume: VolumeId,
    pub path_in_volume: String,
    /// The volume's label when the root was added; display only, it may change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl LibraryRoot {
    /// Identify the volume holding `path` on this machine.
    pub fn from_path(path: &Path) -> Result<Self, VolumeError> {
        Self::from_path_with(path, &OsVolumeLookup)
    }

    /// [`from_path`](Self::from_path) against an injected lookup, for tests and
    /// for callers that already hold one.
    pub fn from_path_with(path: &Path, lookup: &dyn VolumeLookup) -> Result<Self, VolumeError> {
        let location = lookup.locate(path)?;
        let volume = location
            .volume
            .id
            .ok_or_else(|| VolumeError::Network(display_path(path)))?;
        Ok(Self {
            volume,
            path_in_volume: location.path_in_volume,
            label: location.volume.label,
        })
    }

    /// The folder's current absolute path, or `None` while its volume is
    /// absent (or its stored path is not usable).
    pub fn resolve(&self, lookup: &dyn VolumeLookup) -> Option<PathBuf> {
        let relative = self.relative_path()?;
        let volume = lookup.find(&self.volume).ok().flatten()?;
        Some(join_mount(&volume.mount_point, &relative))
    }

    /// The stored path with its components validated: it may not climb out of
    /// the volume, so a hand-edited config cannot resolve to another folder.
    fn relative_path(&self) -> Option<PathBuf> {
        let mut out = PathBuf::new();
        for component in Path::new(&self.path_in_volume).components() {
            match component {
                Component::Normal(part) => out.push(part),
                Component::CurDir => {}
                Component::RootDir | Component::Prefix(_) | Component::ParentDir => return None,
            }
        }
        Some(out)
    }
}

/// Why a path or volume could not be identified.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VolumeError {
    /// Not an absolute path this platform can place on a volume.
    #[error("not a usable absolute path: {0}")]
    InvalidPath(String),
    /// The path is not on any mounted volume.
    #[error("no identifiable volume contains {0}")]
    NoVolume(String),
    /// A UNC path or a mapped network drive. 2.0 has no root identity for
    /// network volumes (V2-D7).
    #[error("{0} is on a network share; library roots need a local volume")]
    Network(String),
    /// An OS call failed.
    #[error("volume lookup failed: {0}")]
    Os(String),
    /// This platform has no volume identity yet.
    #[error("volume identity is not supported on this platform")]
    Unsupported,
}

fn display_path(path: &Path) -> String {
    path.display().to_string()
}

/// Which separator and case rules a path follows. Windows paths accept both
/// separators and compare ASCII-case-insensitively; POSIX paths do not. A
/// non-test build only uses the variant of its own platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum Separators {
    Windows,
    Unix,
}

/// `path` relative to `mount`, with `/` separators, or `None` when `path` is
/// not inside `mount`.
///
/// The prefix must end on a component boundary (`/mnt/usb` does not contain
/// `/mnt/usbx`), which is also what makes the longest mount point win when
/// mounts are nested.
#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
pub(crate) fn relative_to_mount(path: &str, mount: &str, separators: Separators) -> Option<String> {
    let path = components(path, separators);
    let mount = components(mount, separators);
    if mount.len() > path.len() {
        return None;
    }
    let same = match separators {
        Separators::Windows => path
            .iter()
            .zip(&mount)
            .all(|(left, right)| left.eq_ignore_ascii_case(right)),
        Separators::Unix => path[..mount.len()] == mount[..],
    };
    if !same {
        return None;
    }
    Some(path[mount.len()..].join("/"))
}

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
fn components(path: &str, separators: Separators) -> Vec<&str> {
    path.split(|c: char| c == '/' || (separators == Separators::Windows && c == '\\'))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// `mount` plus the validated `relative` path, with the platform's separator.
fn join_mount(mount: &Path, relative: &Path) -> PathBuf {
    if relative.as_os_str().is_empty() {
        return mount.to_path_buf();
    }
    let mount = mount.to_string_lossy();
    let mut out = String::with_capacity(mount.len() + relative.as_os_str().len() + 1);
    out.push_str(mount.trim_end_matches(['/', '\\']));
    for component in relative.components() {
        out.push(std::path::MAIN_SEPARATOR);
        out.push_str(&component.as_os_str().to_string_lossy());
    }
    PathBuf::from(out)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A volume table the test can change between calls.
    struct FakeLookup {
        volumes: RefCell<Vec<VolumeInfo>>,
        separators: Separators,
    }

    impl FakeLookup {
        fn new(separators: Separators, volumes: Vec<VolumeInfo>) -> Self {
            Self {
                volumes: RefCell::new(volumes),
                separators,
            }
        }

        fn attach(&self, volume: VolumeInfo) {
            self.volumes.borrow_mut().push(volume);
        }

        fn detach(&self, id: &VolumeId) {
            self.volumes
                .borrow_mut()
                .retain(|volume| volume.id.as_ref() != Some(id));
        }

        fn remount(&self, id: &VolumeId, mount_point: &str) {
            for volume in self.volumes.borrow_mut().iter_mut() {
                if volume.id.as_ref() == Some(id) {
                    volume.mount_point = PathBuf::from(mount_point);
                }
            }
        }
    }

    impl VolumeLookup for FakeLookup {
        fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
            Ok(self.volumes.borrow().clone())
        }

        fn locate(&self, path: &Path) -> Result<VolumeLocation, VolumeError> {
            let text = path
                .to_str()
                .ok_or_else(|| VolumeError::InvalidPath(display_path(path)))?;
            let best = self
                .volumes
                .borrow()
                .iter()
                .filter_map(|volume| {
                    let mount = volume.mount_point.to_str()?;
                    let path_in_volume = relative_to_mount(text, mount, self.separators)?;
                    Some((mount.len(), volume.clone(), path_in_volume))
                })
                .max_by_key(|(mount_len, _, _)| *mount_len);
            match best {
                Some((_, volume, path_in_volume)) => Ok(VolumeLocation {
                    volume,
                    path_in_volume,
                }),
                None => Err(VolumeError::NoVolume(display_path(path))),
            }
        }
    }

    fn volume(id: &str, mount_point: &str, kind: VolumeKind) -> VolumeInfo {
        VolumeInfo {
            id: Some(VolumeId::from_stored(id)),
            mount_point: PathBuf::from(mount_point),
            label: Some("SOLO".to_owned()),
            kind,
        }
    }

    /// A resolved path with `/` separators, so Windows' `\` and POSIX' `/`
    /// compare in one assertion.
    fn slashes(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    fn windows_lookup() -> FakeLookup {
        FakeLookup::new(
            Separators::Windows,
            vec![volume(
                "win-guid:Volume{00000000-0000-0000-0000-000000000001}",
                "E:\\",
                VolumeKind::Removable,
            )],
        )
    }

    #[test]
    fn a_root_follows_its_volume_when_the_mount_point_changes() {
        let lookup = windows_lookup();
        let root = LibraryRoot::from_path_with(Path::new("E:\\Music\\Rock"), &lookup).unwrap();
        assert_eq!(root.path_in_volume, "Music/Rock");
        assert_eq!(root.label.as_deref(), Some("SOLO"));
        assert_eq!(slashes(&root.resolve(&lookup).unwrap()), "E:/Music/Rock");

        lookup.remount(&root.volume, "F:\\");
        assert_eq!(slashes(&root.resolve(&lookup).unwrap()), "F:/Music/Rock");
    }

    #[test]
    fn an_absent_volume_resolves_to_none_and_comes_back() {
        let lookup = windows_lookup();
        let root = LibraryRoot::from_path_with(Path::new("E:\\Music"), &lookup).unwrap();
        lookup.detach(&root.volume);
        assert_eq!(root.resolve(&lookup), None);

        lookup.attach(volume(
            &root.volume.to_string(),
            "F:\\",
            VolumeKind::Removable,
        ));
        assert_eq!(slashes(&root.resolve(&lookup).unwrap()), "F:/Music");
    }

    #[test]
    fn two_roots_can_share_one_volume() {
        let lookup = windows_lookup();
        let albums = LibraryRoot::from_path_with(Path::new("E:\\Music\\Albums"), &lookup).unwrap();
        let singles =
            LibraryRoot::from_path_with(Path::new("E:\\Music\\Singles"), &lookup).unwrap();
        assert_eq!(albums.volume, singles.volume);
        assert_eq!(
            slashes(&albums.resolve(&lookup).unwrap()),
            "E:/Music/Albums"
        );
        assert_eq!(
            slashes(&singles.resolve(&lookup).unwrap()),
            "E:/Music/Singles"
        );
    }

    #[test]
    fn path_in_volume_is_normalised() {
        let lookup = windows_lookup();
        let cases = [
            ("E:\\Music\\Rock", "Music/Rock"),
            ("E:/Music/Rock/", "Music/Rock"),
            ("E:\\Music//Rock\\", "Music/Rock"),
            ("e:\\Music\\Rock", "Music/Rock"),
            ("E:\\music\\Rock", "music/Rock"),
            ("E:\\", ""),
        ];
        for (path, expected) in cases {
            let root = LibraryRoot::from_path_with(Path::new(path), &lookup).unwrap();
            assert_eq!(root.path_in_volume, expected, "for {path}");
        }
    }

    #[test]
    fn the_volume_root_resolves_to_the_mount_point() {
        let lookup = windows_lookup();
        let root = LibraryRoot::from_path_with(Path::new("E:\\"), &lookup).unwrap();
        assert_eq!(root.path_in_volume, "");
        assert_eq!(slashes(&root.resolve(&lookup).unwrap()), "E:/");
    }

    #[test]
    fn a_folder_mount_inside_another_volume_wins() {
        let lookup = FakeLookup::new(
            Separators::Windows,
            vec![
                volume(
                    "win-guid:Volume{00000000-0000-0000-0000-000000000001}",
                    "E:\\",
                    VolumeKind::Internal,
                ),
                volume(
                    "win-guid:Volume{00000000-0000-0000-0000-000000000002}",
                    "E:\\Mount\\USB\\",
                    VolumeKind::Removable,
                ),
            ],
        );
        let inside = LibraryRoot::from_path_with(Path::new("E:\\Mount\\USB\\Music"), &lookup);
        let inside = inside.unwrap();
        assert!(inside.volume.as_str().ends_with("0002}"));
        assert_eq!(inside.path_in_volume, "Music");

        let outside = LibraryRoot::from_path_with(Path::new("E:\\Music"), &lookup).unwrap();
        assert!(outside.volume.as_str().ends_with("0001}"));
        assert_eq!(outside.path_in_volume, "Music");
    }

    #[test]
    fn resolver_rejects_a_stored_path_that_climbs_out() {
        let lookup = windows_lookup();
        let mut root = LibraryRoot::from_path_with(Path::new("E:\\Music"), &lookup).unwrap();
        for bad in ["../Music", "/Music", "Music/../../Music"] {
            root.path_in_volume = bad.to_owned();
            assert_eq!(root.resolve(&lookup), None, "for {bad}");
        }
        root.path_in_volume = "./Music".to_owned();
        assert_eq!(slashes(&root.resolve(&lookup).unwrap()), "E:/Music");
        #[cfg(target_os = "windows")]
        for bad in ["..\\Music", "C:\\Music"] {
            root.path_in_volume = bad.to_owned();
            assert_eq!(root.resolve(&lookup), None, "for {bad}");
        }
    }

    /// A lookup that cannot ask the storage stack answers from the volume's kind, and a
    /// volume that is not mounted is not taken for an internal drive.
    #[test]
    fn a_drive_class_follows_the_kind_and_an_absent_volume_is_unknown() {
        for (kind, class) in [
            (VolumeKind::Internal, DriveClass::Internal),
            (VolumeKind::Removable, DriveClass::Removable),
            (VolumeKind::Network, DriveClass::Network),
            (VolumeKind::Unknown, DriveClass::Unknown),
        ] {
            let lookup = FakeLookup::new(
                Separators::Windows,
                vec![volume("win-serial:00000001", "E:\\", kind)],
            );
            let id = VolumeId::from_stored("win-serial:00000001");
            assert_eq!(lookup.drive_class(&id), class, "{kind:?}");
            lookup.detach(&id);
            assert_eq!(lookup.drive_class(&id), DriveClass::Unknown, "{kind:?}");
        }
    }

    #[test]
    fn a_network_path_is_refused() {
        let lookup = FakeLookup::new(
            Separators::Windows,
            vec![VolumeInfo {
                id: None,
                mount_point: PathBuf::from("\\\\server\\share\\"),
                label: None,
                kind: VolumeKind::Network,
            }],
        );
        let error = LibraryRoot::from_path_with(Path::new("\\\\server\\share\\Music"), &lookup)
            .unwrap_err();
        assert!(matches!(error, VolumeError::Network(_)));
    }

    #[test]
    fn relative_to_mount_needs_a_component_boundary() {
        assert_eq!(
            relative_to_mount("/mnt/usb/Music", "/mnt/usb", Separators::Unix),
            Some("Music".to_owned())
        );
        assert_eq!(
            relative_to_mount("/mnt/usbx/Music", "/mnt/usb", Separators::Unix),
            None
        );
        assert_eq!(
            relative_to_mount("E:/Music", "E:\\", Separators::Windows),
            Some("Music".to_owned())
        );
        assert_eq!(
            relative_to_mount("E:/Music", "F:\\", Separators::Windows),
            None
        );
        assert_eq!(
            relative_to_mount("/usr", "/", Separators::Unix),
            Some("usr".to_owned())
        );
        assert_eq!(
            relative_to_mount("/", "/", Separators::Unix),
            Some(String::new())
        );
    }

    #[test]
    fn library_root_round_trips_through_toml_as_plain_strings() {
        let root = LibraryRoot {
            volume: VolumeId::from_stored("win-guid:Volume{00000000-0000-0000-0000-000000000001}"),
            path_in_volume: "Music/Rock".to_owned(),
            label: Some("My Passport".to_owned()),
        };
        let text = toml::to_string(&root).unwrap();
        assert!(
            text.contains("volume = \"win-guid:Volume{00000000-0000-0000-0000-000000000001}\""),
            "{text}"
        );
        assert!(text.contains("path_in_volume = \"Music/Rock\""), "{text}");
        assert!(!text.contains("[volume]"), "{text}");
        let back: LibraryRoot = toml::from_str(&text).unwrap();
        assert_eq!(back, root);
    }

    #[test]
    fn library_root_reads_a_hand_written_config_entry() {
        let text = "volume = \"linux-uuid:0f8fad5b-d9cb-469f-a165-70867728950e\"\n\
                    path_in_volume = \"Music/Rock\"\n";
        let root: LibraryRoot = toml::from_str(text).unwrap();
        assert_eq!(root.path_in_volume, "Music/Rock");
        assert_eq!(root.label, None);
        assert_eq!(
            root.volume.as_str(),
            "linux-uuid:0f8fad5b-d9cb-469f-a165-70867728950e"
        );
    }

    /// A unique temp directory; tests never touch the app's own folders.
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    fn temp_dir() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("oxitide-volume-{}-{nanos}", std::process::id()))
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    fn same_folder(left: &Path, right: &Path) -> bool {
        match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
            (Ok(left), Ok(right)) => left == right,
            _ => false,
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_system_drive_has_an_identity_and_round_trips_a_temp_dir() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();

        let root = LibraryRoot::from_path(&dir).unwrap();
        assert!(
            root.volume.as_str().starts_with(windows::GUID_SCHEME)
                || root.volume.as_str().starts_with(windows::SERIAL_SCHEME),
            "identity was {}",
            root.volume
        );
        assert!(
            !root.path_in_volume.contains('\\'),
            "{}",
            root.path_in_volume
        );
        assert!(
            !root.path_in_volume.ends_with('/'),
            "{}",
            root.path_in_volume
        );

        let volumes = list_volumes();
        let info = volumes
            .iter()
            .find(|volume| volume.id.as_ref() == Some(&root.volume))
            .expect("the temp dir's volume is listed");
        assert_eq!(info.kind, VolumeKind::Internal);

        let resolved = root.resolve(&OsVolumeLookup).unwrap();
        assert!(same_folder(&resolved, &dir), "{resolved:?} != {dir:?}");

        // A verbatim path is the same folder on the same volume.
        let verbatim = PathBuf::from(format!(r"\\?\{}", dir.display()));
        let verbatim_root = LibraryRoot::from_path(&verbatim).unwrap();
        assert_eq!(verbatim_root.volume, root.volume);
        assert_eq!(verbatim_root.path_in_volume, root.path_in_volume);
        assert!(same_folder(
            &verbatim_root.resolve(&OsVolumeLookup).unwrap(),
            &dir
        ));

        // A UNC path is refused before any network call.
        assert!(matches!(
            LibraryRoot::from_path(Path::new(r"\\server\share\Music")),
            Err(VolumeError::Network(_))
        ));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_junction_is_identified_by_its_target() {
        let root_dir = temp_dir();
        let target = root_dir.join("target");
        let target_sub = target.join("sub");
        std::fs::create_dir_all(&target_sub).unwrap();
        let link = root_dir.join("link");
        let output = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&target)
            .output()
            .expect("run mklink /J");
        assert!(
            output.status.success(),
            "mklink /J failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let root = LibraryRoot::from_path(&link.join("sub")).unwrap();
        assert!(
            root.path_in_volume.ends_with("target/sub"),
            "{}",
            root.path_in_volume
        );
        assert!(
            !root.path_in_volume.contains("link"),
            "{}",
            root.path_in_volume
        );
        let resolved = root.resolve(&OsVolumeLookup).unwrap();
        assert!(
            same_folder(&resolved, &target_sub),
            "{resolved:?} is not {target_sub:?}"
        );

        // A path that does not exist keeps the lexical answer.
        let missing_root = LibraryRoot::from_path(&link.join("missing")).unwrap();
        assert_eq!(missing_root.volume, root.volume);
        assert!(
            missing_root.path_in_volume.ends_with("/link/missing"),
            "{}",
            missing_root.path_in_volume
        );

        std::fs::remove_dir(&link).expect("remove the junction");
        std::fs::remove_dir_all(&root_dir).ok();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_symlink_is_identified_by_its_target() {
        use std::os::unix::fs::symlink;

        let root_dir = temp_dir();
        let target = root_dir.join("target");
        let target_sub = target.join("sub");
        std::fs::create_dir_all(&target_sub).unwrap();
        let link = root_dir.join("link");
        symlink(&target, &link).unwrap();

        let root = LibraryRoot::from_path(&link.join("sub")).unwrap();
        assert!(
            root.path_in_volume.ends_with("target/sub"),
            "{}",
            root.path_in_volume
        );
        let resolved = root.resolve(&OsVolumeLookup).unwrap();
        assert!(
            same_folder(&resolved, &target_sub),
            "{resolved:?} is not {target_sub:?}"
        );

        // A path that does not exist keeps the lexical answer.
        let missing_root = LibraryRoot::from_path(&link.join("missing")).unwrap();
        assert_eq!(missing_root.volume, root.volume);
        assert!(
            missing_root.path_in_volume.ends_with("/link/missing"),
            "{}",
            missing_root.path_in_volume
        );

        std::fs::remove_file(&link).ok();
        std::fs::remove_dir_all(&root_dir).ok();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_temp_dir_round_trips_through_the_mount_table() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();

        let root = LibraryRoot::from_path(&dir).unwrap();
        assert!(
            root.volume.as_str().starts_with(linux::UUID_SCHEME)
                || root.volume.as_str().starts_with(linux::LABEL_SCHEME)
                || root.volume.as_str().starts_with(linux::DEV_SCHEME),
            "identity was {}",
            root.volume
        );
        assert!(
            !root.path_in_volume.ends_with('/'),
            "{}",
            root.path_in_volume
        );

        let resolved = root.resolve(&OsVolumeLookup).unwrap();
        assert!(same_folder(&resolved, &dir), "{resolved:?} != {dir:?}");

        std::fs::remove_dir_all(&dir).ok();
    }
}

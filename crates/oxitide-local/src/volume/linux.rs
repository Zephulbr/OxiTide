//! Linux volume identity (V2-D7).
//!
//! The mount table (`/proc/self/mountinfo`) says which filesystem holds a path;
//! `/dev/disk/by-uuid` and `/dev/disk/by-label` name that filesystem and sysfs
//! says whether its disk is removable. A filesystem with no UUID falls back to
//! its label, then to its device (`linux-dev:`), which does not survive a port
//! change. The parsing functions take file contents as `&str` and are tested on
//! every platform.

use std::path::Path;

#[cfg(target_os = "linux")]
use std::path::PathBuf;

use super::{
    relative_to_mount, DriveClass, SeekPenalty, Separators, VolumeError, VolumeId, VolumeKind,
};
#[cfg(target_os = "linux")]
use super::{VolumeInfo, VolumeLocation};

pub(crate) const UUID_SCHEME: &str = "linux-uuid:";
pub(crate) const LABEL_SCHEME: &str = "linux-label:";
pub(crate) const DEV_SCHEME: &str = "linux-dev:";

/// One line of `/proc/self/mountinfo` (the fields a root needs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MountEntry {
    pub(crate) mount_point: String,
    /// The directory inside the filesystem that the mount exposes: `/` for a
    /// normal mount, `/@home` for a btrfs subvolume, `/Music` for a bind mount.
    pub(crate) root: String,
    pub(crate) source: String,
    pub(crate) fstype: String,
    pub(crate) major: u32,
    pub(crate) minor: u32,
}

pub(crate) fn parse_mountinfo(text: &str) -> Vec<MountEntry> {
    text.lines().filter_map(parse_mountinfo_line).collect()
}

fn parse_mountinfo_line(line: &str) -> Option<MountEntry> {
    let mut fields = line.split(' ');
    let _mount_id = fields.next()?;
    let _parent_id = fields.next()?;
    let (major, minor) = parse_device(fields.next()?)?;
    let root = unescape_mount_field(fields.next()?);
    let mount_point = unescape_mount_field(fields.next()?);
    let _options = fields.next()?;
    for field in fields.by_ref() {
        if field == "-" {
            break;
        }
    }
    let fstype = fields.next()?;
    let source = unescape_mount_field(fields.next()?);
    Some(MountEntry {
        mount_point,
        root,
        source,
        fstype: unescape_mount_field(fstype),
        major,
        minor,
    })
}

fn parse_device(field: &str) -> Option<(u32, u32)> {
    let (major, minor) = field.split_once(':')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Decode mountinfo's octal escapes (`\040` space, `\011` tab, `\012` newline,
/// `\134` backslash) without panicking on a malformed field.
pub(crate) fn unescape_mount_field(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            let octal = &bytes[index + 1..=index + 3];
            if octal.iter().all(|byte| (b'0'..=b'7').contains(byte)) {
                let value = u32::from(octal[0] - b'0') * 64
                    + u32::from(octal[1] - b'0') * 8
                    + u32::from(octal[2] - b'0');
                out.push(value as u8);
                index += 4;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decode udev's `\x20`-style escapes in a `/dev/disk/by-*` name.
pub(crate) fn decode_udev_name(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = if bytes[index] == b'\\' && bytes.get(index + 1) == Some(&b'x') {
            match (
                bytes.get(index + 2).copied().and_then(hex_digit),
                bytes.get(index + 3).copied().and_then(hex_digit),
            ) {
                (Some(high), Some(low)) => Some(high * 16 + low),
                _ => None,
            }
        } else {
            None
        };
        match escaped {
            Some(byte) => {
                out.push(byte);
                index += 4;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Filesystems that live on another machine. 2.0 has no library roots on them.
pub(crate) fn is_network_fstype(fstype: &str) -> bool {
    matches!(
        fstype,
        "nfs"
            | "nfs4"
            | "cifs"
            | "smbfs"
            | "smb3"
            | "sshfs"
            | "fuse.sshfs"
            | "davfs"
            | "davfs2"
            | "fuse.davfs"
            | "9p"
            | "ceph"
            | "glusterfs"
            | "fuse.glusterfs"
    )
}

/// Kernel filesystems nobody can hold music on. `locate` ignores this list so
/// an unusual mount can still be identified; only the picker's list filters.
pub(crate) fn is_pseudo(fstype: &str) -> bool {
    fstype.starts_with("fuse.gvfs")
        || matches!(
            fstype,
            "proc"
                | "sysfs"
                | "devtmpfs"
                | "devpts"
                | "tmpfs"
                | "ramfs"
                | "squashfs"
                | "overlay"
                | "cgroup"
                | "cgroup2"
                | "pstore"
                | "securityfs"
                | "debugfs"
                | "tracefs"
                | "configfs"
                | "fusectl"
                | "mqueue"
                | "hugetlbfs"
                | "bpf"
                | "autofs"
                | "rpc_pipefs"
                | "nsfs"
                | "efivarfs"
                | "binfmt_misc"
        )
}

pub(crate) fn parse_removable(text: &str) -> bool {
    text.trim() == "1"
}

/// A block device whose sysfs path runs through the USB bus or an SD/MMC
/// reader can be unplugged even when the kernel's `removable` flag is 0 (most
/// USB hard drives and SSDs).
pub(crate) fn removable_bus_path(sysfs_path: &str) -> bool {
    sysfs_path.split('/').any(|component| {
        component == "mmc_host"
            || component.strip_prefix("usb").is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
            })
    })
}

/// The kernel's `removable` flag and the device's sysfs bus together decide
/// whether the disk can be unplugged.
pub(crate) fn removable_from(flag: Option<bool>, sysfs_path: &str) -> bool {
    flag.unwrap_or(false) || removable_bus_path(sysfs_path)
}

pub(crate) fn kind_for(fstype: &str, removable: Option<bool>) -> VolumeKind {
    if is_network_fstype(fstype) {
        return VolumeKind::Network;
    }
    match removable {
        Some(true) => VolumeKind::Removable,
        Some(false) => VolumeKind::Internal,
        None => VolumeKind::Unknown,
    }
}

/// The sysfs reads behind [`drive_class_for`]; tests answer from recorded trees.
pub(crate) trait Sysfs {
    /// The resolved path a sysfs link points to.
    fn resolve(&self, path: &str) -> Option<String>;
    fn read(&self, path: &str) -> Option<String>;
    /// The names in a directory; empty when there is none.
    fn list(&self, path: &str) -> Vec<String>;
}

/// A block device as sysfs shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlockDevice {
    /// The resolved path under `/sys/devices`.
    path: String,
    /// The disk's `removable` flag, where it has one.
    removable: Option<bool>,
    /// The disk's `queue/rotational`, where it has one and reads `0` or `1`.
    rotational: Option<bool>,
    /// The devices a virtual one (LVM, dm-crypt, md) is built from.
    slaves: Vec<BlockDevice>,
}

/// A `queue/rotational` file: `0` no seek penalty, `1` a spinning disk, else unread.
pub(crate) fn parse_rotational(text: &str) -> Option<bool> {
    match text.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// How deep a stack of virtual devices is followed.
const MAX_STACK: u32 = 8;

/// The block device a sysfs link names, with what it is built from.
pub(crate) fn block_device(sysfs: &dyn Sysfs, link: &str) -> Option<BlockDevice> {
    device_at(sysfs, link, 0)
}

fn device_at(sysfs: &dyn Sysfs, link: &str, depth: u32) -> Option<BlockDevice> {
    let path = sysfs.resolve(link)?;
    // A partition's flag, queue and slaves are its disk's, directly above it in sysfs.
    let parent = path.rsplit_once('/').map(|(parent, _)| parent.to_owned());
    let both = [Some(path.clone()), parent];
    let read_first = |file: &str| {
        both.iter()
            .flatten()
            .find_map(|dir| sysfs.read(&format!("{dir}/{file}")))
    };
    let removable = read_first("removable").map(|text| parse_removable(&text));
    let rotational = read_first("queue/rotational").and_then(|text| parse_rotational(&text));
    let mut slaves = Vec::new();
    if depth < MAX_STACK {
        for dir in both.iter().flatten() {
            let names = sysfs.list(&format!("{dir}/slaves"));
            if names.is_empty() {
                continue;
            }
            for name in names {
                // A slave that cannot be read must not let the others answer for it.
                slaves.push(
                    device_at(sysfs, &format!("{dir}/slaves/{name}"), depth + 1).unwrap_or_else(
                        || BlockDevice {
                            path: String::new(),
                            removable: None,
                            rotational: None,
                            slaves: Vec::new(),
                        },
                    ),
                );
            }
            break;
        }
    }
    Some(BlockDevice {
        path,
        removable,
        rotational,
        slaves,
    })
}

/// A path component `<prefix><digits>`.
fn numbered_component(path: &str, prefix: &str) -> bool {
    path.split('/').any(|component| {
        component
            .strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

/// The strict class of the filesystem `fstype` on `device` (`None`: no block device in
/// sysfs, as for btrfs's anonymous device numbers or a FUSE mount).
pub(crate) fn drive_class_for(fstype: &str, device: Option<&BlockDevice>) -> DriveClass {
    if is_network_fstype(fstype) {
        return DriveClass::Network;
    }
    device.map_or(DriveClass::Unknown, device_class)
}

fn device_class(device: &BlockDevice) -> DriveClass {
    let path = device.path.as_str();
    // An iSCSI disk sits under its session.
    if numbered_component(path, "session") {
        return DriveClass::Network;
    }
    // A card (in a built-in reader; one in a USB reader has `removable = 1`).
    if path.split('/').any(|component| component == "mmc_host") || device.removable == Some(true) {
        return DriveClass::Removable;
    }
    if numbered_component(path, "usb") || numbered_component(path, "fw") {
        // Fixed media whose disk answers `0` or `1`; a missing flag or queue is unknown.
        let penalty = match (device.removable, device.rotational) {
            (Some(false), Some(false)) => SeekPenalty::None,
            (Some(false), Some(true)) => SeekPenalty::Incurs,
            _ => SeekPenalty::Unknown,
        };
        return DriveClass::ExternalDisk(penalty);
    }
    if path.contains("/devices/virtual/") {
        // Built from other disks: as slow as the slowest of them, and unknown with none.
        return device
            .slaves
            .iter()
            .map(device_class)
            .max_by_key(|class| slowness(*class))
            .unwrap_or(DriveClass::Unknown);
    }
    match device.removable {
        Some(false) => DriveClass::Internal,
        _ => DriveClass::Unknown,
    }
}

/// Which class a virtual device built from several disks takes: the one furthest from
/// being read beside playback, so one slow or unreadable disk under it decides.
fn slowness(class: DriveClass) -> u8 {
    match class {
        DriveClass::Internal => 0,
        DriveClass::ExternalDisk(SeekPenalty::None) => 1,
        DriveClass::ExternalDisk(SeekPenalty::Unknown) => 2,
        DriveClass::ExternalDisk(SeekPenalty::Incurs) => 3,
        DriveClass::Unknown => 4,
        DriveClass::Removable => 5,
        DriveClass::Network => 6,
    }
}

/// The first name (UUID or label) that udev links to `device`.
pub(crate) fn name_for_device(device: u64, entries: &[(u64, String)]) -> Option<&str> {
    entries
        .iter()
        .find(|(entry, _)| *entry == device)
        .map(|(_, name)| name.as_str())
}

/// The identity a mount entry gets: UUID, then label, then the device, plus the
/// mounted subtree when the mount does not expose the filesystem root.
///
/// The subtree keeps two btrfs subvolumes (or two bind mounts of different
/// directories) apart: they share a filesystem UUID but not their contents, and
/// the subtree path is as stable across mount points as the UUID is.
pub(crate) fn volume_id(
    entry: &MountEntry,
    uuid: Option<&str>,
    label: Option<&str>,
) -> Option<VolumeId> {
    if is_network_fstype(&entry.fstype) {
        return None;
    }
    let subtree = if entry.root == "/" {
        ""
    } else {
        entry.root.as_str()
    };
    if let Some(uuid) = uuid.filter(|uuid| !uuid.is_empty()) {
        return Some(VolumeId::from_stored(format!(
            "{UUID_SCHEME}{}{subtree}",
            uuid.to_ascii_lowercase()
        )));
    }
    if let Some(label) = label.filter(|label| !label.is_empty()) {
        return Some(VolumeId::from_stored(format!(
            "{LABEL_SCHEME}{label}{subtree}"
        )));
    }
    let device = if entry.source.starts_with('/') {
        entry.source.clone()
    } else {
        format!("{}:{}", entry.major, entry.minor)
    };
    Some(VolumeId::from_stored(format!(
        "{DEV_SCHEME}{device}{subtree}"
    )))
}

/// Normalize a path for comparison with mount points: absolute, `/`
/// separators, no `.` or `..` and no trailing separator except the root.
pub(crate) fn prepare_path(path: &Path) -> Result<String, VolumeError> {
    let text = path
        .to_str()
        .ok_or_else(|| VolumeError::InvalidPath(path.display().to_string()))?;
    if !text.starts_with('/') {
        return Err(VolumeError::InvalidPath(path.display().to_string()));
    }
    let mut parts = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(VolumeError::InvalidPath(path.display().to_string()));
                }
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Ok("/".to_owned());
    }
    Ok(format!("/{}", parts.join("/")))
}

#[cfg(target_os = "linux")]
pub(crate) fn volumes() -> Result<Vec<VolumeInfo>, VolumeError> {
    let mounts = mountinfo()?;
    let uuids = by_device("/dev/disk/by-uuid");
    let labels = by_device("/dev/disk/by-label");
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entry in &mounts {
        if is_pseudo(&entry.fstype) {
            continue;
        }
        let info = info(entry, &uuids, &labels);
        if let Some(id) = &info.id {
            if !seen.insert(id.clone()) {
                continue;
            }
        }
        out.push(info);
    }
    out.sort_by(|left, right| left.mount_point.cmp(&right.mount_point));
    Ok(out)
}

#[cfg(target_os = "linux")]
pub(crate) fn locate(path: &Path) -> Result<VolumeLocation, VolumeError> {
    // A symlink points at a folder that may live on another volume; identify
    // the real location. A path that does not exist stays lexical.
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let prepared = prepare_path(&resolved)?;
    let mounts = mountinfo()?;
    let (entry, path_in_volume) = mounts
        .iter()
        .filter_map(|entry| {
            relative_to_mount(&prepared, &entry.mount_point, Separators::Unix)
                .map(|relative| (entry, relative))
        })
        .max_by_key(|(entry, _)| entry.mount_point.len())
        .ok_or_else(|| VolumeError::NoVolume(path.display().to_string()))?;
    if is_network_fstype(&entry.fstype) {
        return Err(VolumeError::Network(path.display().to_string()));
    }
    let uuids = by_device("/dev/disk/by-uuid");
    let labels = by_device("/dev/disk/by-label");
    Ok(VolumeLocation {
        volume: info(entry, &uuids, &labels),
        path_in_volume,
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn find(id: &VolumeId) -> Result<Option<VolumeInfo>, VolumeError> {
    let mounts = mountinfo()?;
    let uuids = by_device("/dev/disk/by-uuid");
    let labels = by_device("/dev/disk/by-label");
    for entry in &mounts {
        let info = info(entry, &uuids, &labels);
        if info.id.as_ref() == Some(id) {
            return Ok(Some(info));
        }
    }
    Ok(None)
}

#[cfg(target_os = "linux")]
pub(crate) fn drive_class(id: &VolumeId) -> DriveClass {
    let Ok(mounts) = mountinfo() else {
        return DriveClass::Unknown;
    };
    let uuids = by_device("/dev/disk/by-uuid");
    let labels = by_device("/dev/disk/by-label");
    let Some(entry) = mounts
        .iter()
        .find(|entry| info(entry, &uuids, &labels).id.as_ref() == Some(id))
    else {
        return DriveClass::Unknown;
    };
    let link = format!("/sys/dev/block/{}:{}", entry.major, entry.minor);
    drive_class_for(&entry.fstype, block_device(&OsSysfs, &link).as_ref())
}

#[cfg(target_os = "linux")]
struct OsSysfs;

#[cfg(target_os = "linux")]
impl Sysfs for OsSysfs {
    fn resolve(&self, path: &str) -> Option<String> {
        let resolved = std::fs::canonicalize(path).ok()?;
        Some(resolved.to_string_lossy().into_owned())
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn list(&self, path: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(path) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect()
    }
}

#[cfg(target_os = "linux")]
fn info(entry: &MountEntry, uuids: &[(u64, String)], labels: &[(u64, String)]) -> VolumeInfo {
    let device = device_number(entry.major, entry.minor);
    let label = name_for_device(device, labels).map(decode_udev_name);
    VolumeInfo {
        id: volume_id(entry, name_for_device(device, uuids), label.as_deref()),
        mount_point: PathBuf::from(&entry.mount_point),
        label,
        kind: kind_for(&entry.fstype, removable(entry)),
    }
}

#[cfg(target_os = "linux")]
fn mountinfo() -> Result<Vec<MountEntry>, VolumeError> {
    let text = std::fs::read_to_string("/proc/self/mountinfo")
        .map_err(|error| VolumeError::Os(format!("/proc/self/mountinfo: {error}")))?;
    Ok(parse_mountinfo(&text))
}

#[cfg(target_os = "linux")]
fn device_number(major: u32, minor: u32) -> u64 {
    libc::makedev(major, minor) as u64
}

#[cfg(target_os = "linux")]
fn by_device(dir: &str) -> Vec<(u64, String)> {
    use std::os::unix::fs::MetadataExt;

    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        // Follow the symlink: its target is the device node.
        let Ok(metadata) = std::fs::metadata(entry.path()) else {
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        out.push((metadata.rdev(), name));
    }
    out.sort();
    out.dedup_by_key(|(device, _)| *device);
    out
}

#[cfg(target_os = "linux")]
fn removable(entry: &MountEntry) -> Option<bool> {
    let link = format!("/sys/dev/block/{}:{}", entry.major, entry.minor);
    let path = std::fs::canonicalize(link).ok()?;
    // Partitions carry the flag on their disk, directly above them in sysfs.
    let parent = path.parent()?;
    let flag = [path.join("removable"), parent.join("removable")]
        .iter()
        .find_map(|candidate| std::fs::read_to_string(candidate).ok())
        .map(|text| parse_removable(&text));
    Some(removable_from(flag, &path.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTINFO: &str = "\
25 0 8:1 / / rw,relatime - ext4 /dev/sda1 rw,errors=remount-ro
36 25 8:17 / /media/My\\040Drive rw,nosuid,nodev - exfat /dev/sdb1 rw,errors=remount-ro
37 36 8:18 / /media/My\\040Drive/Backup rw - ext4 /dev/sdc1 rw
38 25 0:42 / /proc rw - proc proc rw
39 25 0:43 / /mnt/share rw - nfs4 server:/export rw
garbage line
";

    /// A btrfs system: the root and `/home` subvolumes share one UUID and one
    /// device, and `/mnt/home` is a bind mount of `/home`.
    const SUBVOLUME_MOUNTINFO: &str = "\
20 1 259:2 / / rw,relatime - btrfs /dev/nvme0n1p2 rw,subvol=/@
21 20 259:2 /@home /home rw,relatime - btrfs /dev/nvme0n1p2 rw,subvol=/@home
22 20 259:2 /@home /mnt/home rw,relatime - btrfs /dev/nvme0n1p2 rw,subvol=/@home
";

    fn longest<'a>(mounts: &'a [MountEntry], path: &str) -> Option<(&'a MountEntry, String)> {
        mounts
            .iter()
            .filter_map(|entry| {
                relative_to_mount(path, &entry.mount_point, Separators::Unix)
                    .map(|relative| (entry, relative))
            })
            .max_by_key(|(entry, _)| entry.mount_point.len())
    }

    #[test]
    fn mountinfo_is_parsed_and_unescaped() {
        let mounts = parse_mountinfo(MOUNTINFO);
        assert_eq!(mounts.len(), 5);
        assert_eq!(mounts[0].mount_point, "/");
        assert_eq!(mounts[0].root, "/");
        assert_eq!(mounts[0].fstype, "ext4");
        assert_eq!(mounts[0].source, "/dev/sda1");
        assert_eq!((mounts[1].major, mounts[1].minor), (8, 17));
        assert_eq!(mounts[1].mount_point, "/media/My Drive");
        assert_eq!(mounts[1].fstype, "exfat");
        assert_eq!(mounts[3].fstype, "proc");
        assert_eq!(mounts[4].source, "server:/export");
    }

    #[test]
    fn the_longest_mount_point_wins() {
        let mounts = parse_mountinfo(MOUNTINFO);
        let (entry, relative) = longest(&mounts, "/media/My Drive/Backup/Albums").unwrap();
        assert_eq!(entry.mount_point, "/media/My Drive/Backup");
        assert_eq!(relative, "Albums");

        let (entry, relative) = longest(&mounts, "/media/My Drive/Albums").unwrap();
        assert_eq!(entry.mount_point, "/media/My Drive");
        assert_eq!(relative, "Albums");

        let (entry, relative) = longest(&mounts, "/media/My Drive/Backup").unwrap();
        assert_eq!(entry.mount_point, "/media/My Drive/Backup");
        assert_eq!(relative, "");
    }

    #[test]
    fn a_sibling_with_a_longer_name_is_not_a_mount() {
        let mounts = parse_mountinfo(MOUNTINFO);
        let (entry, relative) = longest(&mounts, "/media/My Driver/Albums").unwrap();
        assert_eq!(entry.mount_point, "/");
        assert_eq!(relative, "media/My Driver/Albums");
    }

    #[test]
    fn octal_escapes_are_decoded() {
        assert_eq!(unescape_mount_field("My\\040Drive"), "My Drive");
        assert_eq!(unescape_mount_field("a\\011b"), "a\tb");
        assert_eq!(unescape_mount_field("a\\012b"), "a\nb");
        assert_eq!(unescape_mount_field("a\\134b"), "a\\b");
        // A backslash that does not start an octal escape stays as it is.
        assert_eq!(unescape_mount_field("a\\b"), "a\\b");
        assert_eq!(unescape_mount_field("\\777"), "\u{fffd}");
    }

    #[test]
    fn udev_names_are_decoded() {
        assert_eq!(decode_udev_name("My\\x20Drive"), "My Drive");
        assert_eq!(decode_udev_name("plain-label"), "plain-label");
        assert_eq!(decode_udev_name("a\\x5cb"), "a\\b");
        assert_eq!(decode_udev_name("a\\xzz"), "a\\xzz");
    }

    #[test]
    fn network_filesystems_are_recognised() {
        for fstype in [
            "nfs",
            "nfs4",
            "cifs",
            "smb3",
            "sshfs",
            "fuse.sshfs",
            "davfs",
        ] {
            assert!(is_network_fstype(fstype), "for {fstype}");
        }
        for fstype in ["ext4", "exfat", "btrfs", "vfat", "xfs"] {
            assert!(!is_network_fstype(fstype), "for {fstype}");
        }
    }

    #[test]
    fn pseudo_filesystems_are_kept_out_of_the_list() {
        assert!(is_pseudo("proc"));
        assert!(is_pseudo("tmpfs"));
        assert!(is_pseudo("fuse.gvfsd-fuse"));
        assert!(!is_pseudo("ext4"));
        assert!(!is_pseudo("nfs4"));
    }

    #[test]
    fn kinds_follow_the_removable_flag() {
        assert_eq!(kind_for("ext4", Some(false)), VolumeKind::Internal);
        assert_eq!(kind_for("exfat", Some(true)), VolumeKind::Removable);
        assert_eq!(kind_for("ext4", None), VolumeKind::Unknown);
        assert_eq!(kind_for("cifs", Some(false)), VolumeKind::Network);
    }

    #[test]
    fn a_uuid_is_the_identity() {
        let entry = mount_entry("exfat", "/dev/sdb1", 8, 17);
        let id = volume_id(&entry, Some("0F8FAD5B-D9CB-469F-A165-70867728950E"), None).unwrap();
        assert_eq!(
            id.as_str(),
            "linux-uuid:0f8fad5b-d9cb-469f-a165-70867728950e"
        );
    }

    #[test]
    fn a_label_is_the_fallback_without_a_uuid() {
        let entry = mount_entry("exfat", "/dev/sdb1", 8, 17);
        let id = volume_id(&entry, None, Some("My Drive")).unwrap();
        assert_eq!(id.as_str(), "linux-label:My Drive");
        assert_eq!(
            volume_id(&entry, Some(""), Some("My Drive"))
                .unwrap()
                .as_str(),
            "linux-label:My Drive"
        );
    }

    #[test]
    fn the_device_is_the_last_resort() {
        let entry = mount_entry("vfat", "/dev/sdb1", 8, 17);
        let id = volume_id(&entry, None, None).unwrap();
        assert_eq!(id.as_str(), "linux-dev:/dev/sdb1");

        let pseudo = mount_entry("overlay", "overlay", 0, 42);
        assert_eq!(
            volume_id(&pseudo, None, None).unwrap().as_str(),
            "linux-dev:0:42"
        );
    }

    #[test]
    fn a_network_mount_has_no_identity() {
        let entry = mount_entry("nfs4", "server:/export", 0, 43);
        assert_eq!(volume_id(&entry, Some("ignored"), Some("ignored")), None);
    }

    #[test]
    fn a_mounted_subtree_is_part_of_the_identity() {
        let mounts = parse_mountinfo(SUBVOLUME_MOUNTINFO);
        assert_eq!(mounts.len(), 3);
        assert_eq!(mounts[1].root, "/@home");

        let uuid = Some("1B4E28BA-2FA1-11D2-883F-0016D3CCA427");
        let root_id = volume_id(&mounts[0], uuid, None).unwrap();
        let home_id = volume_id(&mounts[1], uuid, None).unwrap();
        let bind_id = volume_id(&mounts[2], uuid, None).unwrap();
        assert_eq!(
            root_id.as_str(),
            "linux-uuid:1b4e28ba-2fa1-11d2-883f-0016d3cca427"
        );
        assert_eq!(
            home_id.as_str(),
            "linux-uuid:1b4e28ba-2fa1-11d2-883f-0016d3cca427/@home"
        );
        // The same subtree mounted elsewhere has the same identity.
        assert_eq!(home_id, bind_id);

        // A path in /home is identified through the /home mount, not `/`.
        let (entry, relative) = longest(&mounts, "/home/user/Music").unwrap();
        assert_eq!(entry.mount_point, "/home");
        assert_eq!(relative, "user/Music");
        assert!(volume_id(entry, uuid, None)
            .unwrap()
            .as_str()
            .ends_with("/@home"));
    }

    #[test]
    fn names_are_matched_by_device_number() {
        let entries = vec![(8, "uuid-a".to_owned()), (9, "uuid-b".to_owned())];
        assert_eq!(name_for_device(8, &entries), Some("uuid-a"));
        assert_eq!(name_for_device(9, &entries), Some("uuid-b"));
        assert_eq!(name_for_device(7, &entries), None);
    }

    #[test]
    fn paths_are_normalised() {
        assert_eq!(
            prepare_path(Path::new("/mnt/usb/Music/")).unwrap(),
            "/mnt/usb/Music"
        );
        assert_eq!(
            prepare_path(Path::new("//mnt//usb/./Music")).unwrap(),
            "/mnt/usb/Music"
        );
        assert_eq!(
            prepare_path(Path::new("/mnt/usb/../usb/Music")).unwrap(),
            "/mnt/usb/Music"
        );
        assert_eq!(prepare_path(Path::new("/")).unwrap(), "/");
        assert!(matches!(
            prepare_path(Path::new("/..")),
            Err(VolumeError::InvalidPath(_))
        ));
        assert!(matches!(
            prepare_path(Path::new("mnt/usb")),
            Err(VolumeError::InvalidPath(_))
        ));
    }

    #[test]
    fn removable_files_are_read_as_flags() {
        assert!(parse_removable("1\n"));
        assert!(!parse_removable("0\n"));
    }

    #[test]
    fn usb_and_mmc_sysfs_paths_are_removable() {
        let sata =
            "/sys/devices/pci0000:00/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block/sda/sda1";
        let nvme = "/sys/devices/pci0000:00/0000:00:1d.0/nvme/nvme0/nvme0n1/nvme0n1p2";
        let usb_disk = "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host4/target4:0:0/4:0:0:0/block/sdb/sdb1";
        let usb_stick = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/host3/target3:0:0/3:0:0:0/block/sdc/sdc1";
        let sd_card =
            "/sys/devices/pci0000:00/0000:00:14.0/mmc_host/mmc0/mmc0:0001/block/mmcblk0/mmcblk0p1";
        let lvm = "/sys/devices/virtual/block/dm-0";

        assert!(!removable_bus_path(sata));
        assert!(!removable_bus_path(nvme));
        assert!(removable_bus_path(usb_disk));
        assert!(removable_bus_path(usb_stick));
        assert!(removable_bus_path(sd_card));
        assert!(!removable_bus_path(lvm));
        // `usb` must be a component of its own and carry a bus number.
        assert!(!removable_bus_path("/sys/devices/foo/usbfoo/block/sdb"));
        assert!(!removable_bus_path("/sys/devices/foo/usb/block/sdb"));
    }

    #[test]
    fn the_removable_flag_and_the_bus_are_combined() {
        let sata = "/sys/devices/pci0000:00/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block/sda";
        let usb = "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host4/target4:0:0/4:0:0:0/block/sdb";

        assert!(!removable_from(Some(false), sata));
        assert!(removable_from(Some(true), sata));
        assert!(!removable_from(None, sata));
        assert!(removable_from(Some(false), usb));
        assert!(removable_from(None, usb));
        assert!(removable_from(Some(true), usb));

        // The two feeds reach the same kind.
        assert_eq!(
            kind_for("btrfs", Some(removable_from(Some(false), usb))),
            VolumeKind::Removable
        );
        assert_eq!(
            kind_for("ext4", Some(removable_from(Some(false), sata))),
            VolumeKind::Internal
        );
    }

    /// A recorded sysfs tree: where each link resolves to, the files' contents and the
    /// directories' names.
    #[derive(Default)]
    struct Tree {
        links: Vec<(&'static str, &'static str)>,
        files: Vec<(&'static str, &'static str)>,
        dirs: Vec<(&'static str, &'static [&'static str])>,
    }

    impl Sysfs for Tree {
        fn resolve(&self, path: &str) -> Option<String> {
            let found = self.links.iter().find(|(from, _)| *from == path)?;
            Some(found.1.to_owned())
        }

        fn read(&self, path: &str) -> Option<String> {
            let found = self.files.iter().find(|(name, _)| *name == path)?;
            Some(found.1.to_owned())
        }

        fn list(&self, path: &str) -> Vec<String> {
            self.dirs
                .iter()
                .find(|(name, _)| *name == path)
                .map(|(_, names)| names.iter().map(|name| (*name).to_owned()).collect())
                .unwrap_or_default()
        }
    }

    const NVME_PART: &str =
        "/sys/devices/pci0000:00/0000:00:1d.0/0000:3d:00.0/nvme/nvme0/nvme0n1/nvme0n1p3";
    const NVME_DISK_FLAG: &str =
        "/sys/devices/pci0000:00/0000:00:1d.0/0000:3d:00.0/nvme/nvme0/nvme0n1/removable";
    const USB_PART: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host4/target4:0:0/4:0:0:0/block/sdb/sdb1";
    const USB_DISK_FLAG: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host4/target4:0:0/4:0:0:0/block/sdb/removable";
    const DM: &str = "/sys/devices/virtual/block/dm-0";

    fn class(tree: &Tree, fstype: &str, link: &str) -> DriveClass {
        drive_class_for(fstype, block_device(tree, link).as_ref())
    }

    /// One disk or partition: its link resolves to `path`, its disk's flag reads `flag`.
    fn disk(path: &'static str, flag_file: &'static str, flag: &'static str) -> Tree {
        Tree {
            links: vec![("/sys/dev/block/8:1", path)],
            files: vec![(flag_file, flag)],
            dirs: Vec::new(),
        }
    }

    #[test]
    fn an_internal_disk_is_internal_and_a_usb_one_is_an_external_disk() {
        let nvme = disk(NVME_PART, NVME_DISK_FLAG, "0\n");
        assert_eq!(
            class(&nvme, "ext4", "/sys/dev/block/8:1"),
            DriveClass::Internal
        );
        // A USB hard disk's flag is 0: the bus says it can be unplugged, and with no
        // `queue/rotational` its seek penalty is unknown.
        let usb = disk(USB_PART, USB_DISK_FLAG, "0\n");
        assert_eq!(
            class(&usb, "exfat", "/sys/dev/block/8:1"),
            DriveClass::ExternalDisk(SeekPenalty::Unknown)
        );
        // The flag alone is enough for removable media, whatever the disk says.
        let flagged = disk(NVME_PART, NVME_DISK_FLAG, "1\n");
        assert_eq!(
            class(&flagged, "ext4", "/sys/dev/block/8:1"),
            DriveClass::Removable
        );
        let mut stick = disk(USB_PART, USB_DISK_FLAG, "1\n");
        stick.files.push((USB_DISK_QUEUE, "0\n"));
        assert_eq!(
            class(&stick, "vfat", "/sys/dev/block/8:1"),
            DriveClass::Removable
        );
    }

    const USB_DISK_QUEUE: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host4/target4:0:0/4:0:0:0/block/sdb/queue/rotational";

    /// A USB partition whose disk's `queue/rotational` reads `rotational`.
    fn usb_disk(rotational: &'static str) -> Tree {
        let mut tree = disk(USB_PART, USB_DISK_FLAG, "0\n");
        tree.files.push((USB_DISK_QUEUE, rotational));
        tree
    }

    #[test]
    fn a_usb_disk_takes_its_seek_penalty_from_its_disks_queue() {
        assert_eq!(
            class(&usb_disk("0\n"), "exfat", "/sys/dev/block/8:1"),
            DriveClass::ExternalDisk(SeekPenalty::None)
        );
        // Many USB bridges report 1 for an SSD: it yields, the safe side.
        assert_eq!(
            class(&usb_disk("1\n"), "exfat", "/sys/dev/block/8:1"),
            DriveClass::ExternalDisk(SeekPenalty::Incurs)
        );
        for unread in ["", "2\n", "yes"] {
            assert_eq!(
                class(&usb_disk(unread), "exfat", "/sys/dev/block/8:1"),
                DriveClass::ExternalDisk(SeekPenalty::Unknown),
                "{unread:?}"
            );
        }
        // The whole disk mounted, no partition: its own queue answers.
        let whole = Tree {
            links: vec![(
                "/sys/dev/block/8:16",
                "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host4/target4:0:0/4:0:0:0/block/sdb",
            )],
            files: vec![(USB_DISK_FLAG, "0\n"), (USB_DISK_QUEUE, "0\n")],
            dirs: Vec::new(),
        };
        assert_eq!(
            class(&whole, "ext4", "/sys/dev/block/8:16"),
            DriveClass::ExternalDisk(SeekPenalty::None)
        );
        // A queue that reads 0 with no `removable` flag: whether the media is fixed is not
        // known.
        let unflagged = Tree {
            links: vec![("/sys/dev/block/8:1", USB_PART)],
            files: vec![(USB_DISK_QUEUE, "0\n")],
            dirs: Vec::new(),
        };
        assert_eq!(
            class(&unflagged, "exfat", "/sys/dev/block/8:1"),
            DriveClass::ExternalDisk(SeekPenalty::Unknown)
        );
    }

    #[test]
    fn rotational_files_are_read_as_flags() {
        assert_eq!(parse_rotational("0\n"), Some(false));
        assert_eq!(parse_rotational("1\n"), Some(true));
        assert_eq!(parse_rotational(""), None);
        assert_eq!(parse_rotational("01"), None);
    }

    #[test]
    fn sd_firewire_and_iscsi_disks_are_not_internal() {
        const FW_DISK: &str = "/sys/devices/pci0000:00/0000:00:1c.0/0000:03:00.0/fw1/fw1.0/host6/target6:0:0/6:0:0:0/block/sdc";
        for (path, expected) in [
            (
                "/sys/devices/platform/soc/mmc_host/mmc0/mmc0:0001/block/mmcblk0",
                DriveClass::Removable,
            ),
            (FW_DISK, DriveClass::ExternalDisk(SeekPenalty::Unknown)),
            (
                "/sys/devices/platform/host7/session1/target7:0:0/7:0:0:0/block/sdd",
                DriveClass::Network,
            ),
        ] {
            let tree = Tree {
                links: vec![("/sys/dev/block/8:1", path)],
                ..Tree::default()
            };
            assert_eq!(
                class(&tree, "ext4", "/sys/dev/block/8:1"),
                expected,
                "{path}"
            );
        }
        // An SD card says it does not seek, and is still a card.
        const SD: &str = "/sys/devices/platform/soc/mmc_host/mmc0/mmc0:0001/block/mmcblk0";
        let card = Tree {
            links: vec![("/sys/dev/block/179:0", SD)],
            files: vec![
                (
                    "/sys/devices/platform/soc/mmc_host/mmc0/mmc0:0001/block/mmcblk0/removable",
                    "0\n",
                ),
                (
                    "/sys/devices/platform/soc/mmc_host/mmc0/mmc0:0001/block/mmcblk0/queue/rotational",
                    "0\n",
                ),
            ],
            dirs: Vec::new(),
        };
        assert_eq!(
            class(&card, "exfat", "/sys/dev/block/179:0"),
            DriveClass::Removable
        );
        // A FireWire SSD.
        let fw_ssd = Tree {
            links: vec![("/sys/dev/block/8:32", FW_DISK)],
            files: vec![
                (
                    "/sys/devices/pci0000:00/0000:00:1c.0/0000:03:00.0/fw1/fw1.0/host6/target6:0:0/6:0:0:0/block/sdc/removable",
                    "0\n",
                ),
                (
                    "/sys/devices/pci0000:00/0000:00:1c.0/0000:03:00.0/fw1/fw1.0/host6/target6:0:0/6:0:0:0/block/sdc/queue/rotational",
                    "0\n",
                ),
            ],
            dirs: Vec::new(),
        };
        assert_eq!(
            class(&fw_ssd, "hfsplus", "/sys/dev/block/8:32"),
            DriveClass::ExternalDisk(SeekPenalty::None)
        );
    }

    #[test]
    fn network_filesystems_and_what_sysfs_cannot_name_are_not_internal() {
        let nvme = disk(NVME_PART, NVME_DISK_FLAG, "0\n");
        assert_eq!(
            class(&nvme, "nfs4", "/sys/dev/block/8:1"),
            DriveClass::Network
        );
        // btrfs's anonymous device number has no sysfs entry.
        assert_eq!(
            class(&nvme, "btrfs", "/sys/dev/block/0:45"),
            DriveClass::Unknown
        );
        // No `removable` flag anywhere.
        let unflagged = Tree {
            links: vec![("/sys/dev/block/8:1", NVME_PART)],
            ..Tree::default()
        };
        assert_eq!(
            class(&unflagged, "ext4", "/sys/dev/block/8:1"),
            DriveClass::Unknown
        );
    }

    /// LUKS or LVM on a disk: the virtual device's own flag is 0, its disks decide.
    fn stacked(slave_path: &'static str, slave_flag: &'static str) -> Tree {
        Tree {
            links: vec![
                ("/sys/dev/block/253:0", DM),
                ("/sys/devices/virtual/block/dm-0/slaves/under", slave_path),
            ],
            files: vec![
                ("/sys/devices/virtual/block/dm-0/removable", "0\n"),
                (slave_flag, "0\n"),
            ],
            dirs: vec![("/sys/devices/virtual/block/dm-0/slaves", &["under"])],
        }
    }

    #[test]
    fn a_virtual_device_is_what_its_disks_are() {
        let internal = stacked(NVME_PART, NVME_DISK_FLAG);
        assert_eq!(
            class(&internal, "ext4", "/sys/dev/block/253:0"),
            DriveClass::Internal
        );
        let usb = stacked(USB_PART, USB_DISK_FLAG);
        assert_eq!(
            class(&usb, "ext4", "/sys/dev/block/253:0"),
            DriveClass::ExternalDisk(SeekPenalty::Unknown)
        );
        // LUKS on a USB SSD: the disk's queue answers, not the dm device's own.
        let mut usb_ssd = stacked(USB_PART, USB_DISK_FLAG);
        usb_ssd.files.push((USB_DISK_QUEUE, "0\n"));
        usb_ssd
            .files
            .push(("/sys/devices/virtual/block/dm-0/queue/rotational", "1\n"));
        assert_eq!(
            class(&usb_ssd, "ext4", "/sys/dev/block/253:0"),
            DriveClass::ExternalDisk(SeekPenalty::None)
        );

        // One internal and one USB disk under it.
        let mut mixed = stacked(NVME_PART, NVME_DISK_FLAG);
        mixed
            .links
            .push(("/sys/devices/virtual/block/dm-0/slaves/usb", USB_PART));
        mixed.dirs = vec![("/sys/devices/virtual/block/dm-0/slaves", &["under", "usb"])];
        assert_eq!(
            class(&mixed, "ext4", "/sys/dev/block/253:0"),
            DriveClass::ExternalDisk(SeekPenalty::Unknown)
        );

        // A slave that cannot be read, and a virtual device with none (a loop or
        // network block device).
        let mut broken = stacked(NVME_PART, NVME_DISK_FLAG);
        broken.dirs = vec![("/sys/devices/virtual/block/dm-0/slaves", &["under", "gone"])];
        assert_eq!(
            class(&broken, "ext4", "/sys/dev/block/253:0"),
            DriveClass::Unknown
        );
        let mut bare = stacked(NVME_PART, NVME_DISK_FLAG);
        bare.dirs.clear();
        assert_eq!(
            class(&bare, "ext4", "/sys/dev/block/253:0"),
            DriveClass::Unknown
        );
    }

    /// md or LVM over two USB disks: no seek penalty only when both disks say so.
    #[test]
    fn a_virtual_device_over_two_usb_disks_is_as_slow_as_the_slower() {
        const SECOND: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb3/3-1/3-1:1.0/host5/target5:0:0/5:0:0:0/block/sdc/sdc1";
        const SECOND_FLAG: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb3/3-1/3-1:1.0/host5/target5:0:0/5:0:0:0/block/sdc/removable";
        const SECOND_QUEUE: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb3/3-1/3-1:1.0/host5/target5:0:0/5:0:0:0/block/sdc/queue/rotational";
        let pair = |second: &'static str| {
            let mut tree = stacked(USB_PART, USB_DISK_FLAG);
            tree.files.push((USB_DISK_QUEUE, "0\n"));
            tree.links
                .push(("/sys/devices/virtual/block/dm-0/slaves/second", SECOND));
            tree.files.push((SECOND_FLAG, "0\n"));
            tree.files.push((SECOND_QUEUE, second));
            tree.dirs = vec![(
                "/sys/devices/virtual/block/dm-0/slaves",
                &["under", "second"],
            )];
            tree
        };
        assert_eq!(
            class(&pair("0\n"), "ext4", "/sys/dev/block/253:0"),
            DriveClass::ExternalDisk(SeekPenalty::None)
        );
        assert_eq!(
            class(&pair("1\n"), "ext4", "/sys/dev/block/253:0"),
            DriveClass::ExternalDisk(SeekPenalty::Incurs)
        );
        assert_eq!(
            class(&pair(""), "ext4", "/sys/dev/block/253:0"),
            DriveClass::ExternalDisk(SeekPenalty::Unknown)
        );
        // An internal disk under it with the USB SSD: the external one decides.
        let mut with_nvme = stacked(NVME_PART, NVME_DISK_FLAG);
        with_nvme
            .links
            .push(("/sys/devices/virtual/block/dm-0/slaves/usb", USB_PART));
        with_nvme.files.push((USB_DISK_FLAG, "0\n"));
        with_nvme.files.push((USB_DISK_QUEUE, "0\n"));
        with_nvme.dirs = vec![("/sys/devices/virtual/block/dm-0/slaves", &["under", "usb"])];
        assert_eq!(
            class(&with_nvme, "ext4", "/sys/dev/block/253:0"),
            DriveClass::ExternalDisk(SeekPenalty::None)
        );
    }

    fn mount_entry(fstype: &str, source: &str, major: u32, minor: u32) -> MountEntry {
        MountEntry {
            mount_point: "/media/My Drive".to_owned(),
            root: "/".to_owned(),
            source: source.to_owned(),
            fstype: fstype.to_owned(),
            major,
            minor,
        }
    }
}

//! Windows volume identity (V2-D7).
//!
//! The primary identity is the volume GUID path from
//! `GetVolumeNameForVolumeMountPointW` (`win-guid:Volume{…}`), which survives
//! drive-letter changes and reconnects. A volume without a GUID path falls back
//! to its serial number (`win-serial:XXXXXXXX`), which survives drive-letter
//! changes but collides for cloned volumes.
//!
//! The path rules are pure and tested on every platform; only the functions in
//! `win32` call the operating system.

use std::path::Path;

use super::{DriveClass, SeekPenalty, VolumeError, VolumeId, VolumeKind};

pub(crate) const GUID_SCHEME: &str = "win-guid:";
pub(crate) const SERIAL_SCHEME: &str = "win-serial:";

/// Normalize a path for comparison and for `path_in_volume`.
///
/// Strips the `\\?\` prefix, rejects UNC and device paths, resolves `.` and
/// `..` lexically, unifies `/` to `\`, and keeps the case. The result always has
/// a root (`C:\` or `Volume{…}\`) and no trailing separator below the root.
pub(crate) fn prepare_path(path: &Path) -> Result<String, VolumeError> {
    let raw = path
        .to_str()
        .ok_or_else(|| VolumeError::InvalidPath(path.display().to_string()))?;
    if raw.starts_with(r"\\?\UNC\") || raw.starts_with("//?/UNC/") {
        return Err(VolumeError::Network(path.display().to_string()));
    }
    let text = strip_verbatim(raw);
    if text.starts_with(r"\\.\") || text.starts_with("//./") {
        return Err(VolumeError::InvalidPath(path.display().to_string()));
    }
    if text.starts_with(r"\\") || text.starts_with("//") {
        return Err(VolumeError::Network(path.display().to_string()));
    }
    let (root, rest) =
        split_root(text).ok_or_else(|| VolumeError::InvalidPath(path.display().to_string()))?;

    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split(is_separator) {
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

    let mut out = String::with_capacity(text.len() + 1);
    out.push_str(root);
    if parts.is_empty() {
        out.push('\\');
    } else {
        for part in parts {
            out.push('\\');
            out.push_str(part);
        }
    }
    Ok(out)
}

/// `C:` from `C:\Music`, or `Volume{…}` from a verbatim volume path.
fn split_root(text: &str) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        // `C:` is drive-relative (the current directory on C:), not the root.
        if bytes.len() == 2 || !is_separator(bytes[2] as char) {
            return None;
        }
        return Some((&text[..2], &text[2..]));
    }
    let after = text.strip_prefix("Volume{")?;
    let close = after.find('}')?;
    let end = "Volume{".len() + close + 1;
    let rest = &text[end..];
    if rest.is_empty() || rest.starts_with(is_separator) {
        Some((&text[..end], rest))
    } else {
        None
    }
}

fn strip_verbatim(text: &str) -> &str {
    text.strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix("//?/"))
        .unwrap_or(text)
}

/// True for a UNC share path: it has no local volume and must not be resolved
/// (that would touch the network).
pub(crate) fn is_unc(text: &str) -> bool {
    if text.starts_with(r"\\?\UNC\") || text.starts_with("//?/UNC/") {
        return true;
    }
    let text = strip_verbatim(text);
    // A verbatim volume GUID path is local even though it starts with `\\`.
    !text.starts_with("Volume{") && (text.starts_with(r"\\") || text.starts_with("//"))
}

fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// The `Volume{…}` part of a volume GUID path, upper-cased.
pub(crate) fn guid_id(volume_path: &str) -> Option<VolumeId> {
    let text = strip_verbatim(volume_path).trim_end_matches(is_separator);
    let guid = text.strip_prefix("Volume")?;
    if !guid.starts_with('{') || !guid.ends_with('}') {
        return None;
    }
    Some(VolumeId::from_stored(format!(
        "{GUID_SCHEME}Volume{}",
        guid.to_ascii_uppercase()
    )))
}

/// The fallback identity for a volume without a GUID path.
pub(crate) fn serial_id(serial: u32) -> VolumeId {
    VolumeId::from_stored(format!("{SERIAL_SCHEME}{serial:08X}"))
}

pub(crate) fn serial_from_id(id: &VolumeId) -> Option<u32> {
    u32::from_str_radix(id.as_str().strip_prefix(SERIAL_SCHEME)?, 16).ok()
}

/// `GetDriveTypeW` return values used here (`winbase.h`).
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;

/// The storage bus, as far as a library root and the analysis care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BusType {
    Usb,
    Sd,
    Mmc,
    FireWire,
    Ata,
    Sata,
    Scsi,
    Sas,
    Raid,
    Nvme,
    Iscsi,
    /// Everything else: virtual and file-backed disks, Storage Spaces, Fibre Channel,
    /// a bus this build does not know.
    Other,
}

/// `STORAGE_BUS_TYPE` (`winioctl.h`) → [`BusType`].
pub(crate) fn bus_from_raw(raw: i32) -> BusType {
    match raw {
        0x01 => BusType::Scsi,
        // ATAPI and ATA.
        0x02 | 0x03 => BusType::Ata,
        0x04 => BusType::FireWire,
        0x07 => BusType::Usb,
        0x08 => BusType::Raid,
        0x09 => BusType::Iscsi,
        0x0a => BusType::Sas,
        0x0b => BusType::Sata,
        0x0c => BusType::Sd,
        0x0d => BusType::Mmc,
        0x11 => BusType::Nvme,
        _ => BusType::Other,
    }
}

/// Drive type and the storage query's answer → the strict class: `Internal` only for a
/// fixed disk on a bus that is built into the computer. `storage` is `None` when the query
/// failed. A Thunderbolt or eSATA disk reports an internal bus and reads as internal.
/// `seek_penalty` asks the disk, and is called only for a fixed disk on USB or FireWire.
pub(crate) fn drive_class_of(
    drive_type: u32,
    storage: Option<(BusType, bool)>,
    seek_penalty: impl FnOnce() -> SeekPenalty,
) -> DriveClass {
    match drive_type {
        DRIVE_REMOTE => return DriveClass::Network,
        DRIVE_REMOVABLE | DRIVE_CDROM => return DriveClass::Removable,
        _ => {}
    }
    let Some((bus, removable_media)) = storage else {
        return DriveClass::Unknown;
    };
    if removable_media {
        return DriveClass::Removable;
    }
    match bus {
        BusType::Usb | BusType::FireWire if drive_type == DRIVE_FIXED => {
            DriveClass::ExternalDisk(seek_penalty())
        }
        // A card, or a USB or FireWire device of an odd drive type (a RAM disk, none).
        BusType::Usb | BusType::Sd | BusType::Mmc | BusType::FireWire => DriveClass::Removable,
        BusType::Iscsi => DriveClass::Network,
        BusType::Ata
        | BusType::Sata
        | BusType::Scsi
        | BusType::Sas
        | BusType::Raid
        | BusType::Nvme
            if drive_type == DRIVE_FIXED =>
        {
            DriveClass::Internal
        }
        _ => DriveClass::Unknown,
    }
}

/// `STORAGE_PROPERTY_ID` of the seek-penalty query (`winioctl.h`). Only the Windows build
/// asks; the other builds compile this module for its tests.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) const SEEK_PENALTY_PROPERTY: i32 = 7;

/// `sizeof(DEVICE_SEEK_PENALTY_DESCRIPTOR)`: `Version` and `Size` (both `DWORD`, both this
/// size), `IncursSeekPenalty` (`BOOLEAN`) at offset 8, padded to 12.
pub(crate) const SEEK_PENALTY_DESCRIPTOR_LEN: usize = 12;

/// The bytes a seek-penalty query returned → its answer. Anything short, of another
/// version or size, or with a `BOOLEAN` that is neither 0 nor 1 is `Unknown`: a USB bridge
/// that passes on no answer must not be taken for an SSD.
pub(crate) fn seek_penalty_from(returned: &[u8]) -> SeekPenalty {
    let Some(descriptor) = returned.get(..SEEK_PENALTY_DESCRIPTOR_LEN) else {
        return SeekPenalty::Unknown;
    };
    let word = |at: usize| {
        u32::from_le_bytes([
            descriptor[at],
            descriptor[at + 1],
            descriptor[at + 2],
            descriptor[at + 3],
        ])
    };
    let expected = SEEK_PENALTY_DESCRIPTOR_LEN as u32;
    if word(0) != expected || word(4) != expected {
        return SeekPenalty::Unknown;
    }
    match descriptor[8] {
        0 => SeekPenalty::None,
        1 => SeekPenalty::Incurs,
        _ => SeekPenalty::Unknown,
    }
}

/// The plain `GetDriveTypeW` answer, for when the storage query fails.
pub(crate) fn drive_kind(drive_type: u32) -> VolumeKind {
    match drive_type {
        DRIVE_REMOVABLE | DRIVE_CDROM => VolumeKind::Removable,
        DRIVE_FIXED => VolumeKind::Internal,
        DRIVE_REMOTE => VolumeKind::Network,
        // DRIVE_UNKNOWN, DRIVE_NO_ROOT_DIR, DRIVE_RAMDISK.
        _ => VolumeKind::Unknown,
    }
}

/// Drive type, bus type and the device's removable-media flag → kind.
///
/// The bus wins over `DRIVE_FIXED` because Windows reports most USB hard drives
/// and SSDs as fixed disks; the drive type stays the answer when the storage
/// query failed (`bus` is `None`).
pub(crate) fn classify(drive_type: u32, bus: Option<BusType>, removable_media: bool) -> VolumeKind {
    if drive_type == DRIVE_REMOTE {
        return VolumeKind::Network;
    }
    let removable_bus = matches!(
        bus,
        Some(BusType::Usb | BusType::Sd | BusType::Mmc | BusType::FireWire)
    );
    if matches!(drive_type, DRIVE_REMOVABLE | DRIVE_CDROM) || removable_bus || removable_media {
        return VolumeKind::Removable;
    }
    drive_kind(drive_type)
}

pub(crate) fn is_drive_root(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && is_separator(bytes[2] as char)
}

/// Prefer a drive letter over a folder mount when a volume has both.
pub(crate) fn pick_mount(mounts: &[String]) -> Option<&String> {
    mounts
        .iter()
        .find(|mount| is_drive_root(mount))
        .or_else(|| mounts.first())
}

/// The device path a storage query opens: `\\.\C:` for a drive root, or the
/// volume GUID path without its trailing separator. Folder mount points are not
/// device paths; callers pass a drive root or the volume's GUID path.
pub(crate) fn device_path(volume: &str) -> String {
    let trimmed = volume.trim_end_matches(is_separator);
    if is_drive_root(volume) {
        format!(r"\\.\{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

/// Strip the verbatim prefix, unify separators, and leave exactly one trailing
/// separator. `None` for a network path, which has no volume identity.
pub(crate) fn normalize_mount(mount: &str) -> Result<String, VolumeError> {
    let text = strip_verbatim(mount);
    if text.starts_with(r"\\") || text.starts_with("//") {
        return Err(VolumeError::Network(mount.to_owned()));
    }
    let unified = text.replace('/', "\\");
    let trimmed = unified.trim_end_matches('\\');
    if trimmed.is_empty() {
        return Err(VolumeError::Os(format!(
            "volume path '{mount}' has no name"
        )));
    }
    Ok(format!("{trimmed}\\"))
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};

    use windows::core::{HRESULT, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_NO_MORE_FILES, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDriveTypeW,
        GetLogicalDrives, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
        GetVolumePathNameW, GetVolumePathNamesForVolumeNameW, FILE_ATTRIBUTE_NORMAL,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY,
        STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    use super::*;
    use crate::volume::{relative_to_mount, Separators, VolumeInfo, VolumeLocation};

    pub(crate) fn volumes() -> Result<Vec<VolumeInfo>, VolumeError> {
        let mut out: Vec<VolumeInfo> = enumerate_volumes()?
            .into_iter()
            .map(|entry| entry.info)
            .collect();
        out.extend(network_drives());
        Ok(out)
    }

    pub(crate) fn locate(path: &Path) -> Result<VolumeLocation, VolumeError> {
        let input = path
            .to_str()
            .ok_or_else(|| VolumeError::InvalidPath(path.display().to_string()))?;
        // A junction, symlink or subst drive points at a folder on another
        // volume; the root belongs to that volume, not to the link's. A UNC
        // path is refused without touching the network.
        let resolved = if is_unc(input) {
            path.to_path_buf()
        } else {
            std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        };
        let prepared = prepare_path(&resolved).map_err(|error| named_path(error, path))?;
        let text = resolved
            .to_str()
            .ok_or_else(|| VolumeError::InvalidPath(path.display().to_string()))?;
        let raw_mount = volume_path_name(text)?;
        let guid = volume_guid(&raw_mount);
        let kind = volume_kind(guid.as_deref().unwrap_or(&raw_mount));
        if kind == VolumeKind::Network {
            return Err(VolumeError::Network(path.display().to_string()));
        }
        let mount = normalize_mount(&raw_mount)?;
        // The volume GUID path answers for a folder mount point too.
        let info_path = guid.as_deref().unwrap_or(&raw_mount);
        let (label, serial) = volume_information(info_path)
            .map_or((None, None), |(label, serial)| (label, Some(serial)));
        let id = guid
            .as_deref()
            .and_then(guid_id)
            .or_else(|| serial.map(serial_id))
            .ok_or_else(|| VolumeError::NoVolume(path.display().to_string()))?;
        let path_in_volume = relative_to_mount(&prepared, &mount, Separators::Windows)
            .ok_or_else(|| VolumeError::NoVolume(path.display().to_string()))?;
        Ok(VolumeLocation {
            volume: VolumeInfo {
                id: Some(id),
                mount_point: PathBuf::from(mount),
                label,
                kind,
            },
            path_in_volume,
        })
    }

    pub(crate) fn find(id: &VolumeId) -> Result<Option<VolumeInfo>, VolumeError> {
        if let Some(guid) = id.as_str().strip_prefix(GUID_SCHEME) {
            let raw = format!(r"\\?\{guid}\");
            let Ok(mounts) = mount_points(&raw) else {
                return Ok(None);
            };
            let Some(chosen) = pick_mount(&mounts) else {
                return Ok(None);
            };
            let Ok(mount_point) = normalize_mount(chosen) else {
                return Ok(None);
            };
            let label = volume_information(&raw).and_then(|(label, _)| label);
            return Ok(Some(VolumeInfo {
                id: Some(id.clone()),
                mount_point: PathBuf::from(mount_point),
                label,
                kind: volume_kind(&raw),
            }));
        }
        if let Some(wanted) = serial_from_id(id) {
            for entry in enumerate_volumes()? {
                let serial = volume_information(&entry.raw).map(|(_, serial)| serial);
                if serial == Some(wanted) {
                    return Ok(Some(entry.info));
                }
            }
        }
        Ok(None)
    }

    struct VolumeEntry {
        raw: String,
        info: VolumeInfo,
    }

    /// Re-point a path error at the user's input instead of the canonical target.
    fn named_path(error: VolumeError, path: &Path) -> VolumeError {
        match error {
            VolumeError::InvalidPath(_) => VolumeError::InvalidPath(path.display().to_string()),
            VolumeError::Network(_) => VolumeError::Network(path.display().to_string()),
            other => other,
        }
    }

    /// Drive type plus the storage stack's bus type and removable-media flag.
    fn volume_kind(volume: &str) -> VolumeKind {
        let drive = drive_type(volume);
        if drive_kind(drive) == VolumeKind::Network {
            return VolumeKind::Network;
        }
        let (bus, removable_media) = open_device(volume)
            .and_then(|device| storage_properties(&device))
            .map_or((None, false), |(bus, media)| (Some(bus), media));
        classify(drive, bus, removable_media)
    }

    /// The volume's device, opened with no access rights: the storage queries need none,
    /// so no elevation either. `None` when it cannot be opened (an empty optical drive).
    fn open_device(volume: &str) -> Option<FileHandle> {
        let device = device_path(volume);
        let wide = wide(&device);
        // SAFETY: `wide` is NUL-terminated; the handle is closed by `FileHandle`.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .ok()?;
        Some(FileHandle(handle))
    }

    /// One `IOCTL_STORAGE_QUERY_PROPERTY` standard query into `out`; the number of bytes
    /// written, or `None` when the call failed.
    fn query_property(
        device: &FileHandle,
        property: STORAGE_PROPERTY_ID,
        out: *mut c_void,
        length: u32,
    ) -> Option<usize> {
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: property,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut returned = 0u32;
        // SAFETY: `query` is a valid STORAGE_PROPERTY_QUERY, the caller's `out` is writable
        // for `length` bytes, and `returned` receives the number of bytes written.
        unsafe {
            DeviceIoControl(
                device.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(&query as *const STORAGE_PROPERTY_QUERY as *const c_void),
                std::mem::size_of_val(&query) as u32,
                Some(out),
                length,
                Some(&mut returned),
                None,
            )
        }
        .ok()?;
        Some((returned as usize).min(length as usize))
    }

    /// The bus type and removable-media flag from the storage stack.
    fn storage_properties(device: &FileHandle) -> Option<(BusType, bool)> {
        let mut buffer = [0u64; 128];
        let length = std::mem::size_of_val(&buffer) as u32;
        let returned = query_property(
            device,
            StorageDeviceProperty,
            buffer.as_mut_ptr() as *mut c_void,
            length,
        )?;
        if returned < std::mem::size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
            return None;
        }
        // SAFETY: the call succeeded and wrote at least one whole
        // STORAGE_DEVICE_DESCRIPTOR at the start of `buffer`, which is aligned
        // and long enough for it.
        let descriptor = unsafe { &*(buffer.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR) };
        Some((
            bus_from_raw(descriptor.BusType.0),
            descriptor.RemovableMedia,
        ))
    }

    /// What the disk says about its seek penalty, parsed from the bytes it returned (a
    /// failed call is `Unknown`, like a malformed answer).
    fn seek_penalty(device: &FileHandle) -> SeekPenalty {
        let mut buffer = [0u8; 2 * SEEK_PENALTY_DESCRIPTOR_LEN];
        let length = buffer.len() as u32;
        match query_property(
            device,
            STORAGE_PROPERTY_ID(SEEK_PENALTY_PROPERTY),
            buffer.as_mut_ptr() as *mut c_void,
            length,
        ) {
            Some(returned) => seek_penalty_from(&buffer[..returned]),
            None => SeekPenalty::Unknown,
        }
    }

    /// The storage queries of the volume `id` names, for the strict class.
    pub(crate) fn drive_class(id: &VolumeId) -> DriveClass {
        let Some(volume) = volume_path_of(id) else {
            return DriveClass::Unknown;
        };
        let drive = drive_type(&volume);
        if drive == DRIVE_REMOTE {
            return DriveClass::Network;
        }
        let device = open_device(&volume);
        let storage = device.as_ref().and_then(storage_properties);
        drive_class_of(drive, storage, || {
            device.as_ref().map_or(SeekPenalty::Unknown, seek_penalty)
        })
    }

    /// The volume GUID path of a mounted volume.
    fn volume_path_of(id: &VolumeId) -> Option<String> {
        if let Some(guid) = id.as_str().strip_prefix(GUID_SCHEME) {
            let raw = format!(r"\\?\{guid}\");
            let mounted = mount_points(&raw).is_ok_and(|mounts| !mounts.is_empty());
            return mounted.then_some(raw);
        }
        let wanted = serial_from_id(id)?;
        enumerate_volumes()
            .ok()?
            .into_iter()
            .find(|entry| volume_information(&entry.raw).map(|(_, serial)| serial) == Some(wanted))
            .map(|entry| entry.raw)
    }

    fn enumerate_volumes() -> Result<Vec<VolumeEntry>, VolumeError> {
        let mut buffer = vec![0u16; 1024];
        // SAFETY: `buffer` is a writable slice of `buffer.len()` UTF-16 units and
        // the API writes at most that many; the handle is closed by `VolumeHandle`.
        let handle = unsafe { FindFirstVolumeW(&mut buffer) }
            .map_err(|error| VolumeError::Os(format!("FindFirstVolumeW: {error}")))?;
        let handle = VolumeHandle(handle);
        let mut out = Vec::new();
        loop {
            if let Some(raw) = wide_string(&buffer) {
                if let Some(info) = volume_info(&raw) {
                    out.push(VolumeEntry { raw, info });
                }
            }
            // SAFETY: `handle` is open for the whole loop and closed once by the guard.
            match unsafe { FindNextVolumeW(handle.0, &mut buffer) } {
                Ok(()) => {}
                Err(error) if is_error(&error, ERROR_NO_MORE_FILES) => break,
                Err(error) => return Err(VolumeError::Os(format!("FindNextVolumeW: {error}"))),
            }
        }
        Ok(out)
    }

    /// One volume, or `None` when it has no mount point (recovery partitions)
    /// and a library root could never resolve to it.
    fn volume_info(volume_path: &str) -> Option<VolumeInfo> {
        let mounts = mount_points(volume_path).ok()?;
        let chosen = pick_mount(&mounts)?;
        let mount_point = PathBuf::from(normalize_mount(chosen).ok()?);
        let (label, serial) = volume_information(volume_path)
            .map_or((None, None), |(label, serial)| (label, Some(serial)));
        let id = guid_id(volume_path).or_else(|| serial.map(serial_id))?;
        Some(VolumeInfo {
            id: Some(id),
            mount_point,
            label,
            kind: volume_kind(volume_path),
        })
    }

    fn network_drives() -> Vec<VolumeInfo> {
        // SAFETY: GetLogicalDrives takes no arguments and only returns a bitmask.
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for index in 0..26u32 {
            if mask & (1 << index) == 0 {
                continue;
            }
            let letter = (b'A' + index as u8) as char;
            let root = format!("{letter}:\\");
            if drive_kind(drive_type(&root)) != VolumeKind::Network {
                continue;
            }
            let label = volume_information(&root).and_then(|(label, _)| label);
            out.push(VolumeInfo {
                id: None,
                mount_point: PathBuf::from(&root),
                label,
                kind: VolumeKind::Network,
            });
        }
        out
    }

    fn volume_path_name(path: &str) -> Result<String, VolumeError> {
        let wide = wide(path);
        let mut buffer = vec![0u16; 512];
        loop {
            // SAFETY: `wide` is NUL-terminated and `buffer` is writable for its
            // whole length.
            match unsafe { GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut buffer) } {
                Ok(()) => {
                    return wide_string(&buffer).ok_or_else(|| {
                        VolumeError::Os(format!("GetVolumePathNameW({path}) returned no path"))
                    })
                }
                Err(error) if is_error(&error, ERROR_MORE_DATA) && buffer.len() < 0x8000 => {
                    let len = buffer.len() * 2;
                    buffer.resize(len, 0);
                }
                Err(error) => {
                    return Err(VolumeError::Os(format!(
                        "GetVolumePathNameW({path}): {error}"
                    )))
                }
            }
        }
    }

    fn volume_guid(mount: &str) -> Option<String> {
        let wide = wide(mount);
        let mut buffer = vec![0u16; 1024];
        // SAFETY: `wide` is NUL-terminated and `buffer` is writable for its
        // whole length; a mount point needs one trailing backslash.
        unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(wide.as_ptr()), &mut buffer) }.ok()?;
        wide_string(&buffer)
    }

    fn volume_information(path: &str) -> Option<(Option<String>, u32)> {
        let wide = wide(path);
        let mut name = vec![0u16; 1024];
        let mut serial = 0u32;
        // SAFETY: `wide` is NUL-terminated; the buffers are writable for their
        // whole length and the root path ends with a backslash.
        unsafe {
            GetVolumeInformationW(
                PCWSTR(wide.as_ptr()),
                Some(&mut name),
                Some(&mut serial as *mut u32),
                None,
                None,
                None,
            )
        }
        .ok()?;
        let label = wide_string(&name).filter(|label| !label.is_empty());
        Some((label, serial))
    }

    fn mount_points(volume_path: &str) -> Result<Vec<String>, VolumeError> {
        let wide = wide(volume_path);
        let mut buffer = vec![0u16; 4096];
        loop {
            let mut needed = 0u32;
            // SAFETY: `wide` is NUL-terminated and `buffer` is writable for its
            // whole length; `needed` receives the required length.
            match unsafe {
                GetVolumePathNamesForVolumeNameW(
                    PCWSTR(wide.as_ptr()),
                    Some(&mut buffer),
                    &mut needed,
                )
            } {
                Ok(()) => return Ok(multi_string(&buffer)),
                Err(error) if is_error(&error, ERROR_MORE_DATA) => {
                    let needed = needed as usize;
                    if needed <= buffer.len() || needed > 0x8000 {
                        return Err(VolumeError::Os(format!(
                            "GetVolumePathNamesForVolumeNameW({volume_path}): \
                             buffer size {needed}"
                        )));
                    }
                    buffer.resize(needed, 0);
                }
                Err(error) => {
                    return Err(VolumeError::Os(format!(
                        "GetVolumePathNamesForVolumeNameW({volume_path}): {error}"
                    )))
                }
            }
        }
    }

    fn drive_type(path: &str) -> u32 {
        let wide = wide(path);
        // SAFETY: `wide` is NUL-terminated and the call only reads it.
        unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) }
    }

    fn is_error(
        error: &windows::core::Error,
        code: windows::Win32::Foundation::WIN32_ERROR,
    ) -> bool {
        error.code() == HRESULT::from_win32(code.0)
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn wide_string(buffer: &[u16]) -> Option<String> {
        let end = buffer
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(buffer.len());
        if end == 0 {
            return None;
        }
        String::from_utf16(&buffer[..end]).ok()
    }

    fn multi_string(buffer: &[u16]) -> Vec<String> {
        let mut out = Vec::new();
        for chunk in buffer.split(|&unit| unit == 0) {
            if chunk.is_empty() {
                break;
            }
            if let Ok(text) = String::from_utf16(chunk) {
                out.push(text);
            }
        }
        out
    }

    struct VolumeHandle(HANDLE);

    impl Drop for VolumeHandle {
        fn drop(&mut self) {
            // SAFETY: the handle is the one `FindFirstVolumeW` returned and is
            // closed exactly once, here.
            let _ = unsafe { FindVolumeClose(self.0) };
        }
    }

    struct FileHandle(HANDLE);

    impl Drop for FileHandle {
        fn drop(&mut self) {
            // SAFETY: the handle is the one `CreateFileW` returned and is
            // closed exactly once, here.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) use win32::{drive_class, find, locate, volumes};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_drive_paths_are_stripped() {
        assert_eq!(
            prepare_path(Path::new(r"\\?\C:\Music\Rock")).unwrap(),
            r"C:\Music\Rock"
        );
        assert_eq!(
            prepare_path(Path::new("//?/C:/Music/Rock")).unwrap(),
            r"C:\Music\Rock"
        );
    }

    #[test]
    fn separators_and_dot_segments_are_normalised() {
        assert_eq!(
            prepare_path(Path::new("C:/Music//Rock/")).unwrap(),
            r"C:\Music\Rock"
        );
        assert_eq!(
            prepare_path(Path::new(r"C:\Music\.\Rock")).unwrap(),
            r"C:\Music\Rock"
        );
        assert_eq!(
            prepare_path(Path::new(r"C:\Music\..\Jazz")).unwrap(),
            r"C:\Jazz"
        );
        assert_eq!(prepare_path(Path::new(r"C:\")).unwrap(), r"C:\");
    }

    #[test]
    fn climbing_above_the_drive_is_rejected() {
        assert!(matches!(
            prepare_path(Path::new(r"C:\..\Music")),
            Err(VolumeError::InvalidPath(_))
        ));
    }

    #[test]
    fn relative_and_drive_relative_paths_are_rejected() {
        for path in [r"Music\Rock", "Music/Rock", "C:Music", "C:", ".", ""] {
            assert!(
                matches!(
                    prepare_path(Path::new(path)),
                    Err(VolumeError::InvalidPath(_))
                ),
                "for {path:?}"
            );
        }
    }

    #[test]
    fn unc_and_device_paths_are_classified() {
        for path in [
            r"\\server\share\Music",
            r"\\?\UNC\server\share\Music",
            "//server/share/Music",
        ] {
            assert!(
                matches!(prepare_path(Path::new(path)), Err(VolumeError::Network(_))),
                "for {path:?}"
            );
        }
        assert!(matches!(
            prepare_path(Path::new(r"\\.\C:\Music")),
            Err(VolumeError::InvalidPath(_))
        ));
    }

    #[test]
    fn unc_paths_are_recognised_without_a_prefix() {
        for path in [
            r"\\server\share\Music",
            r"\\?\UNC\server\share\Music",
            "//server/share/Music",
            "//?/UNC/server/share/Music",
        ] {
            assert!(is_unc(path), "for {path:?}");
        }
        for path in [
            r"\\?\C:\Music",
            r"\\?\Volume{00000000-0000-0000-0000-000000000001}\Music",
            r"C:\Music",
            r"Music\Rock",
        ] {
            assert!(!is_unc(path), "for {path:?}");
        }
    }

    #[test]
    fn volume_guid_ids_are_upper_case_without_the_prefix() {
        let id = guid_id(r"\\?\Volume{8f8fad5b-d9cb-469f-a165-70867728950e}\").unwrap();
        assert_eq!(
            id.as_str(),
            "win-guid:Volume{8F8FAD5B-D9CB-469F-A165-70867728950E}"
        );
        assert!(guid_id(r"C:\").is_none());
    }

    #[test]
    fn serial_ids_round_trip() {
        let id = serial_id(0x1a2b_3c4d);
        assert_eq!(id.as_str(), "win-serial:1A2B3C4D");
        assert_eq!(serial_from_id(&id), Some(0x1a2b_3c4d));
        assert_eq!(
            serial_from_id(&VolumeId::from_stored("win-guid:Volume{X}")),
            None
        );
    }

    #[test]
    fn drive_types_map_to_kinds() {
        assert_eq!(drive_kind(2), VolumeKind::Removable);
        assert_eq!(drive_kind(3), VolumeKind::Internal);
        assert_eq!(drive_kind(4), VolumeKind::Network);
        assert_eq!(drive_kind(5), VolumeKind::Removable);
        assert_eq!(drive_kind(0), VolumeKind::Unknown);
    }

    #[test]
    fn a_removable_bus_makes_a_fixed_disk_removable() {
        assert_eq!(
            classify(3, Some(BusType::Usb), false),
            VolumeKind::Removable
        );
        assert_eq!(classify(3, Some(BusType::Sd), false), VolumeKind::Removable);
        assert_eq!(
            classify(3, Some(BusType::Mmc), false),
            VolumeKind::Removable
        );
        assert_eq!(
            classify(3, Some(BusType::FireWire), false),
            VolumeKind::Removable
        );
        assert_eq!(
            classify(3, Some(BusType::Other), true),
            VolumeKind::Removable
        );
        assert_eq!(
            classify(3, Some(BusType::Other), false),
            VolumeKind::Internal
        );
        // A failed storage query keeps the drive type's answer.
        assert_eq!(classify(3, None, false), VolumeKind::Internal);
        assert_eq!(classify(2, None, false), VolumeKind::Removable);
        assert_eq!(classify(5, None, false), VolumeKind::Removable);
        assert_eq!(classify(4, Some(BusType::Usb), false), VolumeKind::Network);
        assert_eq!(
            classify(0, Some(BusType::Other), false),
            VolumeKind::Unknown
        );
    }

    /// The `BusType` field of a `STORAGE_DEVICE_DESCRIPTOR` as `winioctl.h` numbers it.
    #[test]
    fn storage_bus_numbers_are_named() {
        for (raw, bus) in [
            (0x00, BusType::Other),
            (0x01, BusType::Scsi),
            (0x02, BusType::Ata),
            (0x03, BusType::Ata),
            (0x04, BusType::FireWire),
            (0x06, BusType::Other),
            (0x07, BusType::Usb),
            (0x08, BusType::Raid),
            (0x09, BusType::Iscsi),
            (0x0a, BusType::Sas),
            (0x0b, BusType::Sata),
            (0x0c, BusType::Sd),
            (0x0d, BusType::Mmc),
            (0x0e, BusType::Other),
            (0x0f, BusType::Other),
            (0x10, BusType::Other),
            (0x11, BusType::Nvme),
            (0x7f, BusType::Other),
            (-1, BusType::Other),
        ] {
            assert_eq!(bus_from_raw(raw), bus, "bus {raw:#x}");
        }
    }

    /// The numbers above are the ones the `windows` crate's headers give.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_bus_numbers_match_the_system_headers() {
        use ::windows::Win32::Storage::FileSystem as fs;
        for (constant, bus) in [
            (fs::BusTypeScsi, BusType::Scsi),
            (fs::BusTypeAtapi, BusType::Ata),
            (fs::BusTypeAta, BusType::Ata),
            (fs::BusType1394, BusType::FireWire),
            (fs::BusTypeUsb, BusType::Usb),
            (fs::BusTypeRAID, BusType::Raid),
            (fs::BusTypeiScsi, BusType::Iscsi),
            (fs::BusTypeSas, BusType::Sas),
            (fs::BusTypeSata, BusType::Sata),
            (fs::BusTypeSd, BusType::Sd),
            (fs::BusTypeMmc, BusType::Mmc),
            (fs::BusTypeNvme, BusType::Nvme),
            (fs::BusTypeVirtual, BusType::Other),
            (fs::BusTypeSpaces, BusType::Other),
        ] {
            assert_eq!(bus_from_raw(constant.0), bus, "{constant:?}");
        }
    }

    /// `drive_class_of` with a seek-penalty question that must not be asked.
    fn class_unasked(drive_type: u32, storage: Option<(BusType, bool)>) -> DriveClass {
        drive_class_of(drive_type, storage, || {
            panic!("the seek penalty was asked for {drive_type} {storage:?}")
        })
    }

    #[test]
    fn only_a_fixed_disk_on_a_built_in_bus_is_internal() {
        let fixed = |bus, removable| class_unasked(3, Some((bus, removable)));
        for bus in [
            BusType::Ata,
            BusType::Sata,
            BusType::Scsi,
            BusType::Sas,
            BusType::Raid,
            BusType::Nvme,
        ] {
            assert_eq!(fixed(bus, false), DriveClass::Internal, "{bus:?}");
            assert_eq!(fixed(bus, true), DriveClass::Removable, "{bus:?} removable");
        }
        // Cards are removable whatever they say about seeking.
        for bus in [BusType::Sd, BusType::Mmc] {
            assert_eq!(fixed(bus, false), DriveClass::Removable, "{bus:?}");
        }
        // A USB card reader or stick that reports removable media.
        assert_eq!(fixed(BusType::Usb, true), DriveClass::Removable);
        assert_eq!(fixed(BusType::FireWire, true), DriveClass::Removable);
        assert_eq!(fixed(BusType::Iscsi, false), DriveClass::Network);
        assert_eq!(fixed(BusType::Other, false), DriveClass::Unknown);
        // A failed storage query is not taken for an internal disk (the badge's
        // `classify` takes it for one).
        assert_eq!(class_unasked(3, None), DriveClass::Unknown);
        assert_eq!(class_unasked(4, None), DriveClass::Network);
        assert_eq!(class_unasked(2, None), DriveClass::Removable);
        assert_eq!(
            class_unasked(5, Some((BusType::Sata, false))),
            DriveClass::Removable
        );
        assert_eq!(
            class_unasked(2, Some((BusType::Usb, false))),
            DriveClass::Removable
        );
        // RAM disks and drives of unknown type.
        assert_eq!(
            class_unasked(6, Some((BusType::Sata, false))),
            DriveClass::Unknown
        );
        assert_eq!(
            class_unasked(6, Some((BusType::Usb, false))),
            DriveClass::Removable
        );
        assert_eq!(class_unasked(0, None), DriveClass::Unknown);
    }

    /// Windows calls most USB and FireWire hard disks and SSDs fixed: their class carries
    /// what the disk says about seeking.
    #[test]
    fn a_fixed_usb_or_firewire_disk_carries_its_seek_penalty() {
        for bus in [BusType::Usb, BusType::FireWire] {
            for penalty in [SeekPenalty::None, SeekPenalty::Incurs, SeekPenalty::Unknown] {
                assert_eq!(
                    drive_class_of(3, Some((bus, false)), || penalty),
                    DriveClass::ExternalDisk(penalty),
                    "{bus:?} {penalty:?}"
                );
            }
        }
    }

    /// A descriptor as the storage stack writes it: `Version`, `Size`, `IncursSeekPenalty`,
    /// three padding bytes.
    fn descriptor(version: u32, size: u32, incurs: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&version.to_le_bytes());
        bytes.extend_from_slice(&size.to_le_bytes());
        bytes.extend_from_slice(&[incurs, 0, 0, 0]);
        bytes
    }

    #[test]
    fn the_seek_penalty_descriptor_is_read_from_its_bytes() {
        assert_eq!(seek_penalty_from(&descriptor(12, 12, 0)), SeekPenalty::None);
        assert_eq!(
            seek_penalty_from(&descriptor(12, 12, 1)),
            SeekPenalty::Incurs
        );
        // Trailing bytes beyond the descriptor are ignored.
        let mut longer = descriptor(12, 12, 0);
        longer.extend_from_slice(&[0xff; 4]);
        assert_eq!(seek_penalty_from(&longer), SeekPenalty::None);
    }

    #[test]
    fn a_short_or_mismatched_seek_penalty_descriptor_is_unknown() {
        let whole = descriptor(12, 12, 0);
        for cut in [0, 4, 8, 9, 11] {
            assert_eq!(
                seek_penalty_from(&whole[..cut]),
                SeekPenalty::Unknown,
                "{cut} bytes"
            );
        }
        for (version, size) in [(0, 12), (8, 12), (16, 12), (12, 0), (12, 8), (12, 16)] {
            assert_eq!(
                seek_penalty_from(&descriptor(version, size, 0)),
                SeekPenalty::Unknown,
                "version {version} size {size}"
            );
        }
        // A BOOLEAN that is neither FALSE nor TRUE.
        assert_eq!(
            seek_penalty_from(&descriptor(12, 12, 2)),
            SeekPenalty::Unknown
        );
        assert_eq!(
            seek_penalty_from(&descriptor(12, 12, 0xff)),
            SeekPenalty::Unknown
        );
    }

    /// The property id and the descriptor layout above are the ones the `windows` crate's
    /// headers give.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_seek_penalty_query_matches_the_system_headers() {
        use ::windows::Win32::System::Ioctl::{
            StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR,
        };
        assert_eq!(StorageDeviceSeekPenaltyProperty.0, SEEK_PENALTY_PROPERTY);
        assert_eq!(
            std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(),
            SEEK_PENALTY_DESCRIPTOR_LEN
        );
        assert_eq!(
            std::mem::offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, Version),
            0
        );
        assert_eq!(
            std::mem::offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, Size),
            4
        );
        assert_eq!(
            std::mem::offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty),
            8
        );
        assert_eq!(
            std::mem::size_of_val(&DEVICE_SEEK_PENALTY_DESCRIPTOR::default().IncursSeekPenalty),
            1
        );
    }

    #[test]
    fn device_paths_are_opened_without_a_trailing_separator() {
        assert_eq!(device_path(r"C:\"), r"\\.\C:");
        assert_eq!(
            device_path(r"\\?\Volume{00000000-0000-0000-0000-000000000001}\"),
            r"\\?\Volume{00000000-0000-0000-0000-000000000001}"
        );
    }

    #[test]
    fn mount_points_prefer_a_drive_letter() {
        let mounts = vec![r"C:\Mount\USB\".to_owned(), r"F:\".to_owned()];
        assert_eq!(pick_mount(&mounts).map(String::as_str), Some(r"F:\"));
        assert_eq!(pick_mount(&[]), None);
        assert!(is_drive_root(r"F:\"));
        assert!(!is_drive_root(r"C:\Mount\"));
    }

    #[test]
    fn mount_paths_are_normalised() {
        assert_eq!(normalize_mount(r"\\?\C:\").unwrap(), r"C:\");
        assert_eq!(normalize_mount("C:/").unwrap(), r"C:\");
        assert_eq!(normalize_mount(r"C:\Mount\USB\").unwrap(), r"C:\Mount\USB\");
        assert!(matches!(
            normalize_mount(r"\\server\share\"),
            Err(VolumeError::Network(_))
        ));
    }
}

# Linux native install: V2 checks (2026-11-27)

**Status:** open. Nothing here is started. It waits for the owner's native Linux install, after the Windows
work is done (owner, 2026-11-27). Until then the V2 Linux code is type-checked at most; no Linux check runs in
WSL.

A list for that session, collected from the M6 tasks. Record results in a run note beside this one, in the table
style of `2026-11-05-linux-v1-final-run.md`, and tick each item here with what was exercised.

## Integration (the owner's main concern)

The design for this part is `docs/superpowers/specs/2026-12-24-oxitide-linux-desktop-design.md`: dialogs, hotkeys, the
window, the desktop's colours and Glass. Its §7 lists the checks per machine. None of it gates 2.0 (LX-D1).

- [ ] How the app integrates with **KDE Plasma on Wayland**: window chrome, the custom title bar, tray, global
      hotkeys, MPRIS, drag and drop, scaling. The owner is not happy with it today; collect what is wrong first.
- [ ] **GTK and Qt themes**: whether the webview, the native dialogs (file picker, folder picker) and the tray
      menu follow the desktop's theme, light and dark.
- [ ] General performance against the Windows build: Home, scrolling long lists, the queue dock, CatJam, idle CPU
      while paused and while playing (the `scripts/perf/` scenarios that run on Linux).

## Gates

- [ ] `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D
      warnings`, the UI gates, `npm --prefix ui run app:build`.
- [x] Clippy: T47 saw three Linux-only warnings in `oxitide-local`'s `tag_write` (two dead items in `replace.rs`,
      an unused import in `tests/tag_write.rs`) in a cross type-check, and T50's cross check of the app crate saw
      `civil_from_days` in `mixes/clock.rs` (T46). Fixed 2026-11-28: a cross `cargo clippy --workspace
      --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` from Windows (stand-in `pkg-config`, C compiler
      and `ar`; nothing linked) exits 0. The native run of the gates above still decides.

## M6 code never compiled or run on Linux

- [ ] **T46, the mixes' day:** `mixes/clock.rs`'s `localtime_r` offset. Check the reshuffle hour on the local
      clock, and across a time zone change (`TZ=`).
- [ ] **T47, the strict drive class** (`volume/linux.rs`, `drive_class`): an internal NVMe or SATA disk is
      `Internal`, a USB stick and an SD card are `Removable`, a USB hard disk is `ExternalDisk(Incurs)` or
      `ExternalDisk(Unknown)` (T49's names), NFS or SMB is `Network`, LUKS and LVM on an internal disk follow
      their disks. Check with the analysis running beside a local track on each.
- [ ] **btrfs (owner: fix it then):** a btrfs mount has an anonymous device number with no `/sys/dev/block`
      entry, so it classifies as `Unknown` and the analysis waits for playback on it. Resolve the filesystem's
      backing device through the mount's source (the mountinfo source field, or the filesystem's devices under
      `/sys/fs/btrfs/<uuid>/devices/`), then classify those disks as a virtual device's are (internal only when
      all are).
- [ ] **T47, thread priorities:** `thread_priority.rs` on Linux (nice from `/proc/self/task/*/stat`, the I/O class
      from `ioprio_get`); its test asserts that the analysis reader inherits the job's nice 19 and idle class.
- [ ] **T47, the hidden-window hold:** hide to the tray and show again under KDE; the analysis event goes out
      once on show.
- [ ] **T49, external SSDs:** a USB SSD's `queue/rotational` reads `0` and the drive is analysed while a track
      plays from it (S16's `drive_class` is `external_disk`, `drive_seek_penalty` is `none`); a USB hard disk
      reads `1` and yields. Note any bridge that reports `1` for an SSD. LUKS on a USB SSD: the class comes
      from the disk underneath, not from the dm device's own queue.
- [ ] **T50, the system clock** (`system_clock.rs`; its tests run natively): on KDE, switch Region settings between
      12 and 24 hours and refocus the app; on GNOME, the clock format at its default, then 12h and 24h; from the
      AppImage, `dconf` runs in its environment. In WebKitGTK, History's times, the stats' hours and a backup
      timestamp follow the choice, also in Chinese.
- [ ] **T51, GNOME only in GNOME:** in a GNOME session (`ubuntu:GNOME`) with `clock-format` at 12h on a 24-hour
      locale, the app follows GNOME; on KDE with an old `clock-format` left in `dconf`, it follows the Region
      settings.
- [ ] **T51, the drive mark:** on Local's folder rows, the switch shows for a USB disk with `rotational=1` and is
      hidden for one with `rotational=0`. A marked USB SSD that reports rotational: `S16-local` shows
      `drive_marked` yes and `drive_yield_tracks` 0.
- [ ] **T51, missing files:** delete a file on a mounted ext4 (and btrfs) drive: Settings shows the missing line,
      Home the unreachable row when under the threshold; a rescan clears both.
- [ ] `S16-local` and `S16-local-off` on the native install.

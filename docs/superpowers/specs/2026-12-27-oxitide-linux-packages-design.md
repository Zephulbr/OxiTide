# Linux: installing and updating (design)

- **Date:** 2026-12-27
- **Status:** Approved in part (owner, 2026-12-27). LP-D1 to LP-D5 and LP-D9 are built and go into 2.0.0. LP-D6 and LP-D8
  are proposed, and LP-D7 waits for the AUR to take new accounts. Updates through pacman without the AUR: later (owner).
- **Owner:** V
- **Scope:** how the Linux packages are published and updated. Builds on
  `2026-10-13-oxitide-track12-distribution-design.md` (Track 12) and takes the AUR and rpm out of its and Track 8's
  "not here".

## 1. Problem

- A `.deb` never updates. The app says "managed by your package manager", but no repository has OxiTide, and these
  installs skip the update check, so they never hear of a new version.
- The release `.deb` could not be installed over the preview's: both own `/usr/bin/oxitide-app` and the same icons,
  and `dpkg` refuses that.
- Arch has a `PKGBUILD` to download by hand. Fedora and openSUSE have the AppImage only.
- Another player is called OxiTide ([yelanxin/OxiTide](https://github.com/yelanxin/OxiTide), closed source, TIDAL and
  local files, Linux too). Its packages are `oxitide` (deb, rpm) and `oxitide-bin` (AUR, since August 2026), and it
  installs `/usr/bin/oxitide`. Our `.deb` is `oxi-tide` with `/usr/bin/oxitide-app`, so the two can be installed
  together; our `PKGBUILD` (`oxitide`, `/usr/bin/oxitide`) clashed with it.

## 2. Decisions

| # | Decision |
|---|---|
| LP-D1 | **The release `.deb` replaces the preview's** (`Conflicts` and `Replaces: oxi-tide-preview`). `dpkg` then removes the preview's package itself. Its data stays, and 2.0 adopts it as before. The other way round is not solved: a preview cannot be installed beside the release from a `.deb`. |
| LP-D2 | **The release is the apt repository.** `scripts/release/make-apt-repo.mjs` writes `Packages` and a signed `InRelease`, attached to the release like any other file. apt reads them through `releases/latest/download/`, which GitHub redirects to the newest release. There is no server and no second copy of the `.deb`, and an update appears when the draft is published, as in the app. `Packages` names the tag's own download, so a release published between `apt update` and `apt upgrade` breaks nothing. |
| LP-D3 | **The `.deb` registers it.** `postinst` writes `/etc/apt/sources.list.d/oxitide.sources` if there is none. It never changes a file that is there, so `Enabled: no` in it is the way to opt out. Removing the package removes the file, because the key goes too and apt reports an error for a source without its key. |
| LP-D4 | **A signing key of its own** (ed25519, no expiry, no password; `docs/release.md`, One-time setup). apt needs an OpenPGP key and the updater's is minisign. The script checks its signature against the public key in the package, so a wrong secret fails the release and not the installed copies. |
| LP-D5 | **Release identity only.** A preview tag writes no index, and the preview's package has no scripts. |
| LP-D6 | *Proposed.* **`.deb` and AUR installs check for updates too** and say how to get one, instead of downloading it. Not through the updater plugin's own `.deb` install: when the system's password prompt is cancelled it asks for the password in a window of its own, then runs `sudo`. |
| LP-D7 | *Waiting.* **An AUR package from the release workflow.** The owner has no AUR account, and new sign-ups are paused (2026-12-27). One that repacks the release's `.deb`, so that nobody compiles, would be `oxitide-zephulbr-bin`. |
| LP-D8 | *Proposed.* **An rpm.** Tauri builds one without extra tools (tried 2026-12-27; not installed anywhere yet). Its index needs a folder, which a release cannot have, so it would go on the Pages site and point at the release's file. |
| LP-D9 | **The Arch recipe is `oxitide-zephulbr`** (owner, 2026-12-27), with the `.deb`'s file names: `/usr/bin/oxitide-app`, `OxiTide.desktop`, `oxitide-app.png`. It declares no conflict with `oxitide`, which would shut out the other player, so whoever has our old package removes it by hand; the release notes say so. |

**Not here:** Flathub. Its [rules](https://docs.flathub.org/docs/for-app-authors/requirements) allow no AI-assisted
manifest and ask for as few permissions as possible, and exclusive output needs direct access to the sound cards.

## 3. What was checked (2026-12-27, Mint 27, apt 3.2.2)

With release-identity packages of a 2.0.0 and a 2.0.1, the real signing key, a throwaway `dpkg` root, and a local server
that redirects like GitHub:

- The preview's package is replaced by 2.0.0, and the repository is registered.
- `apt-get update` is silent, and `upgrade` offers 2.0.1 once it is the latest release.
- With `Enabled: no`, installing 2.0.1 leaves the file as it is. Removing the package removes it.
- A changed `InRelease` and a changed `.deb` are both refused.
- apt's own downloader follows GitHub's real redirects (`latest/download/SHA256SUMS.txt` of 1.2.1).

Not checked: apt against a real release with an index, which exists only once 2.0.0 is published; and Ubuntu 22.04's
older apt.

## 4. Risks

- **A 1.x release published after 2.0 must not become "Latest".** It has no index, so `apt update` would report an error
  on every 2.0 `.deb`, and the updater would read 1.x's manifest. `docs/release.md`, "A 1.x release is never Latest", and `AGENTS.md` say so.
- **A lost key** means that installed copies refuse every later index, and users have to install a newer `.deb` by hand.

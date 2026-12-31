# Privacy

OxiTide has no telemetry and no accounts of its own. This page lists everything that leaves your machine and
how to control each one. The short version is in the [README](../README.md#privacy-and-security).

## Network destinations

| Destination | What for | When | Control |
|---|---|---|---|
| TIDAL | Login, catalog, streams, images, lyrics, and changes to your TIDAL library | If you sign in to TIDAL | Settings → Sources |
| TIDAL | Your public profile: name, handle, bio, links, and the picture, banner or logo you pick | Only when you save a profile edit; images go to an upload link TIDAL issues | Edit profile |
| TIDAL | Pictures for the artists in your local music: the artists' names | Only if you turn on *Artist pictures from TIDAL* | Settings → Sources |
| MusicBrainz and the Cover Art Archive | Covers for local albums that have none: the album's title and artist | Only if you turn on *Missing covers from MusicBrainz* | Settings → Sources |
| TIDAL Connect devices on your network, and TIDAL | [Casting](#tidal-connect-casting) | Only if you turn on *Show Connect devices* | Settings → Connections |
| LRCLIB | Lyrics: the track's title, artist, album and length | When you open lyrics and neither TIDAL nor your file has them | n/a |
| GitHub | The update check | Shortly after start and on "Check for updates" | Settings → System → Updates |
| Last.fm / ListenBrainz | The tracks you play | Only if you connect an account | Settings → Connections |
| Discord (on your machine) | The track that is playing | Only if enabled | Settings → Connections |

Everything marked "only if" is off until you turn it on.

OxiTide works without a TIDAL account. If you only play your own files, you never have to sign in.

## Your music files

- OxiTide reads the folders you add and keeps an index of them in its own data folder. The files, their paths and
  the index never leave your machine.
- The services above can get a track's names (title, artist, album) and its length, and only when you use them.
- Tempo, energy and loudness, for mixes, AutoMix and CatJam, are worked out on your machine.
- OxiTide changes a music file only when you save a change to its tags. It writes to a copy, checks it, and only
  then replaces the original.

## TIDAL Connect casting

Off by default. With *Show Connect devices* on, OxiTide looks for devices on your local network while an output menu
is open, and for a few seconds when a cast starts or reconnects. It does not listen at any other time.

When you play to a device:

- The device has to prove, with a certificate from TIDAL, that it is a TIDAL Connect device. If it can't, nothing is
  sent to it.
- OxiTide gives it a short-lived TIDAL access token, so that it can stream from TIDAL itself. The refresh token, which
  can create new ones, never leaves your machine.
- The queue is stored on TIDAL's servers, where the device reads it. It holds TIDAL tracks only: your local tracks are
  skipped, and nothing about them is sent. OxiTide deletes that queue when the cast ends. If you quit and leave the
  device playing, the queue stays until OxiTide runs again.

The cast log (Settings → Connections, off by default) stays on your machine. It holds no tokens, account details or
network addresses.

## Credentials

- Your session tokens are stored in the OS keyring: Windows Credential Manager, or the Secret Service on Linux.
  Without a keyring, the session lasts only until you quit, and the app tells you.
- Tokens are never logged.
- The login uses OAuth PKCE, so there is no client secret. The TIDAL OAuth *client ID* in the source is a public
  identifier, not a credential.
- OxiTide's Last.fm API key and secret are in the source, as in other desktop scrobblers. They identify the app,
  not you: scrobbling still needs you to authorize your own account in the browser, and the session key that
  grants is kept in the OS keyring. To use your own app key, set it in `config.toml` or through
  `OXITIDE_LASTFM_API_KEY` / `OXITIDE_LASTFM_API_SECRET`.

## Updates through apt

On Debian, Ubuntu and Mint, the `.deb` adds OxiTide's releases on GitHub to your system's package sources. Your system
then contacts GitHub whenever it looks for updates, whether OxiTide is running or not. To stop that, set `Enabled: no` in
`/etc/apt/sources.list.d/oxitide.sources`. Removing the package removes the file.

## Phone remote

Off by default. When on, it listens only for devices on your local network (private and CGNAT ranges), requires QR
pairing, and exposes a fixed allowlist of actions. Pairing codes are single-use and expire after five minutes.

- A paired phone can browse your local music and see its covers, but it can't get the files. It can add songs to your
  playlists and favorites, and save the queue as a playlist.
- It sees the names of this computer's audio outputs and of the TIDAL Connect devices OxiTide already knows, and can
  choose which one plays. It can't change how an output plays, or see the ones you hid.
- The page on the phone keeps a few things in that phone's browser: your last eight searches, how your library is
  sorted, and the theme and cover shape you chose there. The × beside a search removes it; clearing the
  browser's data for the page removes all of it.

## Cache

Recently played TIDAL tracks are cached on disk for fast replay and gapless transitions. The cache has a size limit you
choose (Settings → Storage) and evicts old entries automatically. It is a playback buffer, not a library or an
offline mode. Clear it at any time, or set it to clear on exit. Your own files are played from where they are and are
not copied into it.

## Data location

- **Windows:** everything lives under `%APPDATA%\OxiTide\`. Settings, playlists and history are in `config\`, the cache
  in `config\cache\`, logs in `logs\`, backups in `backups\`, covers it looked up in `fetched-art\`, and the index of
  your music files is `local.db`.
- **Linux:** the same, in one folder under the XDG config directory (`~/.config/oxitide/`).

// A stand-in for the PC side of the phone remote: it serves the built phone page and answers its RPC and events
// with made-up music and drawn covers. It plays nothing, and it never talks to TIDAL: the page's CSP lets it reach
// this server only.
//
//   npm --prefix ui run build
//   node scripts/smoke/phone/pc.mjs [--port 4180] [--lan] [--measure] [--tune] [--no-tidal] [--no-local] [--empty] [--sleeve]
//                                     [--fixed] [--slow <ms>]
//
// --lan        also answers phones on the same network (private addresses only); without it, this computer alone
// --measure    the page scrolls by itself for a minute and says how evenly (measure.js); the result is printed, and
//              added to phone-measured.jsonl in the temporary folder
// --tune       the page is light, whatever the phone is set to, and has sliders for that look (tune.js); where they stand
//              is printed, and kept in phone-tuned.json in the temporary folder
// --no-tidal   TIDAL is signed out as a source
// --no-local   there is no Local library
// --empty      nothing plays and the queue is empty
// --sleeve     the PC draws the playing cover as a sleeve, not a record
// --fixed      the PC's volume is fixed at 100% (exclusive output)
// --slow <ms>  how long every answer takes (40)

import { createServer } from "node:http";
import { existsSync } from "node:fs";
import { appendFile, readFile, writeFile } from "node:fs/promises";
import { networkInterfaces, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { BLACK, hue, luminance, measure, paint, plain, rgb, WHITE } from "./covers.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DIST = path.join(HERE, "../../../ui/dist");
const PRIVATE = /^(::ffff:)?(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)|^::1$/;
const TYPES = { ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".json": "application/json", ".png": "image/png" };
/// The PC's own (`PAGE_CSP` in remote/server.rs) without TIDAL's picture servers.
const CSP =
  "default-src 'self'; img-src 'self' data:; connect-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; " +
  "font-src 'self' data:; object-src 'none'; frame-ancestors 'none'; base-uri 'self'; form-action 'none'";

/* ---- Made-up music ---- */

const ARTISTS = [
  "The Paper Harbours", "Mira Solvane", "Kestrel & Oak", "Low Orbit Choir", "Juno Farrow", "Glasshouse Nine",
  "Tomas Eldwick", "Velvet Causeway", "The Slow Comets", "Anouk Reverie", "North Pier Radio", "Saffron Yards",
];
const ALBUMS = [
  "Lanterns for the Ferry", "Every Window Lit", "Salt Meridian", "A Room Above the Sea", "Hundred Small Fires",
  "Copper Weather", "The Long Way Down to Morning", "Quiet Machines", "Postcards from Orbit", "Marrow & Tide",
  "Soft Static", "Half the Moon", "Blue Hour Atlas", "Orchard Lines", "What the River Kept", "Neon Almanac",
  "Winter Garden Tapes", "Second Sunrise", "Hollow Coast", "Paper Planets", "Ember Season", "Glass & Gravel",
  "Tidewater Hymns", "The Cartographer's Daughter",
];
const WORDS = [
  "Undertow", "Fold the Map", "Carousel", "Nightbus", "Amber Light", "Slow Applause", "Harbour Lights Again", "Kites",
  "Telephone Wires in the Rain", "Parallel", "Honeycomb", "Drift", "Ghost of a Summer", "Marigold", "Outskirts",
  "Signal Fire", "The Year We Didn't Sleep", "Cinder", "Aeroplane", "Backroads", "Half Awake", "Mirrorball",
  "Seventeen Steps to the Water and Back", "Lighthouse", "Rewild", "Tangerine", "Static Bloom", "Afterglow",
];
const GENRES = ["Pop", "Rock", "Hip-Hop", "Electronic", "R&B / Soul", "Jazz", "Classical", "Folk", "Metal", "Ambient"];
const MOODS = ["Focus", "Late night", "Workout", "Dinner", "On the road", "Rainy day"];

/// A Local art id (`a` and 26 base32 characters) that says which cover it is.
const B32 = "abcdefghijklmnopqrstuvwxyz234567";
function artId(n) {
  let id = "";
  for (let i = 0, x = n; i < 26; i += 1, x = Math.floor(x / 32)) id += B32[x % 32];
  return `a${id}`;
}
const artNumber = (id) => [...id.slice(1)].reduceRight((sum, c) => sum * 32 + B32.indexOf(c), 0) % 1000;
const cover = (n) => `local:${artId(n)}`;

/// Two albums in the queue have a plain sleeve: skip on from the first song to see them.
const PLAIN = { 2: WHITE, 4: BLACK };
const albums = ALBUMS.map((title, i) => ({
  id: 100 + i,
  title,
  artists: [{ id: 1 + (i % ARTISTS.length), name: ARTISTS[i % ARTISTS.length] }],
  cover: cover(PLAIN[i] ?? i),
  numberOfTracks: 9,
  duration: 9 * 214,
  releaseDate: `${2004 + ((i * 7) % 22)}-03-14`,
  type: "ALBUM",
  dateAdded: `2026-${String(1 + ((i * 5) % 12)).padStart(2, "0")}-11T10:00:00.000+0000`,
}));
const tracks = albums.flatMap((album, a) =>
  Array.from({ length: 9 }, (_, i) => ({
    id: 1000 + a * 9 + i,
    title: WORDS[(a * 5 + i * 3) % WORDS.length],
    duration: 150 + ((a * 37 + i * 53) % 190),
    artists: album.artists,
    album: { id: album.id, title: album.title, cover: album.cover },
    audioQuality: "LOSSLESS",
    trackNumber: i + 1,
    volumeNumber: 1,
    explicit: i % 7 === 3,
  })),
);
const artists = ARTISTS.map((name, i) => ({ id: 1 + i, name, picture: cover(60 + i) }));
const playlists = ["Sunday, slowly", "Coding with the lights off", "Kitchen dancing", "Ferry crossing", "Loud and early"].map(
  (title, i) => ({
    uuid: `made-up-${i}`,
    title,
    numberOfTracks: 40 + i * 113,
    duration: 9000,
    squareImage: cover(80 + i),
    owned: true,
    description: i === 0 ? "Coffee, the window open, and nowhere to be before noon." : null,
  }),
);
const folder = { kind: "folder", id: "made-up-folder", name: "Road trips", totalNumberOfItems: 2 };
const mixes = Array.from({ length: 8 }, (_, i) => ({
  id: `mix${i}`,
  title: `My Mix ${i + 1}`,
  subTitle: [0, 1, 2].map((n) => ARTISTS[(i * 3 + n) % ARTISTS.length]).join(", "),
  image: cover(90 + i),
}));

const albumItem = (a) => ({
  id: String(a.id), title: a.title, subtitle: a.artists[0].name, item_type: "ALBUM", artwork: a.cover, artist_refs: a.artists,
});
const trackItem = (t) => ({
  id: String(t.id), title: t.title, subtitle: t.artists[0].name, item_type: "TRACK", artwork: t.album.cover,
  artists: [t.artists[0].name], duration: t.duration, explicit: t.explicit, album_title: t.album.title,
});
const mixItem = (m) => ({ id: m.id, title: m.title, subtitle: m.subTitle, item_type: "MIX", artwork: m.image });
const artistItem = (a) => ({ id: String(a.id), title: a.name, subtitle: null, item_type: "ARTIST", artwork: a.picture });
const playlistItem = (p) => ({ id: p.uuid, title: p.title, subtitle: `${p.numberOfTracks} tracks`, item_type: "PLAYLIST", artwork: p.squareImage });
const linkItem = (title, kind) => ({
  id: "", title, subtitle: null, item_type: "PAGE_LINKS", artwork: null,
  api_path: `pages/${kind}_${title.toLowerCase().replace(/[^a-z0-9]+/g, "_")}`,
});
const shelf = (title, kind, items) => ({ title, kind, items });

/// The PC's own files: other records than TIDAL's, by the same made-up bands.
const localAlbums = Array.from({ length: 70 }, (_, i) => {
  const artist = (i * 5 + 3) % ARTISTS.length;
  const again = Math.floor(i / ALBUMS.length);
  return {
    album: `local:rec${i}`,
    title: ALBUMS[(i * 5 + 2) % ALBUMS.length] + ["", " (Live)", " (Demos)"][again],
    artist: ARTISTS[artist],
    artists: [{ ref: `local:band${artist}`, name: ARTISTS[artist] }],
    year: 1974 + ((i * 11) % 50),
    art: cover(30 + i),
    track_count: 8,
    compilation: false,
  };
});
const localTracks = localAlbums.flatMap((album, a) =>
  Array.from({ length: 8 }, (_, i) => ({
    track: `local:song${a * 8 + i}`,
    title: WORDS[(a * 7 + i * 5 + 1) % WORDS.length],
    artist: album.artist,
    artists: album.artists,
    album: album.title,
    album_ref: album.album,
    duration_secs: 140 + ((a * 41 + i * 59) % 200),
    art: album.art,
    track_number: i + 1,
    year: album.year,
    explicit: false,
    // One drive is not connected.
    available: a !== 5,
  })),
);
const localArtists = ARTISTS.map((name, i) => ({ artist: `local:band${i}`, name, art: cover(110 + i) }));
const localMixes = [
  { id: "recent", kind: "recent", parts: {} },
  { id: "on_repeat", kind: "on_repeat", parts: {} },
  { id: "genre:jazz", kind: "genre", parts: { genre: "Jazz" } },
  { id: "decade:1990", kind: "decade", parts: { decade: 1990 } },
  { id: "artist:local:band1", kind: "artist", parts: { artist: { ref: "local:band1", name: ARTISTS[1] } } },
].map((mix, i) => ({ ...mix, track_count: 30, covers: [cover(30 + i * 6)], artists: [] }));
/// What the PC can play on. An exclusive one always plays at 100%, so the PC asks first.
const outputs = [
  { id: "", name: null, now: "Speakers (Realtek Audio)", kind: "speakers", exclusive: false, connected: true },
  { id: "dac", name: "USB DAC", now: null, kind: "usb", exclusive: true, connected: true },
  { id: "tv", name: "The TV in the living room", now: null, kind: "hdmi", exclusive: false, connected: true },
  // Another program has it.
  { id: "phones", name: "Headphones", now: null, kind: "headphones", exclusive: false, connected: true, busy: true },
].map(({ busy = false, ...one }) => ({ ...one, icon: "", busy }));
/// TIDAL Connect players the PC knows. One is switched off.
const players = [
  { id: "made-up-streamer", name: "Streamer upstairs", found: true },
  { id: "made-up-kitchen", name: "Kitchen", found: false },
];
/// How long the PC looks for them.
const BROWSE_MS = 900;

const soundMixes = [{ id: "flow:calm", kind: "flow", parts: { band: "calm" }, track_count: 25, covers: [cover(64)], artists: [] }];

/// The order a Local list is asked for. The newest is the first here.
function ordered(list, { sort, direction } = {}, nameOf) {
  if (!sort || sort === "recently_added") return list;
  const key = sort === "artist" ? (it) => it.artist : sort === "year" ? (it) => String(it.year) : nameOf;
  const sorted = [...list].sort((a, b) => key(a).localeCompare(key(b)));
  return direction === "descending" ? sorted.reverse() : sorted;
}

const home = [
  shelf("Jump back in", "MIXED_TYPES_LIST", [...albums.slice(0, 5).map(albumItem), playlistItem(playlists[0]), mixItem(mixes[1])]),
  shelf("Mixes for you", "MIX_LIST", mixes.map(mixItem)),
  shelf("New tracks you might like", "TRACK_LIST", tracks.filter((_, i) => i % 17 === 2).map(trackItem)),
  shelf("New albums", "ALBUM_LIST", albums.slice(8, 18).map(albumItem)),
  shelf("Artists you follow", "ARTIST_LIST", artists.map(artistItem)),
  shelf("Your playlists", "PLAYLIST_LIST", playlists.map(playlistItem)),
  shelf("Because you like Low Orbit Choir", "ALBUM_LIST", albums.slice(12, 22).map(albumItem)),
  shelf("From long ago", "ALBUM_LIST", albums.slice(3, 12).map(albumItem)),
];
const forYou = [
  shelf("Based on your evenings", "ALBUM_LIST", albums.slice(5, 15).map(albumItem)),
  shelf("Suggested tracks", "TRACK_LIST", tracks.filter((_, i) => i % 23 === 5).map(trackItem)),
  shelf("Suggested artists", "ARTIST_LIST", [...artists].reverse().map(artistItem)),
];
const explore = [
  shelf("Genres", "PAGE_LINKS_CLOUD", GENRES.map((name) => linkItem(name, "genre"))),
  shelf("Moods & activities", "PAGE_LINKS_CLOUD", MOODS.map((name) => linkItem(name, "mood"))),
  shelf("New albums", "ALBUM_LIST", albums.slice(10, 22).map(albumItem)),
  shelf("Popular playlists", "PLAYLIST_LIST", playlists.map(playlistItem)),
  shelf("Rising", "ARTIST_LIST", artists.map(artistItem)),
];

/* ---- What the PC finds in a cover ---- */

const coded = (color) => `#${color.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
const hex = (h, s, l) => coded(rgb(h, s, l));

function palette(ref, theme) {
  const n = artNumber(String(ref).replace(/^local:/, ""));
  const h = hue(n);
  const dark = theme !== "light";
  const { mean, ceiling } = measure(n, dark);
  const ink = plain(n) && (dark ? "#f3efea" : "#302c28");
  /// As light or as dark as it has to be to be read on that end (`fit_contrast`).
  const fit = (turn, s, l) => {
    const reads = (at) => {
      const [one, two] = [luminance(rgb(turn, s, at)) + 0.05, ceiling + 0.05];
      return Math.max(one, two) / Math.min(one, two) >= (dark ? 4.5 : 5.5);
    };
    while (l > 0 && l < 100 && !reads(l)) l += dark ? 1 : -1;
    return ink || hex(turn, s, l);
  };
  return {
    primary: fit(h, 70, dark ? 72 : 34),
    on_primary: dark ? "#141210" : "#ffffff",
    secondary: ink || hex((h + 40) % 360, 45, dark ? 66 : 40),
    tertiary: fit((h + 80) % 360, 50, dark ? 70 : 38),
    backdrop: coded(mean),
    ceiling_l: ceiling,
  };
}

/* ---- The PC ---- */

/// An answer that says why not, as the PC words it: a code and a message.
class Refused extends Error {}

/// `loaded` hears of every time a phone loads the page. With `measured` the page measures itself and that is told; with
/// `tuned` it has sliders, and where they stand is told.
export function createPc({ tidal = true, local = false, empty = false, sleeve = false, fixed = false, slow = 40, loaded = () => {}, measured = null, tuned = null } = {}) {
  const queueRow = (t) => ({
    track_id: `tidal:${t.id}`, title: t.title, artist: t.artists[0].name, album: t.album.title, duration_secs: t.duration,
    cover: t.album.cover,
    artist_refs: t.artists.map((a) => ({ ref: `tidal:${a.id}`, name: a.name })), album_id: `tidal:${t.album.id}`,
  });
  const localRow = (t) => ({
    track_id: t.track, title: t.title, artist: t.artist, album: t.album, duration_secs: t.duration_secs, cover: t.art,
    artist_refs: t.artists, album_id: t.album_ref,
  });
  let queue = empty ? [] : tracks.filter((_, i) => i % 5 === 1).map(queueRow);
  let rev = 1;
  let index = empty ? null : 3;
  let playing = !empty;
  let volume = 0.62;
  /// What it says of itself, whatever it does.
  const said = { coverShape: sleeve ? "sleeve" : "disc", volumeFixed: fixed };
  let shuffle = false;
  let repeat = "off";
  let at = { ms: 63_000, since: Date.now() };
  const hearts = new Set(tracks.filter((_, i) => i % 11 === 0).map((t) => t.id));
  /// Those of the PC's own files, the oldest first.
  const fileHearts = {
    track: new Set(localTracks.filter((_, i) => i % 13 === 4).map((t) => t.track)),
    album: new Set(["local:rec3"]),
    artist: new Set(["local:band2"]),
  };
  let output = outputs[0];
  /// The sleep timer: `until` is when it ends, or null where the track's end does.
  let timer = null;
  /// OxiTide's own playlists, with songs from TIDAL and from the files.
  const own = [
    { name: "Ferry and home", about: "Songs from everywhere, for the way back.", rows: tracks.filter((_, i) => i % 19 === 3).slice(0, 9).map(queueRow) },
    { name: "Kitchen radio", about: "", rows: [] },
  ].map((one, i) => ({
    ...one,
    id: `oxitide:made-up-${i}`,
    at: Date.now() - i * 86_400_000,
    rows: [...one.rows, ...localTracks.filter((_, n) => n % 31 === 7 + i).slice(0, 9).map(localRow)].map((row, n, all) => all[(n * 5) % all.length]),
  }));
  const ownDto = ({ id, name, about, at, rows }) => ({
    id, name, description: about, created_at: at, updated_at: at, count: rows.length,
    covers: [...new Set(rows.map((row) => row.cover))].slice(0, 4),
  });
  const ownById = (id) => {
    const one = own.find((playlist) => playlist.id === id);
    if (!one) throw new Refused("not_found: no such playlist");
    return one;
  };
  const streams = new Set();
  const calls = [];
  let eventId = 0;

  const row = () => (index === null ? null : (queue[index] ?? null));
  const position = () => {
    const length = (row()?.duration_secs ?? 0) * 1000;
    return Math.min(length, at.ms + (playing ? Date.now() - at.since : 0));
  };
  const state = () => {
    const current = row();
    return {
      loggedIn: true,
      playing,
      buffering: false,
      current: current && {
        trackId: current.track_id, title: current.title, artist: current.artist, album: current.album,
        cover: current.cover, durationSecs: current.duration_secs, explicit: false, audioQuality: "lossless",
      },
      currentIndex: index,
      positionMs: position(),
      durationMs: (current?.duration_secs ?? 0) * 1000,
      volume: said.volumeFixed ? 1 : volume,
      shuffle,
      repeat,
      queueLen: queue.length,
      queueRev: rev,
      stream: current && { codec: "flac", sampleRate: 44100, bitDepth: 16, bitrate: null },
      bitPerfect: false,
      dspStages: [],
      castDevice: null,
      castAvailable: true,
      output: { name: output.name, exclusive: output.exclusive },
      sleep: timer
        ? { mode: timer.until ? "duration" : "endOfTrack", minutes: timer.minutes, leftMs: timer.until && Math.max(0, timer.until - Date.now()) }
        : { mode: "off", minutes: null, leftMs: null },
      ...said,
    };
  };
  const send = (name, data) => {
    eventId += 1;
    for (const res of streams) res.write(`event: ${name}\nid: ${eventId}\ndata: ${JSON.stringify(data)}\n\n`);
  };
  const tell = () => send("state", state());
  /// Rows that cannot play. The PC finds out a moment after it got there and passes them over the way it was going.
  let dead = [];
  let passing = null;
  const start = (to, ms = 0) => {
    const back = index !== null && to === index - 1;
    index = to;
    at = { ms, since: Date.now() };
    playing = true;
    clearTimeout(passing);
    if (!dead.includes(to)) return;
    passing = setTimeout(() => {
      const on = back && to > 0 ? to - 1 : to + 1;
      if (on < queue.length) start(on);
      else playing = false;
      tell();
    }, 170);
  };
  const replace = (items, first) => {
    queue = items;
    rev += 1;
    start(Math.min(first, Math.max(0, items.length - 1)));
  };
  const next = () => {
    if (index === null) return;
    if (index + 1 < queue.length) start(index + 1);
    else if (repeat === "all") start(0);
    else playing = false;
  };
  const pause = () => {
    at = { ms: position(), since: Date.now() };
    playing = false;
  };
  const beat = setInterval(() => {
    if (timer?.until && Date.now() >= timer.until) {
      timer = null;
      pause();
      return tell();
    }
    if (!playing || !row()) return;
    if (position() >= row().duration_secs * 1000) {
      const ends = timer !== null && !timer.until;
      next();
      if (ends) {
        timer = null;
        pause();
      }
      tell();
    } else send("position", { positionMs: position(), durationMs: row().duration_secs * 1000 });
  }, 1000);

  const paged = (list, { offset = 0, limit = 100 }) => ({ items: list.slice(offset, offset + limit), total: list.length, offset, limit });
  const found = (list, query, nameOf) => {
    const items = list.filter((one) => nameOf(one).toLowerCase().includes(query.toLowerCase()));
    return { items: items.slice(0, 20), total: items.length };
  };
  /// The name closest to what was typed: a letter left out or one too many still finds it.
  const meant = (names, query) => {
    const letters = (text) => text.toLowerCase().replace(/[^a-z0-9]/g, "");
    const wanted = letters(query);
    const off = (name) => {
      let [i, missed] = [0, 0];
      for (const letter of letters(name)) {
        if (letter === wanted[i]) i += 1;
        else missed += 1;
      }
      return missed + (wanted.length - i);
    };
    return wanted.length < 4 ? null : (names.find((name) => off(name) <= 2) ?? null);
  };
  const byId = (id) => tracks.find((t) => t.id === Number(id));
  const listOf = (seed, count) => Array.from({ length: count }, (_, i) => tracks[(seed * 31 + i * 7) % tracks.length]);

  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const heartFile = (kind, ref, favorite) => {
    if (favorite) fileHearts[kind].add(ref);
    else fileHearts[kind].delete(ref);
    send("favorite", { kind, id: ref, favorite });
  };

  const reads = {
    get_remote_state: state,
    get_sources: () => [
      { key: "tidal", state: tidal ? "ready" : "signed_out" },
      ...(local ? [{ key: "local", state: "ready" }] : []),
    ],
    get_home: () => home,
    get_for_you: () => forYou,
    get_explore: () => explore,
    get_page: ({ path: page }) => [
      shelf("Albums", "ALBUM_LIST", albums.slice(page.length % 8, (page.length % 8) + 9).map(albumItem)),
      shelf("Playlists", "PLAYLIST_LIST", playlists.map(playlistItem)),
      shelf("Tracks", "TRACK_LIST", listOf(page.length, 12).map(trackItem)),
    ],
    get_favorite_mixes: () => mixes,
    get_mix: ({ id }) => {
      const mix = mixes.find((m) => m.id === id) ?? mixes[0];
      return { id: mix.id, title: mix.title, artwork: mix.image, tracks: listOf(mixes.indexOf(mix) + 2, 40) };
    },
    get_track_radio: ({ trackId }) => listOf(trackId, 30),
    get_artist_radio: ({ artistId }) => listOf(artistId, 30),
    get_similar_artists: ({ artistId }) => artists.filter((a) => a.id !== artistId).slice(0, 8),
    get_album: ({ id }) => albums.find((a) => a.id === id) ?? albums[0],
    get_album_tracks: ({ id }) => tracks.filter((t) => t.album.id === id),
    get_playlist: ({ id }) => playlists.find((p) => p.uuid === id) ?? playlists[0],
    get_playlist_tracks_page: (page) => paged(listOf(3, playlists.find((p) => p.uuid === page.id)?.numberOfTracks ?? 40), page),
    get_artist: ({ id }) => artists.find((a) => a.id === id) ?? artists[0],
    get_artist_top_tracks_page: (page) => paged(tracks.filter((t) => t.artists[0].id === page.artistId), page),
    get_artist_albums_all: ({ artistId, filter }) => (filter === "albums" ? albums.filter((a) => a.artists[0].id === artistId) : []),
    get_track: ({ id }) => byId(id) ?? tracks[0],
    get_lyrics: ({ trackId }) => ({
      track_id: trackId, source: "tidal", synced: true, rtl: false,
      lines: WORDS.map((word, i) => ({ time_ms: i * 6500, text: `${word}, and the lights go on without us` })),
    }),
    analyze_cover: ({ uuid, theme }) => palette(uuid, theme),
    get_favorite_tracks_page: (page) => paged(tracks.filter((t) => hearts.has(t.id)), page),
    get_favorite_albums: () => albums,
    get_favorite_artists: () => artists,
    get_favorite_ids: () => ({ tracks: [...hearts], albums: [100, 101], artists: [1] }),
    get_user_playlists: () => playlists,
    get_collection_items: ({ folderId }) => {
      const entries = playlists.map((p) => ({ kind: "playlist", ...p }));
      return folderId === folder.id ? entries.slice(3) : [folder, ...entries.slice(0, 3)];
    },
    get_history_page: (page) =>
      paged(
        listOf(9, 60).map((t, i) => ({ ...queueRow(t), started_at: Date.now() - i * 240_000, listened_ms: 200_000, completed: true })),
        page,
      ),
    get_queue_page: ({ offset, limit }) => ({ ...paged(queue, { offset, limit }), currentIndex: index, queueRev: rev }),
    search: ({ query }) => {
      const artist = found(artists, query, (a) => a.name);
      const album = found(albums, query, (a) => a.title);
      // A mistyped name finds only the artist, as TIDAL's search does.
      const typo = artist.total + album.total === 0 ? artists.find((a) => a.name === meant(ARTISTS, query)) : null;
      const top = typo ?? artist.items[0];
      return {
        tracks: found(tracks, query, (t) => `${t.title} ${t.artists[0].name}`),
        albums: album,
        artists: typo ? { items: [typo], total: 1 } : artist,
        playlists: found(playlists, query, (p) => p.title),
        topHit: top ? { kind: "artist", item: top } : album.items[0] ? { kind: "album", item: album.items[0] } : null,
      };
    },
    search_source: ({ query, limit = 20 }) => {
      const hits = (text) => ({
        tracks: localTracks.filter((t) => `${t.title} ${t.artist}`.toLowerCase().includes(text.toLowerCase())).slice(0, limit),
        albums: localAlbums.filter((a) => a.title.toLowerCase().includes(text.toLowerCase())).slice(0, limit),
        artists: localArtists.filter((a) => a.name.toLowerCase().includes(text.toLowerCase())).slice(0, limit),
        genres: [],
      });
      const own = hits(query);
      if (own.tracks.length + own.albums.length + own.artists.length > 0) return own;
      const corrected = meant([...ARTISTS, ...ALBUMS], query);
      return corrected ? { ...hits(corrected), corrected } : own;
    },
    remote_outputs: () => outputs.map(({ busy, ...one }) => ({ ...one, selected: one.id === output.id })),
    remote_cast_devices: () => sleep(BROWSE_MS).then(() => players),
    get_favorite_refs: () => ({ tracks: [...fileHearts.track], albums: [...fileHearts.album], artists: [...fileHearts.artist] }),
    get_track_summaries: ({ refs }) => refs.map((ref) => (local && localTracks.find((t) => t.track === ref)) || null),
    oxitide_playlists: () => own.map(ownDto),
    oxitide_playlist: ({ id, page }) => {
      const one = ownById(id);
      const rows = one.rows.map((snapshot, position) => ({ position, track: snapshot.track_id, snapshot, added_at: one.at }));
      return { playlist: ownDto(one), entries: paged(rows, page) };
    },
    library_albums: ({ query }) => paged(ordered(localAlbums, query, (a) => a.title), query?.page ?? {}),
    library_artists: ({ query }) => paged(ordered(localArtists, query, (a) => a.name), query?.page ?? {}),
    library_tracks: ({ query }) => {
      const own = localTracks.filter((t) => !query?.artist || t.artists[0].ref === query.artist);
      return paged(ordered(own, query, (t) => (query.sort === "album" ? t.album : t.title)), query?.page ?? {});
    },
    library_album: ({ album }) => ({
      album: localAlbums.find((a) => a.album === album) ?? localAlbums[0],
      tracks: localTracks.filter((t) => t.album_ref === album),
    }),
    library_artist: ({ artist }) => ({
      artist: localArtists.find((a) => a.artist === artist) ?? localArtists[0],
      albums: localAlbums.filter((a) => a.artists[0].ref === artist),
    }),
    local_mixes: () => localMixes,
    local_sound_mixes: () => ({ shelves: soundMixes, analysed: 560, needed: 20 }),
    local_mix: ({ id, page }) => {
      const mix = [...localMixes, ...soundMixes].find((m) => m.id === id) ?? localMixes[0];
      const rows = Array.from({ length: mix.track_count }, (_, i) => localTracks[(id.length * 29 + i * 11) % localTracks.length]);
      return { mix, items: paged(rows, page), reason: null };
    },
  };

  const writes = {
    play_pause: () => {
      at = { ms: position(), since: Date.now() };
      playing = !playing && index !== null;
    },
    next,
    prev: () => {
      if (index === null) return;
      if (position() > 3000 || index === 0) start(index);
      else start(index - 1);
    },
    seek: ({ positionMs }) => void (at = { ms: positionMs, since: Date.now() }),
    set_volume: (p) => void (volume = p.volume),
    set_shuffle: ({ enabled }) => {
      shuffle = enabled;
      if (enabled && index !== null) {
        queue = [...queue.slice(0, index + 1), ...queue.slice(index + 1).reverse()];
        rev += 1;
      }
    },
    set_repeat: ({ mode }) => void (repeat = mode),
    fade_and_pause: pause,
    set_sleep_timer: ({ minutes = null, endOfTrack = false }) => {
      timer = minutes || endOfTrack ? { minutes, until: minutes && Date.now() + minutes * 60_000 } : null;
      return state().sleep;
    },
    remote_set_output: ({ id, fullVolume }) => {
      const to = outputs.find((one) => one.id === id);
      if (!to) throw new Refused("forbidden: not an output of this PC");
      if (to.exclusive && !output.exclusive && !fullVolume) throw new Refused("louder: this output plays at full volume");
      if (to.busy) throw new Refused("failed: the device is in use");
      output = to;
      said.volumeFixed = to.exclusive;
      said.castDevice = null;
    },
    remote_cast_to: ({ deviceId }) => void (said.castDevice = players.find((one) => one.id === deviceId)?.name ?? null),
    remote_stop_cast: () => void (said.castDevice = null),
    retry: () => {},
    play_page_items: ({ items, start: first }) => replace(items.map((i) => queueRow(byId(i.id) ?? tracks[0])), first),
    play_track_ids: ({ ids, start: first }) => replace(ids.map((id) => queueRow(byId(id) ?? tracks[0])), first),
    play_tracks: ({ items, start: first }) => replace(items, first),
    queue_add: ({ items }) => {
      queue = [...queue, ...items];
      rev += 1;
      index ??= 0;
    },
    queue_play_next: ({ items }) => {
      queue = [...queue.slice(0, (index ?? -1) + 1), ...items, ...queue.slice((index ?? -1) + 1)];
      rev += 1;
      index ??= 0;
    },
    queue_remove: ({ index: gone }) => {
      queue = queue.filter((_, i) => i !== gone);
      if (index !== null && gone < index) index -= 1;
      if (queue.length === 0) index = null;
      rev += 1;
    },
    queue_reorder: ({ from, to }) => {
      const now = row();
      const items = [...queue];
      items.splice(to, 0, ...items.splice(from, 1));
      queue = items;
      index = now ? items.indexOf(now) : null;
      rev += 1;
    },
    queue_insert: ({ index: to, items }) => {
      queue = [...queue.slice(0, to), ...items, ...queue.slice(to)];
      if (index !== null && to <= index) index += items.length;
      rev += 1;
    },
    queue_clear_next: () => {
      queue = queue.slice(0, (index ?? -1) + 1);
      rev += 1;
    },
    remote_save_queue: ({ name }) => {
      own.unshift({ id: `oxitide:made-up-${own.length}`, name, about: "", at: Date.now(), rows: [...queue] });
      return ownDto(own[0]);
    },
    oxitide_playlist_add: ({ id, items }) => {
      const one = ownById(id);
      one.rows = [...one.rows, ...items];
      one.at = Date.now();
      return ownDto(one);
    },
    queue_jump: ({ index: to }) => start(to),
    set_favorite_track: ({ trackId, favorite }) => {
      if (favorite) hearts.add(trackId);
      else hearts.delete(trackId);
      send("favorite", { kind: "track", id: `tidal:${trackId}`, favorite });
    },
    set_favorite: ({ item: { kind, ref }, favorite }) => heartFile(kind, ref, favorite),
    set_favorite_album: () => {},
    set_favorite_artist: () => {},
    add_playlist_tracks: ({ trackIds }) => trackIds,
  };

  async function rpc(req, res) {
    let body = "";
    for await (const part of req) {
      body += part;
      if (body.length > 1_000_000) return json(res, 413, { ok: false, error: "too_large: too large" });
    }
    const { method, params } = JSON.parse(body);
    calls.push({ method, params });
    if (calls.length > 2000) calls.shift();
    await sleep(slow);
    const answer = reads[method] ?? writes[method];
    if (!answer) return json(res, 400, { ok: false, error: `unknown_method: ${method}` });
    try {
      json(res, 200, { ok: true, result: (await answer(params ?? {})) ?? null });
    } catch (e) {
      if (!(e instanceof Refused)) throw e;
      return json(res, 200, { ok: false, error: e.message });
    }
    if (writes[method]) tell();
  }

  function json(res, status, value) {
    res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
    res.end(JSON.stringify(value));
  }

  const server = createServer(async (req, res) => {
    const end = (status, body = "", headers = {}) => {
      res.writeHead(status, { "x-content-type-options": "nosniff", ...headers });
      res.end(body);
    };
    try {
      if (!PRIVATE.test(req.socket.remoteAddress ?? "")) return end(403);
      const url = new URL(req.url, "http://pc");
      if (req.method === "POST" && url.pathname === "/api/rpc") return await rpc(req, res);
      if (req.method === "POST" && url.pathname === "/api/pair") return json(res, 200, { ok: true, result: null });
      const told = req.method === "POST" && { "/measured": measured, "/tuned": tuned }[url.pathname];
      if (told) {
        let body = "";
        for await (const part of req) if ((body += part).length > 100_000) return end(413);
        await told(JSON.parse(body));
        return end(204);
      }
      if (req.method !== "GET") return end(405);
      if (url.pathname === "/api/events") {
        res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
        streams.add(res);
        res.on("close", () => streams.delete(res));
        return void res.write(`event: snapshot\nid: ${(eventId += 1)}\ndata: ${JSON.stringify(state())}\n\n`);
      }
      const art = url.pathname.match(/^\/api\/art\/(a[a-z2-7]{26})$/);
      if (art) {
        const size = Math.min(640, Math.max(16, Number(url.searchParams.get("s")) || 320));
        return end(200, paint(artNumber(art[1]), size), { "content-type": "image/png", "cache-control": "max-age=3600" });
      }
      if (url.pathname === "/") return end(302, "", { location: "/remote" });
      if (/^\/remote(\.html)?\/?$/.test(url.pathname)) {
        let page = await readFile(path.join(DIST, "remote.html"), "utf8");
        if (measured) page = page.replace("</body>", '<script src="/measure.js" defer></script></body>');
        if (tuned) page = page.replace("<head>", '<head><script src="/tune.js"></script>');
        loaded();
        return end(200, page, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", "content-security-policy": CSP });
      }
      if ((measured && url.pathname === "/measure.js") || (tuned && url.pathname === "/tune.js")) {
        return end(200, await readFile(path.join(HERE, url.pathname.slice(1))), { "content-type": "text/javascript", "cache-control": "no-store" });
      }
      const name = url.pathname.match(/^\/((?:assets\/)?[\w-][\w.-]*)$/)?.[1];
      const type = name && TYPES[path.extname(name)];
      const file = name && path.join(DIST, name);
      if (!type || !existsSync(file)) return end(404);
      end(200, await readFile(file), { "content-type": type, "cache-control": "no-cache" });
    } catch (e) {
      console.error(e);
      if (!res.headersSent) end(500);
    }
  });

  return {
    server,
    calls,
    state,
    /// Something changes at the PC: any of its state's fields (`{ coverShape: "sleeve" }`, `{ castDevice: "Den" }`).
    say: (fields) => {
      Object.assign(said, fields);
      tell();
    },
    /// These rows of the queue cannot play from now on.
    bar: (rows) => void (dead = rows),
    /// Somebody hearts one of its files there, or takes the heart away: `kind` is track, album or artist.
    heart: heartFile,
    /// Its playback stops with an error.
    fail: (code, message) => send("error", { code, message }),
    listen: (port = 0, host = "127.0.0.1") =>
      new Promise((resolve, reject) => {
        server.once("error", reject);
        server.listen(port, host, () => resolve(server.address().port));
      }),
    close: () => {
      clearInterval(beat);
      clearTimeout(passing);
      for (const res of streams) res.end();
      server.closeAllConnections();
      server.close();
    },
  };
}

/// What measure.js found, as a table.
export function table({ agent, screen, frame, parts }) {
  const rows = parts.map((p) => [p.name, p.perSecond, `${p.late} %`, `${p.worst} ms`, `${p.work} / ${p.workMost} ms`].map(String));
  const head = ["", "frames/s", "late", "slowest 1 %", "page's work, usual / most"];
  const wide = head.map((h, i) => Math.max(h.length, ...rows.map((row) => row[i].length)));
  const lines = [head, ...rows].map((row) => `  ${row.map((cell, i) => (i ? cell.padStart(wide[i]) : cell.padEnd(wide[i]))).join("   ")}`);
  return `${agent}\n${screen[0]} x ${screen[1]} at ${screen[2]}, a frame every ${frame} ms\n\n${lines.join("\n")}\n`;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2);
  const has = (name) => args.includes(name);
  const value = (name, otherwise) => (has(name) ? Number(args[args.indexOf(name) + 1]) : otherwise);
  if (!existsSync(path.join(DIST, "remote.html"))) {
    console.error("The phone page is not built. Run: npm --prefix ui run build");
    process.exit(1);
  }
  const loaded = () => console.log(`${new Date().toLocaleTimeString()}  the page was loaded`);
  const keep = path.join(tmpdir(), "phone-measured.jsonl");
  const measured = async (found) => {
    console.log(`\n${table(found)}\nAdded to ${keep}\n`);
    await appendFile(keep, `${JSON.stringify({ at: new Date().toISOString(), ...found })}\n`);
  };
  const tuned = async (at) => {
    console.log(`${new Date().toLocaleTimeString()}  ${Object.entries(at).map(([name, value]) => `${name} ${value}`).join("   ")}`);
    await writeFile(path.join(tmpdir(), "phone-tuned.json"), JSON.stringify(at));
  };
  const pc = createPc({
    tidal: !has("--no-tidal"), local: !has("--no-local"), empty: has("--empty"), sleeve: has("--sleeve"), fixed: has("--fixed"),
    slow: value("--slow", 40),
    loaded, measured: has("--measure") ? measured : null, tuned: has("--tune") ? tuned : null,
  });
  // Not 4190: browsers refuse it, as a mail protocol's port.
  const port = await pc.listen(value("--port", 4180), has("--lan") ? "0.0.0.0" : "127.0.0.1").catch((e) => {
    console.error(e.code === "EADDRINUSE" ? "That port is taken. Try another with --port." : e.message);
    process.exit(1);
  });
  if (!has("--lan")) console.log(`http://127.0.0.1:${port}/remote`);
  else {
    const own = Object.values(networkInterfaces()).flat().filter((a) => a.family === "IPv4" && !a.internal && PRIVATE.test(a.address));
    console.log("\nOn the phone (same Wi-Fi), open:\n");
    for (const a of own) console.log(`   http://${a.address}:${port}/remote`);
    console.log("\nThe music is made up and nothing is heard. If Windows asks whether Node.js may be reached from");
    console.log("the network, allow it. Ctrl+C stops it.\n");
  }
}

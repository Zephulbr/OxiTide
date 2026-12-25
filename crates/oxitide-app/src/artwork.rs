//! Cover fetch + palette cache for `analyze_cover` (spec §13: extraction
//! happens off the UI critical path, from already-decoded artwork bytes).
//! Fetch/decode failures propagate so the UI keeps its current colors instead
//! of resetting to brand teal (spec §5.2).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use oxitide_core::ArtRef;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;

use crate::local_art::LocalArt;
use crate::palette::{extract_palette, Palette, Room};

const ANALYSIS_SIZE: u32 = 160;
const EXTRACT_SIDE: u32 = 48;
/// Newest-N bound, mirroring `lyrics::CACHE_MAX_ENTRIES`; a palette entry is
/// tiny, but the unbounded map also made every save an O(n) full-file rewrite.
const PALETTE_MAX_ENTRIES: usize = 2_000;
/// Bump when `extract_palette`'s output changes: older files are discarded so
/// already-seen covers are refetched under the new rules.
const CACHE_VERSION: u32 = 7; // 6 → 7: the light room's accents are colours, not near-black
/// The version whose dark palettes are still right: only its light ones are dropped. 1.x
/// writes it, so refusing it would list the file as left out in the upgrade's notice.
const DARK_ONLY_VERSION: u32 = 6;

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct DiskCache {
    #[serde(default)]
    version: u32,
    palettes: HashMap<String, PaletteDto>,
}

/// `palettes.json`'s reader: another version does not read (but see
/// `DARK_ONLY_VERSION`), and the keys come
/// back as `<room>|<ArtRef>` (1.x's `<room>|<uuid>` included; an entry whose art
/// id does not read is dropped, this is only a cache).
pub(crate) fn parse_file(text: &str) -> Result<DiskCache, String> {
    let mut cache = serde_json::from_str::<DiskCache>(text).map_err(|error| error.to_string())?;
    match cache.version {
        CACHE_VERSION => {}
        DARK_ONLY_VERSION => cache.palettes.retain(|key, _| !key.starts_with("light|")),
        other => return Err(format!("unsupported version {other}")),
    }
    Ok(DiskCache {
        version: CACHE_VERSION,
        palettes: read_palettes(cache.palettes),
    })
}

/// The text the service writes for `palettes`.
pub(crate) fn encode_file(palettes: &HashMap<String, PaletteDto>) -> Result<String, String> {
    serde_json::to_string_pretty(&DiskCacheRef {
        version: CACHE_VERSION,
        palettes,
    })
    .map_err(|error| error.to_string())
}

impl DiskCache {
    pub(crate) fn palettes(&self) -> &HashMap<String, PaletteDto> {
        &self.palettes
    }
}

/// `preview`'s palettes plus the keys only `other` has, for the release build's
/// adoption of a preview root (`migrate.rs`, M7-D5).
pub(crate) fn fill_missing(preview: DiskCache, other: DiskCache) -> DiskCache {
    let mut palettes = preview.palettes;
    for (key, palette) in other.palettes {
        palettes.entry(key).or_insert(palette);
    }
    DiskCache {
        version: CACHE_VERSION,
        palettes,
    }
}

/// Borrowed view for serialization, so `save_disk` never clones the map.
#[derive(Serialize)]
struct DiskCacheRef<'a> {
    version: u32,
    palettes: &'a HashMap<String, PaletteDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteDto {
    pub primary: String,
    pub on_primary: String,
    pub secondary: String,
    pub tertiary: String,
    /// Added with the seek cap's backdrop wash; entries cached before it fail
    /// to parse once and the cache self-heals.
    pub backdrop: String,
    pub ceiling_l: f32,
    /// Unix seconds of the last fetch; pre-Phase-D entries default to 0 and
    /// prune first. Not part of the API surface.
    #[serde(default)]
    pub fetched_at: u64,
}

impl From<Palette> for PaletteDto {
    fn from(p: Palette) -> Self {
        Self {
            primary: p.primary,
            on_primary: p.on_primary,
            secondary: p.secondary,
            tertiary: p.tertiary,
            backdrop: p.backdrop,
            ceiling_l: p.ceiling_l,
            fetched_at: 0,
        }
    }
}
impl From<PaletteDto> for Palette {
    fn from(d: PaletteDto) -> Self {
        Self {
            primary: d.primary,
            on_primary: d.on_primary,
            secondary: d.secondary,
            tertiary: d.tertiary,
            backdrop: d.backdrop,
            ceiling_l: d.ceiling_l,
        }
    }
}

/// Materialize disk keys as canonical `<room>|<ArtRef>`. 1.x wrote the bare
/// dashed image id; anything unreadable is dropped.
fn read_palettes(palettes: HashMap<String, PaletteDto>) -> HashMap<String, PaletteDto> {
    palettes
        .into_iter()
        .filter_map(|(key, dto)| {
            let (room, art) = key.split_once('|')?;
            let art = ArtRef::from_legacy_str(art)?;
            Some((format!("{room}|{art}"), dto))
        })
        .collect()
}

/// The palette of an encoded cover: decoded, drawn small and extracted.
fn palette_from_bytes(bytes: &[u8], room: Room) -> Result<Palette, String> {
    let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let small = image::imageops::resize(
        &image.to_rgb8(),
        EXTRACT_SIDE,
        EXTRACT_SIDE,
        image::imageops::FilterType::Triangle,
    );
    let pixels: Vec<(u8, u8, u8)> = small.pixels().map(|p| (p[0], p[1], p[2])).collect();
    Ok(extract_palette(
        &pixels,
        EXTRACT_SIDE as usize,
        EXTRACT_SIDE as usize,
        room,
    ))
}

pub struct ArtworkService {
    http: reqwest::Client,
    base_url: String,
    memory: OnceLock<Mutex<HashMap<String, PaletteDto>>>,
    disk_path: PathBuf,
    /// The Local covers a `local:` palette is read from (V2-D30). Without it a
    /// local cover has no palette.
    local: Option<Arc<LocalArt>>,
}

impl ArtworkService {
    pub fn new(http: reqwest::Client, base_url: String, disk_path: PathBuf) -> Self {
        if let Some(parent) = disk_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            memory: OnceLock::new(),
            disk_path,
            local: None,
        }
    }

    /// Gives the service the Local covers, so a `local:` cover is analysed from
    /// its thumbnail.
    pub fn with_local_art(mut self, local: Arc<LocalArt>) -> Self {
        self.local = Some(local);
        self
    }

    /// The palette map, read from disk on first use so startup never parses it.
    /// Keys are canonical `<room>|<ArtRef>`; 1.x wrote `<room>|<uuid>`, and an
    /// entry whose art id cannot be read is dropped (this is only a cache).
    fn memory(&self) -> &Mutex<HashMap<String, PaletteDto>> {
        self.memory.get_or_init(|| {
            let memory = std::fs::read_to_string(&self.disk_path)
                .ok()
                .and_then(|text| parse_file(&text).ok())
                .map(|cache| cache.palettes)
                .unwrap_or_default();
            Mutex::new(memory)
        })
    }

    /// A cover's analysis URL, through the one artwork rule in
    /// `media_controls`: TIDAL image ids expand against `base`, TIDAL image
    /// URLs are taken as given, and anything else is never fetched. The phone
    /// remote can reach this, so no other host is ever fetched.
    fn url(base: &str, cover: &ArtRef) -> Option<String> {
        crate::media_controls::art_url(cover, ANALYSIS_SIZE, base)
    }

    /// `Err` means "no palette available right now" (artwork another source
    /// owns, HTTP error, or undecodable bytes): the caller keeps its current
    /// colors (spec §5.2).
    pub async fn palette(&self, cover: &ArtRef, room: Room) -> Result<Palette, String> {
        let key = format!("{}|{cover}", room.as_str());
        if let Some(hit) = self.memory().lock().unwrap().get(&key) {
            return Ok(hit.clone().into());
        }
        let palette = match self.fetch(cover, room).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("cover analysis failed for {cover}: {e}");
                return Err(e);
            }
        };
        let mut dto = PaletteDto::from(palette.clone());
        dto.fetched_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.memory().lock().unwrap().insert(key, dto);
        self.save_disk();
        Ok(palette)
    }

    async fn fetch(&self, cover: &ArtRef, room: Room) -> Result<Palette, String> {
        if cover.is_source(LOCAL_SOURCE_KEY) {
            return self.fetch_local(cover, room).await;
        }
        let url = Self::url(&self.base_url, cover)
            .ok_or_else(|| "no analysable artwork for this source".to_string())?;
        let bytes = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;
        palette_from_bytes(&bytes, room)
    }

    /// A local cover is analysed from its 160 px thumbnail, made from the library
    /// when it is not cached yet. The network is never asked. The file is read and
    /// decoded on the blocking pool.
    async fn fetch_local(&self, cover: &ArtRef, room: Room) -> Result<Palette, String> {
        let local = self
            .local
            .as_ref()
            .ok_or_else(|| "no local artwork service".to_string())?;
        let path = local
            .thumbnail_path(cover, ANALYSIS_SIZE)
            .await
            .map_err(|error| error.to_string())?;
        tauri::async_runtime::spawn_blocking(move || {
            let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
            palette_from_bytes(&bytes, room)
        })
        .await
        .map_err(|error| error.to_string())?
    }

    fn save_disk(&self) {
        let mut memory = self.memory().lock().unwrap();
        if memory.len() > PALETTE_MAX_ENTRIES {
            let mut entries: Vec<(String, PaletteDto)> = memory.drain().collect();
            entries.sort_by_key(|(_, dto)| std::cmp::Reverse(dto.fetched_at));
            entries.truncate(PALETTE_MAX_ENTRIES);
            memory.extend(entries);
        }
        let Ok(text) = encode_file(&memory) else {
            return;
        };
        let tmp = self.disk_path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &self.disk_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::fallback_palette;
    use crate::sources::local::testing::FakeLookup;
    use crate::sources::local::LocalSource;
    use oxitide_local::tags::art_ref;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const UUID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const COVER_PATH: &str = "/0f8fad5b/d9cb/469f/a165/70867728950e/160x160.jpg";

    fn art(text: &str) -> ArtRef {
        ArtRef::from_legacy_str(text).expect("test art ref")
    }

    fn png_bytes(color: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(8, 8, image::Rgb(color));
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        buf.into_inner()
    }

    fn service(server: &MockServer, dir: &std::path::Path) -> ArtworkService {
        ArtworkService::new(
            reqwest::Client::new(),
            server.uri(),
            dir.join("palettes.json"),
        )
    }

    fn temp_dir() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "oxitide-artwork-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn palette_dto(primary: &str) -> PaletteDto {
        PaletteDto {
            primary: primary.into(),
            on_primary: "#000000".into(),
            secondary: "#111111".into(),
            tertiary: "#222222".into(),
            backdrop: "#333333".into(),
            ceiling_l: 0.5,
            fetched_at: 0,
        }
    }

    fn write_palettes(path: &std::path::Path, entries: &[(&str, PaletteDto)]) {
        let mut palettes = std::collections::HashMap::new();
        for (key, dto) in entries {
            palettes.insert(key.to_string(), dto.clone());
        }
        let text = serde_json::to_string(&DiskCache {
            version: CACHE_VERSION,
            palettes,
        })
        .unwrap();
        std::fs::write(path, text).unwrap();
    }

    async fn mock_cover(server: &MockServer, expected: u64) {
        Mock::given(method("GET"))
            .and(path(COVER_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png_bytes([200, 30, 40])))
            .expect(expected)
            .mount(server)
            .await;
    }

    /// The constructor must not parse palettes.json; the first use loads what
    /// is on disk *at that moment*, including 1.x's `<room>|<uuid>` keys.
    #[tokio::test]
    async fn disk_palettes_load_lazily_on_first_use() {
        let server = MockServer::start().await;
        let dir = temp_dir();
        let path = dir.join("palettes.json");
        write_palettes(&path, &[(&format!("dark|{UUID}"), palette_dto("#aaaaaa"))]);
        let service = service(&server, &dir);
        write_palettes(&path, &[(&format!("dark|{UUID}"), palette_dto("#bbbbbb"))]);
        let palette = service.palette(&art(UUID), Room::Dark).await.unwrap();
        assert_eq!(palette.primary, "#bbbbbb");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 1.x keyed palettes by `<room>|<uuid>`; 2.0 keys them by
    /// `<room>|<ArtRef>` and reads both (V2-D34).
    #[tokio::test]
    async fn the_1x_and_the_ref_key_forms_both_load() {
        let server = MockServer::start().await;
        let dir = temp_dir();
        let path = dir.join("palettes.json");
        write_palettes(
            &path,
            &[
                (&format!("dark|{UUID}"), palette_dto("#aaaaaa")),
                (&format!("light|tidal:{UUID}"), palette_dto("#bbbbbb")),
            ],
        );
        let service = service(&server, &dir);
        assert_eq!(
            service
                .palette(&art(UUID), Room::Dark)
                .await
                .unwrap()
                .primary,
            "#aaaaaa"
        );
        assert_eq!(
            service
                .palette(&art(UUID), Room::Light)
                .await
                .unwrap()
                .primary,
            "#bbbbbb"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn fetches_and_extracts_a_real_cover() {
        let server = MockServer::start().await;
        mock_cover(&server, 1).await;
        let dir = temp_dir();
        let palette = service(&server, &dir)
            .palette(&art(UUID), Room::Dark)
            .await
            .unwrap();
        assert_ne!(palette.primary, fallback_palette(Room::Dark).primary);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The same cover fetched for both rooms must produce separate cache entries
    /// and different palettes (Review Focus 3/5).
    #[tokio::test]
    async fn rooms_cache_separately_and_extract_differently() {
        let server = MockServer::start().await;
        mock_cover(&server, 2).await;
        let dir = temp_dir();
        let service = service(&server, &dir);
        let dark = service.palette(&art(UUID), Room::Dark).await.unwrap();
        let light = service.palette(&art(UUID), Room::Light).await.unwrap();
        assert_ne!(dark.primary, light.primary);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A palette is written under the canonical `<room>|<ArtRef>` key.
    #[tokio::test]
    async fn fetched_palettes_are_written_with_the_art_ref_key() {
        let server = MockServer::start().await;
        mock_cover(&server, 1).await;
        let dir = temp_dir();
        service(&server, &dir)
            .palette(&art(UUID), Room::Dark)
            .await
            .unwrap();
        let text = std::fs::read_to_string(dir.join("palettes.json")).unwrap();
        let cache: DiskCache = serde_json::from_str(&text).unwrap();
        assert!(cache.palettes.contains_key(&format!("dark|tidal:{UUID}")));
        assert!(!cache.palettes.contains_key(&format!("dark|{UUID}")));

        // A fresh service reads the written key back without HTTP.
        let restarted = service(&MockServer::start().await, &dir);
        assert!(
            restarted.palette(&art(UUID), Room::Dark).await.is_ok(),
            "the written palette must load"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review Focus: offline / 404 / garbage propagate so the UI keeps its
    /// current colors instead of resetting to brand teal (spec §5.2).
    #[tokio::test]
    async fn failures_propagate_to_keep_the_current_colors() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let dir = temp_dir();
        let service = service(&server, &dir);
        assert!(service.palette(&art(UUID), Room::Dark).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Another source's artwork has no analysis path yet, so it never reaches
    /// the network (V2-D19).
    #[tokio::test]
    async fn another_sources_artwork_is_never_fetched() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let dir = temp_dir();
        let service = service(&server, &dir);
        assert!(service
            .palette(&ArtRef::parse("local:abc").unwrap(), Room::Dark)
            .await
            .is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_full_url_is_used_only_on_tidals_image_hosts() {
        let base = "https://resources.tidal.com/images";
        let upload = "https://resources.tidal.com/images/ab/cd/750x750.jpg";
        assert_eq!(
            ArtworkService::url(base, &art(upload)).as_deref(),
            Some(upload)
        );
        assert_eq!(
            ArtworkService::url(base, &art(UUID)).unwrap(),
            format!("{base}/0f8fad5b/d9cb/469f/a165/70867728950e/160x160.jpg")
        );
        let mix = "https://images.tidal.com/0/EIAFGIAF/CAEQ?token=abc";
        assert_eq!(ArtworkService::url(base, &art(mix)).as_deref(), Some(mix));
        // Any other host, scheme, source or path escape is never fetched.
        for other in [
            "https://evil.example/x.jpg",
            "http://192.168.1.1/admin",
            "https://resources.tidal.com.evil.example/x.jpg",
            "https://resources.tidal.com/images/../x",
        ] {
            assert_eq!(ArtworkService::url(base, &art(other)), None, "{other}");
        }
        assert_eq!(ArtworkService::url(base, &art("tidal:../../x")), None);
        assert_eq!(
            ArtworkService::url(base, &ArtRef::parse("local:abc").unwrap()),
            None
        );
    }

    #[tokio::test]
    async fn the_memory_cache_serves_repeats_without_http() {
        let server = MockServer::start().await;
        mock_cover(&server, 1).await;
        let dir = temp_dir();
        let service = service(&server, &dir);
        let first = service.palette(&art(UUID), Room::Dark).await.unwrap();
        let second = service.palette(&art(UUID), Room::Dark).await.unwrap();
        assert_eq!(first, second);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_disk_cache_survives_a_restart() {
        let server = MockServer::start().await;
        mock_cover(&server, 1).await;
        let dir = temp_dir();
        let first = service(&server, &dir)
            .palette(&art(UUID), Room::Dark)
            .await
            .unwrap();
        drop(server); // server gone; a fresh service must read the disk cache
        let second = service(&MockServer::start().await, &dir)
            .palette(&art(UUID), Room::Dark)
            .await
            .unwrap();
        assert_eq!(first, second);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A palette written before versioning (no `version` field) must be
    /// discarded so a change in the extraction rules reaches covers seen
    /// before the change.
    #[tokio::test]
    async fn stale_cache_entries_are_discarded_on_version_mismatch() {
        let server = MockServer::start().await;
        mock_cover(&server, 1).await;
        let dir = temp_dir();
        std::fs::write(
            dir.join("palettes.json"),
            r##"{"palettes":{"dark|0f8fad5b-d9cb-469f-a165-70867728950e":{"primary":"#ffffff","on_primary":"#000000","secondary":"#111111","tertiary":"#222222","backdrop":"#333333","ceiling_l":0.1}}}"##,
        )
        .unwrap();
        let palette = service(&server, &dir)
            .palette(&art(UUID), Room::Dark)
            .await
            .unwrap();
        assert_ne!(palette.primary, "#ffffff");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn unreadable_palette_entries_are_dropped() {
        let server = MockServer::start().await;
        let dir = temp_dir();
        let path = dir.join("palettes.json");
        write_palettes(
            &path,
            &[
                ("dark|not-an-art-id", palette_dto("#aaaaaa")),
                (&format!("dark|{UUID}"), palette_dto("#bbbbbb")),
            ],
        );
        let service = service(&server, &dir);
        let memory = service.memory().lock().unwrap();
        assert_eq!(memory.len(), 1, "the unreadable key is only a cache miss");
        assert!(memory.contains_key(&format!("dark|tidal:{UUID}")));
        drop(memory);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn pruning_keeps_the_newest_palettes() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .expect(0)
            .mount(&server)
            .await;
        let dir = temp_dir();
        let service = service(&server, &dir);
        {
            let mut memory = service.memory().lock().unwrap();
            for i in 0..(PALETTE_MAX_ENTRIES + 5) {
                let mut dto = palette_dto("#000000");
                dto.fetched_at = i as u64;
                memory.insert(format!("dark|tidal:uuid-{i:05}"), dto);
            }
        }
        service.save_disk();

        let memory = service.memory().lock().unwrap();
        assert_eq!(memory.len(), PALETTE_MAX_ENTRIES);
        assert!(
            memory.contains_key("dark|tidal:uuid-02004"),
            "the newest entry was pruned"
        );
        assert!(
            !memory.contains_key("dark|tidal:uuid-00000"),
            "the oldest entry survived"
        );
        drop(memory);
        let text = std::fs::read_to_string(dir.join("palettes.json")).unwrap();
        let cache: DiskCache = serde_json::from_str(&text).unwrap();
        assert_eq!(cache.palettes.len(), PALETTE_MAX_ENTRIES);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn old_palette_files_without_fetched_at_still_parse() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .expect(0)
            .mount(&server)
            .await;
        let dir = temp_dir();
        let path = dir.join("palettes.json");
        let text = format!(
            r##"{{"version":{CACHE_VERSION},"palettes":{{"dark|{UUID}":{{"primary":"#aaaaaa","on_primary":"#000000","secondary":"#111111","tertiary":"#222222","backdrop":"#333333","ceiling_l":0.5}}}}}}"##
        );
        std::fs::write(&path, text).unwrap();
        let palette = service(&server, &dir)
            .palette(&art(UUID), Room::Dark)
            .await
            .unwrap();
        assert_eq!(palette.primary, "#aaaaaa");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 1.x's file (version 6) keeps its dark palettes; its light accents were near-black.
    #[test]
    fn a_version_6_file_keeps_its_dark_palettes_only() {
        let entry = r##"{"primary":"#aaaaaa","on_primary":"#000000","secondary":"#111111","tertiary":"#222222","backdrop":"#333333","ceiling_l":0.5}"##;
        let of = |version: u32| {
            parse_file(&format!(
                r#"{{"version":{version},"palettes":{{"dark|{UUID}":{entry},"light|{UUID}":{entry}}}}}"#
            ))
        };
        let old = of(DARK_ONLY_VERSION).unwrap();
        assert_eq!(
            old.palettes().keys().collect::<Vec<_>>(),
            [&format!("dark|tidal:{UUID}")]
        );
        assert_eq!(of(CACHE_VERSION).unwrap().palettes().len(), 2);
        assert!(of(DARK_ONLY_VERSION - 1).is_err());
    }

    /// A JPEG of one colour, the form the thumbnail cache holds.
    fn jpeg_bytes(color: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(160, 160, image::Rgb(color));
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Jpeg)
            .unwrap();
        buf.into_inner()
    }

    /// A local cover is analysed from its cached 160 px thumbnail, and no request
    /// leaves the machine.
    #[tokio::test]
    async fn a_local_cover_is_analysed_from_its_cached_thumbnail_and_never_fetched() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png_bytes([1, 2, 3])))
            .expect(0)
            .mount(&server)
            .await;
        let dir = temp_dir();
        let cover = art_ref(b"a local cover");
        let cache = dir.join("art");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join(format!("{}-160.jpg", cover.id())),
            jpeg_bytes([200, 30, 40]),
        )
        .unwrap();
        let local = LocalArt::new(Arc::new(LocalSource::new(FakeLookup::with(vec![]))), &dir);
        let palette = service(&server, &dir)
            .with_local_art(Arc::new(local))
            .palette(&cover, Room::Dark)
            .await
            .unwrap();
        assert_ne!(palette.primary, fallback_palette(Room::Dark).primary);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// With no thumbnail and no library a local cover has no palette, and the
    /// network is still never asked.
    #[tokio::test]
    async fn a_local_cover_without_a_library_has_no_palette_and_is_never_fetched() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png_bytes([1, 2, 3])))
            .expect(0)
            .mount(&server)
            .await;
        let dir = temp_dir();
        let cover = art_ref(b"never indexed");
        let local = LocalArt::new(Arc::new(LocalSource::new(FakeLookup::with(vec![]))), &dir);
        let with_local = service(&server, &dir).with_local_art(Arc::new(local));
        assert!(with_local.palette(&cover, Room::Dark).await.is_err());
        assert!(service(&server, &dir)
            .palette(&cover, Room::Dark)
            .await
            .is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}

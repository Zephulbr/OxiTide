//! Local artwork (V2-D30): the `oxiart` protocol and the thumbnail cache.
//!
//! A Local cover is named by its content hash, `local:<id>`, and the webview
//! asks for it as `<id>/<size>`. `convertFileSrc` writes that separator as
//! `%2F`. A request never carries a path: the id is looked up in the Local
//! index, the file that holds the image is read, and the bytes are used only
//! when they hash to the id. The JPEG thumbnail is kept under `cache/art/`,
//! which is rebuilt from the library whenever it is missing.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Cursor, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;
use std::{fmt, num::NonZero};

use futures_util::FutureExt;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{ImageReader, Limits, RgbaImage};
use oxitide_core::ArtRef;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::catalog::LocalCatalog;
use oxitide_local::index::{ArtOrigin, LocalLocation};
use oxitide_local::tags::{art_ref, embedded_front_cover, folder_cover};
use tauri::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use tauri::http::{HeaderValue, Request, Response, StatusCode};
use tauri::UriSchemeResponder;
use tokio::sync::Semaphore;

use crate::fetched_art::ImageStore;
use crate::sources::local::LocalSource;

/// The protocol's name: `oxiart://localhost/<id>/<size>` on WebKitGTK, and
/// `http://oxiart.localhost/<id>%2F<size>` on WebView2.
pub const SCHEME: &str = "oxiart";

/// The thumbnail sizes: the UI's `CoverSize` steps (`ui/src/lib/artwork.ts`). 750 is
/// the artist hero's size (the one large size both TIDAL artist-picture families
/// have), and a Local artist's picture can be one of their covers.
pub const SIZES: [u32; 7] = [80, 160, 320, 480, 640, 750, 1280];

/// The cache may hold this many bytes of thumbnails when it is trimmed. Once it
/// is over the cap, startup trims it to 80 % of the cap, oldest first.
const CACHE_CAP_BYTES: u64 = 1 << 30;
const TRIM_TARGET_BYTES: u64 = CACHE_CAP_BYTES / 5 * 4;

/// How many copies of an image the index lists for a request. A folder image is one
/// file for every track in its folder, so this is more rows than files that are read.
const SOURCE_ROWS: u32 = 64;

/// How many files a request opens before it gives up. A copy whose file changed
/// since the scan is skipped, not served.
const SOURCE_READS: usize = 8;

/// Thumbnails are encoded at this JPEG quality.
const JPEG_QUALITY: u8 = 85;

/// The largest side a picture may have, and the most bytes its decoded pixels may take.
/// Embedded pictures come from arbitrary files, so a picture over either is refused
/// before its pixels are allocated. It is then a 404, like any picture that does not
/// decode.
const MAX_PICTURE_SIDE: u32 = 12_000;
const MAX_DECODE_BYTES: u64 = 256 * 1024 * 1024;

/// The length of an art id: `a`, then the unpadded base32 of an XXH3-128
/// digest. The scanner writes ids this way (`tags::art_ref`).
const ART_ID_LEN: usize = 27;

/// Why a thumbnail cannot be given. Each variant is one response status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtError {
    /// The ref is not a Local cover, or the size is not one of [`SIZES`]: 400.
    Invalid,
    /// No copy of the image holds bytes that hash to its id, or the bytes do not
    /// decode: 404.
    NotFound,
    /// The library is not open, or the cache cannot be written now: 503.
    Unavailable,
}

impl fmt::Display for ArtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ArtError::Invalid => "not a local cover at a thumbnail size",
            ArtError::NotFound => "no copy of the cover is in the library",
            ArtError::Unavailable => "the local library is not available",
        })
    }
}

/// What a trim removed, and what the thumbnails still hold.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Trim {
    pub temp_files: usize,
    pub thumbnails: usize,
    pub bytes_left: u64,
}

/// The Local artwork service: the thumbnail cache under `cache/art/` and the
/// open library the covers are read from.
pub struct LocalArt {
    source: Arc<LocalSource>,
    dir: PathBuf,
    /// Bounds the thumbnails made at once. A request waits for a permit before
    /// it decodes anything.
    generations: Arc<Semaphore>,
    /// The downloaded covers (V2-D44): an image no library file holds is looked for
    /// here, by the same hash.
    fetched: Option<ImageStore>,
}

impl LocalArt {
    /// `cache` is the identity's cache directory; the thumbnails go in its
    /// `art` folder.
    pub fn new(source: Arc<LocalSource>, cache: &Path) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, NonZero::get);
        Self::with_generations(source, cache.join("art"), generation_limit(cores))
    }

    fn with_generations(source: Arc<LocalSource>, dir: PathBuf, generations: usize) -> Self {
        Self {
            source,
            dir,
            generations: Arc::new(Semaphore::new(generations)),
            fetched: None,
        }
    }

    /// Serves the downloaded covers in `store` too.
    pub fn with_fetched(mut self, store: ImageStore) -> Self {
        self.fetched = Some(store);
        self
    }

    /// Startup housekeeping, logged. Every `.tmp` file goes, and the thumbnails
    /// are trimmed when they are over the cap. It must run before the library
    /// opens: until then no thumbnail is being written, so no temporary file is
    /// in use.
    pub fn trim(&self) {
        match trim_dir(&self.dir, CACHE_CAP_BYTES, TRIM_TARGET_BYTES) {
            Ok(trim) => tracing::info!(
                temp_files = trim.temp_files,
                thumbnails = trim.thumbnails,
                bytes = trim.bytes_left,
                "the cover thumbnail cache was trimmed"
            ),
            Err(error) => tracing::warn!("the cover thumbnail cache could not be trimmed: {error}"),
        }
    }

    /// The cached thumbnail of `art` at `size`, made from the library when it is
    /// not cached yet. A cached thumbnail is served without the library, since
    /// it was made from a copy that was checked then. The file appears under its
    /// name only by a rename, so a reader never sees a part-written file.
    pub async fn thumbnail_path(&self, art: &ArtRef, size: u32) -> Result<PathBuf, ArtError> {
        let path = self.path_for(art, size)?;
        let cached = path.clone();
        if on_blocking_pool(move || is_cached(&cached)).await? {
            return Ok(path);
        }
        let library = self.source.library().map_err(|_| ArtError::Unavailable)?;
        let sources = library
            .catalog
            .art_sources(art, SOURCE_ROWS)
            .await
            .map_err(|_| ArtError::Unavailable)?;
        if sources.is_empty() {
            return self.fetched_thumbnail(art, size, path).await;
        }
        let permit = Arc::clone(&self.generations)
            .acquire_owned()
            .await
            .map_err(|_| ArtError::Unavailable)?;
        let (art, target) = (art.clone(), path.clone());
        on_blocking_pool(move || {
            // The permit moves into the work: if the request is dropped while the
            // thumbnail is being made, the slot stays taken until the work ends.
            let _permit = permit;
            generate(&library.catalog, &sources, &art, size, &target)
        })
        .await?
        .map(|()| path)
    }

    /// The thumbnail of a downloaded cover no library file holds (V2-D44), made from
    /// the store's copy when it still hashes to `art`.
    async fn fetched_thumbnail(
        &self,
        art: &ArtRef,
        size: u32,
        path: PathBuf,
    ) -> Result<PathBuf, ArtError> {
        let Some(store) = self.fetched.clone() else {
            return Err(ArtError::NotFound);
        };
        let permit = Arc::clone(&self.generations)
            .acquire_owned()
            .await
            .map_err(|_| ArtError::Unavailable)?;
        let (art, target) = (art.clone(), path.clone());
        on_blocking_pool(move || {
            let _permit = permit;
            if is_cached(&target) {
                return Ok(());
            }
            let original = store.read(&art).ok_or(ArtError::NotFound)?;
            draw(&original, &art, size, &target)
        })
        .await?
        .map(|()| path)
    }

    /// The bytes of the JPEG thumbnail of `art` at `size`, made when it is not cached
    /// (what [`LocalArt::respond`] serves, for a caller that is not the webview: the
    /// phone remote's `/api/art`). The file is read on the blocking pool.
    pub async fn thumbnail_bytes(&self, art: &ArtRef, size: u32) -> Result<Vec<u8>, ArtError> {
        let path = self.thumbnail_path(art, size).await?;
        match on_blocking_pool(move || fs::read(path)).await? {
            Ok(bytes) => Ok(bytes),
            // Trimmed or replaced between the check and the read: ask again later.
            Err(_) => Err(ArtError::Unavailable),
        }
    }

    /// The cached thumbnail of `art` at `size`, when it is there. Nothing is made: the
    /// caller decides whether a thumbnail that is missing is worth waiting for.
    #[cfg(any(target_os = "linux", test))]
    pub async fn cached_path(&self, art: &ArtRef, size: u32) -> Option<PathBuf> {
        let path = self.path_for(art, size).ok()?;
        let cached = path.clone();
        on_blocking_pool(move || is_cached(&cached))
            .await
            .ok()?
            .then_some(path)
    }

    /// The protocol's answer to a request for `target`, the path and query as
    /// the webview sent them. Only `<id>/<size>` is answered; everything else
    /// is a 400 before any file is touched.
    pub async fn respond(&self, target: &str) -> Response<Vec<u8>> {
        let Some((art, size)) = parse_target(target) else {
            return status_response(StatusCode::BAD_REQUEST);
        };
        let path = match self.thumbnail_path(&art, size).await {
            Ok(path) => path,
            Err(ArtError::Invalid) => return status_response(StatusCode::BAD_REQUEST),
            Err(ArtError::NotFound) => return status_response(StatusCode::NOT_FOUND),
            Err(ArtError::Unavailable) => return status_response(StatusCode::SERVICE_UNAVAILABLE),
        };
        match on_blocking_pool(move || fs::read(path)).await {
            Ok(Ok(bytes)) => picture_response(bytes),
            // Trimmed or replaced between the check and the read: ask again later.
            _ => status_response(StatusCode::SERVICE_UNAVAILABLE),
        }
    }

    fn path_for(&self, art: &ArtRef, size: u32) -> Result<PathBuf, ArtError> {
        if !art.is_source(LOCAL_SOURCE_KEY) || !valid_id(art.id()) || !SIZES.contains(&size) {
            return Err(ArtError::Invalid);
        }
        Ok(self.dir.join(thumbnail_name(art.id(), size)))
    }
}

/// Answers one `oxiart` request. The webview's thread only spawns the answer:
/// the index read, the file reads and the decoding run on the async runtime and
/// its blocking pool. The responder is always answered, so a request cannot
/// hang: a panic in the answer is a 503.
pub fn answer(
    art: Option<Arc<LocalArt>>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let target = request
        .uri()
        .path_and_query()
        .map_or_else(String::new, |path| path.as_str().to_owned());
    tauri::async_runtime::spawn(async move {
        let response = match art {
            Some(art) => AssertUnwindSafe(art.respond(&target))
                .catch_unwind()
                .await
                .unwrap_or_else(|_| status_response(StatusCode::SERVICE_UNAVAILABLE)),
            None => status_response(StatusCode::SERVICE_UNAVAILABLE),
        };
        responder.respond(response);
    });
}

static SHARED: OnceLock<Arc<LocalArt>> = OnceLock::new();

/// Makes `covers` the Local covers of the media sessions. Their threads have no
/// app handle (`commands.rs` starts them), so startup installs the one service
/// here, once.
pub fn install(covers: Arc<LocalArt>) {
    let _ = SHARED.set(covers);
}

/// The installed Local covers, if startup installed them.
pub fn shared() -> Option<Arc<LocalArt>> {
    SHARED.get().cloned()
}

/// The phone remote's cover (`GET /api/art/<id>?s=<size>`): the JPEG thumbnail of
/// the Local image with this content hash. `id` and `size` must already be valid
/// (`valid_id`, `parse_size`); the image is looked up in the index by that hash,
/// never by a path, and nothing is read when no copy of it is indexed.
pub async fn remote_cover(id: &str, size: u32) -> crate::remote::ArtAnswer {
    use crate::remote::ArtAnswer;
    let Some(covers) = shared() else {
        return ArtAnswer::Unavailable;
    };
    let Ok(art) = ArtRef::new(LOCAL_SOURCE_KEY, id) else {
        return ArtAnswer::NotFound;
    };
    match covers.thumbnail_bytes(&art, size).await {
        Ok(bytes) => ArtAnswer::Found(bytes),
        Err(ArtError::Invalid | ArtError::NotFound) => ArtAnswer::NotFound,
        Err(ArtError::Unavailable) => ArtAnswer::Unavailable,
    }
}

/// The art and size a request names: `/<id>/<size>`, or `/<id>%2F<size>` as
/// `convertFileSrc` writes it. Nothing else names one: a query, an extra
/// segment, a bad escape or any character outside the id's alphabet all fail.
fn parse_target(target: &str) -> Option<(ArtRef, u32)> {
    let rest = target.strip_prefix('/')?;
    let (id, size) = rest
        .split_once('/')
        .or_else(|| rest.split_once("%2F"))
        .or_else(|| rest.split_once("%2f"))?;
    if !valid_id(id) {
        return None;
    }
    let size = parse_size(size)?;
    Some((ArtRef::new(LOCAL_SOURCE_KEY, id).ok()?, size))
}

/// Whether `id` has the form the scanner writes: `a`, then 26 characters of the
/// lower-case base32 alphabet.
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == ART_ID_LEN
        && id.strip_prefix('a').is_some_and(|rest| {
            rest.bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'2'..=b'7'))
        })
}

/// A size step in its canonical decimal form: `640`, not `0640` or `+640`.
pub(crate) fn parse_size(text: &str) -> Option<u32> {
    let size: u32 = text.parse().ok()?;
    (size.to_string() == text && SIZES.contains(&size)).then_some(size)
}

fn thumbnail_name(id: &str, size: u32) -> String {
    format!("{id}-{size}.jpg")
}

/// The id and size of a thumbnail's file name, when the cache writes that name.
fn parse_thumbnail_name(name: &str) -> Option<(&str, u32)> {
    let stem = name.strip_suffix(".jpg")?;
    let (id, size) = stem.rsplit_once('-')?;
    let size = parse_size(size)?;
    valid_id(id).then_some((id, size))
}

/// `min(4, max(1, cores / 2))`: the thumbnails made at once.
fn generation_limit(cores: usize) -> usize {
    (cores / 2).clamp(1, 4)
}

/// Makes `target`, a thumbnail of `art` at `size`: finds a copy of the image in
/// the library, checks its hash, draws it at `size` and writes it. It runs on the
/// blocking pool while its caller holds a generation permit.
fn generate(
    catalog: &LocalCatalog,
    sources: &[LocalLocation],
    art: &ArtRef,
    size: u32,
    target: &Path,
) -> Result<(), ArtError> {
    // A request that was waiting for a permit may find the thumbnail made meanwhile.
    if is_cached(target) {
        return Ok(());
    }
    let original = original_bytes(catalog, sources, art).ok_or(ArtError::NotFound)?;
    draw(&original, art, size, target)
}

/// Draws `original`, the bytes of `art`, at `size` and writes the thumbnail to `target`.
fn draw(original: &[u8], art: &ArtRef, size: u32, target: &Path) -> Result<(), ArtError> {
    let jpeg = render(original, size).map_err(|error| {
        tracing::warn!("the cover {art} does not decode: {error}");
        ArtError::NotFound
    })?;
    write_thumbnail(target, &jpeg).map_err(|error| {
        tracing::warn!(
            "the cover thumbnail {} could not be written: {error}",
            target.display()
        );
        ArtError::Unavailable
    })
}

/// The bytes of `art`: those of the first copy whose file yields them, in the index's
/// order. A folder image is one file for every track in its folder, so each folder is
/// read once and its repeats cost nothing. At most `SOURCE_READS` files are opened.
fn original_bytes(
    catalog: &LocalCatalog,
    sources: &[LocalLocation],
    art: &ArtRef,
) -> Option<Vec<u8>> {
    let mut folders = HashSet::new();
    let mut reads = 0;
    for location in sources {
        let Some(origin) = location.art_origin else {
            continue;
        };
        if origin == ArtOrigin::Folder {
            let folder = (
                location.root.volume.as_str().to_owned(),
                location.root.path_in_volume.clone(),
                folder_of(&location.relative_path).to_owned(),
            );
            if !folders.insert(folder) {
                continue;
            }
        }
        if reads == SOURCE_READS {
            break;
        }
        reads += 1;
        let Some(file) = catalog.art_file(location) else {
            continue;
        };
        let bytes = match origin {
            ArtOrigin::Embedded => embedded_front_cover(&file)
                .ok()
                .flatten()
                .map(|cover| cover.data),
            ArtOrigin::Folder => file
                .parent()
                .and_then(folder_cover)
                .and_then(|image| fs::read(image).ok()),
        };
        if let Some(bytes) = bytes.filter(|bytes| art_ref(bytes) == *art) {
            return Some(bytes);
        }
    }
    None
}

/// The folder a stored relative path lies in; `""` for a file at the root.
fn folder_of(relative: &str) -> &str {
    relative.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The JPEG thumbnail of `original`: its longer side is `size` when it is larger,
/// it is never enlarged, and transparency is drawn over black.
pub(crate) fn render(original: &[u8], size: u32) -> Result<Vec<u8>, image::ImageError> {
    let mut reader = ImageReader::new(Cursor::new(original)).with_guessed_format()?;
    reader.limits(decode_limits());
    let decoded = reader.decode()?;
    let (width, height) = fit(decoded.width(), decoded.height(), size);
    let mut jpeg = Vec::new();
    // A picture already in 8-bit RGB or RGBA is never copied: an alpha picture is
    // flattened in place. Any other colour model is converted once.
    if decoded.color().has_alpha() {
        let mut picture = decoded.into_rgba8();
        flatten_on_black(&mut picture);
        if (width, height) != picture.dimensions() {
            picture = imageops::resize(&picture, width, height, FilterType::Lanczos3);
        }
        JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY).encode_image(&picture)?;
    } else {
        let mut picture = decoded.into_rgb8();
        if (width, height) != picture.dimensions() {
            picture = imageops::resize(&picture, width, height, FilterType::Lanczos3);
        }
        JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY).encode_image(&picture)?;
    }
    Ok(jpeg)
}

/// The limits every cover is decoded under (see [`MAX_PICTURE_SIDE`]).
fn decode_limits() -> Limits {
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(MAX_PICTURE_SIDE);
    limits.max_image_height = Some(MAX_PICTURE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    limits
}

/// Draws transparency over black, in place: each colour channel is scaled by its
/// pixel's alpha, and the pixel becomes opaque. The JPEG cannot hold alpha, and
/// `to_rgb8` would keep whatever colour a transparent pixel holds.
fn flatten_on_black(picture: &mut RgbaImage) {
    for pixel in picture.pixels_mut() {
        let [red, green, blue, alpha] = pixel.0;
        let alpha = u16::from(alpha);
        let over_black = |channel: u8| ((u16::from(channel) * alpha + 127) / 255) as u8;
        pixel.0 = [over_black(red), over_black(green), over_black(blue), 255];
    }
}

/// The size a picture is drawn at: its longer side is `size` when it is larger,
/// and the other side keeps the ratio. A picture at or below `size` keeps its
/// own size, and a side is never less than one pixel.
fn fit(width: u32, height: u32, size: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= size {
        return (width, height);
    }
    let scale = |side: u32| -> u32 {
        let scaled =
            (u64::from(side) * u64::from(size) + u64::from(longest) / 2) / u64::from(longest);
        u32::try_from(scaled).unwrap_or(u32::MAX).max(1)
    };
    (scale(width), scale(height))
}

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `target` through a temporary file of its own. The data is
/// synced before the rename: a crash after the rename must not leave a truncated
/// thumbnail under a name whose URL is immutable. Two workers that make the same
/// thumbnail never share a temporary file, and a rename puts the finished file
/// under its name in one step.
fn write_thumbnail(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let temp = temp_path(target);
    let written = write_synced(&temp, bytes).and_then(|()| fs::rename(&temp, target));
    match written {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            // Another worker finished the same thumbnail first. Its file was put
            // there by a rename, so it is complete and it is the answer.
            if is_cached(target) {
                Ok(())
            } else {
                Err(error)
            }
        }
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Whether the cache holds a thumbnail at `path`. An empty file is not one: a
/// crash can leave a name with no bytes behind, and that thumbnail is made again.
fn is_cached(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
}

/// A temporary name no other worker in this process shares: the target's name,
/// the process id and a sequence number, ending in `.tmp`.
fn temp_path(target: &Path) -> PathBuf {
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut name = target.as_os_str().to_owned();
    name.push(format!(".{}-{sequence}.tmp", std::process::id()));
    PathBuf::from(name)
}

/// Removes every `.tmp` file in `dir`. When the thumbnails hold more than `cap`
/// bytes, it removes the oldest-modified ones until they hold at most `target`.
/// Only names the cache writes are removed as thumbnails, so anything else in
/// `dir` is left alone.
fn trim_dir(dir: &Path, cap: u64, target: u64) -> io::Result<Trim> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Trim::default()),
        Err(error) => return Err(error),
    };
    let mut trim = Trim::default();
    let mut thumbnails = Vec::new();
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        if name.ends_with(".tmp") {
            if fs::remove_file(&path).is_ok() {
                trim.temp_files += 1;
            }
        } else if parse_thumbnail_name(name).is_some() {
            let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
            thumbnails.push((modified, path, metadata.len()));
        }
    }
    let mut total: u64 = thumbnails.iter().map(|(_, _, len)| *len).sum();
    if total > cap {
        thumbnails.sort();
        for (_, path, len) in thumbnails {
            if total <= target {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                trim.thumbnails += 1;
            }
        }
    }
    trim.bytes_left = total;
    Ok(trim)
}

/// Runs `work` on Tauri's blocking pool. A task that panics is `Unavailable`.
async fn on_blocking_pool<T, F>(work: F) -> Result<T, ArtError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| ArtError::Unavailable)
}

fn picture_response(body: Vec<u8>) -> Response<Vec<u8>> {
    let mut response = Response::new(body);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    // The URL names the image by its hash, so the bytes behind it never change.
    response.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static("max-age=31536000, immutable"),
    );
    response
}

/// Answers with a PNG that `make` prepares off the main thread, or with 404 (Glass's wallpaper on
/// Linux). Its address changes with it, but nothing keeps it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn answer_picture(
    responder: UriSchemeResponder,
    make: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
) {
    tauri::async_runtime::spawn_blocking(move || {
        let mut response = status_response(StatusCode::NOT_FOUND);
        if let Some(picture) = make() {
            *response.status_mut() = StatusCode::OK;
            *response.body_mut() = picture;
            let png = HeaderValue::from_static("image/png");
            response.headers_mut().insert(CONTENT_TYPE, png);
        }
        responder.respond(response);
    });
}

/// An answer without a picture. It is not cached: the same request may succeed
/// once the library is open or the file is back.
fn status_response(code: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = code;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::time::{Duration, SystemTime};

    use image::{DynamicImage, GenericImageView, ImageFormat, Rgb, RgbImage, Rgba};
    use oxitide_local::index::{Index, LocationKey, NewLocation, OpenStatus};
    use oxitide_local::volume::{LibraryRoot, VolumeKind};

    use super::*;
    use crate::sources::local::testing::{drive, folder, FakeLookup, USB};
    use crate::sources::local::LocalLibrary;

    /// A temp folder the test removes when it ends. Nothing here touches the
    /// app's data or cache folders.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("oxitide-local-art-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn cache(&self) -> PathBuf {
            self.0.join("cache")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn encoded(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    fn png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        encoded(
            DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb(color))),
            ImageFormat::Png,
        )
    }

    fn jpeg(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        encoded(
            DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb(color))),
            ImageFormat::Jpeg,
        )
    }

    /// The size of a JPEG, after checking that it is one.
    fn jpeg_size(bytes: &[u8]) -> (u32, u32) {
        assert_eq!(image::guess_format(bytes).unwrap(), ImageFormat::Jpeg);
        image::load_from_memory(bytes).unwrap().dimensions()
    }

    fn write_file(scratch: &Scratch, relative: &str, bytes: &[u8]) {
        let path = scratch.0.join("mount").join("Music").join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn write_aged(path: &Path, len: usize, modified: SystemTime) {
        fs::write(path, vec![0u8; len]).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    /// A Local source whose one library folder, `Music`, is on a mounted volume.
    /// Returns the source with its library attached, and the index behind it.
    fn open_library(scratch: &Scratch) -> (Arc<LocalSource>, Arc<Index>) {
        let mount = scratch.0.join("mount");
        fs::create_dir_all(mount.join("Music")).unwrap();
        let lookup = FakeLookup::with(vec![drive(
            USB,
            mount.to_str().unwrap(),
            VolumeKind::Internal,
        )]);
        let source = Arc::new(LocalSource::new(lookup.clone()));
        let index = Arc::new(Index::open(scratch.0.join("local.db")).unwrap().index);
        let catalog =
            LocalCatalog::new(Arc::clone(&index), lookup, vec![folder(USB, "Music")]).unwrap();
        source.attach(LocalLibrary { catalog }, OpenStatus::Ready);
        (source, index)
    }

    /// Indexes `Music/<relative>` with an image, as a scan does.
    fn index_file(index: &Index, relative: &str, art: Option<(ArtRef, ArtOrigin)>) {
        let root: LibraryRoot = folder(USB, "Music");
        index
            .add_location(NewLocation {
                location: LocationKey {
                    root,
                    relative_path: relative.to_owned(),
                },
                size: 10,
                mtime: 1,
                tags: Default::default(),
                art: art.map(|(art, origin)| oxitide_local::index::LocationArt {
                    art,
                    origin,
                    size: 10,
                }),
            })
            .unwrap();
    }

    /// A folder with a cover image and one track, indexed with that image.
    fn album_with_cover(scratch: &Scratch, index: &Index, album: &str, cover: &[u8]) -> ArtRef {
        let art = art_ref(cover);
        write_file(scratch, &format!("{album}/cover.jpg"), cover);
        write_file(scratch, &format!("{album}/01.flac"), b"audio");
        index_file(
            index,
            &format!("{album}/01.flac"),
            Some((art.clone(), ArtOrigin::Folder)),
        );
        art
    }

    fn art_for(art: &ArtRef, size: u32) -> String {
        format!("/{}/{size}", art.id())
    }

    #[test]
    fn targets_name_only_an_exact_id_and_a_size_step() {
        // The id comes from the real encoder, so its length is never hand-derived.
        let id = art_ref(b"cover").id().to_owned();
        assert_eq!(id.len(), ART_ID_LEN);
        let (art, size) = parse_target(&format!("/{id}/640")).expect("an exact target");
        assert_eq!((art.id(), size), (id.as_str(), 640));
        assert!(parse_target(&format!("/{id}%2F1280")).is_some());
        assert!(parse_target(&format!("/{id}%2f80")).is_some());
        for size in SIZES {
            assert!(parse_target(&format!("/{id}/{size}")).is_some(), "{size}");
        }

        let refused = [
            format!("/{id}/100"),
            format!("/{id}/0640"),
            format!("/{id}/+640"),
            format!("/{id}/"),
            format!("/{id}"),
            format!("/{id}/640/"),
            format!("/{id}/640/x"),
            format!("/{id}//640"),
            format!("/{id}/640?x=1"),
            format!("/{id}/640#x"),
            format!("/{id}/640 "),
            format!("/{id}/640%00"),
            format!("/{id}%2F640%2F"),
            format!("/{id}%2F"),
            format!("{id}/640"),
            format!("/{}/640", &id[..26]),
            format!("/{}X/640", &id[..26]),
            format!("/{}/640", id.to_uppercase()),
            format!("/b{}/640", &id[1..]),
            format!("/{}%2/640", &id[..10]),
            "/..%2F..%2Fsecrets/640".to_owned(),
            format!("/../{id}/640"),
            format!("/{id}\\640"),
            "/a/640".to_owned(),
            "/".to_owned(),
            String::new(),
        ];
        for target in refused {
            assert!(parse_target(&target).is_none(), "{target} was accepted");
        }
    }

    #[test]
    fn thumbnail_names_round_trip_and_nothing_else_parses() {
        let id = art_ref(b"name").id().to_owned();
        assert_eq!(
            parse_thumbnail_name(&thumbnail_name(&id, 1280)),
            Some((id.as_str(), 1280))
        );
        assert_eq!(parse_thumbnail_name(&format!("{id}-100.jpg")), None);
        assert_eq!(parse_thumbnail_name(&format!("{id}-640.png")), None);
        assert_eq!(parse_thumbnail_name(&format!("{id}-640.jpg.1-2.tmp")), None);
        assert_eq!(parse_thumbnail_name("notes.jpg"), None);
    }

    /// `png(1, 1, …)` with its IHDR size changed: the header claims more pixels than the
    /// stream holds. The chunk's CRC is recomputed, so only the size is wrong.
    fn png_claiming(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = png(1, 1, [9, 9, 9]);
        // The signature is 8 bytes; IHDR is length (4), type (4), data (13), CRC (4).
        assert_eq!(&bytes[12..16], b"IHDR");
        bytes[16..20].copy_from_slice(&width.to_be_bytes());
        bytes[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc32(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&crc.to_be_bytes());
        bytes
    }

    /// The CRC-32 that PNG chunks carry.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn a_picture_wider_than_the_limit_is_refused_before_it_is_decoded() {
        let error = render(&png(MAX_PICTURE_SIDE + 1, 1, [40, 40, 40]), 160).unwrap_err();
        assert!(matches!(error, image::ImageError::Limits(_)), "{error}");
    }

    /// Each side is within the limit, but the RGB pixels they imply are over the
    /// budget. The stream holds one pixel, so only the limit can refuse it.
    #[test]
    fn a_picture_whose_pixels_exceed_the_budget_is_refused_before_it_is_allocated() {
        let (width, height) = (12_000, 11_000);
        assert!(u64::from(width) * u64::from(height) * 3 > MAX_DECODE_BYTES);
        let error = render(&png_claiming(width, height), 160).unwrap_err();
        assert!(matches!(error, image::ImageError::Limits(_)), "{error}");
    }

    #[test]
    fn a_picture_over_the_limits_is_a_404_like_any_undecodable_one() {
        let scratch = Scratch::new("over-limits");
        let (source, index) = open_library(&scratch);
        let cover = png(MAX_PICTURE_SIDE + 1, 1, [40, 40, 40]);
        let art = album_with_cover(&scratch, &index, "Album", &cover);
        let covers = LocalArt::with_generations(source, scratch.cache().join("art"), 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(covers.respond(&art_for(&art, 160)));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.headers()[CACHE_CONTROL].to_str().unwrap(),
            "no-store"
        );
    }

    #[test]
    fn a_thumbnail_is_drawn_at_the_longer_side_and_never_enlarged() {
        assert_eq!(fit(1000, 500, 320), (320, 160));
        assert_eq!(fit(500, 1000, 320), (160, 320));
        assert_eq!(fit(100, 50, 640), (100, 50), "smaller than the size");
        assert_eq!(fit(640, 640, 640), (640, 640));
        assert_eq!(fit(3000, 1500, 1280), (1280, 640));
        assert_eq!(fit(3000, 1, 80), (80, 1), "a side is never below one pixel");

        assert_eq!(
            jpeg_size(&render(&png(1000, 500, [200, 40, 40]), 320).unwrap()),
            (320, 160)
        );
        assert_eq!(
            jpeg_size(&render(&png(100, 50, [10, 200, 10]), 640).unwrap()),
            (100, 50)
        );
        assert_eq!(
            jpeg_size(&render(&jpeg(400, 800, [1, 2, 3]), 160).unwrap()),
            (80, 160)
        );
        assert!(render(b"not an image", 160).is_err());
    }

    #[test]
    fn transparency_is_drawn_over_black_not_left_as_the_pixel_colour() {
        // Left half transparent white, right half opaque white.
        let mut image = RgbaImage::new(16, 16);
        for (x, _, pixel) in image.enumerate_pixels_mut() {
            *pixel = if x < 8 {
                Rgba([255, 255, 255, 0])
            } else {
                Rgba([255, 255, 255, 255])
            };
        }
        let jpeg = render(
            &encoded(DynamicImage::ImageRgba8(image), ImageFormat::Png),
            80,
        )
        .unwrap();
        let decoded = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        let mean = |x0: u32, x1: u32| -> u32 {
            let mut total = 0u32;
            for x in x0..x1 {
                for y in 0..16 {
                    total += u32::from(decoded.get_pixel(x, y)[0]);
                }
            }
            total / ((x1 - x0) * 16)
        };
        assert!(mean(0, 8) < 40, "transparent pixels drew {}", mean(0, 8));
        assert!(mean(8, 16) > 215, "opaque pixels drew {}", mean(8, 16));
    }

    #[test]
    fn generations_are_half_the_cores_between_one_and_four() {
        for (cores, limit) in [(1, 1), (2, 1), (3, 1), (4, 2), (8, 4), (16, 4), (64, 4)] {
            assert_eq!(generation_limit(cores), limit, "{cores} cores");
        }
    }

    #[test]
    fn trim_removes_temp_files_and_the_oldest_thumbnails_down_to_the_target() {
        let scratch = Scratch::new("trim");
        let dir = scratch.0.clone();
        let id = art_ref(b"trim").id().to_owned();
        let now = SystemTime::now();
        let hours = |count: u64| now - Duration::from_secs(count * 3600);
        for (age, size) in [(4, 320), (3, 480), (2, 640), (1, 1280)] {
            write_aged(&dir.join(format!("{id}-{size}.jpg")), 1000, hours(age));
        }
        write_aged(&dir.join(format!("{id}-80.jpg.1-2.tmp")), 10, now);
        write_aged(&dir.join("notes.txt"), 500, hours(9));

        let trim = trim_dir(&dir, 3500, 2000).unwrap();
        assert_eq!(
            trim,
            Trim {
                temp_files: 1,
                thumbnails: 2,
                bytes_left: 2000
            }
        );
        assert!(
            !dir.join(format!("{id}-320.jpg")).exists(),
            "the oldest went first"
        );
        assert!(!dir.join(format!("{id}-480.jpg")).exists());
        assert!(dir.join(format!("{id}-640.jpg")).exists());
        assert!(dir.join(format!("{id}-1280.jpg")).exists());
        assert!(
            dir.join("notes.txt").exists(),
            "a file the cache did not write stays"
        );
    }

    #[test]
    fn trim_leaves_a_cache_under_the_cap_and_a_missing_folder_alone() {
        let scratch = Scratch::new("under-cap");
        let id = art_ref(b"small").id().to_owned();
        write_aged(
            &scratch.0.join(format!("{id}-160.jpg")),
            1000,
            SystemTime::now(),
        );
        let trim = trim_dir(&scratch.0, 3500, 2000).unwrap();
        assert_eq!(
            trim,
            Trim {
                temp_files: 0,
                thumbnails: 0,
                bytes_left: 1000
            }
        );
        assert_eq!(
            trim_dir(&scratch.0.join("absent"), 3500, 2000).unwrap(),
            Trim::default()
        );
    }

    #[test]
    fn a_folder_cover_is_served_as_a_jpeg_with_the_cache_headers() {
        let scratch = Scratch::new("folder");
        let (source, index) = open_library(&scratch);
        let cover = jpeg(600, 300, [30, 90, 200]);
        let art = album_with_cover(&scratch, &index, "Album", &cover);
        let covers = LocalArt::with_generations(source, scratch.cache().join("art"), 2);

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(covers.respond(&art_for(&art, 320)));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[CONTENT_TYPE].to_str().unwrap(),
            "image/jpeg"
        );
        assert_eq!(
            response.headers()[CACHE_CONTROL].to_str().unwrap(),
            "max-age=31536000, immutable"
        );
        assert_eq!(jpeg_size(response.body()), (320, 160));
        assert!(scratch
            .cache()
            .join("art")
            .join(thumbnail_name(art.id(), 320))
            .is_file());
    }

    /// The phone remote's route (`/api/art`) gets the same thumbnail as a caller that
    /// is not the webview: by hash and size, from the index, and nothing for a hash
    /// the index does not know or a size that is not a step.
    #[test]
    fn a_cover_is_given_as_bytes_for_the_phone_only_when_the_index_holds_it() {
        let scratch = Scratch::new("bytes");
        let (source, index) = open_library(&scratch);
        let cover = jpeg(600, 300, [30, 90, 200]);
        let art = album_with_cover(&scratch, &index, "Album", &cover);
        let covers = LocalArt::with_generations(source, scratch.cache().join("art"), 2);

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let bytes = runtime.block_on(covers.thumbnail_bytes(&art, 160)).unwrap();
        assert_eq!(jpeg_size(&bytes), (160, 80));
        // A hash no copy holds is not found; a size that is not a step is invalid.
        let unknown = ArtRef::new(LOCAL_SOURCE_KEY, "aabcdefghijklmnopqrstuvwxy2").unwrap();
        assert_eq!(
            runtime.block_on(covers.thumbnail_bytes(&unknown, 160)),
            Err(ArtError::NotFound)
        );
        assert_eq!(
            runtime.block_on(covers.thumbnail_bytes(&art, 100)),
            Err(ArtError::Invalid)
        );
        let tidal = ArtRef::new("tidal", "660f113b-e63f-4c2b-a021-33350ca6948b").unwrap();
        assert_eq!(
            runtime.block_on(covers.thumbnail_bytes(&tidal, 160)),
            Err(ArtError::Invalid),
            "never a TIDAL ref"
        );
    }

    #[test]
    fn the_answers_without_a_picture_are_400_404_and_503_and_never_cached() {
        let scratch = Scratch::new("codes");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cover = art_ref(b"cover");

        // No library open yet: a cover that is not cached has to wait for it.
        let closed = LocalArt::with_generations(
            Arc::new(LocalSource::new(FakeLookup::with(vec![]))),
            scratch.cache().join("art"),
            1,
        );
        assert_eq!(
            runtime.block_on(closed.respond("/nope")).status(),
            StatusCode::BAD_REQUEST
        );
        let waiting = runtime.block_on(closed.respond(&art_for(&cover, 320)));
        assert_eq!(waiting.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            waiting.headers()[CACHE_CONTROL].to_str().unwrap(),
            "no-store"
        );

        // Open, and the image is not in it.
        let (source, _index) = open_library(&scratch);
        let open = LocalArt::with_generations(source, scratch.cache().join("art"), 1);
        let missing = runtime.block_on(open.respond(&art_for(&cover, 320)));
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            missing.headers()[CACHE_CONTROL].to_str().unwrap(),
            "no-store"
        );
        assert_eq!(
            runtime.block_on(open.respond("/a/999")).status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn an_empty_leftover_thumbnail_is_made_again() {
        let scratch = Scratch::new("empty");
        let (source, index) = open_library(&scratch);
        let cover = jpeg(400, 200, [60, 60, 200]);
        let art = album_with_cover(&scratch, &index, "Album", &cover);
        let cache = scratch.cache().join("art");
        fs::create_dir_all(&cache).unwrap();
        // A crash left the name behind with no bytes in it.
        fs::write(cache.join(thumbnail_name(art.id(), 160)), b"").unwrap();
        let covers = LocalArt::with_generations(source, cache.clone(), 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(covers.respond(&art_for(&art, 160)));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(jpeg_size(response.body()), (160, 80));
        assert!(
            fs::metadata(cache.join(thumbnail_name(art.id(), 160)))
                .unwrap()
                .len()
                > 0
        );
    }

    /// The cached path is found when the file is there, and nothing is made when it is
    /// not: the library here is closed, so a made thumbnail would have to come from it.
    #[test]
    fn a_cached_thumbnail_is_found_and_nothing_is_made_for_a_missing_one() {
        let scratch = Scratch::new("cached-path");
        let cache = scratch.cache().join("art");
        fs::create_dir_all(&cache).unwrap();
        let cover = art_ref(b"found");
        let covers = LocalArt::with_generations(
            Arc::new(LocalSource::new(FakeLookup::with(vec![]))),
            cache.clone(),
            1,
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert_eq!(runtime.block_on(covers.cached_path(&cover, 640)), None);

        let path = cache.join(thumbnail_name(cover.id(), 640));
        fs::write(&path, jpeg(64, 64, [1, 2, 3])).unwrap();
        assert_eq!(
            runtime.block_on(covers.cached_path(&cover, 640)),
            Some(path)
        );

        // An empty leftover is not a cached thumbnail, and a size that is no step has none.
        fs::write(cache.join(thumbnail_name(cover.id(), 160)), b"").unwrap();
        assert_eq!(runtime.block_on(covers.cached_path(&cover, 160)), None);
        assert_eq!(runtime.block_on(covers.cached_path(&cover, 100)), None);
    }

    /// A cover looked up for an album (V2-D44) is in no library file: it is served from
    /// the store of downloaded covers, by the same hash, and only by a service that has
    /// the store.
    #[test]
    fn a_downloaded_cover_no_file_holds_is_served_from_the_store() {
        let scratch = Scratch::new("fetched");
        let (source, _index) = open_library(&scratch);
        let store = ImageStore::new(scratch.0.join("fetched-art"));
        let art = store.save(&jpeg(500, 500, [1, 2, 3])).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let without = LocalArt::with_generations(Arc::clone(&source), scratch.cache().join("a"), 1);
        assert_eq!(
            runtime
                .block_on(without.respond(&art_for(&art, 320)))
                .status(),
            StatusCode::NOT_FOUND
        );
        let covers =
            LocalArt::with_generations(source, scratch.cache().join("b"), 1).with_fetched(store);
        let response = runtime.block_on(covers.respond(&art_for(&art, 320)));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(jpeg_size(response.body()), (320, 320));
    }

    #[test]
    fn a_cached_thumbnail_is_served_without_the_library() {
        let scratch = Scratch::new("cached");
        let cache = scratch.cache().join("art");
        fs::create_dir_all(&cache).unwrap();
        let cover = art_ref(b"cached");
        fs::write(
            cache.join(thumbnail_name(cover.id(), 160)),
            jpeg(160, 80, [5, 5, 5]),
        )
        .unwrap();
        let closed = LocalArt::with_generations(
            Arc::new(LocalSource::new(FakeLookup::with(vec![]))),
            cache,
            1,
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(closed.respond(&art_for(&cover, 160)));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(jpeg_size(response.body()), (160, 80));
    }

    #[test]
    fn a_copy_whose_file_changed_is_skipped_and_a_later_copy_is_served() {
        let scratch = Scratch::new("mismatch");
        let (source, index) = open_library(&scratch);
        let cover = jpeg(300, 300, [9, 9, 9]);
        let art = album_with_cover(&scratch, &index, "A", &cover);
        // The same image in a second folder, indexed with the same hash.
        write_file(&scratch, "B/cover.jpg", &cover);
        write_file(&scratch, "B/01.flac", b"audio");
        index_file(&index, "B/01.flac", Some((art.clone(), ArtOrigin::Folder)));
        // A's image is replaced after the scan: its row still names the old hash.
        write_file(&scratch, "A/cover.jpg", &jpeg(300, 300, [200, 0, 0]));

        let covers = LocalArt::with_generations(source, scratch.cache().join("art"), 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(covers.respond(&art_for(&art, 160)));
        assert_eq!(response.status(), StatusCode::OK, "B still holds the image");
        assert_eq!(jpeg_size(response.body()), (160, 160));

        write_file(&scratch, "B/cover.jpg", &jpeg(300, 300, [0, 200, 0]));
        let stale = runtime.block_on(covers.respond(&art_for(&art, 480)));
        assert_eq!(
            stale.status(),
            StatusCode::NOT_FOUND,
            "no copy holds the image any more"
        );
    }

    /// Nine tracks in one folder share its image, which changed after the scan. The
    /// first copies in path order are all in that folder, so they must not use up the
    /// reads: the tenth copy, in another folder, still holds the image.
    #[test]
    fn a_folder_that_changed_does_not_use_up_the_reads_for_the_other_folders() {
        let scratch = Scratch::new("folder-budget");
        let (source, index) = open_library(&scratch);
        let cover = jpeg(300, 300, [9, 9, 9]);
        let art = art_ref(&cover);
        write_file(&scratch, "A/cover.jpg", &cover);
        for track in 1..=9 {
            let relative = format!("A/{track:02}.flac");
            write_file(&scratch, &relative, b"a");
            index_file(&index, &relative, Some((art.clone(), ArtOrigin::Folder)));
        }
        write_file(&scratch, "B/cover.jpg", &cover);
        write_file(&scratch, "B/01.flac", b"b");
        index_file(&index, "B/01.flac", Some((art.clone(), ArtOrigin::Folder)));
        write_file(&scratch, "A/cover.jpg", &jpeg(300, 300, [200, 0, 0]));

        let covers = LocalArt::with_generations(source, scratch.cache().join("art"), 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(covers.respond(&art_for(&art, 160)));
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "folder B still holds the image"
        );
        assert_eq!(jpeg_size(response.body()), (160, 160));
    }

    /// `tone-a.flac` from the local crate's fixtures, with `cover` as its front
    /// picture. The picture block follows STREAMINFO, which stays first, as the FLAC
    /// format requires. The audio is the fixture's own.
    fn flac_with_cover(cover: &[u8]) -> Vec<u8> {
        let fixture = fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../oxitide-local/tests/fixtures/tone-a.flac"
        ))
        .unwrap();
        assert_eq!(&fixture[..4], b"fLaC");
        let info_end = 8
            + (usize::from(fixture[5]) << 16
                | usize::from(fixture[6]) << 8
                | usize::from(fixture[7]));
        let streaminfo_was_last = fixture[4] & 0x80 != 0;
        let (width, height) = image::load_from_memory(cover).unwrap().dimensions();
        let mime = b"image/png";

        let mut picture = Vec::new();
        picture.extend(3u32.to_be_bytes()); // front cover
        picture.extend((mime.len() as u32).to_be_bytes());
        picture.extend(mime);
        picture.extend(0u32.to_be_bytes()); // no description
        picture.extend(width.to_be_bytes());
        picture.extend(height.to_be_bytes());
        picture.extend(24u32.to_be_bytes()); // colour depth
        picture.extend(0u32.to_be_bytes()); // not indexed
        picture.extend((cover.len() as u32).to_be_bytes());
        picture.extend(cover);

        let mut flac = b"fLaC".to_vec();
        flac.push(fixture[4] & 0x7f);
        flac.extend(&fixture[5..info_end]);
        flac.push(if streaminfo_was_last { 0x80 } else { 0x00 } | 6);
        flac.extend(&(picture.len() as u32).to_be_bytes()[1..]);
        flac.extend(picture);
        flac.extend(&fixture[info_end..]);
        flac
    }

    #[test]
    fn an_embedded_picture_is_served_and_an_edited_one_is_not() {
        let scratch = Scratch::new("embedded");
        let (source, index) = open_library(&scratch);
        let cover = png(60, 40, [10, 160, 90]);
        let art = art_ref(&cover);
        write_file(&scratch, "Album/01.flac", &flac_with_cover(&cover));
        index_file(
            &index,
            "Album/01.flac",
            Some((art.clone(), ArtOrigin::Embedded)),
        );

        let covers = LocalArt::with_generations(source, scratch.cache().join("art"), 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = runtime.block_on(covers.respond(&art_for(&art, 320)));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            jpeg_size(response.body()),
            (60, 40),
            "a picture smaller than the size is not enlarged"
        );

        // The file now holds another picture; its row still names the old hash.
        write_file(
            &scratch,
            "Album/01.flac",
            &flac_with_cover(&png(60, 40, [200, 0, 0])),
        );
        let edited = runtime.block_on(covers.respond(&art_for(&art, 480)));
        assert_eq!(edited.status(), StatusCode::NOT_FOUND);
    }

    /// Eight workers write one thumbnail at once. Each has a temporary file of its
    /// own, and whichever rename lands last, one complete file is left and no
    /// temporary survives.
    #[test]
    fn eight_workers_writing_one_thumbnail_leave_one_complete_file() {
        let scratch = Scratch::new("writers");
        let cache = scratch.cache().join("art");
        let target = cache.join(thumbnail_name(art_ref(b"writers").id(), 80));
        let bytes = jpeg(80, 40, [1, 1, 1]);
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let (target, bytes) = (target.clone(), bytes.clone());
                std::thread::spawn(move || write_thumbnail(&target, &bytes))
            })
            .collect();
        for worker in workers {
            worker
                .join()
                .unwrap()
                .expect("every worker finishes its thumbnail");
        }
        assert_eq!(fs::read(&target).unwrap(), bytes);
        let names: Vec<String> = fs::read_dir(&cache)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec![thumbnail_name(art_ref(b"writers").id(), 80)]);
    }

    #[test]
    fn two_requests_for_one_thumbnail_both_succeed_and_leave_one_file() {
        let scratch = Scratch::new("concurrent");
        let (source, index) = open_library(&scratch);
        let cover = jpeg(900, 600, [70, 20, 160]);
        let art = album_with_cover(&scratch, &index, "Album", &cover);
        let cache = scratch.cache().join("art");
        let covers = Arc::new(LocalArt::with_generations(source, cache.clone(), 4));

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let target = art_for(&art, 480);
        let (first, second) = runtime
            .block_on(async { tokio::join!(covers.respond(&target), covers.respond(&target)) });
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(second.status(), StatusCode::OK);
        let names: Vec<String> = fs::read_dir(&cache)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![thumbnail_name(art.id(), 480)],
            "one file, no temporary"
        );
    }
}

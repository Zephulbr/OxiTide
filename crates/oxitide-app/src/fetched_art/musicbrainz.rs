//! Album covers from MusicBrainz and the Cover Art Archive (V2-D44).
//!
//! The album is looked up as a MusicBrainz release group by its title and artist; a
//! result counts only when its title and artist credit match the local album's (the
//! loose keys of `tags::matching`). Its front cover then comes from the Cover Art
//! Archive. MusicBrainz asks clients to identify themselves and to send at most one
//! request a second; this client does both. Nothing is sent but the album's title and
//! artist.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use oxitide_local::index::WantedAlbum;
use oxitide_local::tags::{match_key, title_key};
use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::StatusCode;
use serde_json::Value;
use tokio::sync::Mutex;

use super::{CoverLookup, Found, Unavailable};

/// The services' addresses.
pub const MUSICBRAINZ_API: &str = "https://musicbrainz.org/ws/2";
pub const COVER_ART_ARCHIVE: &str = "https://coverartarchive.org";

/// MusicBrainz allows one request a second on average; a little more keeps clear of it.
const API_SPACING: Duration = Duration::from_millis(1_100);
/// The lowest search score a release group may have.
const MIN_SCORE: u64 = 90;
const SEARCH_LIMIT: u32 = 5;
/// How many matching release groups are tried for a cover.
const CANDIDATES: usize = 3;
/// The largest cover accepted; the 500 px thumbnail is far below it.
const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;

/// What the client sends as its `User-Agent`: the app and where it comes from, as
/// MusicBrainz asks. It names the project, never the user.
fn user_agent() -> String {
    format!(
        "OxiTide/{} ( https://github.com/Zephulbr/OxiTide )",
        env!("CARGO_PKG_VERSION")
    )
}

/// The MusicBrainz and Cover Art Archive client.
pub struct MusicBrainzCovers {
    http: reqwest::Client,
    api: String,
    covers: String,
    spacing: Duration,
    last_call: Mutex<Option<Instant>>,
}

impl MusicBrainzCovers {
    /// A client for the real services.
    pub fn new(http: reqwest::Client) -> Self {
        Self::with_endpoints(http, MUSICBRAINZ_API, COVER_ART_ARCHIVE, API_SPACING)
    }

    /// A client for other addresses (tests point it at a mock server).
    pub fn with_endpoints(
        http: reqwest::Client,
        api: &str,
        covers: &str,
        spacing: Duration,
    ) -> Self {
        Self {
            http,
            api: api.trim_end_matches('/').to_owned(),
            covers: covers.trim_end_matches('/').to_owned(),
            spacing,
            last_call: Mutex::new(None),
        }
    }

    /// Waits until the next MusicBrainz call keeps the spacing.
    async fn pace(&self) {
        let mut last = self.last_call.lock().await;
        if let Some(previous) = *last {
            let due = previous + self.spacing;
            let now = Instant::now();
            if due > now {
                tokio::time::sleep(due - now).await;
            }
        }
        *last = Some(Instant::now());
    }

    /// The release groups MusicBrainz finds for `title` by `artist`, best first,
    /// that match both.
    async fn release_groups(&self, title: &str, artist: &str) -> Result<Vec<String>, Unavailable> {
        self.pace().await;
        let query = format!(
            "releasegroup:\"{}\" AND artist:\"{}\"",
            quoted(title),
            quoted(artist)
        );
        let response = self
            .http
            .get(format!("{}/release-group", self.api))
            .query(&[
                ("query", query.as_str()),
                ("fmt", "json"),
                ("limit", &SEARCH_LIMIT.to_string()),
            ])
            .header(USER_AGENT, user_agent())
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| Unavailable(format!("MusicBrainz: {error}")))?;
        if !response.status().is_success() {
            return Err(Unavailable(format!(
                "MusicBrainz answered {}",
                response.status()
            )));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| Unavailable(format!("MusicBrainz: {error}")))?;
        Ok(matching_groups(&body, title, artist))
    }

    /// The front cover of release group `id`, or `None` when the archive has none.
    async fn front_cover(&self, id: &str) -> Result<Option<Vec<u8>>, Unavailable> {
        let response = self
            .http
            .get(format!("{}/release-group/{id}/front-500", self.covers))
            .header(USER_AGENT, user_agent())
            .send()
            .await
            .map_err(|error| Unavailable(format!("Cover Art Archive: {error}")))?;
        match response.status() {
            status if status.is_success() => {}
            StatusCode::NOT_FOUND => return Ok(None),
            status => {
                return Err(Unavailable(format!("Cover Art Archive answered {status}")));
            }
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_COVER_BYTES as u64)
        {
            return Ok(None);
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| Unavailable(format!("Cover Art Archive: {error}")))?;
        let is_picture = matches!(
            image::guess_format(&bytes),
            Ok(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP)
        );
        Ok((is_picture && bytes.len() <= MAX_COVER_BYTES).then(|| bytes.to_vec()))
    }
}

#[async_trait]
impl CoverLookup for MusicBrainzCovers {
    async fn album_cover(&self, album: &WantedAlbum) -> Result<Found<Vec<u8>>, Unavailable> {
        let Some(artist) = album
            .artist
            .as_deref()
            .filter(|name| !match_key(name).is_empty())
        else {
            return Ok(Found::NoMatch);
        };
        if title_key(&album.title).is_empty() {
            return Ok(Found::NoMatch);
        }
        for group in self
            .release_groups(&album.title, artist)
            .await?
            .into_iter()
            .take(CANDIDATES)
        {
            if let Some(cover) = self.front_cover(&group).await? {
                return Ok(Found::Match {
                    value: cover,
                    matched_by: "musicbrainz: title and artist",
                });
            }
        }
        Ok(Found::NoMatch)
    }
}

/// `text` inside a Lucene phrase: only the quote and the backslash need escaping.
fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The ids of the release groups in a search answer whose score, title and artist
/// credit match, in the answer's order.
fn matching_groups(body: &Value, title: &str, artist: &str) -> Vec<String> {
    let title = title_key(title);
    let artist = match_key(artist);
    let Some(groups) = body.get("release-groups").and_then(Value::as_array) else {
        return Vec::new();
    };
    groups
        .iter()
        .filter(|group| score(group) >= MIN_SCORE)
        .filter(|group| {
            group
                .get("title")
                .and_then(Value::as_str)
                .is_some_and(|candidate| title_key(candidate) == title)
        })
        .filter(|group| credit_matches(group, &artist))
        .filter_map(|group| group.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

/// A search score, which MusicBrainz has sent both as a number and as a string.
fn score(group: &Value) -> u64 {
    match group.get("score") {
        Some(Value::Number(number)) => number.as_u64().unwrap_or(0),
        Some(Value::String(text)) => text.parse().unwrap_or(0),
        _ => 0,
    }
}

/// Whether the group's artist credit is `artist`: the whole credit as written
/// ("Simon & Garfunkel"), or one of the credited names.
fn credit_matches(group: &Value, artist: &str) -> bool {
    let Some(credits) = group.get("artist-credit").and_then(Value::as_array) else {
        return false;
    };
    let mut whole = String::new();
    for credit in credits {
        let name = credit
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let canonical = credit
            .get("artist")
            .and_then(|artist| artist.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if match_key(name) == artist || match_key(canonical) == artist {
            return true;
        }
        whole.push_str(name);
        whole.push_str(
            credit
                .get("joinphrase")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
    }
    match_key(&whole) == artist
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{header_regex, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn album(title: &str, artist: Option<&str>) -> WantedAlbum {
        WantedAlbum {
            id: "album".into(),
            title: title.into(),
            artist: artist.map(str::to_owned),
        }
    }

    fn covers(server: &MockServer) -> MusicBrainzCovers {
        MusicBrainzCovers::with_endpoints(
            reqwest::Client::new(),
            &format!("{}/ws/2", server.uri()),
            &server.uri(),
            Duration::ZERO,
        )
    }

    fn jpeg() -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::new(4, 4))
            .write_to(&mut bytes, image::ImageFormat::Jpeg)
            .unwrap();
        bytes.into_inner()
    }

    fn group(id: &str, score: Value, title: &str, credit: Value) -> Value {
        json!({ "id": id, "score": score, "title": title, "artist-credit": credit })
    }

    #[test]
    fn a_group_counts_with_a_high_score_the_same_title_and_the_artist() {
        let simon = json!([
            { "name": "Simon", "joinphrase": " & ", "artist": { "name": "Paul Simon" } },
            { "name": "Garfunkel", "artist": { "name": "Art Garfunkel" } }
        ]);
        let body = json!({ "release-groups": [
            group("low", json!(60), "Bookends", simon.clone()),
            group("other-title", json!(100), "Bridge Over Troubled Water", simon.clone()),
            group("other-artist", json!(100), "Bookends", json!([{ "name": "Someone" }])),
            group("whole", json!("100"), "Bookends (Remastered)", simon.clone()),
            group("one-name", json!(95), "Bookends", json!([{ "name": "Garfunkel" }]))
        ]});
        assert_eq!(
            matching_groups(&body, "Bookends", "Simon & Garfunkel"),
            vec!["whole".to_owned()]
        );
        assert_eq!(
            matching_groups(&body, "Bookends", "Garfunkel"),
            vec!["whole".to_owned(), "one-name".to_owned()]
        );
        assert!(matching_groups(&json!({}), "Bookends", "Garfunkel").is_empty());
        assert_eq!(quoted(r#"Say "Hi" \o/"#), r#"Say \"Hi\" \\o/"#);
    }

    /// The search names the app, the first group has no cover and the second has one.
    #[tokio::test]
    async fn the_first_matching_group_with_a_front_cover_gives_it() {
        let server = MockServer::start().await;
        let credit = json!([{ "name": "Kansas" }]);
        Mock::given(method("GET"))
            .and(path("/ws/2/release-group"))
            .and(query_param("fmt", "json"))
            .and(query_param(
                "query",
                "releasegroup:\"Leftoverture\" AND artist:\"Kansas\"",
            ))
            .and(header_regex("user-agent", r"^OxiTide/\S+ \( https://"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "release-groups": [
                    group("no-cover", json!(100), "Leftoverture", credit.clone()),
                    group("with-cover", json!(100), "Leftoverture", credit)
                ]})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/release-group/no-cover/front-500"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let cover = jpeg();
        Mock::given(method("GET"))
            .and(path("/release-group/with-cover/front-500"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(cover.clone()),
            )
            .mount(&server)
            .await;

        match covers(&server)
            .album_cover(&album("Leftoverture", Some("Kansas")))
            .await
            .unwrap()
        {
            Found::Match { value, .. } => assert_eq!(value, cover),
            Found::NoMatch => panic!("the second group has a cover"),
        }
    }

    #[tokio::test]
    async fn no_artist_no_group_or_a_non_picture_is_no_match_and_a_503_is_unavailable() {
        let server = MockServer::start().await;
        let client = covers(&server);
        assert!(matches!(
            client.album_cover(&album("Untitled", None)).await.unwrap(),
            Found::NoMatch
        ));

        Mock::given(method("GET"))
            .and(path("/ws/2/release-group"))
            .and(query_param(
                "query",
                "releasegroup:\"Nothing\" AND artist:\"Nobody\"",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "release-groups": [] })))
            .mount(&server)
            .await;
        assert!(matches!(
            client
                .album_cover(&album("Nothing", Some("Nobody")))
                .await
                .unwrap(),
            Found::NoMatch
        ));

        Mock::given(method("GET"))
            .and(path("/ws/2/release-group"))
            .and(query_param(
                "query",
                "releasegroup:\"Text\" AND artist:\"Band\"",
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "release-groups": [
                    group("text", json!(100), "Text", json!([{ "name": "Band" }]))
                ]})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/release-group/text/front-500"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"<html>".to_vec()))
            .mount(&server)
            .await;
        assert!(matches!(
            client
                .album_cover(&album("Text", Some("Band")))
                .await
                .unwrap(),
            Found::NoMatch
        ));

        Mock::given(method("GET"))
            .and(path("/ws/2/release-group"))
            .and(query_param(
                "query",
                "releasegroup:\"Busy\" AND artist:\"Band\"",
            ))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        assert!(client
            .album_cover(&album("Busy", Some("Band")))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn calls_to_musicbrainz_keep_their_spacing() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ws/2/release-group"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "release-groups": [] })))
            .mount(&server)
            .await;
        let client = MusicBrainzCovers::with_endpoints(
            reqwest::Client::new(),
            &format!("{}/ws/2", server.uri()),
            &server.uri(),
            Duration::from_millis(150),
        );
        let started = Instant::now();
        for _ in 0..3 {
            client.album_cover(&album("A", Some("B"))).await.unwrap();
        }
        assert!(started.elapsed() >= Duration::from_millis(300));
    }
}

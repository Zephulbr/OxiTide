//! TIDAL's v2 home feed (`home/feed/static`), read for the two things the v1
//! `pages/home` lacks: the Rewind link (a `DEEP_LINK` shortcut to the
//! year-in-review site) and the "Your listening history" mixes (all-time,
//! yearly and monthly). The feed is a list of heterogeneous modules; anything
//! unrecognised is skipped, so a new module or item type never fails it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::TidalClient;
use crate::error::Result;
use crate::pages::PageItem;

/// The module holding the listening-history mixes, and its View all page.
const HISTORY_MODULE: &str = "HISTORY_MIXES";
const HISTORY_VIEW_ALL: &str = "home/pages/HISTORY_MIXES/view-all";

/// The parts of the v2 home feed Home shows. Both are absent outside their
/// season or on a new account; Home hides what is missing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HomeExtras {
    #[serde(default)]
    pub rewind: Option<RewindLink>,
    /// The feed's listening-history row (TIDAL shows ten).
    #[serde(default)]
    pub history: Vec<PageItem>,
}

/// The Rewind shortcut: a `https://rewind.tidal.com/…` page for the browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RewindLink {
    /// TIDAL's label ("Rewind 2026"); the UI prefers its own with `year`.
    pub title: String,
    pub url: String,
    /// The year the link reviews, from its path (`/2026/…`).
    #[serde(default)]
    pub year: Option<u16>,
    /// The shortcut carries no art; this is the matching yearly history mix's
    /// cover (the same Rewind artwork TIDAL's own tile shows).
    #[serde(default)]
    pub artwork: Option<String>,
}

/// The v2 home endpoints answer 400 without a locale. Titles the feed sends
/// (mix names) stay English like the rest of TIDAL's catalogue text; the
/// labels Home draws around them are the app's own.
fn feed_params() -> Vec<(&'static str, String)> {
    vec![
        ("deviceType", "BROWSER".into()),
        ("platform", "WEB".into()),
        ("locale", "en_US".into()),
    ]
}

impl TidalClient {
    /// The Rewind link and the listening-history row from the v2 home feed.
    pub async fn home_extras(&self) -> Result<HomeExtras> {
        let raw: Value = self.get_v2("home/feed/static", &feed_params()).await?;
        Ok(extras_from_feed(&raw))
    }

    /// Every listening-history mix (the row's View all): all-time, then each
    /// year and its months, newest first.
    pub async fn history_mixes(&self) -> Result<Vec<PageItem>> {
        let raw: Value = self.get_v2(HISTORY_VIEW_ALL, &feed_params()).await?;
        Ok(history_mixes_from(&raw)
            .into_iter()
            .map(|mix| mix.item)
            .collect())
    }
}

/// A Rewind page on TIDAL's own Rewind host; the opener capability allows no
/// other origin for it.
pub fn is_rewind_url(url: &str) -> bool {
    url.strip_prefix("https://rewind.tidal.com/")
        .is_some_and(|rest| {
            !rest.is_empty() && url.len() <= 400 && !url.chars().any(char::is_whitespace)
        })
}

/// The reviewed year: the link's first path segment when it is a year.
fn rewind_year(url: &str) -> Option<u16> {
    let rest = url.strip_prefix("https://rewind.tidal.com/")?;
    let segment = rest.split(['/', '?', '#']).next()?;
    (segment.len() == 4 && segment.bytes().all(|b| b.is_ascii_digit()))
        .then(|| segment.parse().ok())
        .flatten()
}

struct HistoryMix {
    item: PageItem,
    mix_type: String,
    mix_date: String,
}

fn extras_from_feed(raw: &Value) -> HomeExtras {
    let modules = raw
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mixes = modules
        .iter()
        .find(|module| str_at(module, "moduleId") == Some(HISTORY_MODULE))
        .map(history_mixes_from)
        .unwrap_or_default();
    let rewind = modules
        .iter()
        .filter(|module| str_at(module, "type") == Some("SHORTCUT_LIST"))
        .flat_map(module_items)
        .find_map(rewind_link)
        .map(|mut link| {
            link.artwork = link.year.and_then(|year| {
                let year = year.to_string();
                mixes
                    .iter()
                    .find(|mix| mix.mix_type == "HISTORY_YEARLY_MIX" && mix.mix_date == year)
                    .and_then(|mix| mix.item.artwork.clone())
            });
            link
        });
    HomeExtras {
        rewind,
        history: mixes.into_iter().map(|mix| mix.item).collect(),
    }
}

fn module_items(module: &Value) -> &[Value] {
    module
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// `{type: "DEEP_LINK", data: {title, url, externalUrl: true}}` pointing at
/// the Rewind host. Other deep links (`tidal://my-collection/tracks`) are not
/// Rewind and are skipped.
fn rewind_link(item: &Value) -> Option<RewindLink> {
    if str_at(item, "type") != Some("DEEP_LINK") {
        return None;
    }
    let data = item.get("data")?;
    let url = str_at(data, "url").filter(|url| is_rewind_url(url))?;
    let title = str_at(data, "title")
        .map(str::trim)
        .filter(|title| !title.is_empty())?;
    Some(RewindLink {
        title: title.to_string(),
        url: url.to_string(),
        year: rewind_year(url),
        artwork: None,
    })
}

/// The `MIX` entries of a module or a View all page (both list them under
/// `items` as `{type, data}`).
fn history_mixes_from(container: &Value) -> Vec<HistoryMix> {
    module_items(container)
        .iter()
        .filter(|entry| str_at(entry, "type") == Some("MIX"))
        .filter_map(|entry| history_mix(entry.get("data")?))
        .collect()
}

fn history_mix(data: &Value) -> Option<HistoryMix> {
    let id = str_at(data, "id").filter(|id| !id.is_empty())?;
    let text = |key: &str| {
        data.pointer(&format!("/{key}/text"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    let title = text("titleTextInfo").or_else(|| str_at(data, "title").map(str::to_string))?;
    let item = PageItem {
        id: id.to_string(),
        title,
        subtitle: text("subtitleTextInfo"),
        item_type: "MIX".into(),
        artwork: mix_artwork(data),
        artists: Vec::new(),
        duration: None,
        explicit: None,
        audio_quality: None,
        album_title: None,
        release_type: None,
        api_path: None,
        artist_refs: Vec::new(),
        url: None,
    };
    Some(HistoryMix {
        item,
        mix_type: str_at(data, "type").unwrap_or_default().to_string(),
        mix_date: str_at(data, "mixDate").unwrap_or_default().to_string(),
    })
}

/// `mixImages: [{size, url}]`, absolute https urls; MEDIUM (533 px) suits a
/// card, then LARGE, then SMALL.
fn mix_artwork(data: &Value) -> Option<String> {
    let images = data.get("mixImages")?.as_array()?;
    ["MEDIUM", "LARGE", "SMALL"].iter().find_map(|size| {
        images
            .iter()
            .find(|image| str_at(image, "size") == Some(size))
            .and_then(|image| str_at(image, "url"))
            .filter(|url| url.starts_with("https://") && url.len() <= 2048)
            .map(str::to_string)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::SessionInfo;
    use crate::token_store::{MemoryStore, TokenSet};
    use serde_json::json;
    use std::sync::Arc;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const REWIND_URL: &str =
        "https://rewind.tidal.com/2026/00000000-0000-4000-8000-000000000000?src=app&lang=en_US";

    fn client(server: &MockServer) -> TidalClient {
        TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            SessionInfo {
                session_id: "s".into(),
                country_code: "GR".into(),
                user_id: 1,
            },
            TokenSet {
                access_token: "AT".into(),
                refresh_token: Some("RT".into()),
                token_type: "Bearer".into(),
                expires_at: None,
            },
            Arc::new(MemoryStore::default()),
        )
    }

    fn mix(id: &str, kind: &str, date: &str, title: &str, image: &str) -> Value {
        json!({"type": "MIX", "following": false, "data": {
            "type": kind, "id": id, "mixDate": date,
            "mixImages": [
                {"size": "SMALL", "url": format!("{image}_267.jpg"), "width": 267, "height": 267},
                {"size": "MEDIUM", "url": format!("{image}_533.jpg"), "width": 533, "height": 533}
            ],
            "titleTextInfo": {"text": title, "color": "#FFFFFF"},
            "subtitleTextInfo": {"text": "Artist A, Artist B and more", "color": "#FFFFFF"}
        }})
    }

    /// The feed's shape (trimmed from a real response): shortcuts first, the
    /// history row among other rows, unknown modules and item types mixed in.
    fn feed() -> Value {
        json!({
            "header": {"vibes": {"items": []}},
            "page": {"cursor": "x"},
            "items": [
                {"type": "SHORTCUT_LIST", "moduleId": "SHORTCUT_LIST", "title": "Shortcuts", "items": [
                    {"type": "DEEP_LINK", "data": {"title": "Rewind 2026", "id": "rewind_url",
                        "url": REWIND_URL, "externalUrl": true}},
                    {"type": "PLAYLIST", "data": {"uuid": "p-1", "title": "Mine"}},
                    {"type": "DEEP_LINK", "data": {"title": "My Tracks", "id": "tidal://my-collection/tracks",
                        "url": "tidal://my-collection/tracks", "externalUrl": false}}
                ]},
                {"type": "HORIZONTAL_LIST", "moduleId": "DAILY_MIXES", "title": "Custom mixes", "items": [
                    mix("daily-1", "DISCOVERY_MIX", "", "My Daily Discovery", "https://images.tidal.com/0/d")
                ]},
                {"type": "SOMETHING_NEW", "moduleId": "X", "items": [{"type": "WIDGET", "data": 7}]},
                {"type": "HORIZONTAL_LIST", "moduleId": "HISTORY_MIXES", "title": "Your listening history",
                    "viewAll": "home/pages/HISTORY_MIXES/view-all", "items": [
                    mix("all-1", "HISTORY_ALLTIME_MIX", "alltime", "My Most Listened", "https://images.tidal.com/0/a"),
                    mix("year-26", "HISTORY_YEARLY_MIX", "2026", "2026", "https://rewind.tidal.com/2026/rewind_cover_2026"),
                    mix("month-11", "HISTORY_MONTHLY_MIX", "2026-11", "November 2026", "https://images.tidal.com/0/m"),
                    {"type": "VIDEO", "data": {"id": 5}}
                ]}
            ]
        })
    }

    #[tokio::test]
    async fn home_extras_reads_rewind_and_history_with_the_client_version() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v2/home/feed/static"))
            .and(header(
                "x-tidal-client-version",
                crate::client::HOME_CLIENT_VERSION,
            ))
            .and(query_param("deviceType", "BROWSER"))
            .and(query_param("platform", "WEB"))
            .and(query_param("locale", "en_US"))
            .respond_with(ResponseTemplate::new(200).set_body_json(feed()))
            .expect(1)
            .mount(&server)
            .await;
        let extras = client(&server).home_extras().await.unwrap();
        let rewind = extras.rewind.expect("rewind link");
        assert_eq!(rewind.title, "Rewind 2026");
        assert_eq!(rewind.url, REWIND_URL);
        assert_eq!(rewind.year, Some(2026));
        assert_eq!(
            rewind.artwork.as_deref(),
            Some("https://rewind.tidal.com/2026/rewind_cover_2026_533.jpg")
        );
        let ids: Vec<&str> = extras.history.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["all-1", "year-26", "month-11"]);
        let month = &extras.history[2];
        assert_eq!(month.title, "November 2026");
        assert_eq!(month.item_type, "MIX");
        assert_eq!(
            month.subtitle.as_deref(),
            Some("Artist A, Artist B and more")
        );
        assert_eq!(
            month.artwork.as_deref(),
            Some("https://images.tidal.com/0/m_533.jpg")
        );
    }

    #[tokio::test]
    async fn history_mixes_reads_the_view_all_page() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v2/home/pages/HISTORY_MIXES/view-all"))
            .and(header("x-tidal-client-version", crate::client::HOME_CLIENT_VERSION))
            .and(query_param("locale", "en_US"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "title": "Your listening history", "itemLayout": "GRID",
                "items": [
                    mix("year-25", "HISTORY_YEARLY_MIX", "2025", "2025", "https://resources.tidal.com/images/r"),
                    mix("month-12", "HISTORY_MONTHLY_MIX", "2025-12", "December 2025", "https://images.tidal.com/0/m")
                ]
            })))
            .mount(&server)
            .await;
        let mixes = client(&server).history_mixes().await.unwrap();
        let titles: Vec<&str> = mixes.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, ["2025", "December 2025"]);
    }

    #[test]
    fn a_feed_without_the_rows_is_empty() {
        assert_eq!(extras_from_feed(&json!({})), HomeExtras::default());
        assert_eq!(
            extras_from_feed(&json!({"items": "nope"})),
            HomeExtras::default()
        );
    }

    #[test]
    fn rewind_without_its_yearly_mix_has_no_artwork() {
        let raw = json!({"items": [{"type": "SHORTCUT_LIST", "items": [
            {"type": "DEEP_LINK", "data": {"title": "Rewind 2026", "url": REWIND_URL}}
        ]}]});
        let rewind = extras_from_feed(&raw).rewind.unwrap();
        assert_eq!(rewind.year, Some(2026));
        assert_eq!(rewind.artwork, None);
    }

    #[test]
    fn deep_links_off_the_rewind_host_are_not_rewind() {
        for url in [
            "https://tidal.com/rewind/2026",
            "http://rewind.tidal.com/2026/x",
            "https://rewind.tidal.com.evil.example/2026/x",
            "https://rewind.tidal.com/",
            "https://rewind.tidal.com/2026/x y",
            "tidal://rewind",
        ] {
            let raw = json!({"items": [{"type": "SHORTCUT_LIST", "items": [
                {"type": "DEEP_LINK", "data": {"title": "Rewind", "url": url}}
            ]}]});
            assert_eq!(extras_from_feed(&raw).rewind, None, "{url}");
        }
    }

    #[test]
    fn rewind_year_reads_only_a_year_segment() {
        assert_eq!(rewind_year(REWIND_URL), Some(2026));
        assert_eq!(rewind_year("https://rewind.tidal.com/2026?x=1"), Some(2026));
        assert_eq!(rewind_year("https://rewind.tidal.com/latest/x"), None);
        assert_eq!(rewind_year("https://rewind.tidal.com/20266/x"), None);
    }

    #[test]
    fn mixes_without_an_id_or_title_are_dropped() {
        let raw = json!({"items": [
            {"type": "MIX", "data": {"type": "HISTORY_MONTHLY_MIX", "titleTextInfo": {"text": "No id"}}},
            {"type": "MIX", "data": {"id": "m-1", "titleTextInfo": {"text": "  "}}},
            {"type": "MIX", "data": {"id": "m-2", "title": "Fallback", "mixImages": [
                {"size": "LARGE", "url": "http://insecure.example/x.jpg"}
            ]}}
        ]});
        let mixes = history_mixes_from(&raw);
        assert_eq!(mixes.len(), 1);
        assert_eq!(mixes[0].item.title, "Fallback");
        assert_eq!(mixes[0].item.artwork, None);
    }
}

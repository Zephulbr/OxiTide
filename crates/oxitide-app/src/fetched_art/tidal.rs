//! Artist pictures from TIDAL (V2-D44), through the signed-in account.
//!
//! A name alone is ambiguous ("Kansas", "Warrant"), so a candidate counts only when
//! its name matches and one of its TIDAL albums matches an album the local artist is
//! credited on. No confirmation, no picture: a wrong photo is worse than a cover.

use std::collections::HashSet;

use async_trait::async_trait;
use oxitide_core::ArtRef;
use oxitide_local::index::WantedArtist;
use oxitide_local::tags::{match_key, title_key};
use oxitide_tidal::models::ArtistDiscography;
use oxitide_tidal::TidalClient;

use super::{Found, PictureLookup, Unavailable};

/// How many search results are read, and how many same-name candidates are checked.
const SEARCH_LIMIT: u32 = 10;
const CANDIDATES: usize = 3;
/// One page of each discography filter is enough to find an overlap.
const ALBUM_PAGE: u32 = 100;

/// TIDAL's artist pictures for local artists.
pub struct TidalPictures {
    client: TidalClient,
}

impl TidalPictures {
    pub fn new(client: TidalClient) -> Self {
        Self { client }
    }

    /// Whether `artist_id`'s TIDAL discography shares an album with `local`.
    async fn confirms(&self, artist_id: u64, local: &HashSet<String>) -> Result<bool, Unavailable> {
        for filter in [ArtistDiscography::Albums, ArtistDiscography::EpsAndSingles] {
            let albums = self
                .client
                .artist_albums(artist_id, filter, ALBUM_PAGE, 0)
                .await
                .map_err(unavailable)?;
            if albums
                .iter()
                .any(|album| local.contains(&title_key(&album.title)))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[async_trait]
impl PictureLookup for TidalPictures {
    async fn artist_picture(&self, artist: &WantedArtist) -> Result<Found<ArtRef>, Unavailable> {
        let name = match_key(&artist.name);
        let local: HashSet<String> = artist
            .albums
            .iter()
            .map(|title| title_key(title))
            .filter(|key| !key.is_empty())
            .collect();
        if name.is_empty() || local.is_empty() {
            return Ok(Found::NoMatch);
        }
        let results = self
            .client
            .search(&artist.name, &["ARTISTS"], SEARCH_LIMIT, 0)
            .await
            .map_err(unavailable)?;
        let candidates = results
            .artists
            .items
            .into_iter()
            .filter(|candidate| match_key(&candidate.name) == name)
            .take(CANDIDATES);
        for candidate in candidates {
            if !self.confirms(candidate.id, &local).await? {
                continue;
            }
            // Confirmed: TIDAL's picture, or none (then the cover stand-in stays).
            return Ok(
                match candidate
                    .picture
                    .as_deref()
                    .map(|uuid| ArtRef::new("tidal", uuid))
                {
                    Some(Ok(art)) => Found::Match {
                        value: art,
                        matched_by: "tidal: name and an album",
                    },
                    _ => Found::NoMatch,
                },
            );
        }
        Ok(Found::NoMatch)
    }
}

/// A TIDAL error as a reason to stop the pass and try later. A refused or missing
/// item is not transient, but it is still no answer for this artist, so the pass
/// stops all the same rather than record a miss it did not see.
fn unavailable(error: oxitide_tidal::Error) -> Unavailable {
    Unavailable(format!("TIDAL: {error}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxitide_tidal::auth::SessionInfo;
    use oxitide_tidal::token_store::{MemoryStore, TokenSet};
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn client(server: &MockServer) -> TidalClient {
        TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            SessionInfo {
                session_id: "s".into(),
                country_code: "US".into(),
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

    fn wanted(name: &str, albums: &[&str]) -> WantedArtist {
        WantedArtist {
            id: "artist".into(),
            name: name.into(),
            albums: albums.iter().map(|album| (*album).to_owned()).collect(),
        }
    }

    async fn artists(server: &MockServer, items: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path("/search"))
            .and(query_param("types", "ARTISTS"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "artists": { "items": items, "totalNumberOfItems": 2 }
            })))
            .mount(server)
            .await;
    }

    async fn albums(server: &MockServer, artist: u64, filter: &str, titles: &[&str]) {
        let items: Vec<_> = titles
            .iter()
            .enumerate()
            .map(|(index, title)| json!({ "id": index + 1, "title": title, "artists": [] }))
            .collect();
        Mock::given(method("GET"))
            .and(path(format!("/artists/{artist}/albums")))
            .and(query_param("filter", filter))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": items, "totalNumberOfItems": titles.len()
            })))
            .mount(server)
            .await;
    }

    /// Two artists share the name; only the second has the local album, so only its
    /// picture is taken, and an edition suffix does not stand in the way.
    #[tokio::test]
    async fn a_same_name_artist_counts_only_with_an_album_in_common() {
        let server = MockServer::start().await;
        artists(
            &server,
            json!([
                { "id": 11, "name": "Kansas", "picture": "aaaaaaaa-0000-4000-8000-000000000001" },
                { "id": 22, "name": "KANSAS", "picture": "bbbbbbbb-0000-4000-8000-000000000002" },
                { "id": 33, "name": "Kansas City", "picture": "cccccccc-0000-4000-8000-000000000003" }
            ]),
        )
        .await;
        albums(&server, 11, "ALBUMS", &["Something Else"]).await;
        albums(&server, 11, "EPSANDSINGLES", &[]).await;
        albums(&server, 22, "ALBUMS", &["Leftoverture (Expanded Edition)"]).await;

        let found = TidalPictures::new(client(&server))
            .artist_picture(&wanted("Kansas", &["Leftoverture"]))
            .await
            .unwrap();
        match found {
            Found::Match { value, .. } => assert_eq!(
                value,
                ArtRef::new("tidal", "bbbbbbbb-0000-4000-8000-000000000002").unwrap()
            ),
            Found::NoMatch => panic!("the second Kansas has the album"),
        }
    }

    #[tokio::test]
    async fn no_confirmed_candidate_or_no_picture_is_no_match() {
        let server = MockServer::start().await;
        artists(
            &server,
            json!([{ "id": 11, "name": "Warrant", "picture": null }]),
        )
        .await;
        albums(&server, 11, "ALBUMS", &["Cherry Pie"]).await;
        albums(&server, 11, "EPSANDSINGLES", &[]).await;
        let pictures = TidalPictures::new(client(&server));
        assert!(matches!(
            pictures
                .artist_picture(&wanted("Warrant", &["Cherry Pie"]))
                .await
                .unwrap(),
            Found::NoMatch
        ));
        assert!(matches!(
            pictures
                .artist_picture(&wanted("Warrant", &["Another Album"]))
                .await
                .unwrap(),
            Found::NoMatch
        ));
        assert!(
            matches!(
                pictures
                    .artist_picture(&wanted("Warrant", &[]))
                    .await
                    .unwrap(),
                Found::NoMatch
            ),
            "nothing to confirm with: TIDAL is not asked"
        );
    }

    #[tokio::test]
    async fn a_failing_search_is_unavailable_not_a_miss() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/search"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let result = TidalPictures::new(client(&server))
            .artist_picture(&wanted("Kansas", &["Leftoverture"]))
            .await;
        assert!(result.is_err());
    }
}

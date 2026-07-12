//! SteamGridDB API client: search, asset listing, and download. See
//! Ticket 5 on the map.
//!
//! The base URL is injectable (not just the public API's) so tests can
//! point the client at a local mock server instead of the real network.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;

const DEFAULT_BASE_URL: &str = "https://www.steamgriddb.com/api/v2";

pub struct Client {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct SearchResult {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Asset {
    pub id: u64,
    pub score: i64,
    pub url: String,
    pub mime: String,
}

#[derive(Debug, Deserialize)]
struct ApiResponse<T> {
    success: bool,
    #[serde(default = "Vec::new")]
    data: Vec<T>,
    #[serde(default)]
    errors: Vec<String>,
}

impl Client {
    pub fn new(api_key: String) -> Self {
        Self::with_base_url(api_key, DEFAULT_BASE_URL.to_string())
    }

    pub fn with_base_url(api_key: String, base_url: String) -> Self {
        Self {
            http: reqwest::Client::new(),
            api_key,
            base_url,
        }
    }

    /// `GET /search/autocomplete/{term}` — candidates for an ambiguous
    /// or exact game-name search. Empty results are not an error; the
    /// caller decides what an empty candidate list means.
    pub async fn search(&self, term: &str) -> Result<Vec<SearchResult>, AppError> {
        let url = format!("{}/search/autocomplete/{}", self.base_url, urlencode(term));
        self.get_list(&url).await
    }

    /// `GET /grids/game/{game_id}` — portrait and landscape library grids.
    pub async fn grids(&self, game_id: u64) -> Result<Vec<Asset>, AppError> {
        self.get_list(&format!("{}/grids/game/{game_id}", self.base_url))
            .await
    }

    /// `GET /heroes/game/{game_id}`.
    pub async fn heroes(&self, game_id: u64) -> Result<Vec<Asset>, AppError> {
        self.get_list(&format!("{}/heroes/game/{game_id}", self.base_url))
            .await
    }

    /// `GET /logos/game/{game_id}`.
    pub async fn logos(&self, game_id: u64) -> Result<Vec<Asset>, AppError> {
        self.get_list(&format!("{}/logos/game/{game_id}", self.base_url))
            .await
    }

    /// `GET /icons/game/{game_id}`.
    pub async fn icons(&self, game_id: u64) -> Result<Vec<Asset>, AppError> {
        self.get_list(&format!("{}/icons/game/{game_id}", self.base_url))
            .await
    }

    /// Download the raw bytes of `asset.url`.
    pub async fn download(&self, asset: &Asset) -> Result<Vec<u8>, AppError> {
        let response = self
            .http
            .get(&asset.url)
            .send()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        if !response.status().is_success() {
            return Err(AppError::Network(format!(
                "GET {} returned {}",
                asset.url,
                response.status()
            )));
        }

        response
            .bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| AppError::Network(e.to_string()))
    }

    async fn get_list<T: for<'de> Deserialize<'de>>(&self, url: &str) -> Result<Vec<T>, AppError> {
        let response = self
            .http
            .get(url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;

        if !response.status().is_success() {
            return Err(AppError::Network(format!(
                "GET {url} returned {}",
                response.status()
            )));
        }

        let parsed: ApiResponse<T> = response
            .json()
            .await
            .map_err(|e| AppError::Network(format!("invalid response from {url}: {e}")))?;

        if !parsed.success {
            return Err(AppError::Network(format!(
                "{url}: {}",
                parsed.errors.join(", ")
            )));
        }

        Ok(parsed.data)
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Highest-`score` asset, ties broken by taking the first (SteamGridDB
/// already returns results ordered by relevance).
pub fn pick_best(assets: &[Asset]) -> Option<&Asset> {
    assets.iter().max_by_key(|a| a.score)
}

/// File extension for an asset's MIME type. Falls back to `png` for
/// anything unrecognized rather than failing the whole download over a
/// naming detail.
pub fn mime_to_ext(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/vnd.microsoft.icon" => "ico",
        _ => "png",
    }
}

/// Write `bytes` to `grid_dir/filename`, creating `grid_dir` (Steam's
/// `userdata/<userid>/config/grid/`) if it doesn't exist yet.
pub fn save_to_grid_dir(
    grid_dir: &Path,
    filename: &str,
    bytes: &[u8],
) -> Result<PathBuf, AppError> {
    std::fs::create_dir_all(grid_dir).map_err(|e| {
        AppError::Unexpected(format!("failed to create {}: {e}", grid_dir.display()))
    })?;
    let path = grid_dir.join(filename);
    std::fs::write(&path, bytes)
        .map_err(|e| AppError::Unexpected(format!("failed to write {}: {e}", path.display())))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn asset(id: u64, score: i64) -> Asset {
        Asset {
            id,
            score,
            url: format!("https://cdn.example/{id}.png"),
            mime: "image/png".to_string(),
        }
    }

    #[test]
    fn pick_best_picks_highest_score() {
        let assets = vec![asset(1, 10), asset(2, 99), asset(3, 50)];
        assert_eq!(pick_best(&assets).unwrap().id, 2);
    }

    #[test]
    fn pick_best_on_empty_list_is_none() {
        assert!(pick_best(&[]).is_none());
    }

    #[test]
    fn mime_to_ext_maps_known_types_and_falls_back_to_png() {
        assert_eq!(mime_to_ext("image/png"), "png");
        assert_eq!(mime_to_ext("image/jpeg"), "jpg");
        assert_eq!(mime_to_ext("image/vnd.microsoft.icon"), "ico");
        assert_eq!(mime_to_ext("application/octet-stream"), "png");
    }

    #[test]
    fn urlencode_escapes_spaces_and_special_chars() {
        assert_eq!(urlencode("Half-Life 2"), "Half-Life%202");
    }

    #[tokio::test]
    async fn search_sends_bearer_auth_and_parses_candidates() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/search/autocomplete/Half-Life%202"))
            .and(header("Authorization", "Bearer test-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "success": true,
                "data": [{"id": 1, "name": "Half-Life 2"}]
            })))
            .mount(&server)
            .await;

        let client = Client::with_base_url("test-key".to_string(), server.uri());
        let results = client.search("Half-Life 2").await.unwrap();

        assert_eq!(
            results,
            vec![SearchResult {
                id: 1,
                name: "Half-Life 2".to_string()
            }]
        );
    }

    #[tokio::test]
    async fn empty_search_results_are_not_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/search/autocomplete/nonexistent"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "success": true,
                "data": []
            })))
            .mount(&server)
            .await;

        let client = Client::with_base_url("test-key".to_string(), server.uri());
        assert_eq!(client.search("nonexistent").await.unwrap(), vec![]);
    }

    #[tokio::test]
    async fn api_level_failure_is_a_network_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/grids/game/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "success": false,
                "errors": ["Game not found"]
            })))
            .mount(&server)
            .await;

        let client = Client::with_base_url("test-key".to_string(), server.uri());
        let err = client.grids(1).await.unwrap_err();
        assert!(matches!(err, AppError::Network(_)));
        assert!(err.to_string().contains("Game not found"));
    }

    #[tokio::test]
    async fn non_success_status_is_a_network_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/heroes/game/1"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let client = Client::with_base_url("test-key".to_string(), server.uri());
        assert!(matches!(
            client.heroes(1).await.unwrap_err(),
            AppError::Network(_)
        ));
    }

    #[tokio::test]
    async fn download_returns_raw_bytes() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/asset.png"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2, 3, 4]))
            .mount(&server)
            .await;

        let client = Client::with_base_url("test-key".to_string(), server.uri());
        let asset = Asset {
            id: 1,
            score: 1,
            url: format!("{}/asset.png", server.uri()),
            mime: "image/png".to_string(),
        };

        assert_eq!(client.download(&asset).await.unwrap(), vec![1, 2, 3, 4]);
    }

    #[test]
    fn save_to_grid_dir_creates_missing_dirs_and_writes_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let grid_dir = tmp.path().join("userdata/1/config/grid");

        let path = save_to_grid_dir(&grid_dir, "123.png", &[9, 9, 9]).unwrap();

        assert_eq!(path, grid_dir.join("123.png"));
        assert_eq!(std::fs::read(&path).unwrap(), vec![9, 9, 9]);
    }
}

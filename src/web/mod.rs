//! Single-user web backend for MovieBox.
//!
//! Reuses the TUI's service, provider, cache, history, favorites and stream
//! proxy layers behind an authenticated JSON API. The browser never receives
//! upstream stream URLs or auth headers; it only sees opaque playback tickets.

pub mod api;
pub mod auth;
pub mod downloads;
pub mod error;
pub mod state;
pub mod tickets;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};
use tower_http::services::{ServeDir, ServeFile};

pub use state::AppState;

const SESSION_SECRET_FILE: &str = "web_session_secret";

#[derive(Debug, Clone)]
pub struct WebOptions {
    pub bind: String,
    pub password: Option<String>,
    pub password_hash: Option<String>,
    pub public_url: Option<String>,
    pub session_secret: Option<String>,
    pub static_dir: Option<PathBuf>,
}

impl WebOptions {
    pub fn from_env() -> Self {
        let env = |key: &str| {
            std::env::var(key)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Self {
            bind: env("MOVIEBOX_WEB_BIND").unwrap_or_else(|| "127.0.0.1:8787".to_string()),
            password: env("MOVIEBOX_WEB_PASSWORD"),
            password_hash: env("MOVIEBOX_WEB_PASSWORD_HASH"),
            public_url: env("MOVIEBOX_WEB_PUBLIC_URL"),
            session_secret: env("MOVIEBOX_WEB_SESSION_SECRET"),
            static_dir: env("MOVIEBOX_WEB_STATIC_DIR").map(PathBuf::from),
        }
    }
}

/// Resolves the session signing secret from options, a persisted file in the
/// config dir, or a freshly generated random value.
fn resolve_session_secret(options: &WebOptions) -> Vec<u8> {
    if let Some(secret) = options.session_secret.as_deref() {
        return secret.as_bytes().to_vec();
    }
    let Some(config_dir) = crate::config::config_dir() else {
        return auth::hex_decode(&auth::random_hex(32)).unwrap_or_default();
    };
    let path = config_dir.join(SESSION_SECRET_FILE);
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if let Some(bytes) = auth::hex_decode(trimmed)
            && bytes.len() >= 16
        {
            return bytes;
        }
    }
    let hex = auth::random_hex(32);
    let _ = std::fs::create_dir_all(&config_dir);
    if let Err(err) = crate::cache::atomic_write_file(&path, hex.as_bytes()) {
        eprintln!(
            "warning: could not persist web session secret ({err}); sessions reset on restart"
        );
    }
    auth::hex_decode(&hex).unwrap_or_default()
}

pub fn build_state(options: &WebOptions) -> Result<AppState, String> {
    let config = crate::config::load();
    let data_dir =
        crate::config::data_dir().ok_or_else(|| "unable to resolve data dir".to_string())?;
    let _ = std::fs::create_dir_all(&data_dir);

    let secret = resolve_session_secret(options);
    let cookie_secure = options
        .public_url
        .as_deref()
        .is_some_and(|url| url.trim().to_ascii_lowercase().starts_with("https://"));
    let auth = auth::Auth::new(
        options.password.as_deref(),
        options.password_hash.as_deref(),
        secret,
        cookie_secure,
    )?;

    let stream_client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_gzip()
        .no_brotli()
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("failed to build stream client: {e}"))?;

    Ok(AppState {
        service: Arc::new(crate::service::MovieBoxService::new()),
        config: Arc::new(RwLock::new(config)),
        auth: Arc::new(auth),
        tickets: Arc::new(tickets::TicketStore::new()),
        downloads: Arc::new(downloads::DownloadManager::new()),
        history: Arc::new(Mutex::new(crate::history::HistoryManager::new())),
        favorites: Arc::new(Mutex::new(crate::favorites::FavoritesManager::new())),
        data_dir,
        stream_client,
    })
}

pub fn router(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/api/health", get(api::health))
        .route("/api/auth/login", post(api::login))
        .route("/api/auth/logout", post(api::logout))
        .route("/api/auth/status", get(api::auth_status))
        .route("/api/config", get(api::get_config).patch(api::patch_config))
        .route("/api/providers", get(api::list_providers))
        .route("/api/home", get(api::home))
        .route("/api/search", get(api::search))
        .route("/api/suggest", get(api::suggest))
        .route("/api/details", get(api::details))
        .route("/api/streams", get(api::streams))
        .route("/api/play", post(api::play))
        .route("/api/play/tv", post(api::play_tv))
        .route("/api/stream/{ticket}", get(api::stream).head(api::stream))
        .route(
            "/api/stream/{ticket}/{*rest}",
            get(api::stream).head(api::stream),
        )
        .route("/api/image", get(api::image))
        .route(
            "/api/history",
            get(api::get_history).delete(api::delete_history),
        )
        .route("/api/history/all", delete(api::clear_history))
        .route("/api/history/progress", put(api::put_history_progress))
        .route(
            "/api/favorites",
            get(api::get_favorites)
                .post(api::toggle_favorite)
                .delete(api::delete_favorite),
        )
        .route("/api/favorites/all", delete(api::clear_favorites))
        .route(
            "/api/addons",
            get(api::get_addons)
                .post(api::install_addon)
                .patch(api::toggle_addon)
                .delete(api::delete_addon),
        )
        .route(
            "/api/tv/playlists",
            get(api::get_tv_playlists).put(api::put_tv_playlists),
        )
        .route("/api/tv/channels", get(api::get_tv_channels))
        .route(
            "/api/downloads",
            get(api::list_downloads).post(api::start_download),
        )
        .route("/api/downloads/{id}", delete(api::remove_download))
        .route("/api/downloads/{id}/pause", post(api::pause_download))
        .route("/api/downloads/{id}/resume", post(api::resume_download))
        .route("/api/downloads/{id}/cancel", post(api::cancel_download))
        .route("/api/downloads/{id}/file", get(api::download_file))
        .route("/api/events", get(api::events))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(state);

    match static_dir.filter(|dir| dir.is_dir()) {
        Some(dir) => {
            let index = dir.join("index.html");
            // `fallback` (not `not_found_service`) keeps status 200 for SPA routes.
            api.fallback_service(ServeDir::new(&dir).fallback(ServeFile::new(index)))
        }
        None => api,
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

pub async fn run(options: WebOptions) -> Result<(), String> {
    let state = build_state(&options)?;
    let listener = tokio::net::TcpListener::bind(&options.bind)
        .await
        .map_err(|e| format!("failed to bind {}: {e}", options.bind))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    eprintln!("moviebox-web listening on http://{addr}");
    if options.static_dir.is_none() {
        eprintln!("no static dir configured (MOVIEBOX_WEB_STATIC_DIR); serving API only");
    }
    let mut app = router(state, options.static_dir.clone());
    // Hosted deployments can protect the entire application, including static
    // assets and API routes, with HTTP Basic authentication.
    if let Ok(password) = std::env::var("MOVIEBOX_WEB_BASIC_PASSWORD") {
        if password.is_empty() {
            return Err("MOVIEBOX_WEB_BASIC_PASSWORD must not be empty".into());
        }
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, password.as_bytes());
        let expected = ring::hmac::sign(&key, format!("moviebox:{password}").as_bytes());
        app = app.layer(axum::middleware::from_fn(
            move |req: axum::extract::Request, next: axum::middleware::Next| {
                let authorized = req
                    .headers()
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("Basic "))
                    .and_then(|v| {
                        use base64::Engine as _;
                        base64::engine::general_purpose::STANDARD.decode(v).ok()
                    })
                    .is_some_and(|bytes| {
                        ring::hmac::verify(&key, &bytes, expected.as_ref()).is_ok()
                    });
                async move {
                    if authorized {
                        next.run(req).await
                    } else {
                        use axum::response::IntoResponse as _;
                        (
                            axum::http::StatusCode::UNAUTHORIZED,
                            [(
                                axum::http::header::WWW_AUTHENTICATE,
                                "Basic realm=\"MovieBox\", charset=\"UTF-8\"",
                            )],
                            "Authentication required",
                        )
                            .into_response()
                    }
                }
            },
        ));
    } else if std::env::var_os("VERCEL").is_some() {
        return Err("MOVIEBOX_WEB_BASIC_PASSWORD is required on Vercel".into());
    }
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    fn test_options() -> WebOptions {
        WebOptions {
            bind: "127.0.0.1:0".to_string(),
            password: Some("test-password".to_string()),
            password_hash: None,
            public_url: None,
            session_secret: Some("0123456789abcdef0123456789abcdef".to_string()),
            static_dir: None,
        }
    }

    fn test_app() -> Router {
        let state = build_state(&test_options()).expect("state");
        router(state, None)
    }

    async fn body_json(response: axum::response::Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("body");
        serde_json::from_slice(&bytes).expect("json")
    }

    async fn login(app: &Router) -> String {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"password":"test-password"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .expect("set-cookie")
            .to_str()
            .unwrap()
            .to_string();
        cookie.split(';').next().unwrap().to_string()
    }

    #[tokio::test]
    async fn health_is_public() {
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let json = body_json(response).await;
        assert_eq!(json["ok"], true);
    }

    #[tokio::test]
    async fn protected_routes_require_session() {
        let app = test_app();
        for uri in ["/api/config", "/api/home", "/api/downloads", "/api/events"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
        }
    }

    #[tokio::test]
    async fn login_rejects_wrong_password_and_accepts_right_one() {
        let app = test_app();
        let bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"password":"nope"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);

        let cookie = login(&app).await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let json = body_json(response).await;
        assert_eq!(json["authenticated"], true);
    }

    #[tokio::test]
    async fn config_patch_validates_and_persists() {
        let app = test_app();
        let cookie = login(&app).await;

        let bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/config")
                    .header(header::COOKIE, &cookie)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"not_a_key":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

        let ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/config")
                    .header(header::COOKIE, &cookie)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"active_provider":"dramachi","tv_enabled":false}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        let json = body_json(ok).await;
        assert_eq!(json["active_provider"], "dramachi");
        assert_eq!(json["tv_enabled"], false);

        let get = app
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let json = body_json(get).await;
        assert_eq!(json["active_provider"], "dramachi");
    }

    #[tokio::test]
    async fn providers_list_marks_availability() {
        let app = test_app();
        let cookie = login(&app).await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/providers")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let json = body_json(response).await;
        let items = json["items"].as_array().expect("items");
        assert!(items.iter().any(|item| item["id"] == "moviebox"));
        assert!(items.iter().any(|item| item["id"] == "addons"));
    }

    #[tokio::test]
    async fn unknown_ticket_returns_404() {
        let app = test_app();
        let cookie = login(&app).await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/stream/deadbeef/https/example.com/a.mp4")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "body: {}",
            String::from_utf8_lossy(&body)
        );
    }

    #[tokio::test]
    async fn history_progress_roundtrip() {
        let app = test_app();
        let cookie = login(&app).await;
        let put = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/history/progress")
                    .header(header::COOKIE, &cookie)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"provider":"moviebox","subject_id":"mb-1","title":"Test Movie","stype":1,"progress_seconds":120,"duration_seconds":600,"completed":false}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put.status(), StatusCode::OK);

        let get = app
            .oneshot(
                Request::builder()
                    .uri("/api/history")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let json = body_json(get).await;
        let items = json["items"].as_array().expect("items");
        assert!(items.iter().any(|item| item["subject_id"] == "mb-1"));
    }

    #[tokio::test]
    async fn download_actions_on_unknown_id_return_404() {
        let app = test_app();
        let cookie = login(&app).await;
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/downloads/nope/pause")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

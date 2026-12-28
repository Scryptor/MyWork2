//! Раздача собранного интерфейса тем же сервером, что и API.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request};
use chrono::{TimeZone, Utc};
use http_body_util::BodyExt;
use mw_api::{ApiConfig, router};
use mw_core::{Core, FixedClock};
use tower::ServiceExt;

const INDEX: &str = "<!doctype html><html><title>mw</title></html>";
const SCRIPT: &str = "console.log('x');";

struct Site {
    router: Router,
    _dir: tempfile::TempDir,
}

async fn sites(with_ui: bool, addr: SocketAddr) -> Vec<Site> {
    let mut sites = Vec::new();
    for (_, db) in mw_db::testing::all_backends().await {
        let root = tempfile::tempdir().unwrap();
        let ui = root.path().join("ui");
        if with_ui {
            std::fs::create_dir_all(ui.join("_app/immutable/chunks")).unwrap();
            std::fs::write(ui.join("index.html"), INDEX).unwrap();
            std::fs::write(ui.join("_app/x.js"), SCRIPT).unwrap();
            std::fs::write(ui.join("_app/immutable/chunks/a.js"), SCRIPT).unwrap();
            std::fs::write(ui.join("_app/version.json"), "{}").unwrap();
            std::fs::write(root.path().join("secret"), "секрет").unwrap();
        }
        let clock = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 11, 11, 9, 0, 0).unwrap(),
        ));
        let core = Core::open(db, clock, "UTC").await.unwrap();
        let config = ApiConfig::for_listen_addr(addr).with_ui_dir(with_ui.then_some(ui));
        sites.push(Site {
            router: router(core, config),
            _dir: root,
        });
    }
    sites
}

fn media_type(headers: &HeaderMap) -> &str {
    headers["content-type"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .trim()
}

async fn call(site: &Site, method: Method, path: &str, host: &str) -> (u16, HeaderMap, String) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host)
        .header("content-type", "application/json")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50000))));
    let resp = site.router.clone().oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

async fn assert_json_404(site: &Site, path: &str) {
    let (code, headers, body) = call(site, Method::GET, path, "h").await;
    assert_eq!(code, 404, "{path}");
    assert_eq!(media_type(&headers), "application/json", "{path}");
    let error: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(error["code"], "not_found", "{path}: {body}");
}

#[tokio::test]
async fn serves_files_and_falls_back_to_index() {
    for site in sites(true, ([0, 0, 0, 0], 8080).into()).await {
        for path in [
            "/../secret",
            "/%2e%2e/secret",
            "/_app/../../secret",
            "/..%2fsecret",
        ] {
            let (code, _, body) = call(&site, Method::GET, path, "h").await;
            assert!(!body.contains("секрет"), "{path}: {body}");
            assert!(matches!(code, 200 | 404 | 400), "{path}: {code}");
        }

        for path in [
            "/_app/immutable/chunks/gone.js",
            "/_app/nope.js",
            "/_app/immutable/",
            "/_app/",
        ] {
            let (code, headers, body) = call(&site, Method::GET, path, "h").await;
            assert_eq!(code, 404, "{path}");
            assert!(!body.contains("<title>mw</title>"), "{path}: {body}");
            assert_eq!(headers["cache-control"], "no-store", "{path}");
        }

        for (path, expected) in [
            ("/", INDEX),
            ("/orders/10481", INDEX),
            ("/some/spa/route", INDEX),
            ("/_app/version.json", "{}"),
            ("/_app/x.js", SCRIPT),
        ] {
            let (code, headers, body) = call(&site, Method::GET, path, "h").await;
            assert_eq!((code, body.as_str()), (200, expected), "{path}");
            assert_eq!(headers["cache-control"], "no-store", "{path}");
            assert_eq!(headers["x-content-type-options"], "nosniff", "{path}");
            if expected == INDEX {
                assert_eq!(media_type(&headers), "text/html", "{path}");
            }
        }
        let (code, _, body) = call(&site, Method::HEAD, "/_app/x.js", "h").await;
        assert_eq!((code, body.as_str()), (200, ""));

        for (method, expected) in [(Method::GET, SCRIPT), (Method::HEAD, "")] {
            let (code, headers, body) =
                call(&site, method, "/_app/immutable/chunks/a.js", "h").await;
            assert_eq!((code, body.as_str()), (200, expected));
            assert_eq!(
                headers["cache-control"],
                "public, max-age=31536000, immutable"
            );
            assert_eq!(headers["x-content-type-options"], "nosniff");
        }

        for path in ["/api/v1/nope", "/api"] {
            assert_json_404(&site, path).await;
        }
        let (code, _, body) = call(&site, Method::GET, "/api/v1/server-info", "h").await;
        assert_eq!(code, 200);
        assert!(
            serde_json::from_str::<serde_json::Value>(&body)
                .unwrap()
                .get("server_time")
                .is_some(),
            "{body}"
        );
        let (code, _, body) = call(&site, Method::POST, "/orders/1", "h").await;
        assert_eq!(code, 405);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            "bad_request",
            "{body}"
        );
    }
}

#[tokio::test]
async fn without_a_folder_unknown_paths_are_json_404() {
    for site in sites(false, ([0, 0, 0, 0], 8080).into()).await {
        assert_json_404(&site, "/").await;
    }
}

#[tokio::test]
async fn loopback_checks_hosts_and_prevents_framing_on_success_and_error() {
    for site in sites(true, ([127, 0, 0, 1], 8080).into()).await {
        for (path, host, expected) in [
            ("/", "localhost:8080", 200),
            ("/_app/x.js", "localhost:8080", 200),
            ("/orders/10481", "localhost:8080", 200),
            ("/api/v1/server-info", "localhost:8080", 200),
            ("/api/v1/nope", "localhost:8080", 404),
            ("/", "evil.example", 403),
        ] {
            let (code, headers, body) = call(&site, Method::GET, path, host).await;
            assert_eq!(code, expected, "{path} {host}");
            if path == "/" && code == 200 {
                assert_eq!(body, INDEX);
            }
            assert_eq!(headers["x-frame-options"], "DENY", "{path} {host}");
            assert_eq!(
                headers["content-security-policy"], "frame-ancestors 'none'",
                "{path} {host}"
            );
        }
    }
}

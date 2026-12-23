//! Сеанс сотрудника, двоичный импорт, решение и скачивание неизменённого файла.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use axum::{
    body::{Body, Bytes},
    http::{Method, Request, StatusCode},
};
use common::{Listen, TestApi, TestResponse, apis, capture_logs, create_order, new_order};
use mw_domain::permission::Permission;
use serde_json::{Value, json};

const ROOT: &str = "/api/v1/diagnostics";
const IMPORT: &str = "/api/v1/diagnostics/import";
const OCTET: &str = "application/octet-stream";
const BEFORE: &[u8] =
    include_bytes!("../../../apps/pc-diagnostics/tests/fixtures/v1/01-before.mwdiag");
const AFTER: &[u8] =
    include_bytes!("../../../apps/pc-diagnostics/tests/fixtures/v1/02-after.mwdiag");
const KEYS: &[u8] =
    include_bytes!("../../../apps/pc-diagnostics/tests/fixtures/v1/03-keyboard.mwdiag");

async fn upload(
    t: &TestApi,
    path: &str,
    token: Option<&str>,
    mime: &str,
    body: Body,
) -> TestResponse {
    let mut req = Request::post(path)
        .header("host", "127.0.0.1:8080")
        .header("content-type", mime);
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    t.request(req.body(body).unwrap()).await
}

fn ok(r: TestResponse) -> Value {
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(
        r.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    assert_eq!(r.headers["x-content-type-options"], "nosniff");
    r.body
}

#[tokio::test]
async fn diagnostics_api() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let editor = t.token_with("master", &[Permission::OrdersEdit]).await;
        let weak = t.token_with("visitor", &[Permission::ClientsView]).await;
        let card = create_order(&t, &token, new_order("Проверка", "", "Orion", "N15")).await;
        let id = card["id"].as_i64().unwrap();
        let log = capture_logs();
        let path = format!("{IMPORT}?order_id={id}");
        let bytes = BEFORE;
        let pending = ok(upload(&t, &path, Some(&editor), OCTET, Body::from(bytes)).await);
        assert_eq!(pending["state"], "pending");
        assert_eq!(pending["target"], json!({"kind":"number","id":id}));
        assert_eq!(pending["summary"]["serial"], "DEMO-015");
        assert!(pending.get("receipt").is_none());
        let rid = pending["id"].as_i64().unwrap();
        let prefix = format!("{ROOT}/{rid}");
        let repeat = ok(upload(&t, &path, Some(&editor), OCTET, Body::from(bytes)).await);
        assert_eq!(pending, repeat);
        let all = ok(t
            .get(&format!("{ROOT}?limit=2&offset=0"), Some(&editor))
            .await);
        assert_eq!(all["total"], 1);
        assert_eq!(all["items"][0]["receipt"], pending);
        let view = ok(t.get(&prefix, Some(&editor)).await);
        assert_eq!(view["channels"][0]["max"], 96.0);
        let target = ok(t
            .get(&format!("{prefix}/target?order_id={id}"), Some(&editor))
            .await);
        assert_eq!(target["selected"]["id"], id);
        let request = json!({"kind":"accept","version":pending["version"],"order_id":id,
            "order_version":target["selected"]["version"],"reviewed":target["warnings"],"note":"Осмотр учебного ноутбука"});
        let decide = format!("{prefix}/decision");
        let mut unknown = request.clone();
        unknown["act_as"] = json!("admin");
        assert_eq!(
            t.send(Method::POST, &decide, Some(&editor), Some(unknown))
                .await
                .status,
            400
        );
        let mut missing = request.clone();
        missing["reviewed"] = json!([]);
        assert_eq!(
            t.send(Method::POST, &decide, Some(&editor), Some(missing))
                .await
                .status,
            422
        );
        let approved = ok(t
            .send(Method::POST, &decide, Some(&editor), Some(request))
            .await);
        assert_eq!(approved["state"], "accepted");
        assert_eq!(approved["order_id"], id);
        let card = ok(t.get(&format!("{ROOT}?order_id={id}"), Some(&editor)).await);
        assert_eq!(card["items"][0]["receipt"], approved);
        assert_eq!(ok(t.get(ROOT, Some(&editor)).await)["total"], 0);
        let (status, headers, downloaded) = t
            .get_raw_accepting_gzip(&format!("{prefix}/original"), &editor)
            .await;
        assert_eq!(status, 200);
        assert_eq!(headers["content-type"], OCTET);
        assert!(
            headers["cache-control"]
                .to_str()
                .unwrap()
                .contains("no-store")
        );
        let disposition = headers["content-disposition"].to_str().unwrap();
        assert!(disposition.starts_with("attachment;") && disposition.contains(".mwdiag"));
        assert!(!headers.contains_key("content-encoding"));
        assert_eq!(downloaded, bytes);
        let line = ok(t
            .get(&format!("{prefix}/series?channel=0"), Some(&editor))
            .await);
        assert_eq!(line["points"].as_array().unwrap().len(), 901);
        let second = ok(upload(&t, &path, Some(&editor), OCTET, Body::from(AFTER)).await);
        let compare = format!("{prefix}/compare?order_id={id}&after={}", second["id"]);
        let pair = ok(t.get(&compare, Some(&editor)).await);
        assert_eq!(pair["metrics"][0]["delta"], -22.0);
        assert_eq!(pair["metrics"][1]["delta"], -15.0);
        for route in [
            ROOT.into(),
            prefix.clone(),
            format!("{prefix}/target"),
            format!("{prefix}/series?channel=0"),
            format!("{prefix}/original"),
            compare,
        ] {
            assert_eq!(t.get(&route, None).await.status, 401);
            assert_eq!(t.get(&route, Some(&weak)).await.status, 403);
        }
        let reject = json!({"kind":"reject","version":second["version"]});
        let second_path = format!("{ROOT}/{}", second["id"]);
        let action = format!("{second_path}/decision");
        assert_eq!(
            t.send(Method::POST, &action, Some(&weak), Some(reject.clone()))
                .await
                .status,
            403
        );
        let refused = ok(t
            .send(Method::POST, &action, Some(&editor), Some(reject))
            .await);
        assert_eq!(refused["state"], "rejected");
        assert!(refused["summary"].is_null());
        assert_eq!(t.get(&second_path, Some(&editor)).await.status, 404);
        let logs = log.text();
        for secret in [
            "Осмотр учебного ноутбука",
            "DEMO-015",
            "order_id=",
            pending["sha256"].as_str().unwrap(),
            &editor,
        ] {
            assert!(!logs.contains(secret));
        }
    }
}

fn unreadable() -> Body {
    Body::from_stream(futures::stream::poll_fn(
        |_| -> std::task::Poll<Option<Result<Bytes, std::io::Error>>> {
            panic!("Тело не должно читаться до проверки доступа и параметров")
        },
    ))
}

#[tokio::test]
async fn uploads_deny_access_before_reading_and_keep_binary_limits_separate() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let reader = t.token_with("visitor", &[]).await;
        let status = upload(&t, IMPORT, Some(&reader), OCTET, unreadable())
            .await
            .status;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            upload(&t, IMPORT, None, OCTET, unreadable()).await.status,
            401
        );
        for content in [
            "text/plain",
            "application/json",
            "multipart/form-data",
            "application/x-www-form-urlencoded",
        ] {
            assert_eq!(
                upload(&t, IMPORT, Some(&token), content, unreadable())
                    .await
                    .status,
                415
            );
        }
        for uri in [
            "?order_id=-5",
            "?order_id=0",
            "?extra=7",
            "?order_id=1&order_id=2",
        ] {
            assert_eq!(
                upload(
                    &t,
                    &format!("{IMPORT}{uri}"),
                    Some(&token),
                    OCTET,
                    unreadable()
                )
                .await
                .status,
                400
            );
        }
        assert_eq!(
            upload(
                &t,
                &format!("{ROOT}/1/decision"),
                Some(&token),
                OCTET,
                unreadable()
            )
            .await
            .status,
            415
        );
        for (extra, expected) in [(0, 422), (1, 413)] {
            let body = Body::from(vec![0u8; mw_core::MAX_DIAGNOSTIC_BYTES + extra]);
            assert_eq!(
                upload(&t, IMPORT, Some(&token), OCTET, body).await.status,
                expected
            );
        }
        let pending = ok(upload(&t, IMPORT, Some(&token), OCTET, Body::from(KEYS)).await);
        assert_eq!(pending["state"], "pending");
        assert!(pending["target"].is_null());
        for path in [
            "/0",
            "/-1",
            "?order_id=0",
            "?skip=1",
            "/1/series",
            "/1/series?channel=-1",
            "/1/compare?after=2",
            "/1/compare?order_id=1&after=-1",
            "/1/target?order_id=0",
        ] {
            let r = t.get(&format!("{ROOT}{path}"), Some(&token)).await;
            assert_eq!(r.status, 400, "{path} {}", r.body);
        }
        assert_eq!(
            t.get(&format!("{ROOT}?limit=0"), Some(&token)).await.status,
            422
        );
        for path in [
            "/pc-diagnostics/v1/offer",
            "/pc-diagnostics/v1/upload",
            "/pc-diagnostics/v1/status",
        ] {
            assert_eq!(
                t.send(Method::POST, path, None, Some(json!({})))
                    .await
                    .status,
                404
            );
        }
    }
}

#[tokio::test]
async fn existing_open_mode_allows_local_file_only() {
    for t in apis(Listen::Loopback).await {
        let local = ok(upload(&t, IMPORT, None, OCTET, Body::from(KEYS)).await);
        assert_eq!(ok(t.get(ROOT, None).await)["items"][0]["receipt"], local);
    }
}

#[tokio::test]
async fn two_in_progress_imports_limit_memory_and_free_slots_after_the_last_block() {
    use std::{sync::Arc, time::Duration};
    use tokio::sync::Barrier;
    for t in apis(Listen::Loopback).await {
        let start = Arc::new(Barrier::new(3));
        let finish = Arc::new(Barrier::new(3));
        let waiting = || {
            let entered = start.clone();
            let ready = finish.clone();
            Body::from_stream(futures::stream::once(async move {
                entered.wait().await;
                ready.wait().await;
                Ok::<_, std::io::Error>(Bytes::from_static(KEYS))
            }))
        };
        let session = async {
            let first = upload(&t, IMPORT, None, OCTET, waiting());
            let second = upload(&t, IMPORT, None, OCTET, waiting());
            let third = async {
                start.wait().await;
                let busy = upload(&t, IMPORT, None, OCTET, unreadable()).await;
                assert_eq!(busy.status, 503);
                assert_eq!(ok(t.get(ROOT, None).await)["total"], 0);
                finish.wait().await;
            };
            let (left, right, ()) = tokio::join!(first, second, third);
            assert_eq!(ok(left), ok(right));
            let _ = ok(upload(&t, IMPORT, None, OCTET, Body::from(BEFORE)).await);
            assert_eq!(ok(t.get(ROOT, None).await)["total"], 2);
        };
        tokio::time::timeout(Duration::from_secs(10), session)
            .await
            .unwrap();
    }
}

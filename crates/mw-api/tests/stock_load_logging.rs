//! Данные загрузки не попадают в ошибки, журнал и отчёт для поддержки.
//!
//! Как в logging.rs, тест один в своём процессе. Подписчик tracing действует
//! на текущем потоке, а другие тесты не должны параллельно вызывать тот же журнал.
#![allow(clippy::unwrap_used)]

mod common;

use axum::{
    body::Body,
    http::{Method, Request},
};
use common::{Listen, apis, capture_logs};
use serde_json::json;

const PREVIEW: &str = "/api/v1/stock/load/preview";
const APPLY: &str = "/api/v1/stock/load/apply";
const OCTET: &str = "application/octet-stream";
const JSON: &str = "application/json";

#[tokio::test]
async fn stock_request_errors_never_echo_values_in_replies_logs_or_diagnostics() {
    let logs = capture_logs();
    for listen in [Listen::Loopback, Listen::Network] {
        for t in apis(listen).await {
            let admin = match listen {
                Listen::Network => Some(t.admin_token().await),
                Listen::Loopback => None,
            };
            let mut ids = Vec::new();
            let requests = [
                (
                    Request::post("/api/v1/orders"),
                    JSON,
                    r#"{"need_call":"PRIVATE-MARKER"}"#,
                    400,
                ),
                (
                    Request::patch("/api/v1/clients/1?version=1"),
                    JSON,
                    r#"{"blacklisted":"PRIVATE-MARKER"}"#,
                    400,
                ),
                (
                    Request::post(PREVIEW),
                    JSON,
                    r#"{"options":{"catalog":true,"stock":false,"supplier":"","use_price":false},"rows":[{"source_row":"PRIVATE-MARKER","name":"Модуль"}]}"#,
                    400,
                ),
                (
                    Request::post(PREVIEW),
                    JSON,
                    r#"{"options":{"PRIVATE-MARKER":0}}"#,
                    400,
                ),
                (
                    Request::post(APPLY),
                    JSON,
                    r#"{"request_key":"PRIVATE-MARKER","batch_no":"PRIVATE-MARKER"}"#,
                    400,
                ),
                (
                    Request::post(APPLY),
                    JSON,
                    r#"{"request_key":"PRIVATE-MARKER","rows":["#,
                    400,
                ),
                (
                    Request::post("/api/v1/stock/entries"),
                    JSON,
                    r#"{"request_key":"PRIVATE-MARKER","item":{"price":"PRIVATE-MARKER"}}"#,
                    400,
                ),
                (
                    Request::post("/api/v1/stock/catalog/search"),
                    JSON,
                    r#"{"query":"PRIVATE-MARKER","limit":"PRIVATE-MARKER"}"#,
                    400,
                ),
                (
                    Request::patch("/api/v1/stock/catalog/1?version=1"),
                    JSON,
                    r#"{"price":"PRIVATE-MARKER"}"#,
                    400,
                ),
                (
                    Request::put("/api/v1/stock/catalog/1/link"),
                    JSON,
                    r#"{"version":1,"target":"PRIVATE-MARKER"}"#,
                    400,
                ),
                (
                    Request::post("/api/v1/stock/load/read?format=PRIVATE-MARKER"),
                    OCTET,
                    "PRIVATE-MARKER",
                    400,
                ),
                (
                    Request::post(
                        "/api/v1/stock/load/read?format=csv&delimiter=semicolon&encoding=utf8",
                    ),
                    OCTET,
                    "\"PRIVATE-MARKER",
                    422,
                ),
            ];
            for (mut request, mime, data, status) in requests {
                if let Some(token) = &admin {
                    request = request.header("authorization", format!("Bearer {token}"));
                }
                let request = request
                    .header("host", "localhost")
                    .header("content-type", mime)
                    .body(Body::from(data))
                    .unwrap();
                let response = t.request(request).await;
                assert_eq!(response.status, status, "{}", response.body);
                assert_eq!(
                    response.body["code"],
                    if status == 400 {
                        "bad_request"
                    } else {
                        "validation"
                    }
                );
                assert_eq!(response.body["diagnostics"], json!([]));
                assert!(!response.body.to_string().contains("PRIVATE-MARKER"));
                assert!(serde_json::from_value::<mw_api::ErrorBody>(response.body).is_ok());
                ids.push(
                    response.headers["x-mw-request-id"]
                        .to_str()
                        .unwrap()
                        .to_owned(),
                );
            }
            let report = t
                .send(
                    Method::POST,
                    "/api/v1/support/diagnostics",
                    admin.as_deref(),
                    Some(json!({"request_ids":ids})),
                )
                .await;
            assert_eq!(report.status, 200);
            assert_eq!(report.body["entries"].as_array().unwrap().len(), ids.len());
            assert!(!report.body.to_string().contains("PRIVATE-MARKER"));
            let text = logs.text();
            assert!(text.contains(PREVIEW));
            for id in &ids {
                assert!(text.contains(id), "запрос {id} не записан в журнал");
            }
            assert!(!text.contains("PRIVATE-MARKER"));
        }
    }
}

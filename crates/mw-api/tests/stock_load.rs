//! Границы загрузки и безопасные ответы на некорректные данные прайса.
#![allow(clippy::unwrap_used)]
mod common;

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
    routing::any,
};
use common::{Listen, TestResponse, apis};
use mw_domain::permission::Permission::{StockEdit, StockView};
use serde_json::{Value, json};
use std::net::SocketAddr;
use tower::ServiceExt;

const READ: &str = "/api/v1/stock/load/read?format=csv&delimiter=semicolon&encoding=utf8";
const PREVIEW: &str = "/api/v1/stock/load/preview";
const APPLY: &str = "/api/v1/stock/load/apply";
const OCTET: &str = "application/octet-stream";
const JSON: &str = "application/json";
const MIB: usize = 1024 * 1024;

fn post(path: &str, mime: &str, token: Option<&str>, body: impl Into<Body>) -> Request<Body> {
    let mut request = Request::post(path)
        .header("host", "localhost")
        .header("content-type", mime);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    request.body(body.into()).unwrap()
}

fn error(response: &TestResponse, status: u16, code: &str) {
    assert_eq!(response.status, status, "{}", response.body);
    assert_eq!(response.body["code"], code);
    assert!(serde_json::from_value::<mw_api::ErrorBody>(response.body.clone()).is_ok());
    assert_eq!(response.body["diagnostics"], json!([]));
}

fn preview() -> Value {
    json!({"options":{"catalog":true,"stock":false,"supplier":"","use_price":false},
           "rows":[{"source_row":1,"name":"Модуль"}]})
}

#[tokio::test]
async fn load_routes_are_scoped() {
    for t in apis(Listen::Network).await {
        let token = t.token_with("operator", &[StockView, StockEdit]).await;
        let reader = t.token_with("reader", &[StockView]).await;
        let auth = Some(token.as_str());
        let read = async |path: &str, mime: &str, token: Option<&str>| {
            t.request(post(path, mime, token, "Модуль;0012")).await
        };
        error(&read(READ, OCTET, None).await, 401, "unauthenticated");
        error(&read(READ, OCTET, Some(&reader)).await, 403, "forbidden");
        error(
            &t.send(Method::POST, PREVIEW, Some(&reader), Some(preview()))
                .await,
            403,
            "forbidden",
        );
        for mime in [
            JSON,
            "text/plain",
            "multipart/form-data; boundary=ABC",
            "application/x-www-form-urlencoded",
        ] {
            error(&read(READ, mime, auth).await, 415, "bad_request");
        }
        for path in [
            PREVIEW,
            APPLY,
            "/api/v1/stock/entries",
            "/api/v1/stock/catalog/search",
            "/api/v1/stock",
        ] {
            error(&read(path, OCTET, auth).await, 415, "bad_request");
        }
        for query in [
            "",
            "format=xls",
            "format=paste&name=private",
            "format=csv&sheet=-1",
            "format=xlsx&sheets_only=2",
            "format=csv&format=paste",
        ] {
            error(
                &read(&format!("/api/v1/stock/load/read?{query}"), OCTET, auth).await,
                400,
                "bad_request",
            );
        }
        let over = t
            .request(post(READ, OCTET, auth, vec![b'x'; 8 * MIB + 1]))
            .await;
        error(&over, 413, "bad_request");
        let table = read(READ, OCTET, auth).await;
        assert_eq!(table.status, 200, "{}", table.body);
        assert_eq!(table.body["rows"][0]["cells"][1]["text"], "0012");
        assert_eq!(
            table.body["options"],
            json!({"format":"csv","encoding":"utf8","delimiter":"semicolon"})
        );
        let bad = read(
            "/api/v1/stock/load/read?format=xlsx&sheets_only=true",
            OCTET,
            auth,
        )
        .await;
        error(&bad, 422, "validation");
        assert_eq!(bad.body["fields"][0]["code"], "invalid");
        let mut input = preview();
        input["rows"][0]["quantity"] = json!(2);
        error(
            &t.send(Method::POST, PREVIEW, auth, Some(input)).await,
            400,
            "bad_request",
        );
        let mut input = preview();
        input["rows"][0]["price"] = Value::Null;
        error(
            &t.send(Method::POST, PREVIEW, auth, Some(input)).await,
            400,
            "bad_request",
        );
        let mut input = preview();
        input["options"]["catalog"] = json!(false);
        error(
            &t.send(Method::POST, PREVIEW, auth, Some(input)).await,
            422,
            "validation",
        );

        // Чужой просмотр не даёт права создать предложение или повторить команду.
        let admin = t.admin_token().await;
        let mut input = preview();
        let result = t
            .send(Method::POST, PREVIEW, Some(&admin), Some(input.clone()))
            .await;
        assert_eq!(result.status, 200);
        let checked = &result.body["rows"][0];
        input["rows"][0]["choice"] = checked["choice"].clone();
        let batch = json!({
            "load_id":"file","request_key":"part","batch_no":1,"batch_count":1,
            "options":input["options"],"rows":[{"row":input["rows"][0],"token":checked["token"]}]
        });
        let apply = async |user: &str| {
            t.send(Method::POST, APPLY, Some(user), Some(batch.clone()))
                .await
        };
        error(&apply(&token).await, 403, "forbidden");
        let written = apply(&admin).await;
        assert_eq!(written.status, 200, "{}", written.body);
        error(&apply(&reader).await, 403, "forbidden");
        let id = written.body["rows"][0]["offer_id"].as_i64().unwrap();
        let stale = t
            .send(
                Method::PATCH,
                &format!("/api/v1/stock/catalog/{id}?version=0"),
                auth,
                Some(json!({"price":10})),
            )
            .await;
        error(&stale, 409, "conflict");
        assert_eq!(stale.body["current_version"], 1);
    }
}

#[tokio::test]
async fn only_the_reader_and_preview_raise_their_body_limits() {
    for t in apis(Listen::Loopback).await {
        // Недопустимый для UTF-8 байт должен дойти до декодера ровно на границе.
        let exact = t
            .request(post(READ, OCTET, None, vec![0xff; 8 * MIB]))
            .await;
        error(&exact, 422, "validation");
        assert_eq!(exact.body["fields"][0]["field"], "encoding");
        let mut body = preview().to_string().into_bytes();
        body.resize(16 * MIB, b' ');
        let exact = t.request(post(PREVIEW, JSON, None, body.clone())).await;
        assert_eq!(exact.status, 200, "{}", exact.body);
        body.push(b' ');
        error(
            &t.request(post(PREVIEW, JSON, None, body)).await,
            413,
            "bad_request",
        );
        for path in [
            APPLY,
            "/api/v1/stock",
            "/api/v1/stock/entries",
            "/api/v1/stock/catalog/search",
        ] {
            error(
                &t.request(post(path, JSON, None, vec![b' '; MIB + 1])).await,
                413,
                "bad_request",
            );
        }
    }
}

#[tokio::test]
async fn workstation_allows_octets_only_for_the_exact_read_command() {
    let dir = tempfile::tempdir().unwrap();
    let app = mw_api::workstation_router(dir.path(), any(|| async { StatusCode::NO_CONTENT }));
    for (method, path, mime, status) in [
        (Method::POST, READ, OCTET, 204),
        (Method::PUT, READ, OCTET, 415),
        (Method::POST, READ, JSON, 415),
        (Method::POST, READ, "multipart/form-data", 415),
        (Method::POST, READ, "text/plain", 415),
        (Method::POST, PREVIEW, OCTET, 415),
        (Method::POST, APPLY, OCTET, 415),
        (Method::POST, PREVIEW, JSON, 204),
        (Method::POST, "/api/v1/stock/load/read/", OCTET, 415),
    ] {
        let mut req = post(path, mime, None, "x");
        *req.method_mut() = method;
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50001))));
        let reply = app.clone().oneshot(req).await.unwrap();
        assert_eq!(reply.status().as_u16(), status, "{path}: {mime}");
    }
}

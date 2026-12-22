//! Справочник и оба способа создания позиции на настоящих маршрутах API.
#![allow(clippy::unwrap_used)]
mod common;
use axum::http::Method;
use common::{Listen, TestApi, apis};
use mw_domain::permission::Permission::{StockCreate, StockEdit, StockView};
use serde_json::{Value, json};

const SEARCH: &str = "/api/v1/stock/catalog/search";
const SUPPLIERS: &str = "/api/v1/stock/catalog/suppliers";
const ENTRIES: &str = "/api/v1/stock/entries";
const PREVIEW: &str = "/api/v1/stock/load/preview";
const APPLY: &str = "/api/v1/stock/load/apply";

async fn command(t: &TestApi, token: &str, path: &str, body: Value) -> Value {
    let response = t.send(Method::POST, path, Some(token), Some(body)).await;
    assert_eq!(
        response.status, 200,
        "{} {path}: {}",
        t.label, response.body
    );
    response.body
}

fn input(sku: &str, name: &str, catalog: bool, stock: bool) -> Value {
    json!({
        "options":{"catalog":catalog,"stock":stock,"supplier":"Вектор","use_price":true},
        "rows":[{"source_row":2,"name":name,"sku":sku,"price":"25,01"}]
    })
}

async fn import(
    t: &TestApi,
    token: &str,
    sku: &str,
    name: &str,
    catalog: bool,
    stock: bool,
) -> Value {
    let mut body = input(sku, name, catalog, stock);
    let preview = command(t, token, PREVIEW, body.clone()).await;
    assert_eq!(preview["summary"]["selected"], 1, "{preview}");
    let checked = &preview["rows"][0];
    body["rows"][0]["choice"] = checked["choice"].clone();
    let batch = json!({
        "load_id":format!("file-{sku}"),"request_key":format!("part-{sku}"),"batch_no":1,"batch_count":1,
        "options":body["options"],"rows":[{"row":body["rows"][0],"token":checked["token"]}]
    });
    let first = command(t, token, APPLY, batch.clone()).await;
    assert_eq!(command(t, token, APPLY, batch).await, first);
    let row = &first["rows"][0];
    assert_eq!(row["source_row"], 2);
    assert_eq!(row["offer_id"].is_i64(), catalog);
    assert_eq!(row["item_id"].is_i64(), stock);
    if !catalog {
        assert_eq!(row.get("offer_id"), Some(&Value::Null));
    }
    if !stock {
        assert_eq!(row.get("item_id"), Some(&Value::Null));
    }
    row.clone()
}

#[tokio::test]
async fn stock_catalog_contract() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let auth = Some(admin.as_str());
        let reader = t.token_with("reader", &[StockView]).await;
        let create = t.token_with("create", &[StockCreate, StockView]).await;
        let edit = t.token_with("edit", &[StockEdit, StockView]).await;
        assert_eq!(t.get(SUPPLIERS, None).await.status, 401);

        let offer = import(&t, &create, "A", "Плата", true, false).await;
        let item = import(&t, &create, "B", "Шлейф", false, true).await;
        let both = import(&t, &create, "C", "Разъём", true, true).await;
        assert_eq!(
            t.get(SUPPLIERS, Some(&reader)).await.body,
            json!(["Вектор"])
        );
        assert_eq!(t.get("/api/v1/stock", auth).await.body["total"], 2);
        let search = |query: &str| json!({"query":query,"limit":50,"offset":0});
        assert_eq!(command(&t, &reader, SEARCH, search("")).await["total"], 2);
        let linked = command(&t, &reader, SEARCH, search("C")).await;
        assert_eq!(linked["items"][0]["link"]["id"], both["item_id"]);
        assert_eq!(linked["items"][0]["price"], 2501);
        let preview = command(&t, &edit, PREVIEW, input("A2", "Плата", true, true)).await;
        let row = &preview["rows"][0];
        assert_eq!(row["status"], "no_access");
        assert!(row.get("token").is_none() && row.get("allowed").is_none());
        let preview = command(&t, &edit, PREVIEW, input("A", "Плата", true, true)).await;
        assert_eq!(preview["rows"][0]["allowed"], json!(["link"]));

        let id = offer["offer_id"].as_i64().unwrap();
        let patch = async |token: &str, version: i64, body: Value| {
            t.send(
                Method::PATCH,
                &format!("/api/v1/stock/catalog/{id}?version={version}"),
                Some(token),
                Some(body),
            )
            .await
        };
        assert_eq!(patch(&reader, 1, json!({"price":0})).await.status, 403);
        assert_eq!(patch(&edit, 1, json!({"sku":null})).await.status, 400);
        let zero = patch(&edit, 1, json!({"price":0})).await;
        assert_eq!(zero.body["price"], 0);
        let stale = patch(&edit, 1, json!({"price":null})).await;
        assert_eq!(stale.status, 409);
        assert_eq!(stale.body["code"], "conflict");
        assert_eq!(stale.body["current_version"], 2);
        let cleared = patch(&edit, 2, json!({"price":null})).await;
        assert_eq!(cleared.body.get("price"), Some(&Value::Null));
        let link = async |body: Value| {
            t.send(
                Method::PUT,
                &format!("/api/v1/stock/catalog/{id}/link"),
                Some(&edit),
                Some(body),
            )
            .await
        };
        assert_eq!(link(json!({"version":3})).await.status, 400);
        let target = json!({"id":item["item_id"],"version":1});
        let linked = link(json!({"version":3,"target":target})).await;
        assert_eq!(linked.body["link"]["kind"], "live");
        let free = link(json!({"version":4,"target":null})).await;
        assert_eq!(free.body["link"], json!({"kind":"free"}));

        let entry = json!({"item":{"name":"Плата"},"offer":{"id":id,"version":5},"request_key":"create-once"});
        assert_eq!(
            t.send(Method::POST, ENTRIES, Some(&edit), Some(entry.clone()))
                .await
                .status,
            403
        );
        let created = command(&t, &create, ENTRIES, entry.clone()).await;
        assert_eq!(command(&t, &create, ENTRIES, entry).await, created);
        let new_id = created["id"].as_i64().unwrap();
        assert_eq!(t.get("/api/v1/stock", auth).await.body["total"], 3);
        assert_eq!(
            t.send(
                Method::DELETE,
                &format!("/api/v1/stock/{new_id}?version=1"),
                auth,
                None
            )
            .await
            .status,
            204
        );
        let hidden = command(&t, &reader, SEARCH, search("A")).await;
        assert_eq!(hidden["items"][0]["link"], json!({"kind":"unavailable"}));
        let visible = command(&t, &admin, SEARCH, search("A")).await;
        assert_eq!(
            visible["items"][0]["link"],
            json!({"kind":"deleted","id":new_id})
        );

        // Прежняя команда не оборачивается в StockEntryCommand и по-прежнему возвращает карточку.
        let old = t
            .send(
                Method::POST,
                "/api/v1/stock",
                auth,
                Some(json!({"name":"Кнопка","quantity":3})),
            )
            .await;
        assert_eq!(old.status, 201);
        assert_eq!(old.body["quantity"], 3);
        assert_eq!(old.body["display_name"], "Кнопка");
        assert_eq!(
            t.send(
                Method::POST,
                "/api/v1/stock",
                auth,
                Some(json!({"name":"Плата","request_key":"extra"}))
            )
            .await
            .status,
            400
        );
    }
}

#[tokio::test]
async fn old_server_does_not_advertise_stock_catalog() {
    for t in apis(Listen::Loopback).await {
        let mut info = t.get("/api/v1/server-info", None).await.body;
        assert_eq!(info["stock_catalog"], true);
        assert_eq!(info["stock_entry_purchase"], true);
        info.as_object_mut().unwrap().remove("stock_entry_purchase");
        info.as_object_mut().unwrap().remove("stock_catalog");
        let parsed: mw_api::ServerInfo = serde_json::from_value(info).unwrap();
        assert!(!parsed.stock_catalog);
        assert!(!parsed.stock_entry_purchase);
    }
}

#[tokio::test]
async fn entry_purchase_requires_cash_rights_and_is_atomic() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let auth = Some(admin.as_str());
        let creator = t.token_with("creator", &[StockView, StockCreate]).await;
        let entry = json!({
            "request_key":"paid",
            "item":{"name":"Плата","quantity":2,"price":15000},
            "purchase":{"payment":{"amount":28500,"method":"transfer"},"note":"Партия"}
        });
        let send = async |body: Value| t.send(Method::POST, ENTRIES, auth, Some(body)).await;
        assert_eq!(
            t.send(Method::POST, ENTRIES, Some(&creator), Some(entry.clone()))
                .await
                .status,
            403
        );
        for (field, value) in [
            ("quantity", json!(0)),
            ("amount", json!(0)),
            ("amount", json!(-1)),
            ("amount", json!(100_000_000_000_i64)),
            ("note", json!("я".repeat(501))),
        ] {
            let mut bad = entry.clone();
            match field {
                "quantity" => bad["item"][field] = value,
                "note" => bad["purchase"][field] = value,
                _ => bad["purchase"]["payment"][field] = value,
            }
            assert_eq!(send(bad).await.status, 422, "{field}");
        }
        let mut bad = entry.clone();
        bad["purchase"]["point_id"] = json!(7);
        assert_eq!(send(bad).await.status, 400);
        assert_eq!(t.get("/api/v1/stock", auth).await.body["total"], 0);
        assert_eq!(t.get("/api/v1/cash", auth).await.body["total"], 0);
        assert_eq!(t.get("/api/v1/reports/stock", auth).await.body["total"], 0);

        let made = command(&t, &admin, ENTRIES, entry.clone()).await;
        assert_eq!(command(&t, &admin, ENTRIES, entry).await, made);
        let cash = t.get("/api/v1/cash", auth).await.body;
        assert_eq!(cash["total"], 1);
        assert_eq!(cash["items"][0]["amount"], -28500);
        assert_eq!(cash["items"][0]["method"], "transfer");
        let report = t.get("/api/v1/reports/stock", auth).await.body;
        assert_eq!(report["total"], 1);
        assert_eq!(report["totals"]["received"], 2);
        let row = &report["items"][0];
        let path = format!("/api/v1/stock/{}/operations", made["id"]);
        let reverse = json!({"request_key":"undo","version":row["version"],"note":"Ошибка",
             "operation":{"kind":"reverse","operation_id":row["id"]}});
        assert_eq!(command(&t, &admin, &path, reverse).await["quantity"], 0);
        assert_eq!(
            t.get("/api/v1/cash", auth).await.body["totals"]["closing"],
            0
        );
    }
}

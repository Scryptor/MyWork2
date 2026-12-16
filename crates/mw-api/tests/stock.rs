//! Склад: позиции по HTTP — список, сводка, добавление, правка с версией, удаление, история.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::Method;
use common::{Listen, apis, ids};
use mw_domain::permission::Permission;
use serde_json::json;

#[tokio::test]
async fn stock_compatibility_matches_only_a_complete_pair() {
    for t in apis(Listen::Network).await {
        let token = t
            .token_with(
                "pairs",
                &[
                    Permission::StockView,
                    Permission::StockCreate,
                    Permission::StockEdit,
                ],
            )
            .await;
        let pairs = json!([{"brand":"Honor","model":"X9"}]);
        let created = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&token),
                Some(json!({
                    "brand":"Samsung", "model":"A505", "compatibility":pairs
                })),
            )
            .await;
        assert_eq!(created.status, 201, "{}: {}", t.label, created.body);
        assert_eq!(created.body["compatibility"], pairs);
        let id = created.body["id"].as_i64().unwrap();
        let hit = t
            .get("/api/v1/stock?brand=honor&model=X9", Some(&token))
            .await;
        assert_eq!(hit.body["total"], 1);
        assert_eq!(ids(&hit.body), vec![id]);
        assert_eq!(hit.body["items"][0]["compatibility"], pairs);
        let miss = t
            .get("/api/v1/stock?brand=Honor&model=A505", Some(&token))
            .await;
        assert_eq!(miss.body["total"], 0);
        let patch = async |version: i64, body| {
            t.send(
                Method::PATCH,
                &format!("/api/v1/stock/{id}?version={version}"),
                Some(&token),
                Some(body),
            )
            .await
        };
        for invalid in [
            json!(null),
            json!([{"brand":"Honor","model":"X9","extra":1}]),
            json!([{"brand":"Honor"}]),
            json!([{"brand":null,"model":"X9"}]),
        ] {
            let body = json!({"compatibility": invalid});
            assert_eq!(patch(1, body.clone()).await.status, 400);
            let create = t
                .send(Method::POST, "/api/v1/stock", Some(&token), Some(body))
                .await;
            assert_eq!(create.status, 400);
        }
        let empty = patch(1, json!({"compatibility":[{"brand":"  ","model":"X9"}]})).await;
        assert_eq!(empty.status, 422);
        assert_eq!(empty.body["fields"][0]["field"], "compatibility");
        let old_client = patch(1, json!({"note":"Проверено"})).await;
        assert_eq!(old_client.status, 200);
        assert_eq!(old_client.body["compatibility"], pairs);
        let cleared = patch(2, json!({"compatibility":[]})).await;
        assert_eq!(cleared.status, 200);
        assert_eq!(cleared.body["compatibility"], json!([]));
        assert_eq!(
            t.get("/api/v1/stock?brand=honor&model=X9", Some(&token))
                .await
                .body["total"],
            0
        );
    }
}

#[tokio::test]
async fn stock_device_values_use_live_pairs_and_literal_search() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let reader = t.token_with("reader", &[Permission::StockView]).await;
        let create = async |body| {
            let r = t
                .send(Method::POST, "/api/v1/stock", Some(&admin), Some(body))
                .await;
            assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
            r.body["id"].as_i64().unwrap()
        };
        create(
            json!({"brand":"Nova Max", "model":"X 9", "quantity":0, "compatibility":[
                {"brand":" Other ", "model":"A505"},
                {"brand":"nova  max", "model":"X_9%"}
            ]}),
        )
        .await;
        create(json!({"brand":"Other", "model":"A505", "compatibility":[
            {"brand":"Nova Max", "model":"x   9"},
            {"brand":"Solo", "model":"X 9"}
        ]}))
        .await;
        create(json!({"name":"Без модели", "brand":"Other"})).await;
        create(json!({"name":"Универсальная"})).await;
        let deleted = create(json!({"brand":"Deleted","model":"Unused","compatibility":[
            {"brand":"Solo","model":"Removed"}, {"brand":"Gone","model":"Removed"}
        ]}))
        .await;
        assert_eq!(
            t.send(
                Method::DELETE,
                &format!("/api/v1/stock/{deleted}?version=1"),
                Some(&admin),
                None
            )
            .await
            .status,
            204
        );

        let path = "/api/v1/stock/device-values";
        for (params, expected) in [
            ("", json!(["Nova Max", "Other", "Solo"])),
            ("?brand=+++&query=+TH+", json!(["Other"])),
            ("?brand=+NOVA+++max+", json!(["X 9", "X_9%"])),
            ("?brand=nova+max&query=x++9", json!(["X 9"])),
            ("?brand=Nova+Max&query=_", json!(["X_9%"])),
            ("?brand=Nova+Max&query=%25", json!(["X_9%"])),
            ("?brand=Other", json!(["A505"])),
            ("?brand=solo", json!(["X 9"])),
            ("?brand=Nova", json!([])),
            ("?brand=gone", json!([])),
        ] {
            let r = t.get(&format!("{path}{params}"), Some(&reader)).await;
            assert_eq!(r.status, 200, "{} {params}: {}", t.label, r.body);
            assert_eq!(r.body, expected, "{} {params}", t.label);
        }
        assert_eq!(
            t.get(&format!("{path}?deleted=true"), Some(&reader))
                .await
                .status,
            400
        );
    }
}

#[tokio::test]
async fn stock_device_values_limit_unique_keys_after_filtering() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let pairs = (0..22)
            .rev()
            .map(|n| json!({"brand":"Demo", "model":format!("M{n:02}")}))
            .collect::<Vec<_>>();
        let r = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&admin),
                Some(json!({"brand":"Demo","model":"A","compatibility":pairs})),
            )
            .await;
        assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        let path = "/api/v1/stock/device-values?brand=demo&query=M";
        let r = t.get(path, Some(&admin)).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(
            r.body,
            json!((0..20).map(|n| format!("M{n:02}")).collect::<Vec<_>>())
        );
    }
}

#[tokio::test]
async fn stock_item_endpoints() {
    for t in apis(Listen::Network).await {
        let token = t
            .token_with(
                "sklad",
                &[
                    Permission::StockView,
                    Permission::StockCreate,
                    Permission::StockEdit,
                    Permission::StockDelete,
                ],
            )
            .await;
        let post = async |body: serde_json::Value| {
            t.send(Method::POST, "/api/v1/stock", Some(&token), Some(body))
                .await
        };
        // Поля, которых нет в теле, — пустые.
        let r = post(json!({
            "part_type": "Дисплей", "device_type": "Телефон", "model": "A52",
            "quantity": 1, "price": 250000, "restock_threshold": 2
        }))
        .await;
        assert_eq!(
            (
                r.status,
                &r.body["display_name"],
                &r.body["name"],
                &r.body["needs_restock"],
                &r.body["version"]
            ),
            (
                201,
                &json!("Дисплей Телефон A52"),
                &json!(""),
                &json!(true),
                &json!(1)
            ),
            "{}: {}",
            t.label,
            r.body
        );
        assert_eq!(r.body["compatibility"], json!([]));
        let display = r.body["id"].as_i64().unwrap();
        let r = post(json!({ "name": "Шлейф", "quantity": 9, "price": 10000 })).await;
        assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        let cable = r.body["id"].as_i64().unwrap();

        let r = post(json!({ "nam": "Опечатка" })).await;
        assert_eq!(
            (r.status, &r.body["code"]),
            (400, &json!("bad_request")),
            "{}",
            t.label
        );
        let r = post(json!({})).await;
        assert_eq!(
            (
                r.status,
                &r.body["fields"][0]["field"],
                &r.body["fields"][0]["code"]
            ),
            (422, &json!("name"), &json!("required")),
            "{}",
            t.label
        );

        let page = t
            .get(
                "/api/v1/stock?query=%D0%B4%D0%B8%D1%81%D0%BF%D0%BB%D0%B5%D0%B9&restock=true&sort=quantity&descending=true",
                Some(&token),
            )
            .await;
        assert_eq!(
            (page.status, ids(&page.body), &page.body["total"]),
            (200, vec![display], &json!(1)),
            "{}: {}",
            t.label,
            page.body
        );
        let page = t
            .get("/api/v1/stock?sort=quantity&descending=true", Some(&token))
            .await;
        assert_eq!(ids(&page.body), vec![cable, display], "{}", t.label);
        let page = t.get("/api/v1/stock", Some(&token)).await;
        assert_eq!(ids(&page.body), vec![display, cable], "{}", t.label);
        let page = t.get("/api/v1/stock?descending=true", Some(&token)).await;
        assert_eq!(ids(&page.body), vec![cable, display], "{}", t.label);
        let page = t.get("/api/v1/stock?limit=1&offset=1", Some(&token)).await;
        assert_eq!(
            (ids(&page.body), &page.body["total"]),
            (vec![cable], &json!(2)),
            "{}",
            t.label
        );
        assert_eq!(
            t.get("/api/v1/stock?page=2", Some(&token)).await.status,
            400,
            "{}",
            t.label
        );
        let r = t.get("/api/v1/stock/summary", Some(&token)).await;
        assert_eq!(
            (r.status, &r.body),
            (200, &json!({ "restock": 1 })),
            "{}",
            t.label
        );
        let r = t
            .get(&format!("/api/v1/stock/{display}"), Some(&token))
            .await;
        assert_eq!(
            (r.status, &r.body["price"], &r.body["part_type"]),
            (200, &json!(250000), &json!("Дисплей")),
            "{}",
            t.label
        );

        let patch = async |version: Option<i64>, body: serde_json::Value| {
            let path = match version {
                Some(v) => format!("/api/v1/stock/{display}?version={v}"),
                None => format!("/api/v1/stock/{display}"),
            };
            t.send(Method::PATCH, &path, Some(&token), Some(body)).await
        };
        let r = patch(None, json!({ "quantity": 5 })).await;
        assert_eq!(
            (r.status, &r.body["code"]),
            (400, &json!("bad_request")),
            "{}",
            t.label
        );
        let r = patch(Some(1), json!({ "quantity": 5 })).await;
        assert_eq!(
            (
                r.status,
                &r.body["quantity"],
                &r.body["version"],
                &r.body["needs_restock"]
            ),
            (200, &json!(5), &json!(2), &json!(false)),
            "{}: {}",
            t.label,
            r.body
        );
        let r = patch(Some(1), json!({ "quantity": 6 })).await;
        assert_eq!(
            (
                r.status,
                &r.body["code"],
                &r.body["current_version"],
                &r.body["message"]
            ),
            (
                409,
                &json!("conflict"),
                &json!(2),
                &json!(format!(
                    "Запись изменена другим пользователем: позиция склада № {display}. Обновите данные"
                ))
            ),
            "{}",
            t.label
        );
        assert_eq!(
            patch(Some(2), json!({ "quantity": null })).await.status,
            400,
            "{}",
            t.label
        );
        assert_eq!(
            patch(Some(2), json!({ "colour": "Чёрный" })).await.status,
            400,
            "{}",
            t.label
        );
        let r = patch(Some(2), json!({ "quantity": -1 })).await;
        assert_eq!(
            (r.status, &r.body["fields"][0]["field"]),
            (422, &json!("quantity")),
            "{}",
            t.label
        );

        let r = t
            .get(&format!("/api/v1/stock/{display}/history"), Some(&token))
            .await;
        let actions: Vec<&str> = r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["action"].as_str().unwrap())
            .collect();
        assert_eq!(
            (r.status, actions, &r.body["items"][0]["stock_item_id"]),
            (200, vec!["stock.updated", "stock.created"], &json!(display)),
            "{}",
            t.label
        );
        let r = t
            .get(
                &format!("/api/v1/stock/{display}/history?limit=1&offset=1"),
                Some(&token),
            )
            .await;
        assert_eq!(
            (&r.body["items"][0]["action"], &r.body["total"]),
            (&json!("stock.created"), &json!(2)),
            "{}",
            t.label
        );

        let r = t
            .send(
                Method::DELETE,
                &format!("/api/v1/stock/{display}"),
                Some(&token),
                None,
            )
            .await;
        assert_eq!(r.status, 400, "{}: без версии", t.label);
        let r = t
            .send(
                Method::DELETE,
                &format!("/api/v1/stock/{display}?version=2"),
                Some(&token),
                None,
            )
            .await;
        assert_eq!(r.status, 204, "{}: {}", t.label, r.body);
        let r = t
            .get(&format!("/api/v1/stock/{display}"), Some(&token))
            .await;
        assert_eq!(
            (r.status, &r.body["code"], &r.body["message"]),
            (
                404,
                &json!("not_found"),
                &json!(format!("Не найдено: позиция склада № {display}"))
            ),
            "{}",
            t.label
        );
        assert_eq!(
            ids(&t.get("/api/v1/stock", Some(&token)).await.body),
            vec![cable],
            "{}",
            t.label
        );
        assert_eq!(
            t.get("/api/v1/stock/summary", Some(&token)).await.body,
            json!({ "restock": 0 }),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn stock_rights_and_item_journal() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let r = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&admin),
                Some(json!({ "name": "Дисплей" })),
            )
            .await;
        assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        let id = r.body["id"].as_i64().unwrap();

        let viewer = t.token_with("priemka", &[Permission::StockView]).await;
        let r = t
            .get(&format!("/api/v1/audit?stock_item_id={id}"), Some(&viewer))
            .await;
        assert_eq!(
            (r.status, &r.body["total"], &r.body["items"][0]["action"]),
            (200, &json!(1), &json!("stock.created")),
            "{}: {}",
            t.label,
            r.body
        );
        let r = t.get("/api/v1/audit", Some(&viewer)).await;
        assert_eq!(
            (r.status, &r.body["permission"]),
            (403, &json!("audit_view")),
            "{}",
            t.label
        );
        let r = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&viewer),
                Some(json!({ "name": "Шлейф" })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["permission"]),
            (403, &json!("stock_create")),
            "{}",
            t.label
        );

        let master = t.token_with("master", &[Permission::OrdersEdit]).await;
        for path in [
            "/api/v1/stock".to_owned(),
            "/api/v1/stock/summary".to_owned(),
            "/api/v1/stock/device-values".to_owned(),
            format!("/api/v1/stock/{id}"),
            format!("/api/v1/stock/{id}/history"),
            format!("/api/v1/audit?stock_item_id={id}"),
        ] {
            let r = t.get(&path, Some(&master)).await;
            assert_eq!(
                (r.status, &r.body["permission"]),
                (403, &json!("stock_view")),
                "{}: {path}",
                t.label
            );
        }
        let r = t
            .send(
                Method::PATCH,
                &format!("/api/v1/stock/{id}?version=1"),
                Some(&viewer),
                Some(json!({ "quantity": 2 })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["permission"]),
            (403, &json!("stock_edit")),
            "{}",
            t.label
        );
        let r = t
            .send(
                Method::DELETE,
                &format!("/api/v1/stock/{id}?version=1"),
                Some(&viewer),
                None,
            )
            .await;
        assert_eq!(
            (r.status, &r.body["permission"]),
            (403, &json!("stock_delete")),
            "{}",
            t.label
        );
    }
}

fn png() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(40, 30, image::Rgb([200, 30, 30]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn stock_photo_endpoints() {
    use axum::body::Body;
    use axum::http::Request;

    for t in apis(Listen::Network).await {
        let token = t
            .token_with(
                "sklad",
                &[
                    Permission::StockView,
                    Permission::StockCreate,
                    Permission::StockEdit,
                ],
            )
            .await;
        let viewer = t.token_with("smotr", &[Permission::StockView]).await;
        let r = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&token),
                Some(json!({ "name": "Дисплей" })),
            )
            .await;
        let id = r.body["id"].as_i64().unwrap();
        let post = async |ct: &str, tok: &str| {
            let req = Request::post(format!("/api/v1/stock/{id}/photos?name=a.png"))
                .header("host", "127.0.0.1:8080")
                .header("content-type", ct)
                .header("authorization", format!("Bearer {tok}"))
                .body(Body::from(png()))
                .unwrap();
            t.request(req).await
        };
        let r = post("multipart/form-data; boundary=x", &token).await;
        assert_eq!(r.status, 415, "{}", t.label);
        let r = post("application/octet-stream", &viewer).await;
        assert_eq!(r.status, 403, "{}", t.label);
        let r = post("application/octet-stream", &token).await;
        assert_eq!(
            (r.status, &r.body["stock_item_id"]),
            (201, &json!(id)),
            "{}",
            t.label
        );
        let aid = r.body["id"].as_i64().unwrap();
        let r = t
            .get(&format!("/api/v1/stock/{id}/photos"), Some(&viewer))
            .await;
        assert_eq!((r.status, r.body.as_array().map(Vec::len)), (200, Some(1)));
        let r = t
            .get_raw(&format!("/api/v1/attachments/{aid}/thumb"), &viewer)
            .await;
        assert_eq!(r.0, 200, "{}", t.label);
        let nobody = t.token_with("nikto", &[Permission::OrdersEdit]).await;
        let r = t
            .get_raw(&format!("/api/v1/attachments/{aid}/file"), &nobody)
            .await;
        assert_eq!(r.0, 403, "{}", t.label);
    }
}

#[tokio::test]
async fn compatible_parts_and_deleted_items_have_separate_rights_and_versions() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let reader = t.token_with("reader", &[Permission::StockView]).await;
        let intake = t.token_with("intake", &[Permission::OrdersEdit]).await;
        let mut matches = vec![];
        for (brand, model, name, quantity) in [
            ("B", "A52", "A52 B", 10),
            ("A", "A52s", "A52 B", 5),
            ("A", "A52", "Дисплей", 0),
            ("a", "a52", "Шлейф", 2),
        ] {
            let r = t
                .send(
                    Method::POST,
                    "/api/v1/stock",
                    Some(&admin),
                    Some(json!({
                        "name": name, "brand": brand, "model": model, "quantity": quantity
                    })),
                )
                .await;
            assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
            if name != "A52 B" {
                matches.push(r.body["id"].as_i64().unwrap());
            }
        }
        let query = "/api/v1/stock?brand=a&model=A52&sort=quantity&descending=true";
        assert_eq!(t.get(query, Some(&intake)).await.status, 403);
        let first = t.get(&format!("{query}&limit=1"), Some(&reader)).await;
        assert_eq!(first.status, 200, "{}: {}", t.label, first.body);
        assert_eq!(ids(&first.body), [matches[1]]);
        assert_eq!(first.body["total"], 2);
        let second = t
            .get(&format!("{query}&limit=1&offset=1"), Some(&reader))
            .await;
        assert_eq!(ids(&second.body), [matches[0]]);
        let id = matches[0];
        let delete = format!("/api/v1/stock/{id}?version=1");
        assert_eq!(
            t.send(Method::DELETE, &delete, Some(&admin), None)
                .await
                .status,
            204
        );
        assert_eq!(ids(&t.get(query, Some(&reader)).await.body), [matches[1]]);
        let deleted = "/api/v1/stock?deleted=true&query=a52";
        assert_eq!(t.get(deleted, Some(&reader)).await.status, 403);
        let page = t.get(deleted, Some(&admin)).await;
        assert_eq!(ids(&page.body), [id]);
        assert_eq!(page.body["items"][0]["version"], 2);
        let restore = format!("/api/v1/stock/{id}/restore?version=2");
        assert_eq!(
            t.send(Method::POST, &restore, Some(&reader), None)
                .await
                .status,
            403
        );
        let r = t.send(Method::POST, &restore, Some(&admin), None).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["version"], 3);
        assert_eq!(t.get(deleted, Some(&admin)).await.body["total"], 0);
        assert_eq!(t.get(query, Some(&reader)).await.body["total"], 2);
    }
}

//! Страница клиента открывается без входа, только по ключу с документа.
#![allow(clippy::unwrap_used)]

use crate::common::{
    Listen, TestApi, apis, capture_logs, create_order, new_order, status_id_by_name,
};
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request};
use http_body_util::BodyExt;
use mw_core::Actor;
use mw_db::entity::order;
use sea_orm::EntityTrait;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn context_menu_status_link_requires_only_order_access_and_stays_out_of_the_list() {
    let logs = capture_logs();
    for api in apis(Listen::Loopback).await {
        let created = api
            .send(
                Method::POST,
                "/api/v1/orders",
                None,
                Some(new_order("Тест", "", "Марка", "Модель")),
            )
            .await;
        assert_eq!(created.status, 201);
        let id = created.body["id"].as_i64().unwrap();
        let path = format!("/api/v1/orders/{id}/status-link");
        let off = api.get(&path, None).await;
        assert_eq!(off.status, 200, "{}", api.label);
        assert_eq!(off.body, json!({"url": ""}));
        let missing = api.get("/api/v1/orders/999999/status-link", None).await;
        assert_eq!(missing.status, 404);
        assert_eq!(missing.body["code"], "not_found");
        let admin = Actor::unrestricted("Тест");
        api.core
            .update_settings(
                &admin,
                mw_core::SettingsPatch {
                    status_url: Some("https://shop.example/".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let key = order::Entity::find_by_id(id)
            .one(api.core.db())
            .await
            .unwrap()
            .unwrap()
            .status_token
            .unwrap();
        let expected = json!({"url": format!("https://shop.example/status?key={key}")});
        assert_eq!(api.get(&path, None).await.body, expected);
        let reader = api.token_with("reader", &[]).await;
        assert_eq!(api.get(&path, None).await.status, 401);
        assert_eq!(api.get(&path, Some(&reader)).await.body, expected);
        let list = api.get("/api/v1/orders", Some(&reader)).await;
        assert_eq!(list.body["items"][0]["id"], id);
        assert!(!list.body.to_string().contains(&key));
        api.core.delete_order(&admin, id, 1).await.unwrap();
        assert_eq!(api.get(&path, Some(&reader)).await.body, json!({"url": ""}));
        assert!(!logs.text().contains(&key));
    }
}

async fn page(api: &TestApi, path: &str) -> (u16, HeaderMap, String) {
    let resp = api
        .router
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let text = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    (status, headers, text)
}

#[tokio::test]
async fn only_current_status_is_visible_with_an_enabled_link() {
    let logs = capture_logs();
    for api in apis(Listen::Network).await {
        let auth = api.admin_token().await;
        let admin = Actor::unrestricted("Тест");
        let mut input = new_order("ТестовоеИмя", "", "НевидимаяМарка", "СкрытаяМодель");
        let mut picture = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(20, 20)
            .write_to(&mut picture, image::ImageFormat::Png)
            .unwrap();
        let photo = api
            .core
            .add_draft_attachment(&admin, "private", "private-image.png", picture.into_inner())
            .await
            .unwrap();
        input["attachment_draft"] = json!("private");
        input["checklist"] = json!({
            "template":{"id":"phone","name":"СкрытыйШаблон","items":[
                {"key":"screen","label":"Экран","group":"Корпус","icon":"display"}
            ]},
            "results":[{"key":"screen","status":"defect","note":"СкрытаяПроверка"}],
            "note":"СкрытаяЗаметка",
            "photos":[{"attachment_id":photo.id,"description":"СкрытыйДефект","x":0.0,"y":0.0,"width":1.0,"height":1.0}]
        });
        let created = create_order(&api, &auth, input).await;
        assert_eq!(created["checklist"]["photos"][0]["attachment_id"], photo.id);
        let id = created["id"].as_i64().unwrap();
        let key = order::Entity::find_by_id(id)
            .one(api.core.db())
            .await
            .unwrap()
            .unwrap()
            .status_token
            .unwrap();
        assert_eq!(key.len(), 32);
        assert!(key.bytes().all(|c| c.is_ascii_hexdigit()));
        assert!(!created.to_string().contains(&key));
        let path = format!("/status?key={key}");
        let disabled = page(&api, &path).await;
        assert_eq!(disabled.0, 404);
        let patch = |url: &str| {
            api.send(
                Method::PATCH,
                "/api/v1/settings",
                Some(&auth),
                Some(json!({"status_url": url})),
            )
        };
        for url in [
            "https://",
            "http://example.org",
            "https://a@b",
            "https://a.example/path",
            "https://a.example?user=x",
            "https://a.example/#key",
        ] {
            assert_eq!(patch(url).await.status, 422, "{url}");
        }
        let res = patch(" https://shop.example/ ").await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["status_url"], "https://shop.example");
        for bad in [
            "/status",
            "/status?key=1",
            "/status?key=bad",
            "/status?key=00000000000000000000000000000000",
            "/status?key=bad&key=other",
        ] {
            let r = page(&api, bad).await;
            assert_eq!((r.0, r.2.as_str()), (404, disabled.2.as_str()));
        }
        let (code, headers, html) = page(&api, &path).await;
        assert_eq!(code, 200);
        assert_eq!(headers["referrer-policy"], "no-referrer");
        assert_eq!(headers["cache-control"], "no-store");
        assert_eq!(headers["x-frame-options"], "DENY");
        assert!(html.contains("Диагностика"));
        for private in [
            key.as_str(),
            "ТестовоеИмя",
            "НевидимаяМарка",
            "СкрытаяМодель",
            "СкрытыйШаблон",
            "СкрытаяПроверка",
            "СкрытаяЗаметка",
            "СкрытыйДефект",
            "private-image.png",
            "checklist",
            "attachment_id",
        ] {
            assert!(!html.contains(private));
        }
        let ready = status_id_by_name(&api.core, "Готов").await;
        let order = api.core.change_status(&admin, id, 1, ready).await.unwrap();
        let html = page(&api, &path).await.2;
        assert!(html.contains("Готов"));
        assert!(!html.contains("Диагностика"));
        api.core
            .update_status(
                &admin,
                ready,
                mw_core::StatusPatch {
                    name: Some("<test>В работе & готово</test>".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let html = page(&api, &path).await.2;
        assert!(html.contains("&lt;test&gt;В работе &amp; готово&lt;/test&gt;"));
        assert!(!html.contains("<test>"));
        let hold = api.core.reserve_replacement().unwrap();
        assert_eq!(page(&api, &path).await.0, 503);
        drop(hold);
        assert_eq!(patch("").await.status, 200);
        assert_eq!(page(&api, &path).await.0, 404);
        assert_eq!(patch("https://shop.example").await.status, 200);
        api.core
            .delete_order(&admin, id, order.version)
            .await
            .unwrap();
        assert_eq!(page(&api, &path).await.0, 404);
        assert!(!logs.text().contains(&key));
    }
}

#[tokio::test]
async fn status_page_ignores_extra_query_params() {
    for api in apis(Listen::Network).await {
        let auth = api.admin_token().await;
        let created = create_order(&api, &auth, new_order("Тест", "", "Марка", "Модель")).await;
        let key = order::Entity::find_by_id(created["id"].as_i64().unwrap())
            .one(api.core.db())
            .await
            .unwrap()
            .unwrap()
            .status_token
            .unwrap();
        api.core
            .update_settings(
                &Actor::unrestricted("Тест"),
                mw_core::SettingsPatch {
                    status_url: Some("https://shop.example".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        for path in [
            format!("/status?key={key}&fbclid=x"),
            format!("/status?utm=1&key={key}"),
            format!("/status?key={key}&key=bad"),
        ] {
            let (code, _, html) = page(&api, &path).await;
            assert_eq!(code, 200);
            assert!(html.contains("Диагностика"));
            assert!(!html.contains(&key));
        }
        let (code, _, _) = page(&api, &format!("/status?key=bad&key={key}")).await;
        assert_eq!(code, 404);
    }
}

//! Вложения: загрузка, отдача файлов, подписи, удаление, черновики приёма.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::Request;
use common::{Listen, TestApi, TestResponse, apis, create_order, new_order};
use mw_domain::permission::Permission;
use serde_json::json;

fn png() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(40, 30, image::Rgb([200, 30, 30]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

async fn upload(
    t: &TestApi,
    path: &str,
    token: &str,
    content_type: &str,
    body: Vec<u8>,
) -> TestResponse {
    let req = Request::post(path)
        .header("host", "127.0.0.1:8080")
        .header("content-type", content_type)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(body))
        .unwrap();
    t.request(req).await
}

const OCTET: &str = "application/octet-stream";

#[tokio::test]
async fn photo_upload_and_thumb() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = o["id"].as_i64().unwrap();
        let r = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments?name=photo.png"),
            &token,
            OCTET,
            png(),
        )
        .await;
        assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        assert_eq!(r.body["kind"], "photo");
        let aid = r.body["id"].as_i64().unwrap();
        let thumb = t
            .get_raw_accepting_gzip(&format!("/api/v1/attachments/{aid}/thumb"), &token)
            .await;
        assert_eq!(thumb.0, 200);
        assert_eq!(thumb.1["content-type"], "image/jpeg");
        assert!(!thumb.1.contains_key("content-encoding"));
        assert_eq!(
            thumb.1["cache-control"],
            "private, max-age=31536000, immutable"
        );
        assert_eq!(
            thumb.1["content-security-policy"],
            "sandbox; default-src 'none'; frame-ancestors 'none'"
        );
        assert_eq!(thumb.1["x-content-type-options"], "nosniff");
        assert!(
            thumb.1["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("inline")
        );
        assert_eq!(&thumb.2[..2], &[0xff, 0xd8]);
        let list = t
            .get(&format!("/api/v1/orders/{id}/attachments"), Some(&token))
            .await;
        assert_eq!(list.body.as_array().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn upload_content_types_and_limits() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = o["id"].as_i64().unwrap();
        let path = format!("/api/v1/orders/{id}/attachments?name=a.png");
        for ct in [
            "multipart/form-data; boundary=x",
            "text/plain",
            "application/json",
            "application/x-www-form-urlencoded",
        ] {
            let r = upload(&t, &path, &token, ct, png()).await;
            assert_eq!(r.status, 415, "{} {ct}", t.label);
        }
        // Octet-stream допустим только для загрузок.
        let r = upload(&t, "/api/v1/orders", &token, OCTET, b"{}".to_vec()).await;
        assert_eq!(r.status, 415);
        // Без имени.
        let r = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments"),
            &token,
            OCTET,
            png(),
        )
        .await;
        assert_eq!(r.status, 400);
        let r = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments?name=%20"),
            &token,
            OCTET,
            png(),
        )
        .await;
        assert_eq!(r.status, 400);
        // 26 МБ.
        let big = vec![0u8; 26 * 1024 * 1024];
        let r = upload(&t, &path, &token, OCTET, big).await;
        assert!(
            r.status == 413 || (r.status == 422 && r.body["code"] == "too_large"),
            "{}: {} {}",
            t.label,
            r.status,
            r.body
        );
        assert!(r.body["code"].is_string());
        // Обычные маршруты по-прежнему ограничены 1 МБ.
        let mut huge = new_order("x", "", "A", "B");
        huge["malfunction"] = json!("я".repeat(1_100_000));
        let r = t
            .send(
                axum::http::Method::POST,
                "/api/v1/orders",
                Some(&token),
                Some(huge),
            )
            .await;
        assert_eq!(r.status, 413);
    }
}

#[tokio::test]
async fn pdf_is_served_as_attachment_with_utf8_name() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = o["id"].as_i64().unwrap();
        let r = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments?name=%D0%B0%D0%BA%D1%82.pdf"),
            &token,
            OCTET,
            b"%PDF-1.4 test".to_vec(),
        )
        .await;
        assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        let aid = r.body["id"].as_i64().unwrap();
        let f = t
            .get_raw(&format!("/api/v1/attachments/{aid}/file"), &token)
            .await;
        assert_eq!(f.0, 200);
        assert_eq!(
            f.1["content-disposition"],
            "attachment; filename*=UTF-8''%D0%B0%D0%BA%D1%82.pdf"
        );
        assert_eq!(f.2, b"%PDF-1.4 test");
        assert_eq!(f.1["cache-control"], "private, max-age=31536000, immutable");
    }
}

#[tokio::test]
async fn caption_delete_and_permissions() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = o["id"].as_i64().unwrap();
        let r = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments?name=a.png"),
            &token,
            OCTET,
            png(),
        )
        .await;
        let aid = r.body["id"].as_i64().unwrap();
        let patch_path = format!("/api/v1/attachments/{aid}");
        let p = |body| {
            t.send(
                axum::http::Method::PATCH,
                &patch_path,
                Some(&token),
                Some(body),
            )
        };
        assert_eq!(
            p(json!({ "caption": "Царапина", "extra": 1 })).await.status,
            400
        );
        let r = p(json!({ "caption": "Царапина" })).await;
        assert_eq!((r.status, &r.body["caption"]), (200, &json!("Царапина")));

        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        for (method, body) in [
            (
                axum::http::Method::PATCH,
                Some(json!({ "caption": "Скол" })),
            ),
            (axum::http::Method::DELETE, None),
        ] {
            let denied = t.send(method, &patch_path, Some(&clerk), body).await;
            assert_eq!(denied.status, 403);
            assert_eq!(denied.body["code"], "forbidden");
        }
        let photos = t
            .get(&format!("/api/v1/orders/{id}/attachments"), Some(&token))
            .await;
        assert_eq!(photos.body[0]["caption"], "Царапина");

        let viewer = t.token_with("viewer", &[]).await;
        let r = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments?name=b.png"),
            &viewer,
            OCTET,
            png(),
        )
        .await;
        assert_eq!(r.status, 403);
        assert_eq!(
            t.get(&format!("/api/v1/orders/{id}/attachments"), Some(&viewer))
                .await
                .status,
            200
        );
        let d = t
            .send(
                axum::http::Method::DELETE,
                &format!("/api/v1/attachments/{aid}"),
                Some(&token),
                None,
            )
            .await;
        assert_eq!(d.status, 204);
        assert_eq!(
            t.get(&format!("/api/v1/attachments/{aid}/file"), Some(&token))
                .await
                .status,
            404
        );
    }
}

#[tokio::test]
async fn draft_flow_and_idempotent_intake() {
    for t in apis(Listen::Network).await {
        let token = t.token_with("clerk", &[Permission::OrdersCreate]).await;
        let key = "0f8fad5b-d9cb-469f-a165-70867728950e";
        for n in ["a.png", "b.png"] {
            let r = upload(
                &t,
                &format!("/api/v1/intake-drafts/{key}/attachments?name={n}"),
                &token,
                OCTET,
                png(),
            )
            .await;
            assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        }
        let l = t
            .get(
                &format!("/api/v1/intake-drafts/{key}/attachments"),
                Some(&token),
            )
            .await;
        assert_eq!(l.body.as_array().unwrap().len(), 2);
        // Выброшенный черновик.
        let other = "11111111-d9cb-469f-a165-70867728950e";
        for n in ["a.png", "b.png"] {
            upload(
                &t,
                &format!("/api/v1/intake-drafts/{other}/attachments?name={n}"),
                &token,
                OCTET,
                png(),
            )
            .await;
        }
        // Приёмщик без права правки заказов подписывает и убирает фото своего приёма.
        let first = t
            .get(
                &format!("/api/v1/intake-drafts/{other}/attachments"),
                Some(&token),
            )
            .await
            .body[0]["id"]
            .as_i64()
            .unwrap();
        let c = t
            .send(
                axum::http::Method::PATCH,
                &format!("/api/v1/attachments/{first}"),
                Some(&token),
                Some(json!({ "caption": "Скол" })),
            )
            .await;
        assert_eq!((c.status, &c.body["caption"]), (200, &json!("Скол")));
        let d = t
            .send(
                axum::http::Method::DELETE,
                &format!("/api/v1/attachments/{first}"),
                Some(&token),
                None,
            )
            .await;
        assert_eq!(d.status, 204, "{}", t.label);
        let d = t
            .send(
                axum::http::Method::DELETE,
                &format!("/api/v1/intake-drafts/{other}"),
                Some(&token),
                None,
            )
            .await;
        assert_eq!(d.status, 204);
        assert!(
            t.get(
                &format!("/api/v1/intake-drafts/{other}/attachments"),
                Some(&token)
            )
            .await
            .body
            .as_array()
            .unwrap()
            .is_empty()
        );

        let mut body = new_order("Иван", "", "A", "B");
        body["attachment_draft"] = json!(key);
        body["request_key"] = json!("req-1");
        let o = create_order(&t, &token, body.clone()).await;
        let id = o["id"].as_i64().unwrap();
        let in_order = t
            .get(&format!("/api/v1/orders/{id}/attachments"), Some(&token))
            .await;
        assert_eq!(in_order.body.as_array().unwrap().len(), 2, "{}", t.label);
        let again = create_order(&t, &token, body).await;
        assert_eq!(again["id"], o["id"]);
    }
}

/// Встроенно отдаются только растровые фото; SVG (может нести скрипт) — только скачиванием.
/// Файлы не встраиваются чужими сайтами (`Cross-Origin-Resource-Policy`).
#[tokio::test]
async fn only_raster_images_are_inline_and_files_stay_same_origin() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = o["id"].as_i64().unwrap();
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
        let r = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments?name=pic.svg"),
            &token,
            OCTET,
            svg.to_vec(),
        )
        .await;
        assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        assert_eq!(r.body["kind"], "file");
        assert_eq!(r.body["content_type"], "image/svg+xml");
        let aid = r.body["id"].as_i64().unwrap();
        let f = t
            .get_raw(&format!("/api/v1/attachments/{aid}/file"), &token)
            .await;
        assert_eq!(f.0, 200);
        assert_eq!(
            f.1["content-disposition"],
            "attachment; filename*=UTF-8''pic.svg"
        );
        assert_eq!(f.1["cross-origin-resource-policy"], "same-origin");

        let p = upload(
            &t,
            &format!("/api/v1/orders/{id}/attachments?name=photo.png"),
            &token,
            OCTET,
            png(),
        )
        .await;
        let pid = p.body["id"].as_i64().unwrap();
        for (variant, name) in [("file", "photo.jpg"), ("thumb", "photo.thumb.jpg")] {
            let r = t
                .get_raw(&format!("/api/v1/attachments/{pid}/{variant}"), &token)
                .await;
            assert_eq!(r.0, 200);
            assert_eq!(
                r.1["content-disposition"],
                format!("inline; filename*=UTF-8''{name}").as_str(),
                "{variant}"
            );
            assert_eq!(r.1["cross-origin-resource-policy"], "same-origin");
        }
    }
}

#[tokio::test]
async fn client_files_require_client_rights_and_download_as_originals() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let order = create_order(&t, &admin, new_order("Клиент", "", "А", "Б")).await;
        let client_id = order["client_id"].as_i64().unwrap();
        let base = format!("/api/v1/clients/{client_id}/attachments");
        let upload_to = format!("{base}?name=%D0%BF%D0%BB%D0%B0%D1%82%D0%B0.brd");
        let editor = t
            .token_with(
                "editor",
                &[Permission::ClientsView, Permission::ClientsEdit],
            )
            .await;
        let viewer = t.token_with("viewer", &[Permission::ClientsView]).await;
        let orders = t
            .token_with(
                "orders",
                &[Permission::OrdersEdit, Permission::OrdersCreate],
            )
            .await;
        for ct in [
            "multipart/form-data; boundary=x",
            "text/plain",
            "application/json",
        ] {
            assert_eq!(
                upload(&t, &upload_to, &editor, ct, vec![1]).await.status,
                415
            );
        }
        assert_eq!(
            upload(&t, &format!("{base}?name=%20"), &editor, OCTET, vec![1])
                .await
                .status,
            400
        );
        assert_eq!(
            upload(&t, &upload_to, &viewer, OCTET, vec![1]).await.status,
            403
        );
        let bytes = vec![0xD5; 2 * 1024 * 1024];
        let saved = upload(&t, &upload_to, &editor, OCTET, bytes.clone()).await;
        assert_eq!(saved.status, 201, "{}: {}", t.label, saved.body);
        assert_eq!(saved.body["client_id"], client_id);
        assert_eq!(saved.body["name"], "плата.brd");
        assert!(saved.body["order_id"].is_null());
        let id = saved.body["id"].as_i64().unwrap();
        let file = format!("/api/v1/attachments/{id}/file");
        assert_eq!(t.get(&base, Some(&viewer)).await.body, json!([saved.body]));
        assert_eq!(t.get(&base, Some(&orders)).await.status, 403);
        assert_eq!(t.get_raw(&file, &orders).await.0, 403);
        let (status, headers, body) = t.get_raw(&file, &viewer).await;
        assert_eq!(status, 200);
        assert_eq!(
            headers["content-disposition"],
            "attachment; filename*=UTF-8''%D0%BF%D0%BB%D0%B0%D1%82%D0%B0.brd"
        );
        assert_eq!(headers["content-type"], OCTET);
        assert_eq!(headers["cache-control"], "private, no-store");
        assert_eq!(body, bytes);
    }
}

#[tokio::test]
async fn work_files_stream_past_photo_limit_and_download_once() {
    use axum::http::Method;
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Клиент", "", "A", "B")).await;
        let id = order["id"].as_i64().unwrap();
        let folders = format!("/api/v1/clients/{}/folders", order["client_id"]);
        assert_eq!(t.get(&folders, Some(&token)).await.body, json!([id]));
        let base = format!("/api/v1/orders/{id}");
        let path = format!("{base}/files?name=board.bin");
        assert_eq!(
            upload(&t, &path, &token, "text/plain", vec![2])
                .await
                .status,
            415
        );
        let reader = t.token_with("reader", &[]).await;
        assert_eq!(upload(&t, &path, &reader, OCTET, vec![2]).await.status, 403);
        let large = vec![37; 26 * 1024 * 1024];
        let saved = upload(&t, &path, &token, OCTET, large.clone()).await;
        assert_eq!(saved.status, 201, "{}", saved.body);
        assert_eq!(
            saved.body,
            json!({"name":"board.bin","size":large.len(),"directory":false})
        );
        assert_eq!(
            t.get(&format!("{base}/files"), Some(&token)).await.body,
            json!([saved.body])
        );
        let ticket = t
            .send(
                Method::POST,
                &format!("{base}/download?name=board.bin"),
                Some(&token),
                None,
            )
            .await;
        let url = format!("{base}/download?ticket={}", ticket.body.as_str().unwrap());
        let (status, headers, bytes) = t.get_raw(&url, &token).await;
        assert_eq!(status, 200);
        assert!(
            headers["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("attachment")
        );
        assert_eq!(bytes.len(), large.len());
        assert!(bytes == large);
        assert_eq!(t.get(&url, None).await.status, 401);
        assert_eq!(
            t.send(Method::DELETE, &path, Some(&reader), None)
                .await
                .status,
            403
        );
        assert_eq!(
            t.send(Method::DELETE, &path, Some(&token), None)
                .await
                .status,
            204
        );
        assert_eq!(
            t.get(&format!("{base}/files"), Some(&token)).await.body,
            json!([])
        );
    }
}

async fn order_with_work_file(t: &TestApi, token: Option<&str>) -> String {
    let order = t
        .send(
            axum::http::Method::POST,
            "/api/v1/orders",
            token,
            Some(new_order("Клиент", "", "A", "B")),
        )
        .await;
    assert_eq!(order.status, 201);
    let base = format!("/api/v1/orders/{}", order.body["id"]);
    let mut req = Request::post(format!("{base}/files?name=work.txt"))
        .header("host", "127.0.0.1:8080")
        .header("content-type", OCTET);
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    assert_eq!(
        t.request(req.body(Body::from("work")).unwrap())
            .await
            .status,
        201
    );
    base
}

async fn download_url(t: &TestApi, base: &str, token: Option<&str>) -> String {
    let r = t
        .send(
            axum::http::Method::POST,
            &format!("{base}/download?name=work.txt"),
            token,
            None,
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    format!("{base}/download?ticket={}", r.body.as_str().unwrap())
}

#[tokio::test]
async fn download_tickets_are_limited_per_user() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let other = t.token_with("reader", &[]).await;
        let base = order_with_work_file(&t, Some(&admin)).await;
        let reader = download_url(&t, &base, Some(&other)).await;
        let mut pending = Vec::new();
        for _ in 0..17 {
            pending.push(download_url(&t, &base, Some(&admin)).await);
        }
        assert_eq!(t.get(&pending[0], None).await.status, 401);
        for link in [&pending[16], &reader] {
            let response = t.get(link, None).await;
            assert_eq!(response.status, 200);
            assert_eq!(response.body, "work");
        }
    }
}

#[tokio::test]
async fn failed_download_names_the_user_in_the_journal() {
    use axum::http::Method;
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let base = order_with_work_file(&t, Some(&admin)).await;
        let link = download_url(&t, &base, Some(&admin)).await;
        let deleted = t
            .send(
                Method::DELETE,
                &format!("{base}/files?name=work.txt"),
                Some(&admin),
                None,
            )
            .await;
        assert_eq!(deleted.status, 204);
        let response = t.get(&link, None).await;
        assert_eq!(response.status, 409);
        let id = response.headers["x-mw-request-id"].to_str().unwrap();
        let r = t
            .send(
                Method::POST,
                "/api/v1/support/diagnostics",
                Some(&admin),
                Some(json!({"request_ids":[id]})),
            )
            .await;
        assert_eq!(r.status, 200);
        let message = r.body["entries"][0]["message"].as_str().unwrap();
        assert!(message.contains("Сотрудник admin"), "{message}");
    }
}

#[tokio::test]
async fn open_mode_ticket_stops_after_sign_in_is_enabled() {
    for t in apis(Listen::Loopback).await {
        let base = order_with_work_file(&t, None).await;
        let link = download_url(&t, &base, None).await;
        t.create_admin_user("admin").await;
        assert_eq!(t.get(&link, None).await.status, 401);
    }
}

#[tokio::test]
async fn downloads_expire_and_follow_session_revocation() {
    use axum::http::Method;
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Клиент", "", "A", "B")).await;
        let base = format!("/api/v1/orders/{}", order["id"]);
        assert_eq!(
            t.send(
                Method::POST,
                &format!("{base}/folders?name=work"),
                Some(&token),
                None
            )
            .await
            .status,
            201
        );
        assert_eq!(
            upload(
                &t,
                &format!("{base}/files?name=work%2Ffirmware.bin"),
                &token,
                OCTET,
                vec![4]
            )
            .await
            .status,
            201
        );
        let link = || async {
            let code = t
                .send(
                    Method::POST,
                    &format!("{base}/download?name=work%2Ffirmware.bin"),
                    Some(&token),
                    None,
                )
                .await;
            format!("{base}/download?ticket={}", code.body.as_str().unwrap())
        };
        let url = link().await;
        t.clock.advance(chrono::Duration::minutes(1));
        assert_eq!(t.get(&url, None).await.status, 401);
        let url = link().await;
        t.core.logout(&token).await.unwrap();
        assert_eq!(t.get(&url, None).await.status, 401);
    }
}

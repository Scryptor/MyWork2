//! Документы заказа в PDF и PNG.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{Listen, apis, create_order, new_order};
use base64::Engine as _;

const STICKER_58X40: &str = "label_w_mm=58&label_h_mm=40";

#[tokio::test]
async fn intake_copies_belong_to_one_order_print_only() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let base = format!("/api/v1/orders/{}/documents", order["id"]);
        for (suffix, layout) in [
            ("&intake_copies=1", "one_per_page"),
            ("&intake_copies=2", "two_across"),
            ("", "two_across"),
        ] {
            let r = t
                .get(
                    &format!("{base}/intake_act?format=png&dpi=72{suffix}"),
                    Some(&token),
                )
                .await;
            assert_eq!(r.status, 200, "{}: {suffix}", t.label);
            assert_eq!(r.body["layout"], layout, "{}", t.label);
        }
        let (status, _, pdf) = t
            .get_raw(&format!("{base}/intake_act?intake_copies=1"), &token)
            .await;
        assert_eq!(status, 200);
        assert!(pdf.starts_with(b"%PDF-"));
        for path in [
            format!("{base}/intake_act?intake_copies=0"),
            format!("{base}/intake_act?intake_copies=3"),
            format!("{base}/sticker?intake_copies=1"),
            format!("{base}/issue_act?intake_copies=2"),
            "/api/v1/documents/intake_act?intake_copies=1".to_owned(),
        ] {
            let r = t.get(&path, Some(&token)).await;
            assert_eq!(r.status, 422, "{path}");
            assert_eq!(r.body["fields"][0]["field"], "intake_copies");
        }
    }
}

#[tokio::test]
async fn split_acts_use_the_printed_layout_before_page_selection() {
    use axum::http::Method;
    use serde_json::json;

    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let mut ids = Vec::new();
        for words in [1000, 1, 1000] {
            let mut input = new_order("Тест", "", "А", "Б");
            input["malfunction"] = json!("осмотр ".repeat(words));
            let order = create_order(&t, &token, input).await;
            ids.push(order["id"].as_i64().unwrap());
        }
        let base = format!("/api/v1/orders/{}/documents/intake_act", ids[0]);
        let template_path = "/api/v1/document-templates/intake_act";
        let mut template = t.get(template_path, Some(&token)).await.body["template"].clone();
        for (version, expected, layout, fallback) in [
            (0, 1, "two_across", false),
            (1, 0, "sheet_per_copy", false),
            (2, 1, "two_across", true),
        ] {
            if version > 0 {
                template["layout"] = json!("sheet_per_copy");
                if fallback {
                    template["blocks"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"copies":"both","body":{"type":"typst_code","code":"#nope"}}));
                }
                let saved = t
                    .send(
                        Method::PUT,
                        template_path,
                        Some(&token),
                        Some(json!({"template":template, "version":version-1})),
                    )
                    .await;
                assert_eq!(saved.status, 200, "{}: {}", t.label, saved.body);
            }

            let png = t
                .get(&format!("{base}?format=png&dpi=72&pages=1"), Some(&token))
                .await;
            assert_eq!(png.status, 200, "{}", t.label);
            assert_eq!(png.body["layout"], layout);
            assert_eq!(png.body["standard_fallback"], fallback);
            assert_eq!(png.body["pages"].as_array().unwrap().len(), 1);
            assert_eq!(png.body["split_acts"], expected, "{}", t.label);
            for (query, count) in [("pages=1", expected), ("intake_copies=1", 0)] {
                let (status, headers, pdf) = t.get_raw(&format!("{base}?{query}"), &token).await;
                assert_eq!(status, 200, "{}", t.label);
                assert!(pdf.starts_with(b"%PDF-"));
                assert_eq!(headers["x-mw-split-acts"], count.to_string());
            }
            let (status, headers, pdf) = t
                .post_raw(
                    "/api/v1/documents/intake_act/batch",
                    &token,
                    json!({"order_ids":[ids[0], ids[1], ids[2], ids[2], ids[0]]}),
                )
                .await;
            assert_eq!(status, 200, "{}", t.label);
            assert_eq!(
                headers["content-disposition"],
                "inline; filename=\"akt-priema-3.pdf\""
            );
            assert!(pdf.starts_with(b"%PDF-"));
            assert_eq!(headers["x-mw-split-acts"], (expected * 2).to_string());
        }
        let stored = t.get(template_path, Some(&token)).await.body;
        assert_eq!(stored["version"], 2);
        assert_eq!(stored["template"], template);
    }
}

fn png_size(png: &[u8]) -> (u32, u32) {
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

#[tokio::test]
async fn order_act_comes_as_pdf_named_after_the_order() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = order["id"].as_i64().unwrap();
        for (kind, name) in [
            ("intake_act", "akt-priema"),
            ("issue_act", "akt-vydachi"),
            ("warranty_intake_act", "akt-priema-garantiya"),
            ("warranty_issue_act", "akt-vydachi-garantiya"),
            ("sticker", "naklejka"),
        ] {
            let (status, headers, body) = t
                .get_raw(&format!("/api/v1/orders/{id}/documents/{kind}"), &token)
                .await;
            assert_eq!(status, 200, "{}: {kind}", t.label);
            assert_eq!(headers["content-type"], "application/pdf");
            assert_eq!(
                headers["content-disposition"],
                format!("inline; filename=\"{name}-{id}.pdf\"").as_str(),
                "{}",
                t.label
            );
            assert!(body.starts_with(b"%PDF-"), "{}: {kind}", t.label);
        }
    }
}

#[tokio::test]
async fn sticker_png_has_the_label_size_at_the_raster_dpi() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = order["id"].as_i64().unwrap();
        // The preview is rendered at 110 dpi, the barcode snaps to the 203 dpi printer.
        let r = t
            .get(
                &format!(
                    "/api/v1/orders/{id}/documents/sticker?format=png&dpi=110&printer_dpi=203&{STICKER_58X40}"
                ),
                Some(&token),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["dpi"], 110);
        assert!((r.body["width_mm"].as_f64().unwrap() - 58.0).abs() < 0.01);
        assert!((r.body["height_mm"].as_f64().unwrap() - 40.0).abs() < 0.01);
        let pages = r.body["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 1, "{}", t.label);
        let png = base64::engine::general_purpose::STANDARD
            .decode(pages[0].as_str().unwrap())
            .unwrap();
        assert_eq!(&png[..4], b"\x89PNG", "{}", t.label);
        let (w, h) = png_size(&png);
        let px = |mm: f64| mm / 25.4 * 110.0;
        assert!(
            (f64::from(w) - px(58.0)).abs() <= 1.0 && (f64::from(h) - px(40.0)).abs() <= 1.0,
            "{}: {w}x{h}",
            t.label
        );
        // PNG by default: 110 dpi.
        let r = t
            .get(
                &format!("/api/v1/orders/{id}/documents/sticker?format=png"),
                Some(&token),
            )
            .await;
        assert_eq!(r.body["dpi"], 110, "{}", t.label);
        assert_eq!(r.body["layout"], "one_per_page");
        let act = t
            .get(
                &format!("/api/v1/orders/{id}/documents/issue_act?format=png"),
                Some(&token),
            )
            .await;
        assert_eq!(act.body["layout"], "two_across", "{}", t.label);
    }
}

#[tokio::test]
async fn wrong_parameters_are_rejected_in_russian() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = order["id"].as_i64().unwrap();
        let base = format!("/api/v1/orders/{id}/documents/sticker");
        for (query, field) in [
            ("format=png&dpi=1000", "dpi"),
            ("format=png&dpi=71", "dpi"),
            ("printer_dpi=601", "printer_dpi"),
            ("label_w_mm=14&label_h_mm=40", "label_w_mm"),
            ("label_w_mm=58&label_h_mm=201", "label_h_mm"),
            ("offset_x_mm=10.5", "offset_x_mm"),
            ("offset_y_mm=-11", "offset_y_mm"),
        ] {
            let r = t.get(&format!("{base}?{query}"), Some(&token)).await;
            assert_eq!(r.status, 422, "{}: {query}: {}", t.label, r.body);
            assert_eq!(r.body["fields"][0]["field"], field, "{}: {query}", t.label);
            assert!(!r.body["fields"][0]["message"].as_str().unwrap().is_empty());
        }
        for query in [
            "label_w_mm=58",
            "label_h_mm=40",
            "format=pdf&dpi=203",
            "format=gif",
            "dpi=abc&format=png",
            "unknown=1",
        ] {
            let r = t.get(&format!("{base}?{query}"), Some(&token)).await;
            assert_eq!(r.status, 400, "{}: {query}: {}", t.label, r.body);
            assert_eq!(r.body["code"], "bad_request", "{}: {query}", t.label);
        }
        let r = t.get(&format!("{base}?dpi=203"), Some(&token)).await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);
        assert!(
            r.body["message"].as_str().unwrap().contains("png"),
            "{}: {}",
            t.label,
            r.body
        );
        let r = t
            .get("/api/v1/orders/999999/documents/sticker", Some(&token))
            .await;
        assert_eq!(r.status, 404, "{}: {}", t.label, r.body);
        let r = t
            .get(
                &format!("/api/v1/orders/{id}/documents/contract"),
                Some(&token),
            )
            .await;
        assert!(
            r.status == 400 || r.status == 404,
            "{}: {}",
            t.label,
            r.status
        );
    }
}

/// `pages` выбирает страницы: неверная запись — 422 `pages` `invalid`, страница за концом документа —
/// 422 `pages` `out_of_range`, верный выбор — только эти страницы, в PDF и в PNG.
#[tokio::test]
async fn pages_choose_what_is_exported() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = order["id"].as_i64().unwrap();
        let base = format!("/api/v1/orders/{id}/documents/intake_act");
        for (query, code) in [
            ("pages=abc", "invalid"),
            ("pages=0", "invalid"),
            ("pages=1,,2", "invalid"),
            ("format=png&pages=2-1", "invalid"),
            ("pages=5", "out_of_range"),
            ("format=png&pages=1-2", "out_of_range"),
        ] {
            let r = t.get(&format!("{base}?{query}"), Some(&token)).await;
            assert_eq!(r.status, 422, "{}: {query}: {}", t.label, r.body);
            assert_eq!(
                r.body["fields"][0]["field"], "pages",
                "{}: {query}",
                t.label
            );
            assert_eq!(r.body["fields"][0]["code"], code, "{}: {query}", t.label);
            assert!(!r.body["fields"][0]["message"].as_str().unwrap().is_empty());
        }
        let (status, headers, body) = t.get_raw(&format!("{base}?pages=1"), &token).await;
        assert_eq!(status, 200, "{}", t.label);
        assert_eq!(headers["content-type"], "application/pdf");
        assert!(body.starts_with(b"%PDF-"), "{}", t.label);
        let r = t
            .get(&format!("{base}?format=png&pages=%201%20"), Some(&token))
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["pages"].as_array().unwrap().len(), 1, "{}", t.label);
        // Документ без заказа — тот же параметр.
        let (status, _, _) = t
            .get_raw("/api/v1/documents/issue_act?pages=1", &token)
            .await;
        assert_eq!(status, 200, "{}", t.label);
    }
}

#[tokio::test]
async fn without_an_order_the_blank_and_calibration_print_and_the_rest_are_samples() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (status, headers, body) = t.get_raw("/api/v1/documents/issue_act", &token).await;
        assert_eq!(status, 200, "{}", t.label);
        assert_eq!(
            headers["content-disposition"], "inline; filename=\"akt-vydachi.pdf\"",
            "{}",
            t.label
        );
        assert!(body.starts_with(b"%PDF-"), "{}", t.label);

        let r = t
            .get(
                "/api/v1/documents/calibration?format=png&label_w_mm=40&label_h_mm=30",
                Some(&token),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert!((r.body["width_mm"].as_f64().unwrap() - 40.0).abs() < 0.01);
        assert!((r.body["height_mm"].as_f64().unwrap() - 30.0).abs() < 0.01);

        let (status, headers, _) = t
            .get_raw("/api/v1/documents/blank_intake_act", &token)
            .await;
        assert_eq!(status, 200, "{}", t.label);
        assert_eq!(
            headers["content-disposition"], "inline; filename=\"akt-priema-pustoj.pdf\"",
            "{}",
            t.label
        );
        let (_, headers, _) = t.get_raw("/api/v1/documents/calibration", &token).await;
        assert_eq!(
            headers["content-disposition"], "inline; filename=\"kalibrovka.pdf\"",
            "{}",
            t.label
        );
    }
}

/// Документы с данными клиента не оседают в кэше браузера и прокси: оба маршрута, PDF и PNG.
#[tokio::test]
async fn documents_are_never_cached() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
        let id = order["id"].as_i64().unwrap();
        for path in [
            format!("/api/v1/orders/{id}/documents/intake_act"),
            format!("/api/v1/orders/{id}/documents/sticker?format=png"),
            "/api/v1/documents/issue_act".to_owned(),
            "/api/v1/documents/calibration?format=png".to_owned(),
        ] {
            let (status, headers, _) = t.get_raw(&path, &token).await;
            assert_eq!(status, 200, "{}: {path}", t.label);
            assert_eq!(
                headers["cache-control"], "private, no-store",
                "{}: {path}",
                t.label
            );
        }
    }
}

#[tokio::test]
async fn documents_need_a_signed_in_user() {
    for t in apis(Listen::Network).await {
        t.create_admin_user("admin").await;
        let r = t.get("/api/v1/documents/issue_act", None).await;
        assert_eq!(r.status, 401, "{}", t.label);
        let r = t.get("/api/v1/orders/1/documents/intake_act", None).await;
        assert_eq!(r.status, 401, "{}", t.label);
    }
}

#[tokio::test]
async fn batch_comes_as_one_pdf_named_after_the_count() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let mut ids = Vec::new();
        for _ in 0..3 {
            let order = create_order(&t, &token, new_order("Иван", "", "A", "B")).await;
            ids.push(order["id"].as_i64().unwrap());
        }
        let body = serde_json::json!({
            "order_ids": [ids[0], ids[1], ids[2], ids[0]],
            "label_w_mm": 58, "label_h_mm": 40,
        });
        let (status, headers, pdf) = t
            .post_raw("/api/v1/documents/sticker/batch", &token, body)
            .await;
        assert_eq!(status, 200, "{}", t.label);
        assert_eq!(headers["content-type"], "application/pdf");
        assert_eq!(
            headers["content-disposition"], "inline; filename=\"naklejka-3.pdf\"",
            "{}",
            t.label
        );
        assert_eq!(headers["cache-control"], "private, no-store");
        assert!(pdf.starts_with(b"%PDF-"), "{}", t.label);

        // Лишнее поле — 400.
        let r = t
            .send(
                axum::http::Method::POST,
                "/api/v1/documents/sticker/batch",
                Some(&token),
                Some(serde_json::json!({"order_ids": [ids[0]], "extra": 1})),
            )
            .await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);

        // Нет заказа — 404 с номером в сообщении.
        let r = t
            .send(
                axum::http::Method::POST,
                "/api/v1/documents/sticker/batch",
                Some(&token),
                Some(serde_json::json!({"order_ids": [ids[0], 999999]})),
            )
            .await;
        assert_eq!(r.status, 404, "{}: {}", t.label, r.body);
        assert!(
            r.body["message"]
                .as_str()
                .unwrap()
                .contains("Заказ № 999999 не найден"),
            "{}: {}",
            t.label,
            r.body
        );

        // Вид без заказа и пустой список — 422.
        let r = t
            .send(
                axum::http::Method::POST,
                "/api/v1/documents/calibration/batch",
                Some(&token),
                Some(serde_json::json!({"order_ids": [ids[0]]})),
            )
            .await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        let r = t
            .send(
                axum::http::Method::POST,
                "/api/v1/documents/sticker/batch",
                Some(&token),
                Some(serde_json::json!({"order_ids": []})),
            )
            .await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
    }
}

#[tokio::test]
async fn batch_needs_a_signed_in_user() {
    for t in apis(Listen::Network).await {
        t.create_admin_user("admin").await;
        let r = t
            .send(
                axum::http::Method::POST,
                "/api/v1/documents/sticker/batch",
                None,
                Some(serde_json::json!({"order_ids": [1]})),
            )
            .await;
        assert_eq!(r.status, 401, "{}", t.label);
    }
}

#[tokio::test]
async fn checklist_document_uses_the_saved_stage_and_only_the_selected_photo_crop() {
    use axum::body::Body;
    use axum::http::{Method, Request};
    use serde_json::json;

    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let mut body = new_order("Клиент", "", "Марка", "Модель");
        let mut sheet = json!({
            "template":{"id":"phone","name":"Телефон","items":[
                {"key":"screen","label":"Экран","group":"Корпус","icon":"display"}
            ]},
            "results":[{"key":"screen","status":"defect","note":"Полоса"}],
            "note":"Проверка экрана",
            "photos":[]
        });
        body["checklist"] = sheet.clone();
        let order = create_order(&t, &token, body).await;
        let id = order["id"].as_i64().unwrap();
        let path = format!("/api/v1/orders/{id}");
        let intake = format!("{path}/checklist/intake/document");
        let outgoing = format!("{path}/checklist/outgoing/document");
        assert_eq!(t.get(&intake, None).await.status, 401);
        assert_eq!(t.get(&outgoing, Some(&token)).await.status, 404);
        let (status, headers, pdf) = t.get_raw(&intake, &token).await;
        assert_eq!(status, 200, "{}", t.label);
        assert_eq!(headers["content-type"], "application/pdf");
        assert_eq!(headers["cache-control"], "private, no-store");
        assert!(pdf.starts_with(b"%PDF-"));

        let img = image::RgbImage::from_fn(160, 80, |x, _| {
            image::Rgb(if x < 80 { [255, 0, 0] } else { [0, 255, 0] })
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let req = Request::post(format!("{path}/attachments?name=detail.png"))
            .header("host", "127.0.0.1:8080")
            .header("content-type", "application/octet-stream")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(bytes.into_inner()))
            .unwrap();
        let photo = t.request(req).await;
        assert_eq!(photo.status, 201);
        sheet["photos"] = json!([{
            "attachment_id":photo.body["id"], "description":"Правый край",
            "x":0.5, "y":0.0, "width":0.5, "height":1.0
        }]);
        let patch = t
            .send(
                Method::PATCH,
                &format!("{path}?version=1"),
                Some(&token),
                Some(json!({"outgoing_checklist":sheet})),
            )
            .await;
        assert_eq!(patch.status, 200, "{}: {}", t.label, patch.body);
        for (url, count) in [(&intake, 1), (&outgoing, 2)] {
            let r = t
                .get(&format!("{url}?format=png&dpi=72"), Some(&token))
                .await;
            assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
            assert_eq!(r.body["layout"], "one_per_page");
            assert_eq!(r.body["pages"].as_array().unwrap().len(), count);
            assert!((r.body["width_mm"].as_f64().unwrap() - 210.).abs() < 0.01);
            assert!((r.body["height_mm"].as_f64().unwrap() - 297.).abs() < 0.01);
            if count == 2 {
                let png = base64::engine::general_purpose::STANDARD
                    .decode(r.body["pages"][1].as_str().unwrap())
                    .unwrap();
                let page = image::load_from_memory(&png).unwrap().to_rgb8();
                assert!(page.pixels().filter(|p| p[1] > 220 && p[0] < 30).count() > 10000);
                assert!(!page.pixels().any(|p| p[0] > 220 && p[1] < 30));
            }
        }
        sheet["photos"] = serde_json::Value::Array(vec![sheet["photos"][0].clone(); 12]);
        let updated = t
            .send(
                Method::PATCH,
                &format!("{path}?version=2"),
                Some(&token),
                Some(json!({"outgoing_checklist":sheet})),
            )
            .await;
        assert_eq!(updated.status, 200);
        let raster = t
            .get(&format!("{outgoing}?format=png&dpi=300"), Some(&token))
            .await;
        assert_eq!(raster.status, 200);
        let dpi = raster.body["dpi"].as_u64().unwrap();
        assert_eq!(raster.body["pages"].as_array().unwrap().len(), 7);
        assert!((140..300).contains(&dpi));
        let raw = base64::engine::general_purpose::STANDARD
            .decode(raster.body["pages"][0].as_str().unwrap())
            .unwrap();
        let (width, height) = png_size(&raw);
        assert!(width * height * 7 * 4 < 64 * 1024 * 1024);
        assert!((f64::from(width) - 210.0 / 25.4 * dpi as f64).abs() < 1.0);
        let (status, _, pdf) = t.get_raw(&format!("{outgoing}?pages=2"), &token).await;
        assert_eq!(status, 200);
        assert!(pdf.starts_with(b"%PDF-"));
        assert_eq!(
            t.get(&format!("{intake}?pages=2"), Some(&token))
                .await
                .status,
            422
        );
    }
}

#[tokio::test]
async fn checklist_prints_a_summary_or_individual_pages_without_reading_other_photos() {
    use axum::http::Method;
    use mw_core::{Actor, AttachmentVariant};
    use serde_json::json;

    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Клиент", "", "Марка", "Модель")).await;
        let id = order["id"].as_i64().unwrap();
        let path = format!("/api/v1/orders/{id}");
        let url = format!("{path}/checklist/intake/document");
        let actor = Actor::unrestricted("Тест");
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(80, 60)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let original = t
            .core
            .add_order_attachment(&actor, id, "missing.png", bytes.get_ref().clone())
            .await
            .unwrap();
        let present = t
            .core
            .add_order_attachment(&actor, id, "ok.png", bytes.into_inner())
            .await
            .unwrap();
        let crop = |attachment_id: i64| json!({"attachment_id":attachment_id,"description":"Скол","x":0.0,"y":0.0,"width":1.0,"height":1.0});
        let sheet = json!({
            "template":{"id":"phone","name":"Телефон","items":[
                {"key":"screen","label":"Экран","group":"Корпус","icon":"display"}
            ]},
            "results":[],
            "note":"",
            "photos":[crop(original.id),crop(original.id),crop(present.id)]
        });
        let saved = t
            .send(
                Method::PATCH,
                &format!("{path}?version=1"),
                Some(&token),
                Some(json!({"checklist":sheet})),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let before = t
            .get(&format!("{url}?format=png&dpi=72"), Some(&token))
            .await;
        assert_eq!(before.status, 200);
        let file = t
            .core
            .attachment_file(&actor, original.id, AttachmentVariant::Full)
            .await
            .unwrap();
        std::fs::rename(&file.path, file.path.with_extension("missing")).unwrap();

        let (status, _, pdf) = t.get_raw(&format!("{url}?pages=1"), &token).await;
        assert_eq!(status, 200, "{}", t.label);
        assert!(pdf.starts_with(b"%PDF-"));
        for (selection, indices) in [("1", vec![0]), ("3", vec![2]), ("1,3", vec![0, 2])] {
            let r = t
                .get(
                    &format!("{url}?format=png&dpi=72&pages={selection}"),
                    Some(&token),
                )
                .await;
            assert_eq!(r.status, 200, "{} {selection}", t.label);
            let pages = r.body["pages"].as_array().unwrap();
            assert_eq!(pages.len(), indices.len());
            for (page, index) in pages.iter().zip(indices) {
                assert!(
                    page == &before.body["pages"][index],
                    "Сохраняются номера листов и фото"
                );
            }
        }
        for suffix in ["", "?pages=2"] {
            assert_eq!(
                t.get(&format!("{url}{suffix}"), Some(&token)).await.status,
                422,
                "{}",
                t.label
            );
        }
    }
}

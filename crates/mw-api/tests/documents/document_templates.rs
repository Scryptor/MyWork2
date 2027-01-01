//! Шаблоны документов: список, правка, превью черновика, файл `.mwtemplate`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{Listen, apis, create_order, new_order};
use axum::http::Method;
use mw_domain::permission::Permission;
use serde_json::{Value, json};

const BASE: &str = "/api/v1/document-templates";

fn text_block(text: &str) -> Value {
    json!({
        "copies": "both",
        "body": {"type": "text", "text": text, "size_pt": null, "bold": false, "align": "left"}
    })
}

#[tokio::test]
async fn templates_round_trip_over_http() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get(BASE, Some(&token)).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body.as_array().unwrap().len(), 7, "{}", t.label);

        let r = t.get(&format!("{BASE}/intake_act"), Some(&token)).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["version"], 0);
        assert_eq!(r.body["custom"], false);
        let mut template = r.body["template"].clone();
        template["blocks"]
            .as_array_mut()
            .unwrap()
            .push(text_block("Правка"));

        let put = |version: i64, template: Value| {
            let t = &t;
            let token = token.clone();
            async move {
                t.send(
                    Method::PUT,
                    &format!("{BASE}/intake_act"),
                    Some(&token),
                    Some(json!({"template": template, "version": version})),
                )
                .await
            }
        };
        let r = put(0, template.clone()).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["version"], 1);
        assert_eq!(r.body["custom"], true);

        let mut other = template.clone();
        other["blocks"]
            .as_array_mut()
            .unwrap()
            .push(text_block("Ещё"));
        let r = put(0, other).await;
        assert_eq!(r.status, 409, "{}: {}", t.label, r.body);

        let mut extra = template.clone();
        extra["blocks"][0]["body"]["surprise"] = json!(1);
        let r = put(1, extra).await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);

        let mut bad = template.clone();
        bad["page"]["size"] = json!("a5");
        bad["layout"] = json!("two_per_a4");
        let r = put(1, bad).await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["fields"][0]["field"], "layout", "{}", t.label);
    }
}

#[tokio::test]
async fn preview_returns_pages() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get(&format!("{BASE}/intake_act"), Some(&token)).await;
        let template = r.body["template"].clone();
        let body = json!({"template": template});
        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/intake_act/preview"),
                Some(&token),
                Some(body.clone()),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(
            r.headers["cache-control"], "private, no-store",
            "{}",
            t.label
        );
        assert!(
            !r.body["pages"].as_array().unwrap().is_empty(),
            "{}",
            t.label
        );
        assert!((r.body["width_mm"].as_f64().unwrap() - 297.0).abs() < 0.01);

        let plain = t.token_with("plain", &[Permission::OrdersCreate]).await;
        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/intake_act/preview"),
                Some(&plain),
                Some(body),
            )
            .await;
        assert_eq!(r.status, 403, "{}: {}", t.label, r.body);
    }
}

#[tokio::test]
async fn sticker_qr_advice_uses_printer_resolution_not_preview_resolution() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get(&format!("{BASE}/sticker"), Some(&token)).await;
        let mut template = r.body["template"].clone();
        // 60 байт в режиме M — 33 модуля. По три точки на модуль при 203 dpi требуют 12,39 мм.
        let link = format!("https://example.org/{}", "a".repeat(40));
        template["blocks"] = json!([{
            "copies": "both",
            "body": {"type": "qr", "link": link, "size_mm": 10, "caption": "", "align": "center"}
        }]);
        for (dpi, expected) in [(203, json!(13)), (300, Value::Null)] {
            let r = t
                .send(
                    Method::POST,
                    &format!("{BASE}/sticker/preview"),
                    Some(&token),
                    Some(json!({"template": template, "dpi": 110, "printer_dpi": dpi})),
                )
                .await;
            assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
            assert_eq!(r.body.get("qr_min_size_mm"), Some(&expected), "{dpi} dpi");
            assert_eq!(r.body["pages"].as_array().unwrap().len(), 1);
        }
    }
}

/// Ошибка своего Typst-кода в превью: 422 с полем блока и строкой ошибки.
#[tokio::test]
async fn preview_names_the_code_block_and_line_of_an_error() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get(&format!("{BASE}/intake_act"), Some(&token)).await;
        let mut template = r.body["template"].clone();
        template["blocks"].as_array_mut().unwrap().insert(
            1,
            json!({"copies": "both", "body": {"type": "typst_code", "code": "#nope"}}),
        );
        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/intake_act/preview"),
                Some(&token),
                Some(json!({"template": template, "include_regions": true})),
            )
            .await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["code"], "validation", "{}", t.label);
        assert_eq!(
            r.body["message"], "Ошибка в своём Typst-коде",
            "{}",
            t.label
        );
        assert_eq!(r.body["fields"][0]["field"], "blocks.1.code", "{}", t.label);
        assert_eq!(r.body["fields"][0]["code"], "typst_error", "{}", t.label);
        assert_eq!(r.body["diagnostics"][0]["place"]["line"], 1, "{}", t.label);
        assert_eq!(
            r.body["diagnostics"][0]["place"]["block"],
            json!([1]),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn file_export_and_import() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (status, headers, body) = t.get_raw(&format!("{BASE}/intake_act/file"), &token).await;
        assert_eq!(status, 200, "{}", t.label);
        assert_eq!(headers["content-type"], "application/json");
        // Своего `Cache-Control` у файла шаблона нет: остаётся общий `no-store`.
        assert_eq!(headers["cache-control"], "no-store", "{}", t.label);
        let disposition = headers["content-disposition"].to_str().unwrap();
        assert!(disposition.starts_with("attachment"), "{disposition}");
        assert!(
            disposition.contains("akt-priema.mwtemplate"),
            "{disposition}"
        );
        let file: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(file["format"], "mwtemplate");
        assert_eq!(file["format_version"], 9);

        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/issue_act/file"),
                Some(&token),
                Some(file),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["kind"], "issue_act");

        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/issue_act/file"),
                Some(&token),
                Some(json!({"format": "x"})),
            )
            .await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["fields"][0]["field"], "format", "{}", t.label);
    }
}

fn act_band(pictures: Value) -> Value {
    json!({
        "copies": "both",
        "body": {"type": "columns", "gap_mm": 2, "columns": [[], pictures]},
        "print": {"band": true}
    })
}

#[tokio::test]
async fn act_format_v7_rejects_overlapping_pictures_before_save_and_import() {
    let logo = json!({
        "copies": "both",
        "body": {"type": "logo", "width_mm": 20, "height_mm": 10, "align": "left"},
        "print": {"picture": {"x_mm": 15, "y_mm": 2, "width_mm": 20}}
    });
    let band = act_band(json!([logo, logo]));
    assert_rejected_act(band, "blocks.0.columns.1.1.print.picture", "overlap").await;
}

#[tokio::test]
async fn act_format_v7_rejects_clipped_qr_caption_before_save_and_import() {
    let band = act_band(json!([{
        "copies": "both",
        "body": {
            "type": "qr", "size_mm": 20, "link": "https://example.org",
            "caption": "Сайт", "align": "left"
        },
        "print": {"picture": {"x_mm": 0, "y_mm": 182, "width_mm": 20}}
    }]));
    assert_rejected_act(band, "blocks.0.columns.1.0.print.picture", "outside").await;
}

#[tokio::test]
async fn act_format_v7_rejects_logo_over_barcode_digits_before_save_and_import() {
    let band = act_band(json!([{
        "copies": "both",
        "body": {"type": "barcode", "height_mm": 10, "digits": true, "align": "left"},
        "print": {"picture": {"x_mm": 0, "y_mm": 0, "width_mm": 40}}
    }, {
        "copies": "both",
        "body": {"type": "logo", "width_mm": 20, "height_mm": 10, "align": "left"},
        "print": {"picture": {"x_mm": 0, "y_mm": 13, "width_mm": 20}}
    }]));
    assert_rejected_act(band, "blocks.0.columns.1.1.print.picture", "overlap").await;
}

#[tokio::test]
async fn act_format_v7_rejects_impossible_logo_offsets_before_save_and_import() {
    let logo = json!({
        "copies": "both",
        "body": {"type": "logo", "width_mm": 100, "height_mm": 15, "align": "left"},
        "print": {"left_mm": 70, "before_mm": 200}
    });
    assert_rejected_act(logo, "blocks.0.print", "no_room").await;
}

async fn assert_rejected_act(block: Value, field: &str, code: &str) {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let url = format!("{BASE}/intake_act");
        let mut template = t.get(&url, Some(&token)).await.body["template"].clone();
        template["layout"] = json!("two_across");
        template["page"] = json!({
            "size": "a4", "landscape": true,
            "margins_mm": {"top": 6, "left": 6, "right": 6, "bottom": 0}
        });
        template["blocks"] = json!([block]);
        for (method, target, request) in [
            (
                Method::PUT,
                url.clone(),
                json!({"template": template, "version": 0}),
            ),
            (
                Method::POST,
                format!("{url}/file"),
                json!({
                    "format": "mwtemplate", "format_version": 7, "template": template
                }),
            ),
        ] {
            let r = t.send(method, &target, Some(&token), Some(request)).await;
            assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
            assert_eq!(
                r.body["fields"][0]["field"], field,
                "{}: {}",
                t.label, r.body
            );
            assert_eq!(r.body["fields"][0]["code"], code, "{}: {}", t.label, r.body);
        }
        let current = t.get(&url, Some(&token)).await;
        assert_eq!(current.body["version"], 0);
        assert_eq!(current.body["custom"], false);
    }
}

#[tokio::test]
async fn import_into_wrong_kind_is_422() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (_, _, body) = t.get_raw(&format!("{BASE}/intake_act/file"), &token).await;
        let file: Value = serde_json::from_slice(&body).unwrap();
        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/sticker/file"),
                Some(&token),
                Some(file),
            )
            .await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["fields"][0]["field"], "layout", "{}", t.label);
        assert_eq!(r.body["fields"][0]["code"], "not_allowed", "{}", t.label);
    }
}

#[tokio::test]
async fn calibration_is_422() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get(&format!("{BASE}/calibration"), Some(&token)).await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["fields"][0]["field"], "kind", "{}", t.label);
        assert_eq!(r.body["fields"][0]["code"], "not_editable", "{}", t.label);
    }
}

#[tokio::test]
async fn fields_listed() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get("/api/v1/document-fields", Some(&token)).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        let fields = r.body.as_array().unwrap();
        assert_eq!(fields.len(), 50, "{}", t.label);
        for (key, placeholder) in [
            ("order.status_url", "заказ.ссылка_статуса"),
            ("order.received_time", "заказ.время_приёма"),
            ("order.waiver", "заказ.уступка"),
            ("order.warranty_source", "заказ.основание_гарантии"),
            ("order.warranty_decision", "заказ.решение_по_гарантии"),
        ] {
            assert!(
                fields
                    .iter()
                    .any(|f| f["key"] == key && f["placeholder"] == placeholder),
                "{}: {key}",
                t.label
            );
        }
    }
}

#[tokio::test]
async fn printing_uses_saved_template() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get(&format!("{BASE}/intake_act"), Some(&token)).await;
        let mut template = r.body["template"].clone();
        template["blocks"]
            .as_array_mut()
            .unwrap()
            .push(text_block("Проверка API"));
        let r = t
            .send(
                Method::PUT,
                &format!("{BASE}/intake_act"),
                Some(&token),
                Some(json!({"template": template, "version": 0})),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        let r = t
            .get("/api/v1/documents/intake_act?format=png", Some(&token))
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert!(
            !r.body["pages"].as_array().unwrap().is_empty(),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn legacy_template_text_is_served_or_404() {
    use mw_db::entity::{legacy_import, legacy_row};
    use sea_orm::{ActiveModelTrait, ActiveValue::NotSet, Set};

    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        // Импорта нет: 404 и у вида с файлом.
        let r = t
            .get(&format!("{BASE}/intake_act/legacy"), Some(&token))
            .await;
        assert_eq!(r.status, 404, "{}: {}", t.label, r.body);

        let import = legacy_import::ActiveModel {
            id: NotSet,
            imported_at: Set(chrono::NaiveDate::from_ymd_opt(2026, 11, 1)
                .unwrap()
                .and_hms_opt(10, 0, 0)
                .unwrap()),
            source_path: Set("fixture".to_owned()),
            mode: Set("into_empty".to_owned()),
            report: Set("{}".to_owned()),
        }
        .insert(t.core.db())
        .await
        .unwrap();
        legacy_row::ActiveModel {
            id: NotSet,
            import_id: Set(import.id),
            source: Set("file".to_owned()),
            source_key: Set("Shablon_Act_Priema.htm".to_owned()),
            target_table: Set(None),
            target_id: Set(None),
            raw: Set(
                json!({"encoding": "windows-1251", "text": "<p>FIOPRINT<o:p></o:p></p>"})
                    .to_string(),
            ),
        }
        .insert(t.core.db())
        .await
        .unwrap();

        let r = t
            .get(&format!("{BASE}/intake_act/legacy"), Some(&token))
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["file"], "Shablon_Act_Priema.htm", "{}", t.label);
        assert_eq!(r.body["text"], "{клиент.фио}", "{}", t.label);
        for kind in ["sticker", "issue_act"] {
            let r = t.get(&format!("{BASE}/{kind}/legacy"), Some(&token)).await;
            assert_eq!(r.status, 404, "{} {kind}: {}", t.label, r.body);
        }
        let r = t.get(&format!("{BASE}/intake_act/legacy"), None).await;
        assert_eq!(r.status, 401, "{}", t.label);
    }
}

async fn standard(t: &crate::common::TestApi, token: &str, kind: &str) -> Value {
    let r = t.get(&format!("{BASE}/{kind}"), Some(token)).await;
    assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
    r.body["template"].clone()
}

#[tokio::test]
async fn rights_beat_validation_on_put() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let mut bad = standard(&t, &admin, "intake_act").await;
        bad["page"]["size"] = json!("a5");
        bad["layout"] = json!("two_per_a4");
        let plain = t.token_with("plain", &[Permission::OrdersCreate]).await;
        let r = t
            .send(
                Method::PUT,
                &format!("{BASE}/intake_act"),
                Some(&plain),
                Some(json!({"template": bad, "version": 0})),
            )
            .await;
        assert_eq!(r.status, 403, "{}: {}", t.label, r.body);
    }
}

#[tokio::test]
async fn put_and_file_upload_need_the_settings_right() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let template = standard(&t, &admin, "intake_act").await;
        let (_, _, file) = t.get_raw(&format!("{BASE}/intake_act/file"), &admin).await;
        let file: Value = serde_json::from_slice(&file).unwrap();
        let plain = t.token_with("plain", &[Permission::OrdersCreate]).await;
        let r = t
            .send(
                Method::PUT,
                &format!("{BASE}/intake_act"),
                Some(&plain),
                Some(json!({"template": template, "version": 0})),
            )
            .await;
        assert_eq!(r.status, 403, "{}: {}", t.label, r.body);
        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/intake_act/file"),
                Some(&plain),
                Some(file),
            )
            .await;
        assert_eq!(r.status, 403, "{}: {}", t.label, r.body);
    }
}

#[tokio::test]
async fn unknown_kind_is_400() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let template = standard(&t, &admin, "intake_act").await;
        let r = t.get(&format!("{BASE}/no_such_kind"), Some(&admin)).await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);
        let r = t
            .send(
                Method::PUT,
                &format!("{BASE}/no_such_kind"),
                Some(&admin),
                Some(json!({"template": template, "version": 0})),
            )
            .await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);
        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/no_such_kind/preview"),
                Some(&admin),
                Some(json!({"template": template})),
            )
            .await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);
    }
}

#[tokio::test]
async fn preview_of_another_kind_is_422() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let template = standard(&t, &admin, "intake_act").await;
        let r = t
            .send(
                Method::POST,
                &format!("{BASE}/issue_act/preview"),
                Some(&admin),
                Some(json!({"template": template})),
            )
            .await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["fields"][0]["field"], "kind", "{}", t.label);
        assert_eq!(r.body["fields"][0]["code"], "mismatch", "{}", t.label);
    }
}

#[tokio::test]
async fn preview_with_order_id_uses_the_order() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let template = standard(&t, &admin, "intake_act").await;
        let order =
            crate::common::create_order(&t, &admin, crate::common::new_order("Иван", "", "A", "B"))
                .await;
        let id = order["id"].as_i64().unwrap();
        let preview = |order_id: i64| {
            let (t, admin, template) = (&t, admin.clone(), template.clone());
            async move {
                t.send(
                    Method::POST,
                    &format!("{BASE}/intake_act/preview"),
                    Some(&admin),
                    Some(json!({"template": template, "order_id": order_id})),
                )
                .await
            }
        };
        let r = preview(id).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert!(!r.body["pages"].as_array().unwrap().is_empty());
        // Заказ действительно берётся из базы: несуществующий даёт 404, а не образец.
        let r = preview(id + 1000).await;
        assert_eq!(r.status, 404, "{}: {}", t.label, r.body);
    }
}

#[tokio::test]
async fn preview_renders_the_draft_not_the_standard() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let standard = standard(&t, &admin, "intake_act").await;
        let mut draft = standard.clone();
        draft["page"]["size"] = json!("a5");
        draft["page"]["landscape"] = json!(false);
        draft["layout"] = json!("one_per_page");
        let preview = |template: Value| {
            let (t, admin) = (&t, admin.clone());
            async move {
                t.send(
                    Method::POST,
                    &format!("{BASE}/intake_act/preview"),
                    Some(&admin),
                    Some(json!({"template": template})),
                )
                .await
            }
        };
        let base = preview(standard).await;
        // На книжном A5 стандартной шапке шириной 138,5 мм тесно между полями по 6 мм.
        let outside = preview(draft.clone()).await;
        assert_eq!(outside.status, 422, "{}: {}", t.label, outside.body);
        assert_eq!(outside.body["fields"][0]["code"], "outside");
        draft["page"]["margins_mm"]["left"] = json!(4);
        draft["page"]["margins_mm"]["right"] = json!(4);
        let changed = preview(draft).await;
        assert_eq!(base.status, 200, "{}: {}", t.label, base.body);
        assert_eq!(changed.status, 200, "{}: {}", t.label, changed.body);
        let width = |r: &crate::common::TestResponse| r.body["width_mm"].as_f64().unwrap();
        assert!((width(&base) - 297.0).abs() < 0.01, "{}", t.label);
        assert!((width(&changed) - 148.0).abs() < 0.01, "{}", t.label);
    }
}

#[tokio::test]
async fn block_code_over_http() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let r = t.get(&format!("{BASE}/intake_act"), Some(&token)).await;
        let template = r.body["template"].clone();
        let at = template["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .position(|b| {
                b["body"]["type"] == "text" && b["body"]["text"].as_str().unwrap().contains('{')
            })
            .unwrap();
        let url = format!("{BASE}/intake_act/block-code");
        let send = |token: String, body: Value| {
            let (t, url) = (&t, url.clone());
            async move { t.send(Method::POST, &url, Some(&token), Some(body)).await }
        };
        let r = send(token.clone(), json!({"template": template, "path": [at]})).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert!(
            r.body["code"].as_str().unwrap().contains("v(\""),
            "{}",
            t.label
        );

        let r = send(
            token.clone(),
            json!({"template": template, "path": [at], "surprise": 1}),
        )
        .await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);

        let r = send(token.clone(), json!({"template": template, "path": [999]})).await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["fields"][0]["field"], "path", "{}", t.label);
        assert_eq!(
            r.body["fields"][0]["code"], "code_unavailable",
            "{}",
            t.label
        );

        let plain = t.token_with("plain", &[Permission::OrdersCreate]).await;
        let r = send(plain, json!({"template": template, "path": [at]})).await;
        assert_eq!(r.status, 403, "{}: {}", t.label, r.body);
    }
}

#[tokio::test]
async fn fallback_without_renderer_has_private_support_detail() {
    for mut t in apis(Listen::Network).await {
        let core = mw_core::Core::open(t.core.db().clone(), t.clock.clone(), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(t.core.data_dir_path().unwrap().to_owned());
        t.router = mw_api::router(
            core,
            mw_api::ApiConfig::for_listen_addr(([0, 0, 0, 0], 8080).into()),
        );
        let token = t.admin_token().await;
        let mut template = standard(&t, &token, "intake_act").await;
        template["blocks"].as_array_mut().unwrap().insert(
            1,
            json!({"copies":"both","body":{"type":"typst_code","code":"#text[Тест]"}}),
        );
        let saved = t
            .send(
                Method::PUT,
                &format!("{BASE}/intake_act"),
                Some(&token),
                Some(json!({"template":template,"version":0})),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let printed = t
            .get("/api/v1/documents/intake_act?format=png", Some(&token))
            .await;
        assert_eq!(printed.status, 200);
        assert_eq!(printed.headers["x-mw-support-error"], "1");
        let id = printed.headers["x-mw-request-id"].to_str().unwrap();
        let details = t
            .send(
                Method::POST,
                "/api/v1/support/diagnostics",
                Some(&token),
                Some(json!({"request_ids":[id]})),
            )
            .await;
        assert!(
            details.body["entries"][0]["message"]
                .as_str()
                .unwrap()
                .contains("рендерер не настроен")
        );
    }
}

#[tokio::test]
async fn code_refusal_support_detail_has_no_field_values() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let name = "ТестоваяСтрокаКлиента";
        let order =
            crate::common::create_order(&t, &token, crate::common::new_order(name, "", "A", "B"))
                .await;
        let id = order["id"].as_i64().unwrap();
        let mut template = standard(&t, &token, "intake_act").await;
        template["blocks"].as_array_mut().unwrap().insert(
            1,
            json!({"copies":"both","body":{"type":"typst_code","code":r#"#panic(v("client.name"))"#}}),
        );
        let preview = t
            .send(
                Method::POST,
                &format!("{BASE}/intake_act/preview"),
                Some(&token),
                Some(json!({"template":template,"order_id":id})),
            )
            .await;
        assert_eq!(preview.status, 422, "{}", t.label);
        assert!(preview.body["diagnostics"].to_string().contains(name));
        let saved = t
            .send(
                Method::PUT,
                &format!("{BASE}/intake_act"),
                Some(&token),
                Some(json!({"template":template,"version":0})),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let printed = t
            .get(
                &format!("/api/v1/orders/{id}/documents/intake_act?format=png&dpi=72"),
                Some(&token),
            )
            .await;
        assert_eq!(printed.status, 200);
        assert_eq!(printed.headers["x-mw-support-error"], "1");
        for response in [preview, printed] {
            let id = response.headers["x-mw-request-id"].to_str().unwrap();
            let details = t
                .send(
                    Method::POST,
                    "/api/v1/support/diagnostics",
                    Some(&token),
                    Some(json!({"request_ids":[id]})),
                )
                .await;
            assert_eq!(details.status, 200);
            assert!(!details.body.to_string().contains(name), "{}", t.label);
            let message = details.body["entries"][0]["message"].as_str().unwrap();
            assert!(message.contains("ошибок в своём коде: 1"), "{message}");
        }
    }
}

#[tokio::test]
async fn editor_preview_is_read_only() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let editor = t.token_with("editor", &[Permission::SettingsManage]).await;
        let plain = t.token_with("plain", &[Permission::OrdersEdit]).await;
        let order = create_order(&t, &admin, new_order("Выбор", "", "А", "Б")).await;
        let path = format!("{BASE}/intake_act");
        let preview = format!("{path}/preview");
        let before = t.get(&path, Some(&editor)).await.body;
        let settings = t.core.settings();
        let mut template = before["template"].clone();
        template["blocks"] = json!([
            text_block("Условия: {Фирма.Договор_Выдачи}"),
            text_block("{ФИРМА.ДОГОВОР_ПРИЕМА}"),
            text_block("{клиент.фио}")
        ]);
        let original = json!({"template": template, "order_id": order["id"], "dpi": 72});
        let mut body = original.clone();
        body["include_regions"] = json!(true);
        body["terms_draft"] = json!({"group": "issue", "value": {"text":"Черновик<br>Обмен за 200 ₽", "formatted":false}});
        let post = |token: &str, body: Value| {
            let path = &preview;
            let token = token.to_owned();
            let api = &t;
            async move { api.send(Method::POST, path, Some(&token), Some(body)).await }
        };

        // Доступ проверяется до загрузки чужого заказа, даже если его нет.
        let mut missing = body.clone();
        missing["order_id"] = json!(999999);
        for request in [body.clone(), missing.clone()] {
            let denied = post(&plain, request).await;
            assert_eq!(denied.status, 403, "{}: {}", t.label, denied.body);
            assert_eq!(denied.body["permission"], "settings_manage");
        }
        assert_eq!(post(&editor, missing).await.status, 404);
        let response = post(&editor, body.clone()).await;
        assert_eq!(response.status, 200, "{}: {}", t.label, response.body);
        assert_eq!(response.headers["cache-control"], "private, no-store");
        let maps = response.body["editor_pages"].as_array().unwrap();
        assert_eq!(maps.len(), response.body["pages"].as_array().unwrap().len());
        assert_eq!(maps.len(), 1);
        assert_eq!(maps[0]["regions"].as_array().unwrap().len(), 6);
        for private in ["Черновик", "Выбор", "Обмен", "ФИРМА"] {
            assert!(!maps[0].to_string().contains(private));
        }
        let old = post(&editor, original).await;
        assert_eq!(old.status, 200, "{}", t.label);
        assert!(old.body.get("editor_pages").is_none());
        assert!(old.body["pages"] != response.body["pages"]);

        // Тот же заказ с теми же блоками и уже подставленным текстом выдачи.
        let mut expected = template.clone();
        expected["blocks"][0] = text_block("Условия: Черновик\nОбмен за 200 руб.");
        let baseline = post(
            &editor,
            json!({"template":expected,"order_id":order["id"],"dpi":72}),
        )
        .await;
        assert_eq!(baseline.status, 200, "{}", t.label);
        assert!(
            baseline.body["pages"] == response.body["pages"],
            "{}",
            t.label
        );
        let after = t.get(&path, Some(&editor)).await.body;
        assert_eq!(after["template"], before["template"]);
        assert_eq!(after["version"], before["version"]);
        assert_eq!(t.core.settings(), settings);

        let mut invalid = body.clone();
        invalid["terms_draft"]["value"]["firm_phone"] = json!("подмена");
        assert_eq!(post(&editor, invalid).await.status, 400);
        let mut invalid = body.clone();
        invalid["terms_draft"]["group"] = json!("firm_phone");
        assert_eq!(post(&editor, invalid).await.status, 400);
        let batch = t
            .send(
                Method::POST,
                "/api/v1/documents/intake_act/batch",
                Some(&editor),
                Some(json!({
                    "order_ids":[order["id"]],
                    "include_regions":true,
                    "terms_draft":body["terms_draft"]
                })),
            )
            .await;
        assert_eq!(batch.status, 400);
        let pdf = t
            .get(
                "/api/v1/documents/intake_act?format=pdf&include_regions=true",
                Some(&editor),
            )
            .await;
        assert_eq!(pdf.status, 400);
    }
}

#[tokio::test]
async fn editor_preview_terms_info_uses_saved_models() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let plain = t.token_with("plain", &[Permission::OrdersEdit]).await;
        let terms = "/api/v1/document-terms";
        assert_eq!(t.get(terms, Some(&plain)).await.status, 403, "{}", t.label);
        let r = t.get(terms, Some(&admin)).await;
        assert_eq!(r.status, 200, "{}", t.label);
        assert_eq!(r.headers["cache-control"], "private, no-store");
        assert_eq!(
            r.body["file_version"],
            mw_domain::document_template::TEMPLATE_FILE_VERSION
        );
        assert_eq!(
            r.body["standard"],
            json!({"text": mw_domain::act_terms::TERMS_V1, "formatted": true})
        );
        assert_eq!(
            r.body["intake_kinds"],
            json!(["intake_act", "warranty_intake_act", "blank_intake_act"])
        );
        assert_eq!(
            r.body["issue_kinds"],
            json!(["issue_act", "warranty_issue_act"])
        );
        assert_eq!(r.body["has_custom_code"], false);
        let path = format!("{BASE}/intake_act");
        let mut template = t.get(&path, Some(&admin)).await.body["template"].clone();
        template["blocks"] = json!([
            {"copies":"both","body":{"type":"columns","gap_mm":2.0,"columns":[
                [text_block("Пометка {ФИРМА.ДОГОВОР_ПРИЕМА}")],
                [text_block("{Фирма.Договор_Выдачи} {фирма.договор_выдачи}")]
            ]}},
            {"copies":"both","body":{"type":"typst_code","code":"Свой код"}}
        ]);
        let saved = t
            .send(
                Method::PUT,
                &path,
                Some(&admin),
                Some(json!({"template":template,"version":0})),
            )
            .await;
        assert_eq!(saved.status, 200, "{}: {}", t.label, saved.body);
        let mixed = t.get(terms, Some(&admin)).await.body;
        assert_eq!(mixed["intake_kinds"], r.body["intake_kinds"]);
        assert_eq!(
            mixed["issue_kinds"],
            json!(["intake_act", "issue_act", "warranty_issue_act"])
        );
        assert_eq!(mixed["has_custom_code"], true);
        assert!(!mixed.to_string().contains("Пометка"));
        assert!(!mixed.to_string().contains("Свой код"));
        template["blocks"] = json!([text_block("Свой договор")]);
        let saved = t
            .send(
                Method::PUT,
                &path,
                Some(&admin),
                Some(json!({"template":template,"version":1})),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", t.label);
        let custom = t.get(terms, Some(&admin)).await.body;
        assert_eq!(
            custom["intake_kinds"],
            json!(["warranty_intake_act", "blank_intake_act"])
        );
        assert_eq!(custom["issue_kinds"], r.body["issue_kinds"]);
        assert_eq!(custom["has_custom_code"], false);
    }
}

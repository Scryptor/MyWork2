#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::*;
use mw_core::TermsGuard;
use mw_core::documents::{
    DocumentBatchRequest, DocumentBytes, DocumentOutput, DocumentRequest, plain_text,
};
use mw_core::{ClientRef, CoreError, NewClient, NewOrder, OrderPatch, SettingsPatch};
use mw_db::entity::order;
use mw_docs::{RenderOptions, font_covers};
use mw_domain::act_terms::initial_terms;
use mw_domain::documents::DocumentKind;
use mw_domain::money::{DOC_CURRENCY_REPLACEMENTS, Money, format_money_doc};
use mw_domain::pages::PageSelection;
use sea_orm::{ActiveModelTrait, Set};

/// Между разрядами — узкий неразрывный пробел, перед знаком валюты — неразрывный, как в интерфейсе.
fn sum(text: &str) -> String {
    text.replace(' ', "\u{202f}").replace('_', "\u{a0}")
}

fn request(kind: DocumentKind, order_id: Option<i64>) -> DocumentRequest {
    DocumentRequest {
        kind,
        order_id,
        sample: false,
        options: RenderOptions::default(),
        draft: None,
        include_regions: false,
        terms_draft: None,
        pages: None,
    }
}

async fn text(t: &TestCore, req: DocumentRequest) -> String {
    t.core
        .render_document(&admin(), req.clone())
        .await
        .unwrap_or_else(|e| panic!("{}: {req:?}: {e}", t.label))
        .text()
}

/// Каждая строка — по разу в каждом экземпляре акта.
fn assert_twice(label: &str, out: &str, rows: &[String]) {
    for row in rows {
        assert_eq!(
            out.matches(row.as_str()).count(),
            2,
            "{label}: {row:?} в {out:?}"
        );
    }
}

fn order_with_client(phones_list: &[&str]) -> NewOrder {
    NewOrder {
        client: ClientRef::New(NewClient {
            full_name: "Пётр Иванов".into(),
            phones: phones(phones_list),
            ..Default::default()
        }),
        ..sample_new_order()
    }
}

#[tokio::test]
async fn international_phone_prints_once_with_code() -> Result<(), CoreError> {
    for t in cores().await {
        let order = create_order_with(&t, |n| {
            n.client = ClientRef::New(NewClient {
                full_name: "Мария".into(),
                phones: vec![country_phone("12025550143", "US")],
                ..Default::default()
            })
        })
        .await;
        let act = text(&t, request(DocumentKind::IntakeAct, Some(order.id))).await;
        assert_twice(t.label, &act, &["Телефон+1 202 555-0143".into()]);
    }
    Ok(())
}

#[tokio::test]
async fn intake_act_and_sticker_print_the_selected_day() -> Result<(), CoreError> {
    for t in cores().await {
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    received_at: Some("2026-11-10T19:50:00".parse().unwrap()),
                    ..sample_new_order()
                },
            )
            .await?;
        let act = text(&t, request(DocumentKind::IntakeAct, Some(order.id))).await;
        assert_twice(
            t.label,
            &act,
            &[
                format!("Акт приёма № {} от 11 ноября 2026", order.id),
                "Дата и время приёма10 ноября 2026 19:50".into(),
            ],
        );
        let sticker = text(&t, request(DocumentKind::Sticker, Some(order.id))).await;
        assert!(
            sticker.contains(&format!("№ {} · 10 ноября 2026", order.id)),
            "{}: {sticker}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn intake_act_prints_the_order_its_client_and_the_firm() -> Result<(), CoreError> {
    for t in cores().await {
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    firm_name: Some("Сервис «Тест»".into()),
                    ..Default::default()
                },
            )
            .await?;
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    serial: "SN-1".into(),
                    prepayment: Money::from_rubles(1500),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    ..order_with_client(&["8 (921) 123 45 67", "123456"])
                },
            )
            .await?;
        let out = text(&t, request(DocumentKind::IntakeAct, Some(order.id))).await;
        assert_twice(
            t.label,
            &out,
            &[
                format!("Акт приёма № {} от 11 ноября 2026", order.id),
                "КлиентПётр Иванов".into(),
                "Телефон+7 921 123-45-67".into(),
                "АдресНе указан".into(),
                "УстройствоТелефон Samsung A52".into(),
                "Серийный номерSN-1".into(),
                "Неисправность со слов клиента: Разбит экран".into(),
                "Предварительная стоимостьНе оговорена".into(),
                format!("Предоплата{}", sum("1 500_руб.")),
                "Сервис «Тест»".into(),
                order.barcode.clone(),
            ],
        );
        assert!(!out.contains("12-34-56"), "{}: {out:?}", t.label);
        assert!(font_covers(&out).is_empty(), "{}: {out:?}", t.label);

        // The sign of the settings, as it is when the font has it.
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    currency_symbol: Some("€".into()),
                    ..Default::default()
                },
            )
            .await?;
        let out = text(&t, request(DocumentKind::IntakeAct, Some(order.id))).await;
        assert_twice(t.label, &out, &[format!("Предоплата{}", sum("1 500_€"))]);

        let sticker = text(&t, request(DocumentKind::Sticker, Some(order.id))).await;
        for line in [
            format!("№ {} · 11 ноября 2026", order.id),
            "Пётр Иванов".into(),
            "+7 921 123-45-67".into(),
            "Телефон Samsung A52".into(),
            order.barcode.clone(),
        ] {
            assert_eq!(
                sticker.matches(line.as_str()).count(),
                1,
                "{}: {line:?} в {sticker:?}",
                t.label
            );
        }
    }
    Ok(())
}

#[test]
fn plain_text_turns_mywork2_html_into_lines() {
    let examples = [
        (
            "ИП Иванов И. И.<br>ИНН 000000000000",
            "ИП Иванов И. И.\nИНН 000000000000",
        ),
        (
            "Строка 1<br/>Строка 2<BR />Строка 3",
            "Строка 1\nСтрока 2\nСтрока 3",
        ),
        (
            "<b>Внимание!</b> Срок хранения&nbsp;— 30 дней",
            "Внимание! Срок хранения\u{a0}— 30 дней",
        ),
        ("ООО &quot;Пример&quot;", "ООО \"Пример\""),
        ("Договор &#8470; 5, &#x2116; 6", "Договор № 5, № 6"),
        ("&amp; &lt;приложение&gt; &#39;А&#39;", "& <приложение> 'А'"),
        ("<p>Первый</p>\r\n<p>Второй</p>", "Первый\nВторой"),
        ("<div>а</div><div>б</div>", "а\nб"),
        ("<ul><li>а</li><li>б</li></ul>", "а\nб"),
        ("Сдал<br>\r\nПринял<br>\n", "Сдал\nПринял"),
        ("а<br><br><br><br>б", "а\n\nб"),
        ("а\n\n\n\nб", "а\n\nб"),
        ("  <br>текст<br>  ", "текст"),
        ("<font color=\"red\">Важно</font>", "Важно"),
        ("<!-- <br> -->текст", "текст"),
        ("&copy; 2026 &#0; &#xZZ;", "© 2026 &#0; &#xZZ;"),
    ];
    for (html, text) in examples {
        assert_eq!(plain_text(html), text, "{html:?}");
    }
    for text in [
        "Срок ремонта — до 45 дней.\nГарантия 30 дней.",
        "Абзац\n\nДругой абзац",
        "Скидка < 5 % & цена > 0",
        "R&D; 3 <4",
        "",
    ] {
        assert_eq!(plain_text(text), text, "{text:?}");
    }
}

/// Разметкой считаются только знакомые теги HTML: адреса, ссылки и слова в угловых скобках
/// остаются текстом.
#[test]
fn plain_text_keeps_angle_brackets_that_are_not_html() {
    for text in [
        "Пишите: <info@service.ru>",
        "Сайт <https://service.ru/price>",
        "<Важно> Без чека не выдаём",
        "a < b > c",
        "<a.b> <bra> <pre-order> <b1> <brx>",
        "Цена &laquo без точки с запятой",
        "&unknown; &laquo",
    ] {
        assert_eq!(plain_text(text), text, "{text:?}");
    }
    let examples = [
        (
            "&laquo;Пример&raquo; &mdash; &ndash; &hellip;",
            "«Пример» — – …",
        ),
        ("Д&apos;Артаньян &copy; 2026", "Д'Артаньян © 2026"),
        ("<p>A<p>B", "A\nB"),
        ("Шапка<div>Текст</div>", "Шапка\nТекст"),
        (
            "<table><tr><td>а</td></tr><tr><td>б</td></tr></table>",
            "а\nб",
        ),
        (
            "Начало<H2 class=\"x\">Раздел</H2>Текст",
            "Начало\nРаздел\nТекст",
        ),
        ("<ol><li>раз<li>два</ol>", "раз\nдва"),
        ("<P>A</P><P>B</P>", "A\nB"),
        ("<p>A</p>\n<p>\nB</p>", "A\nB"),
        ("<!DOCTYPE html><p>Текст</p>", "Текст"),
        (
            "<b>жирно</b> <I>курсив</I> <a href=\"x\">ссылка</a>",
            "жирно курсив ссылка",
        ),
        ("<img src=\"logo.png\"/>Текст<hr>", "Текст"),
        (
            "<html><head><title></title></head><body>Текст</body></html>",
            "Текст",
        ),
    ];
    for (html, text) in examples {
        assert_eq!(plain_text(html), text, "{html:?}");
    }
}

/// Строка из одних пробелов и табуляций пуста: «больше двух переводов строк» действует через неё.
#[test]
fn plain_text_collapses_blank_lines() {
    assert_eq!(plain_text("а\n   \n \t \n\nб"), "а\n\nб");
}

/// Инструкции `<?…?>`, теги с двоеточием (`<o:p>`) и `tfoot`/`code` из Word и редакторов — не текст.
#[test]
fn plain_text_drops_office_tags() {
    let html = "<p>Текст<o:p></o:p></p><?xml version=\"1.0\"?><table><tfoot><tr><td>Итог</td></tr></tfoot></table>";
    assert_eq!(plain_text(html), "Текст\nИтог");
    assert_eq!(plain_text("<code>а</code> <o:p>б</o:p>"), "а б");
    assert_eq!(
        plain_text("а<v:shape id=\"x\">б</v:shape><O:P class=\"y\">в"),
        "абв"
    );
}

/// Двоеточие в `<…>` — тег только из букв по обе стороны (`o:p`); время и адреса остаются текстом.
#[test]
fn plain_text_keeps_colon_text_that_is_not_a_tag() {
    for text in [
        "работаем <10:30>",
        "до </10:30>",
        "<1a:b> <a:1> <a:> <:b> <a:b:c> <mailto:x@y> <https://x.ru>",
    ] {
        assert_eq!(plain_text(text), text, "{text:?}");
    }
}

/// `<?` без `?>` дальше по тексту — обычный текст.
#[test]
fn plain_text_keeps_question_text() {
    assert_eq!(plain_text("a <? b"), "a <? b");
}

/// Без закрывающих `>` и `;` разбор не просматривает остаток текста заново на каждом `<` и `&`.
#[test]
fn plain_text_is_linear_on_unclosed_brackets_and_ampersands() {
    let inputs = [
        "<&".repeat(50_000),
        "<a&b".repeat(25_000),
        "<br ".repeat(25_000),
        "&#x".repeat(33_000),
        "<!--".repeat(25_000),
        "<?".repeat(25_000),
    ];
    let started = std::time::Instant::now();
    for input in &inputs {
        let out = plain_text(input);
        assert!(out.len() >= input.len() / 2, "{}", out.len());
    }
    // Квадратичный разбор просматривал бы на каждом `<` и `&` остаток в десятки тысяч знаков: миллиарды
    // шагов, десятки секунд в отладочной сборке. Линейный укладывается в доли секунды; запас до 5 с —
    // для загруженных машин CI (на macOS бывало 1,15 с).
    let elapsed = started.elapsed();
    assert!(elapsed < std::time::Duration::from_secs(5), "{elapsed:?}");
}

#[tokio::test]
async fn html_in_the_settings_prints_as_lines_and_stays_saved() -> Result<(), CoreError> {
    for t in cores().await {
        let legal = "ИП Примеров П. П.<br>ИНН 000000000000<br/>Р/с&nbsp;0000";
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    firm_legal_details: Some(legal.into()),
                    intake_terms: Some("<p>Устройство принято.</p>\r\n<p>Срок — 3 дня.</p>".into()),
                    intake_terms_guard: Some(TermsGuard {
                        expected: initial_terms(None),
                        formatted: true,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let mut req = request(DocumentKind::IntakeAct, Some(order.id));
        let out = text(&t, req.clone()).await;
        // В новой шапке каждая строка — самостоятельный фрейм.
        assert_twice(
            t.label,
            &out,
            &[
                "ИП Примеров П. П.".into(),
                "ИНН 000000000000".into(),
                "Р/с\u{a0}0000".into(),
                "1.Устройство принято.".into(),
                "2.Срок — 3 дня.".into(),
            ],
        );
        // В прежнем бланке проверяем переносы в одном текстовом блоке.
        req.draft = Some(
            mw_docs::presets(req.kind)
                .into_iter()
                .find(|p| p.id == "portrait")
                .unwrap()
                .template,
        );
        let out = text(&t, req).await;
        assert_twice(
            t.label,
            &out,
            &[
                "ИП Примеров П. П.\nИНН 000000000000\nР/с\u{a0}0000".into(),
                "Устройство принято.\nСрок — 3 дня.".into(),
            ],
        );
        for markup in ["<", "&nbsp;", "&#"] {
            assert!(!out.contains(markup), "{}: {markup} в {out:?}", t.label);
        }
        assert_eq!(t.core.settings().firm_legal_details, legal, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn issue_act_prints_an_order_not_issued_yet_without_the_issue_date() -> Result<(), CoreError>
{
    for t in cores().await {
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    prepayment: Money::from_rubles(1500),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    ..sample_new_order()
                },
            )
            .await?;
        let title = format!("Акт выдачи № {} от 11 ноября 2026", order.id);
        let out = text(&t, request(DocumentKind::IssueAct, Some(order.id))).await;
        let after_title: Vec<&str> = out
            .match_indices(&title)
            .map(|(at, _)| out[at + title.len()..].trim_start())
            .collect();
        assert_eq!(after_title.len(), 2, "{}: {out:?}", t.label);
        for after in after_title {
            let intake = format!(
                "Дата выдачиАкт приёма№ {} от 11 ноября 2026 09:00Клиент",
                order.id
            );
            assert!(after.starts_with(&intake), "{}: {out:?}", t.label);
        }

        let master = make_master(&t.core, "Мастер Иванов").await;
        let order = t
            .core
            .update_order(
                &admin(),
                order.id,
                order.version,
                OrderPatch {
                    final_price: Some(Some(Money::from_rubles(5000))),
                    discount: Some(Money::from_rubles(500)),
                    work_done: Some("Замена экрана".into()),
                    master_user_id: Some(Some(master)),
                    ..Default::default()
                },
            )
            .await?;
        settlements::issue_on_credit(&t.core, &admin(), order.id, order.version).await?;
        let out = text(&t, request(DocumentKind::IssueAct, Some(order.id))).await;
        assert_twice(
            t.label,
            &out,
            &[
                format!("Акт выдачи № {} от 11 ноября 2026", order.id),
                "Дата выдачи11 ноября 2026".into(),
                "Выполненные работыЗамена экрана".into(),
                "МастерМастер Иванов".into(),
                "Гарантия30 дней".into(),
                format!("Стоимость{}", sum("5 000_руб.")),
                format!("Скидка{}", sum("500_руб.")),
                format!("Предоплата{}", sum("1 500_руб.")),
                // «К оплате» = итог − предоплата − скидка.
                format!("К оплате{}", sum("3 000_руб.")),
            ],
        );
    }
    Ok(())
}

/// Пароль и графический ключ — поля шаблона: стандартные документы заказа их не печатают (акт
/// отдают клиенту), шаблон мастерской, где они написаны, — печатает.
#[tokio::test]
async fn standard_acts_do_not_print_password_or_pattern() -> Result<(), CoreError> {
    use mw_domain::document_template::{Align, Block, BlockBody, CopyFilter};
    for t in cores().await {
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    device_password: "Zx-0000-pw".into(),
                    device_pattern: "1236".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        for kind in [
            DocumentKind::IntakeAct,
            DocumentKind::IssueAct,
            DocumentKind::WarrantyIntakeAct,
            DocumentKind::WarrantyIssueAct,
            DocumentKind::Sticker,
        ] {
            let out = text(&t, request(kind, Some(order.id))).await;
            assert!(out.contains("Samsung"), "{}: {kind:?}: {out:?}", t.label);
            for secret in ["Zx-0000-pw", "1 · 2 · 3 · 6", "1236"] {
                assert!(
                    !out.contains(secret),
                    "{}: {kind:?}: {secret} в {out:?}",
                    t.label
                );
            }
        }

        let mut own = mw_docs::standard_template(DocumentKind::IntakeAct);
        own.blocks.push(Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Text {
                text: "Пароль: {заказ.пароль}. Ключ: {заказ.графический_ключ}.".into(),
                size_pt: None,
                bold: false,
                align: Align::Left,
                one_line: false,
                frame: false,
                numbered: false,
            },
        });
        t.core
            .save_document_template(
                &admin(),
                DocumentKind::IntakeAct,
                mw_core::TemplateSave {
                    template: own,
                    version: 0,
                },
            )
            .await?;
        let out = text(&t, request(DocumentKind::IntakeAct, Some(order.id))).await;
        assert_twice(
            t.label,
            &out,
            &["Пароль: Zx-0000-pw. Ключ: 1 · 2 · 3 · 6.".into()],
        );
    }
    Ok(())
}

#[tokio::test]
async fn order_documents_need_an_order_or_the_sample() -> Result<(), CoreError> {
    for t in cores().await {
        assert_validation(
            t.core
                .render_document(&admin(), request(DocumentKind::IssueAct, None))
                .await
                .map(|doc| doc.text()),
            &[("order_id", "required")],
        );
        let missing = t
            .core
            .render_document(&admin(), request(DocumentKind::IssueAct, Some(999_999)))
            .await;
        assert!(
            matches!(missing, Err(CoreError::NotFound { id: 999_999, .. })),
            "{}: {:?}",
            t.label,
            missing.map(|d| d.text())
        );

        let sample = DocumentRequest {
            sample: true,
            ..request(DocumentKind::IssueAct, None)
        };
        let out = text(&t, sample.clone()).await;
        assert_twice(
            t.label,
            &out,
            &[
                "Акт выдачи № 1234 от 27 ноября 2026".into(),
                "Дата выдачи25 ноября 2026".into(),
            ],
        );

        // The same rights as viewing the order: no permission is needed.
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let nobody = actor_with(&[]);
        t.core.get_order(&nobody, order.id).await?;
        let doc = t
            .core
            .render_document(&nobody, request(DocumentKind::IntakeAct, Some(order.id)))
            .await?;
        assert_eq!(doc.page_count(), 1, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn blank_act_and_calibration_print_without_an_order() -> Result<(), CoreError> {
    for t in cores().await {
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    firm_name: Some("Сервис «Тест»".into()),
                    ..Default::default()
                },
            )
            .await?;
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        for order_id in [None, Some(order.id)] {
            let out = text(&t, request(DocumentKind::BlankIntakeAct, order_id)).await;
            assert_twice(
                t.label,
                &out,
                &["Сервис «Тест»".into(), "Акт приёма №".into()],
            );
            for absent in ["Пётр Иванов", "Сервисный центр «Пример»", "Не указан"]
            {
                assert!(!out.contains(absent), "{}: {absent} в {out:?}", t.label);
            }
        }

        let calibration = DocumentRequest {
            options: RenderOptions {
                intake_copies: None,
                label_mm: Some((40.0, 30.0)),
                offset_mm: (0.0, 0.0),
                dpi: Some(203),
            },
            ..request(DocumentKind::Calibration, None)
        };
        let doc = t.core.render_document(&admin(), calibration).await?;
        let (w, h) = doc.page_size_mm();
        assert!(
            (w - 40.0).abs() < 0.01 && (h - 30.0).abs() < 0.01,
            "{w}x{h}"
        );
        assert!(
            doc.text().contains("40 × 30 мм · 203 dpi"),
            "{}",
            doc.text()
        );
    }
    Ok(())
}

/// The table of replacements in `format_money_doc` is exactly what the document font lacks.
#[test]
fn currency_signs_the_document_font_lacks_are_replaced_by_words() {
    for (sign, word) in DOC_CURRENCY_REPLACEMENTS {
        assert_eq!(
            font_covers(sign),
            sign.chars().collect::<Vec<_>>(),
            "{sign}"
        );
        assert!(
            font_covers(word).is_empty(),
            "{word}: {:?}",
            font_covers(word)
        );
        let printed = format_money_doc(Money::from_kopecks(-1_234_567), sign);
        assert!(font_covers(&printed).is_empty(), "{printed:?}");
    }
    for sign in ["$", "€"] {
        assert!(font_covers(sign).is_empty(), "{sign}");
    }
}

/// Знаки, которых нет в шрифте, печатаются словами и в свободном тексте: в неисправности, работах,
/// договорах и сведениях о фирме — так же, как в суммах.
#[tokio::test]
async fn currency_signs_in_free_text_print_as_words() -> Result<(), CoreError> {
    for t in cores().await {
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    issue_terms: Some("Диагностика — 500 ₽, для Казахстана 2000 ₸.".into()),
                    issue_terms_guard: Some(TermsGuard {
                        expected: initial_terms(None),
                        formatted: true,
                    }),
                    firm_details: Some("Оплата в ₴ не принимается".into()),
                    ..Default::default()
                },
            )
            .await?;
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    malfunction: "Не включается после ремонта за 3000 ₽".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        let order = t
            .core
            .update_order(
                &admin(),
                order.id,
                order.version,
                OrderPatch {
                    work_done: Some("Замена платы (₸ 15 000)".into()),
                    ..Default::default()
                },
            )
            .await?;
        let out = text(&t, request(DocumentKind::IssueAct, Some(order.id))).await;
        assert!(
            font_covers(&out).is_empty(),
            "{}: {:?} в {out:?}",
            t.label,
            font_covers(&out)
        );
        assert_twice(
            t.label,
            &out,
            &[
                "Диагностика — 500 руб., для Казахстана 2000 тг.".into(),
                "Оплата в грн не принимается".into(),
                "Неисправность: Не включается после ремонта за 3000 руб.".into(),
                "Выполненные работыЗамена платы (тг 15 000)".into(),
            ],
        );
    }
    Ok(())
}

/// Знак валюты с пробелами по краям — как в интерфейсе: обрезанный, а пустой — «₽» (в документе
/// «руб.»).
#[tokio::test]
async fn a_blank_or_padded_currency_symbol_prints_as_the_interface_shows_it()
-> Result<(), CoreError> {
    for t in cores().await {
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    prepayment: Money::from_rubles(1500),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    ..sample_new_order()
                },
            )
            .await?;
        for (symbol, shown) in [("  ", "руб."), (" ₽ ", "руб."), (" $ ", "$")] {
            t.core
                .update_settings(
                    &admin(),
                    SettingsPatch {
                        currency_symbol: Some(symbol.into()),
                        ..Default::default()
                    },
                )
                .await?;
            let out = text(&t, request(DocumentKind::IntakeAct, Some(order.id))).await;
            assert_twice(
                t.label,
                &out,
                &[format!("Предоплата{}", sum(&format!("1 500_{shown}")))],
            );
        }
    }
    Ok(())
}

/// Ruling 12: the sample is the sample order on the firm's own details; an empty setting keeps the
/// sample value. («Пример» alone is not checked: the sample client lives on «ул. Примерная».)
#[tokio::test]
async fn sample_prints_the_firms_own_details_where_they_are_set() -> Result<(), CoreError> {
    let sample = DocumentRequest {
        sample: true,
        ..request(DocumentKind::IntakeAct, None)
    };
    for t in cores().await {
        let out = text(&t, sample.clone()).await;
        assert_twice(
            t.label,
            &out,
            &[
                "Сервисный центр «Пример»".into(),
                "ИП Примеров П. П., ИНН 000000000000".into(),
            ],
        );

        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    firm_name: Some("Сервис «Тест»".into()),
                    firm_legal_details: Some("ИП Тестов Т. Т.<br>ИНН 111111111111".into()),
                    ..Default::default()
                },
            )
            .await?;
        let out = text(&t, sample.clone()).await;
        assert_twice(
            t.label,
            &out,
            &[
                "Сервис «Тест»".into(),
                "ИП Тестов Т. Т.".into(),
                "ИНН 111111111111".into(),
                // The order, the client and the firm's details left empty come from the sample.
                "Акт приёма № 1234 от 22 ноября 2026".into(),
                "КлиентПетров Пётр Петрович".into(),
                "г. Энск, ул. Мастеров, д. 5".into(),
            ],
        );
        for absent in ["«Пример»", "ИП Примеров"] {
            assert!(!out.contains(absent), "{}: {absent} в {out:?}", t.label);
        }
    }
    Ok(())
}

/// Width and height of a PNG from its IHDR chunk.
fn png_size(png: &[u8]) -> (u32, u32) {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "не PNG");
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

#[tokio::test]
async fn export_document_gives_a_pdf_or_png_pages() -> Result<(), CoreError> {
    for t in cores().await {
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let act = t
            .core
            .export_document(
                &admin(),
                request(DocumentKind::IntakeAct, Some(order.id)),
                DocumentOutput::Pdf,
            )
            .await?;
        let DocumentBytes::Pdf(pdf) = &act.bytes else {
            panic!("{}: {act:?}", t.label);
        };
        assert!(pdf.starts_with(b"%PDF-"), "{}", t.label);
        assert_eq!(act.page_count, 1, "{}", t.label);
        let (w, h) = act.page_size_mm;
        assert!(
            (w - 297.0).abs() < 0.01 && (h - 210.0).abs() < 0.01,
            "{w}x{h}"
        );

        let label = DocumentRequest {
            options: RenderOptions {
                intake_copies: None,
                label_mm: Some((58.0, 40.0)),
                offset_mm: (0.0, 0.0),
                dpi: Some(203),
            },
            ..request(DocumentKind::Sticker, Some(order.id))
        };
        let sticker = t
            .core
            .export_document(&admin(), label, DocumentOutput::Png { dpi: 203 })
            .await?;
        let DocumentBytes::Png(pages) = &sticker.bytes else {
            panic!("{}: {sticker:?}", t.label);
        };
        assert_eq!((pages.len(), sticker.page_count), (1, 1), "{}", t.label);
        let (w, h) = sticker.page_size_mm;
        assert!(
            (w - 58.0).abs() < 0.01 && (h - 40.0).abs() < 0.01,
            "{w}x{h}"
        );
        let (px_w, px_h) = png_size(&pages[0]);
        let px = |mm: f64| mm / 25.4 * 203.0;
        assert!(
            (f64::from(px_w) - px(58.0)).abs() <= 1.0 && (f64::from(px_h) - px(40.0)).abs() <= 1.0,
            "{}: {px_w}x{px_h}",
            t.label
        );
    }
    Ok(())
}

/// The same checks as `render_document`: the export goes the same way to the data.
#[tokio::test]
async fn export_document_fails_as_render_document_does() {
    for t in cores().await {
        for req in [
            request(DocumentKind::IssueAct, None),
            request(DocumentKind::IssueAct, Some(999_999)),
        ] {
            let rendered = t.core.render_document(&admin(), req.clone()).await.err();
            let exported = t
                .core
                .export_document(&admin(), req.clone(), DocumentOutput::Pdf)
                .await
                .err();
            assert!(rendered.is_some(), "{}: {req:?}", t.label);
            assert_eq!(
                format!("{exported:?}"),
                format!("{rendered:?}"),
                "{}: {req:?}",
                t.label
            );
        }
        let sample = DocumentRequest {
            sample: true,
            ..request(DocumentKind::IssueAct, None)
        };
        assert_validation(
            t.core
                .export_document(&admin(), sample, DocumentOutput::Png { dpi: 0 })
                .await,
            &[("dpi", "out_of_range")],
        );
    }
}

/// Границы размера наклейки, смещения и разрешения проверяет ядро: ни один вызывающий не заставит
/// его строить огромный растр.
#[tokio::test]
async fn export_document_checks_label_offset_and_dpi_bounds() {
    let with = |options: RenderOptions| DocumentRequest {
        sample: true,
        options,
        ..request(DocumentKind::Sticker, None)
    };
    let label = |w, h| RenderOptions {
        label_mm: Some((w, h)),
        ..RenderOptions::default()
    };
    let offset = |x, y| RenderOptions {
        offset_mm: (x, y),
        ..RenderOptions::default()
    };
    let printer = |dpi| RenderOptions {
        dpi: Some(dpi),
        ..RenderOptions::default()
    };
    type Case = (
        DocumentRequest,
        DocumentOutput,
        Vec<(&'static str, &'static str)>,
    );
    let cases: Vec<Case> = vec![
        (
            with(label(14.9, 40.0)),
            DocumentOutput::Pdf,
            vec![("label_w_mm", "out_of_range")],
        ),
        (
            with(label(58.0, 200.1)),
            DocumentOutput::Pdf,
            vec![("label_h_mm", "out_of_range")],
        ),
        (
            with(label(500.0, 1.0)),
            DocumentOutput::Pdf,
            vec![
                ("label_w_mm", "out_of_range"),
                ("label_h_mm", "out_of_range"),
            ],
        ),
        (
            with(label(f32::NAN, 40.0)),
            DocumentOutput::Pdf,
            vec![("label_w_mm", "out_of_range")],
        ),
        (
            with(offset(10.1, 0.0)),
            DocumentOutput::Pdf,
            vec![("offset_x_mm", "out_of_range")],
        ),
        (
            with(offset(0.0, -10.1)),
            DocumentOutput::Pdf,
            vec![("offset_y_mm", "out_of_range")],
        ),
        (
            with(printer(71)),
            DocumentOutput::Pdf,
            vec![("printer_dpi", "out_of_range")],
        ),
        (
            with(printer(601)),
            DocumentOutput::Pdf,
            vec![("printer_dpi", "out_of_range")],
        ),
        (
            with(RenderOptions::default()),
            DocumentOutput::Png { dpi: 601 },
            vec![("dpi", "out_of_range")],
        ),
        (
            with(RenderOptions::default()),
            DocumentOutput::Png { dpi: 71 },
            vec![("dpi", "out_of_range")],
        ),
    ];
    for t in cores().await {
        for (req, output, expected) in &cases {
            assert_validation(
                t.core.export_document(&admin(), req.clone(), *output).await,
                expected,
            );
        }
        // Границы включены.
        let edge = with(RenderOptions {
            intake_copies: None,
            label_mm: Some((15.0, 200.0)),
            offset_mm: (-10.0, 10.0),
            dpi: Some(600),
        });
        t.core
            .export_document(&admin(), edge, DocumentOutput::Png { dpi: 72 })
            .await
            .unwrap_or_else(|e| panic!("{}: {e}", t.label));
    }
}

/// Заказ из MyWork 2 с кодом не в UPC-A: наклейка с Code 128 строится, сканер находит заказ.
#[tokio::test]
async fn legacy_barcode_is_printed_and_found() -> Result<(), CoreError> {
    for t in cores().await {
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        // Как у импортированных заказов: значение пишется в обход создания заказа.
        order::ActiveModel {
            id: Set(order.id),
            barcode: Set("A-1053".to_owned()),
            ..Default::default()
        }
        .update(t.core.db())
        .await
        .unwrap();

        let sticker = text(&t, request(DocumentKind::Sticker, Some(order.id))).await;
        assert_eq!(
            sticker.matches("A-1053").count(),
            1,
            "{}: {sticker:?}",
            t.label
        );
        let exported = t
            .core
            .export_document(
                &admin(),
                request(DocumentKind::Sticker, Some(order.id)),
                DocumentOutput::Pdf,
            )
            .await?;
        assert_eq!(exported.page_count, 1, "{}", t.label);

        let found = t.core.find_orders_by_barcode(&admin(), "A-1053\n").await?;
        assert_eq!(
            found.iter().map(|o| o.id).collect::<Vec<_>>(),
            vec![order.id],
            "{}",
            t.label
        );
    }
    Ok(())
}

/// A small PNG of one colour, the firm's logo.
fn logo_png() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(80, 30, image::Rgb([20, 60, 160]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[tokio::test]
async fn act_prints_uploaded_logo() -> Result<(), CoreError> {
    for (label, db) in mw_db::testing::all_backends().await {
        let clock = std::sync::Arc::new(mw_core::FixedClock::new(
            chrono::TimeZone::with_ymd_and_hms(&chrono::Utc, 2026, 11, 11, 9, 0, 0).unwrap(),
        ));
        let dir = tempfile::tempdir().unwrap();
        let core = mw_core::Core::open(db, clock, "UTC")
            .await?
            .with_attachments_dir(dir.path().to_path_buf());
        let order = core.create_order(&admin(), sample_new_order()).await?;
        let actor = admin();
        let export = |output: DocumentOutput| {
            core.export_document(
                &actor,
                request(DocumentKind::IntakeAct, Some(order.id)),
                output,
            )
        };
        let pages = || async {
            match export(DocumentOutput::Png { dpi: 96 }).await?.bytes {
                DocumentBytes::Png(pages) => Ok::<_, CoreError>(pages),
                other => panic!("{label}: {other:?}"),
            }
        };
        let before = pages().await?;
        core.set_firm_logo(&admin(), logo_png()).await?;
        assert_ne!(pages().await?, before, "{label}: логотипа на листе нет");
        export(DocumentOutput::Pdf).await?;
        core.remove_firm_logo(&admin()).await?;
        assert_eq!(pages().await?, before, "{label}: логотип остался на листе");
        export(DocumentOutput::Pdf).await?;
    }
    Ok(())
}

fn batch(kind: DocumentKind, order_ids: Vec<i64>) -> DocumentBatchRequest {
    DocumentBatchRequest {
        kind,
        order_ids,
        options: RenderOptions {
            label_mm: Some((58.0, 40.0)),
            ..RenderOptions::default()
        },
    }
}

async fn orders(t: &TestCore, n: usize) -> Vec<i64> {
    let mut ids = Vec::new();
    for _ in 0..n {
        ids.push(
            t.core
                .create_order(&admin(), sample_new_order())
                .await
                .unwrap()
                .id,
        );
    }
    ids
}

#[tokio::test]
async fn batch_pdf_has_a_document_per_order() -> Result<(), CoreError> {
    for t in cores().await {
        let ids = orders(&t, 3).await;
        let stickers = t
            .core
            .export_documents(&admin(), batch(DocumentKind::Sticker, ids.clone()))
            .await?;
        let DocumentBytes::Pdf(pdf) = &stickers.bytes else {
            panic!("{}: {stickers:?}", t.label);
        };
        assert!(pdf.starts_with(b"%PDF-"), "{}", t.label);
        assert_eq!(stickers.page_count, 3, "{}", t.label);

        // Акт приёма «2 на лист A4»: на заказ один лист.
        let acts = t
            .core
            .export_documents(
                &admin(),
                DocumentBatchRequest {
                    options: RenderOptions::default(),
                    ..batch(DocumentKind::IntakeAct, ids)
                },
            )
            .await?;
        assert_eq!(acts.page_count, 3, "{}", t.label);
        let (w, h) = acts.page_size_mm;
        assert!(
            (w - 297.0).abs() < 0.01 && (h - 210.0).abs() < 0.01,
            "{w}x{h}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn batch_limits() {
    for t in cores().await {
        assert_validation(
            t.core
                .export_documents(&admin(), batch(DocumentKind::Sticker, vec![]))
                .await,
            &[("order_ids", "required")],
        );
        assert_validation(
            t.core
                .export_documents(&admin(), batch(DocumentKind::Sticker, (1..=101).collect()))
                .await,
            &[("order_ids", "too_many")],
        );
        // Повторы не считаются: 100 разных номеров по два раза проходят проверку числа.
        let doubled: Vec<i64> = (1..=100).flat_map(|n| [n, n]).collect();
        let res = t
            .core
            .export_documents(&admin(), batch(DocumentKind::Sticker, doubled))
            .await;
        assert!(
            matches!(res, Err(CoreError::NotFound { .. })),
            "{}: {res:?}",
            t.label
        );
        assert_validation(
            t.core
                .export_documents(&admin(), batch(DocumentKind::Calibration, vec![1]))
                .await,
            &[("kind", "not_allowed")],
        );
        assert_validation(
            t.core
                .export_documents(&admin(), batch(DocumentKind::BlankIntakeAct, vec![1]))
                .await,
            &[("kind", "not_allowed")],
        );
    }
}

#[tokio::test]
async fn batch_drops_repeats() -> Result<(), CoreError> {
    for t in cores().await {
        let ids = orders(&t, 2).await;
        let file = t
            .core
            .export_documents(
                &admin(),
                batch(DocumentKind::Sticker, vec![ids[0], ids[1], ids[0]]),
            )
            .await?;
        assert_eq!(file.page_count, 2, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn batch_missing_order_names_it() -> Result<(), CoreError> {
    for t in cores().await {
        let ids = orders(&t, 1).await;
        let res = t
            .core
            .export_documents(
                &admin(),
                batch(DocumentKind::Sticker, vec![ids[0], 999_999, 999_998]),
            )
            .await;
        assert!(
            matches!(res, Err(CoreError::NotFound { id: 999_999, .. })),
            "{}: {res:?}",
            t.label
        );
    }
    Ok(())
}

/// Наклейка 58 × 40 мм, текст которой не влезает в одну страницу: ровно три страницы на заказ.
fn three_page_sticker() -> mw_domain::document_template::Template {
    use mw_domain::document_template::{Align, Block, BlockBody, CopyFilter};
    let mut template = mw_docs::standard_template(DocumentKind::Sticker);
    template.blocks = vec![Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::Text {
            text: vec!["слово"; WORDS_FOR_THREE_PAGES].join(" "),
            size_pt: None,
            bold: false,
            align: Align::Left,
            one_line: false,
            frame: false,
            numbered: false,
        },
    }];
    template
}
const WORDS_FOR_THREE_PAGES: usize = 200;

#[tokio::test]
async fn batch_total_page_cap() -> Result<(), CoreError> {
    for t in cores().await {
        let saved = t
            .core
            .save_document_template(
                &admin(),
                DocumentKind::Sticker,
                mw_core::TemplateSave {
                    template: three_page_sticker(),
                    version: 0,
                },
            )
            .await?;
        let _ = saved;
        let ids = orders(&t, 67).await;
        let one = t
            .core
            .export_documents(&admin(), batch(DocumentKind::Sticker, vec![ids[0]]))
            .await?;
        assert_eq!(one.page_count, 3, "{}: шаблон даёт три страницы", t.label);
        // 66 × 3 = 198 страниц проходят, 67 × 3 = 201 — нет.
        let ok = t
            .core
            .export_documents(&admin(), batch(DocumentKind::Sticker, ids[..66].to_vec()))
            .await?;
        assert_eq!(ok.page_count, 198, "{}", t.label);
        assert_validation(
            t.core
                .export_documents(&admin(), batch(DocumentKind::Sticker, ids))
                .await,
            &[("template", "too_many_pages")],
        );
    }
    Ok(())
}

/// Блок своего Typst-кода для обоих экземпляров.
fn code_block(code: &str) -> mw_domain::document_template::Block {
    use mw_domain::document_template::{Block, BlockBody, CopyFilter};
    Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::TypstCode { code: code.into() },
    }
}

/// Превью образца по черновику `draft`.
fn draft_request(draft: mw_domain::document_template::Template) -> DocumentRequest {
    let kind = draft.kind;
    DocumentRequest {
        sample: true,
        draft: Some(draft),
        ..request(kind, None)
    }
}

async fn png_pages(t: &TestCore, req: DocumentRequest) -> Result<Vec<Vec<u8>>, CoreError> {
    match t
        .core
        .export_document(&admin(), req, DocumentOutput::Png { dpi: 72 })
        .await?
        .bytes
    {
        DocumentBytes::Png(pages) => Ok(pages),
        other => panic!("{}: ждали PNG: {other:?}", t.label),
    }
}

/// Черновик со своим кодом строится и показывается: код печатается на листе.
#[tokio::test]
async fn draft_with_code_previews() -> Result<(), CoreError> {
    for t in code_cores().await {
        let plain = mw_docs::standard_template(DocumentKind::IntakeAct);
        let mut with_code = plain.clone();
        with_code.blocks.push(code_block("КОД-ПРЕВЬЮ"));
        let pages = png_pages(&t, draft_request(with_code)).await?;
        assert!(!pages.is_empty(), "{}", t.label);
        assert_ne!(
            pages,
            png_pages(&t, draft_request(plain)).await?,
            "{}: кода нет на листе",
            t.label
        );
    }
    Ok(())
}

/// Ошибка своего кода в превью — `TemplateCode` с блоком и строкой, без запасного пути.
#[tokio::test]
async fn draft_code_error_names_block_and_line() {
    for t in code_cores().await {
        let mut draft = mw_docs::standard_template(DocumentKind::IntakeAct);
        draft.blocks.insert(2, code_block("#nope"));
        let res = png_pages(&t, draft_request(draft)).await;
        let Err(CoreError::TemplateCode(diagnostics)) = &res else {
            panic!("{}: ждали ошибку кода: {res:?}", t.label);
        };
        let place = diagnostics[0]
            .place
            .as_ref()
            .unwrap_or_else(|| panic!("{}: без места: {diagnostics:?}", t.label));
        assert_eq!(
            (place.block.as_slice(), place.line),
            (&[2][..], 1),
            "{}: {diagnostics:?}",
            t.label
        );
    }
}

/// Без пула и без `with_code_in_process` шаблон со своим кодом не строится (503), без кода — как
/// раньше.
#[tokio::test]
async fn code_without_renderer_is_unavailable() -> Result<(), CoreError> {
    for t in cores().await {
        let plain = mw_docs::standard_template(DocumentKind::IntakeAct);
        let mut with_code = plain.clone();
        with_code.blocks.push(code_block("КОД"));
        let res = png_pages(&t, draft_request(with_code)).await;
        assert!(
            matches!(res, Err(CoreError::Unavailable(_))),
            "{}: {res:?}",
            t.label
        );
        assert!(!png_pages(&t, draft_request(plain)).await?.is_empty());
    }
    Ok(())
}

/// Сохранённый шаблон с битым кодом печатается стандартным: документ и пачка не ломаются. И в ядре,
/// где код строится, и в ядре без рендерера.
#[tokio::test]
async fn saved_broken_code_prints_the_standard() -> Result<(), CoreError> {
    let all = code_cores()
        .await
        .into_iter()
        .map(|t| ("код в процессе", t))
        .chain(cores().await.into_iter().map(|t| ("без рендерера", t)));
    for (how, t) in all {
        let ids = orders(&t, 2).await;
        let sticker = || request(DocumentKind::Sticker, Some(ids[0]));
        let standard = png_pages(&t, sticker()).await?;
        let mut template = mw_docs::standard_template(DocumentKind::Sticker);
        template.blocks.push(code_block("#nope"));
        t.core
            .save_document_template(
                &admin(),
                DocumentKind::Sticker,
                mw_core::TemplateSave {
                    template,
                    version: 0,
                },
            )
            .await?;
        assert_eq!(
            png_pages(&t, sticker()).await?,
            standard,
            "{} {how}: напечатан не стандартный шаблон",
            t.label
        );
        let both = t
            .core
            .export_documents(&admin(), batch(DocumentKind::Sticker, ids.clone()))
            .await?;
        assert_eq!(both.page_count, 2, "{} {how}", t.label);
        assert!(both.standard_fallback);
        let kind = DocumentKind::Sticker;
        let warning = t
            .core
            .get_document_template(&admin(), kind)
            .await?
            .print_warning
            .unwrap();
        assert!(
            !warning.is_empty() && !warning.contains("nope"),
            "{warning}"
        );
        assert!(
            t.core
                .get_document_template(&actor_with(&[]), kind)
                .await?
                .print_warning
                .is_none()
        );
        t.core
            .save_document_template(
                &admin(),
                kind,
                mw_core::TemplateSave {
                    template: mw_docs::standard_template(kind),
                    version: 1,
                },
            )
            .await?;
        assert!(
            t.core
                .get_document_template(&admin(), kind)
                .await?
                .print_warning
                .is_none()
        );
    }
    Ok(())
}

/// PDF документа или пачки.
fn pdf_of(label: &str, file: mw_core::documents::DocumentFile) -> Vec<u8> {
    match file.bytes {
        DocumentBytes::Pdf(pdf) => pdf,
        other => panic!("{label}: ждали PDF: {other:?}"),
    }
}

/// Сохраняет шаблон наклейки: стандартный и блок своего кода `code` в конце.
async fn save_sticker_with_code(t: &TestCore, code: &str) -> Result<(), CoreError> {
    let mut template = mw_docs::standard_template(DocumentKind::Sticker);
    template.blocks.push(code_block(code));
    t.core
        .save_document_template(
            &admin(),
            DocumentKind::Sticker,
            mw_core::TemplateSave {
                template,
                version: 0,
            },
        )
        .await?;
    Ok(())
}

/// Сохранённый шаблон с рабочим кодом печатается своим кодом, а не стандартным: и документ, и пачка.
#[tokio::test]
async fn saved_working_code_prints_its_code() -> Result<(), CoreError> {
    for t in code_cores().await {
        let ids = orders(&t, 2).await;
        let sticker = || request(DocumentKind::Sticker, Some(ids[0]));
        let both = || batch(DocumentKind::Sticker, ids.clone());
        let standard = png_pages(&t, sticker()).await?;
        let standard_batch = pdf_of(t.label, t.core.export_documents(&admin(), both()).await?);
        // PDF строится одинаково: иначе неравенство ниже ничего не доказывает.
        let again = pdf_of(t.label, t.core.export_documents(&admin(), both()).await?);
        assert_eq!(again, standard_batch, "{}: PDF пачки меняется сам", t.label);

        save_sticker_with_code(&t, "КОД-ПЕЧАТЬ").await?;
        assert_ne!(
            png_pages(&t, sticker()).await?,
            standard,
            "{}: документ напечатан стандартным шаблоном",
            t.label
        );
        let file = t.core.export_documents(&admin(), both()).await?;
        assert_eq!(file.page_count, 2, "{}", t.label);
        assert_ne!(
            pdf_of(t.label, file),
            standard_batch,
            "{}: пачка напечатана стандартным шаблоном",
            t.label
        );
    }
    Ok(())
}

/// Свой код, который компилируется, но не выгружается в PDF (файл приложен дважды — ошибка только
/// typst-pdf; превью в редакторе — PNG, автор её не видит): PDF документа и пачки печатается
/// стандартным шаблоном, а не 500.
#[tokio::test]
async fn saved_code_failing_only_in_pdf_prints_the_standard() -> Result<(), CoreError> {
    for t in code_cores().await {
        let ids = orders(&t, 2).await;
        let sticker = || request(DocumentKind::Sticker, Some(ids[0]));
        let both = || batch(DocumentKind::Sticker, ids.clone());
        let export = || async {
            t.core
                .export_document(&admin(), sticker(), DocumentOutput::Pdf)
                .await
        };
        let standard = pdf_of(t.label, export().await?);
        let standard_batch = pdf_of(t.label, t.core.export_documents(&admin(), both()).await?);

        save_sticker_with_code(
            &t,
            r#"#pdf.attach("a.txt", bytes("1"))#pdf.attach("a.txt", bytes("2"))"#,
        )
        .await?;
        assert_eq!(
            pdf_of(t.label, export().await?),
            standard,
            "{}: документ напечатан не стандартным шаблоном",
            t.label
        );
        assert_eq!(
            pdf_of(t.label, t.core.export_documents(&admin(), both()).await?),
            standard_batch,
            "{}: пачка напечатана не стандартным шаблоном",
            t.label
        );
    }
    Ok(())
}

/// Ссылки фирмы печатаются текстом; пустая настройка — пустое место.
#[tokio::test]
async fn firm_links_print_as_text() -> Result<(), CoreError> {
    use mw_domain::document_template::{Align, Block, BlockBody, CopyFilter};
    for t in cores().await {
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    firm_links: Some({
                        let mut list = mw_domain::links::default_links();
                        list[2].url = "https://t.me/example_service".into();
                        list
                    }),
                    ..Default::default()
                },
            )
            .await?;
        let mut template = mw_docs::standard_template(DocumentKind::IntakeAct);
        template.blocks = vec![Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Text {
                text: "TG={фирма.телеграм}; YA={ФИРМА.ЯНДЕКС_КАРТЫ}.".into(),
                size_pt: None,
                bold: false,
                align: Align::Left,
                one_line: false,
                frame: false,
                numbered: false,
            },
        }];
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let req = DocumentRequest {
            sample: false,
            order_id: Some(order.id),
            ..draft_request(template)
        };
        let out = text(&t, req).await;
        assert!(
            out.contains("TG=https://t.me/example_service; YA=."),
            "{}: {out:?}",
            t.label
        );
    }
    Ok(())
}

fn link_text(text: &str) -> mw_domain::document_template::Block {
    use mw_domain::document_template::{Align, Block, BlockBody, CopyFilter};
    Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::Text {
            text: text.into(),
            size_pt: None,
            bold: false,
            align: Align::Left,
            one_line: false,
            frame: false,
            numbered: false,
        },
    }
}

fn link_qr(link: &str) -> mw_domain::document_template::Block {
    use mw_domain::document_template::{Align, Block, BlockBody, CopyFilter};
    Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::Qr {
            qr_icon: None,
            link: link.into(),
            size_mm: 20.0,
            caption: String::new(),
            align: Align::Left,
        },
    }
}

fn links_patch(list: Vec<mw_domain::links::FirmLink>) -> SettingsPatch {
    SettingsPatch {
        firm_links: Some(list),
        ..Default::default()
    }
}

fn firm_link(id: &str, name: &str, url: &str, enabled: bool) -> mw_domain::links::FirmLink {
    mw_domain::links::FirmLink {
        id: id.into(),
        name: name.into(),
        url: url.into(),
        enabled,
        qr_icon: None,
    }
}

/// Лист заказа по черновику из `blocks` на месте блоков стандартного акта приёма.
async fn blocks_png(
    t: &TestCore,
    order_id: i64,
    blocks: Vec<mw_domain::document_template::Block>,
) -> Vec<Vec<u8>> {
    let mut template = mw_docs::standard_template(DocumentKind::IntakeAct);
    template.blocks = blocks;
    let req = DocumentRequest {
        sample: false,
        order_id: Some(order_id),
        ..draft_request(template)
    };
    png_pages(t, req).await.unwrap()
}

/// Сохраняет акт приёма из `blocks` (`version` — прежняя правка) и печатает лист заказа без черновика:
/// шаблон берётся как для настоящей печати (`template_for_print`). Возвращает листы и новую правку.
async fn saved_blocks_png(
    t: &TestCore,
    order_id: i64,
    blocks: Vec<mw_domain::document_template::Block>,
    version: i64,
) -> (Vec<Vec<u8>>, i64) {
    let mut template = mw_docs::standard_template(DocumentKind::IntakeAct);
    template.blocks = blocks;
    let saved = t
        .core
        .save_document_template(
            &admin(),
            DocumentKind::IntakeAct,
            mw_core::TemplateSave { template, version },
        )
        .await
        .unwrap();
    let pages = png_pages(t, request(DocumentKind::IntakeAct, Some(order_id)))
        .await
        .unwrap();
    (pages, saved.version)
}

/// QR-код заказа появляется только при включённой публикации. Он отличает два заказа
/// с одинаковым содержимым, при повторной печати одного заказа не меняется.
#[tokio::test]
async fn status_qr_is_optional_and_specific_to_one_order() -> Result<(), CoreError> {
    for t in cores().await {
        let first = t.core.create_order(&admin(), sample_new_order()).await?;
        let second = t.core.create_order(&admin(), sample_new_order()).await?;
        let qr = || vec![link_qr("{заказ.ссылка_статуса}")];
        let empty = blocks_png(&t, first.id, vec![]).await;
        assert!(blocks_png(&t, first.id, qr()).await == empty);
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    status_url: Some("https://shop.example".into()),
                    ..Default::default()
                },
            )
            .await?;
        let label = blocks_png(&t, first.id, qr()).await;
        assert!(label != empty);
        assert!(blocks_png(&t, second.id, qr()).await != label);
        assert!(blocks_png(&t, first.id, qr()).await == label);
    }
    Ok(())
}

/// Шаблон, написанный до списка ссылок, печатает те же адреса: QR и текст по старым именам и
/// `firm.*` в своём коде.
#[tokio::test]
async fn legacy_link_substitutions_print_as_before() -> Result<(), CoreError> {
    for t in code_cores().await {
        let mut list = mw_domain::links::default_links();
        list[0].url = "https://yandex.ru/maps/?text=example".into();
        list[2].url = "https://t.me/example_service".into();
        list.push(firm_link(
            "google_maps",
            "Google Карты",
            "https://maps.google.com/?q=example",
            true,
        ));
        t.core.update_settings(&admin(), links_patch(list)).await?;
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let qr = || link_qr("{фирма.телеграм}");
        let note = || link_text("{фирма.яндекс_карты}");
        let code = |qr_call: &str| code_block(&format!("#v(\"firm.google_maps\") {qr_call}"));
        let call = "#qr-image(\"firm.telegram\", 20mm)";
        let full = vec![qr(), note(), code(call)];
        let (all, version) = saved_blocks_png(&t, order.id, full, 0).await;
        // Печатается сохранённый шаблон, без черновика.
        let out = text(&t, request(DocumentKind::IntakeAct, Some(order.id))).await;
        assert!(
            out.contains("https://yandex.ru/maps/?text=example"),
            "{}: {out:?}",
            t.label
        );
        assert!(
            out.contains("https://maps.google.com/?q=example"),
            "{}: {out:?}",
            t.label
        );
        let (no_block, version) =
            saved_blocks_png(&t, order.id, vec![note(), code(call)], version).await;
        let (no_call, _) =
            saved_blocks_png(&t, order.id, vec![qr(), note(), code("")], version).await;
        assert_ne!(all, no_block, "{}: нет QR-блока", t.label);
        assert_ne!(all, no_call, "{}: нет qr-image", t.label);
    }
    Ok(())
}

/// Переименование и перестановка ссылки шаблонам не мешают: они знают её по `id`.
#[tokio::test]
async fn renamed_link_keeps_printing() -> Result<(), CoreError> {
    for t in cores().await {
        let mut list = mw_domain::links::default_links();
        list[2].url = "https://t.me/example_service".into();
        t.core
            .update_settings(&admin(), links_patch(list.clone()))
            .await?;
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let with = || vec![link_qr("{ссылка.telegram}")];
        let before = blocks_png(&t, order.id, with()).await;
        let none = blocks_png(&t, order.id, vec![]).await;
        assert_ne!(before, none, "{}: QR печатается", t.label);
        let mut telegram = list.remove(2);
        telegram.name = "Наш Telegram".into();
        list.push(telegram);
        t.core.update_settings(&admin(), links_patch(list)).await?;
        assert_eq!(
            blocks_png(&t, order.id, with()).await,
            before,
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn firm_link_icon_follows_settings_without_rewriting_the_template() -> Result<(), CoreError> {
    use mw_domain::document_template::BlockBody;
    let link = "{ссылка.telegram}";
    let block = |icon: &str| {
        let mut block = link_qr(link);
        if let BlockBody::Qr { qr_icon, .. } = &mut block.body {
            *qr_icon = Some(icon.to_owned());
        }
        block
    };
    for t in cores().await {
        let mut links = mw_domain::links::default_links();
        let url = "https://example.org/?price=250₽";
        links[2].url = url.into();
        t.core
            .update_settings(&admin(), links_patch(links.clone()))
            .await?;
        let id = t.core.create_order(&admin(), sample_new_order()).await?.id;
        let (plain, version) = saved_blocks_png(&t, id, vec![link_qr(link)], 0).await;
        let marked = blocks_png(&t, id, vec![block("telegram")]).await;
        assert!(plain != marked, "{}", t.label);
        let kind = DocumentKind::IntakeAct;
        let saved = || png_pages(&t, request(kind, Some(id)));
        links[2].qr_icon = Some("telegram".into());
        links[2].name = "Написать мастеру".into();
        links.swap(0, 2);
        t.core
            .update_settings(&admin(), links_patch(links.clone()))
            .await?;
        assert!(saved().await? == marked, "{}: общий значок", t.label);
        assert!(blocks_png(&t, id, vec![link_qr("{фирма.телеграм}")]).await == marked);
        assert!(blocks_png(&t, id, vec![link_qr(url)]).await == plain);
        assert!(blocks_png(&t, id, vec![block("none")]).await == plain);

        links[0].qr_icon = Some("max".into());
        t.core
            .update_settings(&admin(), links_patch(links.clone()))
            .await?;
        assert!(saved().await? == blocks_png(&t, id, vec![block("max")]).await);
        assert!(blocks_png(&t, id, vec![block("telegram")]).await == marked);
        let current = t.core.get_document_template(&admin(), kind).await?;
        assert_eq!(current.version, version);
        assert_eq!(current.template.blocks, [link_qr(link)]);
        links[0].enabled = false;
        t.core.update_settings(&admin(), links_patch(links)).await?;
        assert!(saved().await? == blocks_png(&t, id, vec![]).await);
    }
    Ok(())
}

/// Выключенная ссылка пуста в документах и в образце; `{ссылка.<нет такой>}` — тоже пусто, а не текст.
#[tokio::test]
async fn disabled_link_is_empty_in_documents() -> Result<(), CoreError> {
    for t in cores().await {
        let mut list = mw_domain::links::default_links();
        list[2].url = "https://t.me/example_service".into();
        t.core
            .update_settings(&admin(), links_patch(list.clone()))
            .await?;
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let template = |text: &str| {
            let mut template = mw_docs::standard_template(DocumentKind::IntakeAct);
            template.blocks = vec![link_text(text)];
            template
        };
        let probe = "T={ссылка.telegram}|F={фирма.телеграм}|G={ссылка.link_gone}.";
        let on = DocumentRequest {
            sample: false,
            order_id: Some(order.id),
            ..draft_request(template(probe))
        };
        let out = text(&t, on).await;
        assert!(
            out.contains("T=https://t.me/example_service|F=https://t.me/example_service|G=."),
            "{}: {out:?}",
            t.label
        );
        list[2].enabled = false;
        t.core.update_settings(&admin(), links_patch(list)).await?;
        for sample in [false, true] {
            let req = DocumentRequest {
                sample,
                order_id: (!sample).then_some(order.id),
                ..draft_request(template(probe))
            };
            let out = text(&t, req).await;
            assert!(
                out.contains("T=|F=|G=."),
                "{} sample={sample}: {out:?}",
                t.label
            );
        }
    }
    Ok(())
}

/// Образец: адрес включённой ссылки из настроек, иначе пример; пример свой у каждой ссылки.
#[tokio::test]
async fn sample_links_come_from_settings_or_examples() -> Result<(), CoreError> {
    for t in cores().await {
        let mut list = mw_domain::links::default_links();
        list[0].url = "https://yandex.ru/maps/?text=mine".into();
        t.core.update_settings(&admin(), links_patch(list)).await?;
        let mut template = mw_docs::standard_template(DocumentKind::IntakeAct);
        template.blocks = vec![link_text(
            "Y={ссылка.yandex_maps}|T={ссылка.telegram}|C={ссылка.link_own}",
        )];
        let out = text(&t, draft_request(template)).await;
        assert!(
            out.contains("Y=https://yandex.ru/maps/?text=mine|T=https://t.me/example_service|C="),
            "{}: {out:?}",
            t.label
        );
    }
    Ok(())
}

/// Акт приёма, где каждый экземпляр на своём листе: документ из двух страниц без своего кода.
fn sheet_per_copy_act() -> mw_domain::document_template::Template {
    let mut template = mw_docs::standard_template(DocumentKind::IntakeAct);
    template.layout = mw_domain::document_template::Layout::SheetPerCopy;
    template
}

fn pages(text: &str) -> Option<PageSelection> {
    Some(PageSelection::parse(text).unwrap())
}

/// Выбор страниц печатает только их: в превью черновика и в акте заказа по сохранённому шаблону,
/// в PNG и в PDF.
#[tokio::test]
async fn a_page_selection_prints_only_those_pages() -> Result<(), CoreError> {
    for t in cores().await {
        let all = png_pages(&t, draft_request(sheet_per_copy_act())).await?;
        assert_eq!(all.len(), 2, "{}", t.label);
        assert_ne!(all[0], all[1], "{}: экземпляры различимы", t.label);
        let second = DocumentRequest {
            pages: pages("2"),
            ..draft_request(sheet_per_copy_act())
        };
        assert_eq!(
            png_pages(&t, second.clone()).await?,
            all[1..],
            "{}",
            t.label
        );
        let pdf = t
            .core
            .export_document(&admin(), second, DocumentOutput::Pdf)
            .await?;
        assert_eq!(pdf.page_count, 1, "{}", t.label);

        // Печать заказа: сохранённый шаблон, без черновика.
        t.core
            .save_document_template(
                &admin(),
                DocumentKind::IntakeAct,
                mw_core::TemplateSave {
                    template: sheet_per_copy_act(),
                    version: 0,
                },
            )
            .await?;
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let act = request(DocumentKind::IntakeAct, Some(order.id));
        let whole = png_pages(&t, act.clone()).await?;
        assert_eq!(whole.len(), 2, "{}", t.label);
        let first = DocumentRequest {
            pages: pages("1"),
            ..act
        };
        assert_eq!(
            png_pages(&t, first.clone()).await?,
            whole[..1],
            "{}",
            t.label
        );
        let pdf = t
            .core
            .export_document(&admin(), first, DocumentOutput::Pdf)
            .await?;
        assert_eq!(pdf.page_count, 1, "{}", t.label);
        assert!(pdf_of(t.label, pdf).starts_with(b"%PDF-"));
    }
    Ok(())
}

/// Страница за концом документа — ошибка поля `pages`, а не пустой или неполный файл.
#[tokio::test]
async fn pages_beyond_the_document_are_refused() -> Result<(), CoreError> {
    for t in cores().await {
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        let act = request(DocumentKind::IntakeAct, Some(order.id));
        let whole = png_pages(&t, act.clone()).await?;
        assert_eq!(whole.len(), 1, "{}: акт в одну страницу", t.label);
        for (selection, output) in [
            ("5", DocumentOutput::Pdf),
            ("5", DocumentOutput::Png { dpi: 72 }),
            ("1-2", DocumentOutput::Pdf),
        ] {
            let req = DocumentRequest {
                pages: pages(selection),
                ..act.clone()
            };
            assert_validation(
                t.core.export_document(&admin(), req, output).await,
                &[("pages", "out_of_range")],
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn issue_act_due_ignores_the_payment_at_issue() -> Result<(), CoreError> {
    for t in cores().await {
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    prepayment: Money::from_rubles(1500),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    ..sample_new_order()
                },
            )
            .await?;
        let master = make_master(&t.core, "Мастер Иванов").await;
        let order = t
            .core
            .update_order(
                &admin(),
                order.id,
                order.version,
                OrderPatch {
                    final_price: Some(Some(Money::from_rubles(5000))),
                    discount: Some(Money::from_rubles(500)),
                    work_done: Some("Замена экрана".into()),
                    master_user_id: Some(Some(master)),
                    ..Default::default()
                },
            )
            .await?;
        t.core
            .issue_order_with(
                &admin(),
                order.id,
                order.version,
                mw_core::IssueRequest {
                    payment: Some(Money::from_rubles(3000)),
                    ..Default::default()
                },
            )
            .await?;
        let out = text(&t, request(DocumentKind::IssueAct, Some(order.id))).await;
        assert_twice(
            t.label,
            &out,
            &[
                format!("Предоплата{}", sum("1 500_руб.")),
                format!("К оплате{}", sum("3 000_руб.")),
            ],
        );
    }
    Ok(())
}

#[tokio::test]
async fn act_headers_follow_the_point_of_intake_and_of_pickup() -> Result<(), CoreError> {
    for t in cores().await {
        let mut ids = Vec::new();
        for (name, address, hours, phone) in [
            ("Приём", "ул. Первая, 1", "Ежедневно", "123-45-67"),
            ("Выдача", "ул. Вторая, 2", "По будням", "765-43-21"),
        ] {
            let point = t.core.create_service_point(&admin(), name).await?;
            assert_eq!(
                (&point.address[..], &point.hours[..], &point.phone[..]),
                ("", "", "")
            );
            let patch = mw_core::ServicePointPatch {
                address: Some(format!("  {address} ")),
                hours: Some(hours.into()),
                phone: Some(phone.into()),
                ..Default::default()
            };
            assert!(matches!(
                t.core
                    .update_service_point(&actor_with(&[]), point.id, patch.clone())
                    .await,
                Err(CoreError::Forbidden(_))
            ));
            let saved = t
                .core
                .update_service_point(&admin(), point.id, patch)
                .await?;
            assert_eq!(saved.address, address);
            ids.push(point.id);
        }
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    service_point_id: Some(ids[0]),
                    ..order_with_client(&[])
                },
            )
            .await?;
        let issue = text(&t, request(DocumentKind::IssueAct, Some(order.id))).await;
        assert_twice(
            t.label,
            &issue,
            &[
                "ул. Первая, 1".into(),
                "Ежедневно".into(),
                "123-45-67".into(),
            ],
        );
        let order = t
            .core
            .update_order(
                &admin(),
                order.id,
                order.version,
                OrderPatch {
                    pickup_point_id: Some(Some(ids[1])),
                    ..Default::default()
                },
            )
            .await?;
        for kind in [DocumentKind::IssueAct, DocumentKind::WarrantyIssueAct] {
            let issue = text(&t, request(kind, Some(order.id))).await;
            assert_twice(
                t.label,
                &issue,
                &[
                    "ул. Вторая, 2".into(),
                    "По будням".into(),
                    "765-43-21".into(),
                    format!("Акт приёма№ {} от 11 ноября 2026", order.id),
                ],
            );
            assert!(!issue.contains("ул. Первая"));
        }
        for kind in [DocumentKind::IntakeAct, DocumentKind::WarrantyIntakeAct] {
            let intake = text(&t, request(kind, Some(order.id))).await;
            assert_twice(
                t.label,
                &intake,
                &[
                    "ул. Первая, 1".into(),
                    "Ежедневно".into(),
                    "123-45-67".into(),
                ],
            );
            assert!(!intake.contains("ул. Вторая"));
        }
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    default_service_point_id: Some(Some(ids[1])),
                    ..Default::default()
                },
            )
            .await?;
        let blank = text(&t, request(DocumentKind::BlankIntakeAct, None)).await;
        assert_twice(
            t.label,
            &blank,
            &[
                "ул. Вторая, 2".into(),
                "По будням".into(),
                "765-43-21".into(),
            ],
        );
    }
    Ok(())
}

#[tokio::test]
async fn buyout_does_not_print_a_customer_handoff() -> Result<(), CoreError> {
    for t in cores().await {
        let order = settlements::buyout(&t.core, Money::ZERO).await?;
        let other = t.core.create_order(&admin(), sample_new_order()).await?;
        for kind in [DocumentKind::IssueAct, DocumentKind::WarrantyIssueAct] {
            assert_validation(
                t.core
                    .export_document(&admin(), request(kind, Some(order.id)), DocumentOutput::Pdf)
                    .await,
                &[("kind", "not_allowed")],
            );
            t.core
                .save_document_template(
                    &admin(),
                    kind,
                    mw_core::TemplateSave {
                        template: mw_docs::standard_template(kind),
                        version: 0,
                    },
                )
                .await?;
            assert_validation(
                t.core
                    .render_document(&admin(), request(kind, Some(order.id)))
                    .await
                    .map(|_| ()),
                &[("kind", "not_allowed")],
            );
            assert_validation(
                t.core
                    .export_documents(&admin(), batch(kind, vec![other.id, order.id]))
                    .await,
                &[("kind", "not_allowed")],
            );
        }
        assert!(
            text(&t, request(DocumentKind::Sticker, Some(order.id)))
                .await
                .contains("Samsung")
        );
    }
    Ok(())
}

#[tokio::test]
async fn issue_act_shows_waiver_and_preserves_original_price() -> Result<(), CoreError> {
    for t in cores().await {
        let order = settlements::waive_balance(&t.core).await?;
        let out = text(&t, request(DocumentKind::IssueAct, Some(order.id))).await;
        assert_twice(
            t.label,
            &out,
            &[
                format!("Стоимость{}", sum("3 600_руб.")),
                format!("Скидка{}", sum("100_руб.")),
                format!("Списано{}", sum("2 000_руб.")),
                format!("К оплате{}", sum("1 000_руб.")),
            ],
        );
    }
    Ok(())
}

#[tokio::test]
async fn saved_issue_act_shows_verified_history_after_payment() -> Result<(), CoreError> {
    use mw_docs::model::{Align, Block, BlockBody, CopyFilter};
    for t in cores().await {
        t.core
            .import_bundle(&admin(), sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let kind = DocumentKind::IssueAct;
        let mut template = mw_docs::standard_template(kind);
        template.blocks.push(Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Text {
                text: "Остаток {заказ.остаток}, оплачено {заказ.оплачено}".into(),
                size_pt: None,
                bold: false,
                align: Align::Left,
                one_line: false,
                frame: false,
                numbered: false,
            },
        });
        t.core
            .save_document_template(
                &admin(),
                kind,
                mw_core::TemplateSave {
                    template,
                    version: 0,
                },
            )
            .await?;
        let out = text(&t, request(kind, Some(5))).await;
        assert_twice(
            t.label,
            &out,
            &[format!("Остаток —, оплачено {}", sum("500_руб."))],
        );
        settlements::verify_history(&t.core).await?;
        settlements::pay_after_verification(&t.core).await?;
        let out = text(&t, request(kind, Some(5))).await;
        assert_twice(
            t.label,
            &out,
            &[format!(
                "Остаток {}, оплачено {}",
                sum("500_руб."),
                sum("800_руб.")
            )],
        );
    }
    Ok(())
}

#[tokio::test]
async fn document_keeps_client_address_for_any_role() -> Result<(), CoreError> {
    for t in cores().await {
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    client: ClientRef::New(NewClient {
                        full_name: "Тестова".into(),
                        address: "Зелёный проезд".into(),
                        ..Default::default()
                    }),
                    ..sample_new_order()
                },
            )
            .await?;
        let actor = actor_with(&[mw_domain::permission::Permission::OrdersEdit]);
        let out = t
            .core
            .render_document(&actor, request(DocumentKind::IntakeAct, Some(order.id)))
            .await?
            .text();
        assert!(out.contains("Зелёный проезд"), "{out}");
    }
    Ok(())
}

#[tokio::test]
async fn batch_documents_use_bounded_queries() -> Result<(), CoreError> {
    let mut measurements = Vec::new();
    for t in cores().await {
        let point = t.core.create_service_point(&admin(), "Центр").await?;
        let source = create_order_with(&t, |order| order.service_point_id = Some(point.id)).await;
        let mut ids = copy_orders(&t, source.id, 99).await;
        ids.push(source.id);
        let (reader, log) = logged_core(&t).await;
        log.take();
        let file = reader
            .export_documents(&admin(), batch(DocumentKind::Sticker, ids))
            .await?;
        assert_eq!(file.page_count, 100, "{}", t.label);
        let count = log.take().len();
        eprintln!("{}: {count} запросов на 100 заказов", t.label);
        measurements.push(count);
    }
    assert!(
        measurements.iter().all(|n| (1..=20).contains(n)),
        "{measurements:?}"
    );
    Ok(())
}

#[tokio::test]
async fn act_terms_in_samples_orders_and_blank_survive_manual_clear() -> Result<(), CoreError> {
    use mw_domain::act_terms::{TERMS_CONSENT, TERMS_HEADING};
    for t in cores().await {
        let order = t.core.create_order(&admin(), sample_new_order()).await?;
        for kind in DocumentKind::ALL
            .into_iter()
            .filter(|kind| !kind.is_label())
        {
            let req = DocumentRequest {
                sample: true,
                ..request(kind, None)
            };
            let doc = t.core.render_document(&admin(), req).await?;
            assert_eq!(doc.page_count(), 1, "{}: {kind:?}", t.label);
            let out = doc.text().replace('\n', "");
            assert_twice(
                t.label,
                &out,
                &[
                    TERMS_HEADING.into(),
                    "*Правила".into(),
                    TERMS_CONSENT.into(),
                    "Подпись заказчика".into(),
                    "Подпись исполнителя".into(),
                ],
            );
        }
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    intake_terms: Some(String::new()),
                    intake_terms_guard: Some(TermsGuard {
                        expected: initial_terms(None),
                        formatted: true,
                    }),
                    issue_terms: Some(String::new()),
                    issue_terms_guard: Some(TermsGuard {
                        expected: initial_terms(None),
                        formatted: true,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        mw_db::migrate(t.core.db()).await?;
        let reopened = mw_core::Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(reopened.settings().intake_terms, "");
        assert_eq!(reopened.settings().issue_terms, "");
        for kind in DocumentKind::ALL
            .into_iter()
            .filter(|kind| !kind.is_label())
        {
            for id in [None, Some(order.id)] {
                let req = DocumentRequest {
                    sample: id.is_none(),
                    ..request(kind, id)
                };
                let out = reopened.render_document(&admin(), req).await?.text();
                for absent in [
                    TERMS_HEADING,
                    "ознакомлен(а)",
                    "*Правила",
                    "Срок диагностики",
                    "Устройство получено",
                ] {
                    assert!(
                        !out.contains(absent),
                        "{}: {kind:?} {id:?}: {absent}",
                        t.label
                    );
                }
                assert_twice(
                    t.label,
                    &out,
                    &["Подпись заказчика".into(), "Подпись исполнителя".into()],
                );
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn act_terms_without_format_flag_keep_plain_html_on_reopen() -> Result<(), CoreError> {
    use mw_db::entity::setting;
    use mw_domain::act_terms::TERMS_HEADING;
    use sea_orm::EntityTrait;

    for t in cores().await {
        // Старый договор уже сохранён. У него нет признака оформления.
        let html = "  Своё условие<br>Вторая строка  ";
        setting::ActiveModel {
            key: Set("issue_terms".to_owned()),
            value: Set(serde_json::to_string(html).unwrap()),
        }
        .update(t.core.db())
        .await?;
        setting::Entity::delete_by_id("issue_terms_formatted")
            .exec(t.core.db())
            .await?;
        let reopened = mw_core::Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(reopened.settings().issue_terms, html);
        assert!(!reopened.settings().issue_terms_formatted);
        assert!(reopened.settings().intake_terms_formatted);
        for kind in [DocumentKind::IssueAct, DocumentKind::WarrantyIssueAct] {
            let req = DocumentRequest {
                sample: true,
                ..request(kind, None)
            };
            let out = reopened.render_document(&admin(), req).await?.text();
            assert_twice(
                t.label,
                &out,
                &["Своё условие".into(), "Вторая строка".into()],
            );
            for absent in [
                TERMS_HEADING,
                "ознакомлен(а)",
                "1. Своё условие",
                "2. Вторая строка",
                "1.Своё условие",
                "2.Вторая строка",
                "<br>",
            ] {
                assert!(!out.contains(absent), "{}: {kind:?}: {absent}", t.label);
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn editor_preview_forbids_print_parameters_outside_a_complete_draft_png() {
    use mw_core::documents::TermsDraft;
    use mw_domain::act_terms::TermsGroup;

    for t in cores().await {
        let png = DocumentOutput::Png { dpi: 72 };
        for field in ["include_regions", "terms_draft"] {
            let mut req = draft_request(mw_docs::standard_template(DocumentKind::IntakeAct));
            req.include_regions = field == "include_regions";
            req.terms_draft = (field == "terms_draft").then(|| TermsDraft {
                group: TermsGroup::Intake,
                value: initial_terms(None),
            });
            assert_validation(
                t.core
                    .export_document(&admin(), req.clone(), DocumentOutput::Pdf)
                    .await,
                &[(field, "not_allowed")],
            );
            req.pages = Some(PageSelection::parse("1").unwrap());
            assert_validation(
                t.core.export_document(&admin(), req.clone(), png).await,
                &[(field, "not_allowed")],
            );
            req.pages = None;
            req.draft = None;
            assert_validation(
                t.core.export_document(&admin(), req, png).await,
                &[(field, "not_allowed")],
            );
        }
    }
}

#[tokio::test]
async fn editor_preview_uses_the_same_text_and_style_as_print() -> Result<(), CoreError> {
    use mw_core::documents::TermsDraft;
    use mw_domain::act_terms::{TermsGroup, TermsValue};

    for t in cores().await {
        let kind = DocumentKind::IntakeAct;
        let order = create_order_with(&t, |_| {}).await;
        let ordinary = request(kind, Some(order.id));
        let mut draft = ordinary.clone();
        draft.draft = Some(mw_docs::standard_template(kind));
        let text = "Первое условие<br>Обмен за 200 ₽.";
        draft.terms_draft = Some(TermsDraft {
            group: TermsGroup::Intake,
            value: TermsValue {
                text: text.into(),
                formatted: false,
            },
        });
        assert!(!format!("{draft:?}").contains(text));
        let before = t.core.settings();
        let log = audit_details(&t.core, "settings.updated").await;
        let preview = png_pages(&t, draft.clone()).await?;
        draft.include_regions = true;
        let png = DocumentOutput::Png { dpi: 72 };
        let mapped = t.core.export_document(&admin(), draft.clone(), png).await?;
        assert_eq!(mapped.editor_pages.unwrap().len(), preview.len());
        assert!(mapped.bytes == DocumentBytes::Png(preview.clone()));
        draft.terms_draft.as_mut().unwrap().value.formatted = true;
        assert!(preview != png_pages(&t, draft).await?);
        assert_eq!(t.core.settings(), before);
        assert_eq!(audit_details(&t.core, "settings.updated").await, log);
        assert!(
            audit_details(&t.core, "document_template.updated")
                .await
                .is_empty()
        );

        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    intake_terms: Some(text.into()),
                    intake_terms_guard: Some(TermsGuard {
                        expected: initial_terms(None),
                        formatted: false,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        let printed = t.core.export_document(&admin(), ordinary, png).await?;
        assert!(printed.editor_pages.is_none());
        assert!(printed.bytes == DocumentBytes::Png(preview), "{}", t.label);
    }
    Ok(())
}

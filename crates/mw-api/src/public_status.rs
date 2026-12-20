//! Публичная страница статуса, отдельная от API и интерфейса сотрудников.
//! Ключ всегда в строке запроса, которую журнал запросов отбрасывает.

use axum::extract::{RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

use crate::state::AppState;

pub(crate) async fn page(State(state): State<AppState>, RawQuery(query): RawQuery) -> Response {
    let key = query
        .as_deref()
        .and_then(|q| q.split('&').find_map(|param| param.strip_prefix("key=")))
        .unwrap_or_default();
    // Страница вне /api/v1, поэтому держим ту же границу замены базы явно.
    let Ok(_guard) = state.core.try_hold_api_access() else {
        return unavailable();
    };
    match state.core.public_order_status(key).await {
        Ok(Some(status)) => {
            let text = status
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            html(
                StatusCode::OK,
                &text,
                "Обновите страницу, чтобы проверить статус ещё раз.",
            )
        }
        Ok(None) => html(
            StatusCode::NOT_FOUND,
            "Ссылка недоступна",
            "Проверьте код на документе или свяжитесь с мастерской.",
        ),
        Err(_) => unavailable(),
    }
}

fn unavailable() -> Response {
    html(
        StatusCode::SERVICE_UNAVAILABLE,
        "Статус временно недоступен",
        "Обновите страницу через несколько минут.",
    )
}

fn html(code: StatusCode, heading: &str, message: &str) -> Response {
    let body = format!(
        r#"<!doctype html>
<html lang="ru"><head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Статус ремонта</title>
<style>
:root {{ color-scheme: light dark; font: 112.5%/1.5 system-ui, sans-serif }}
body {{ margin: 0; display: grid; min-height: 100svh; place-items: center }}
main {{ max-width: 24rem; margin: 1.5rem; border-inline-start: .2rem solid; padding-inline-start: 1.25rem; overflow-wrap: anywhere }}
h1 {{ margin: 0; font-size: 1.8rem; line-height: 1.2 }}
p {{ margin: .75rem 0 }}
</style>
</head><body><main>
<p>Статус ремонта</p>
<h1>{heading}</h1>
<p>{message}</p>
</main></body></html>"#
    );
    (
        code,
        [
            (header::REFERRER_POLICY, "no-referrer"),
            (header::HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"),
        ],
        Html(body),
    ).into_response()
}

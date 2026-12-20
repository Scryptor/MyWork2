//! Извлекатели, которые отвечают ошибками в едином формате.

use axum::body::{Body, Bytes};
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use mw_core::CoreError;
use mw_domain::validation::FieldError;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::error::ApiError;

/// Тело запроса и ответа в JSON.
pub(crate) struct Json<T>(pub(crate) T);

fn nul_error(field: &str) -> ApiError {
    CoreError::Validation(vec![FieldError::with_message(
        field.replace('\0', ""),
        "invalid",
        "Удалите нулевой символ из текста",
    )])
    .into()
}

fn nul_field<'a>(value: &'a Value, field: &'a str) -> Option<&'a str> {
    match value {
        Value::String(s) if s.contains('\0') => Some(field),
        Value::Array(values) => values.iter().find_map(|value| nul_field(value, field)),
        Value::Object(object) => object.iter().find_map(|(name, value)| {
            if name.contains('\0') {
                Some(name.as_str())
            } else {
                nul_field(value, name)
            }
        }),
        _ => None,
    }
}

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        let (parts, body) = req.into_parts();
        // Сохраняем ограничение размера маршрута и обычные ошибки формата axum.
        let bytes = Bytes::from_request(Request::from_parts(parts.clone(), body), state).await?;
        let req = Request::from_parts(parts, Body::from(bytes.clone()));
        let parsed = axum::Json::<T>::from_request(req, state).await;
        // Литерал "\\u0000" допустим. Второй раз разбираем только подозрительные тела.
        if matches!(&parsed, Ok(_) | Err(JsonRejection::JsonDataError(_)))
            && bytes.windows(6).any(|s| s == br"\u0000")
            && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
            && let Some(field) = nul_field(&value, "body")
        {
            return Err(nul_error(field));
        }
        Ok(Self(parsed?.0))
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

/// Параметры пути.
#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Path), rejection(ApiError))]
pub(crate) struct Path<T>(pub(crate) T);

/// Параметры запроса; повторяющиеся параметры собираются в `Vec`.
pub(crate) struct Query<T>(pub(crate) T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        if parts.uri.query().is_some_and(|q| q.contains("%00"))
            && let Ok(fields) =
                axum::extract::Query::<Vec<(String, String)>>::try_from_uri(&parts.uri)
            && let Some((name, _)) = fields
                .0
                .iter()
                .find(|(k, v)| k.contains('\0') || v.contains('\0'))
        {
            return Err(nul_error(name));
        }
        let query = axum_extra::extract::Query::<T>::from_request_parts(parts, state).await?;
        Ok(Self(query.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use axum::routing::{get, post};
    use http_body_util::BodyExt;
    use serde::Deserialize;
    use tower::ServiceExt;

    #[derive(Deserialize)]
    struct Ids {
        #[serde(default)]
        id: Vec<i64>,
        #[allow(dead_code)]
        sort: Option<Sort>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct BodyDto {
        name: String,
        count: Option<u32>,
        sort: Option<Sort>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Sort {
        Name,
    }

    fn app() -> Router {
        Router::new()
            .route(
                "/q",
                get(|Query(q): Query<Ids>| async move { format!("{:?}", q.id) }),
            )
            .route(
                "/p/{n}",
                get(|Path(n): Path<i64>| async move { n.to_string() }),
            )
            .route("/j", post(|Json(_): Json<BodyDto>| async { "ok" }))
    }

    async fn call(req: Request<Body>) -> (u16, serde_json::Value) {
        let resp = app().oneshot(req).await.unwrap();
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                serde_json::Value::String(String::from_utf8_lossy(&bytes).into())
            }),
        )
    }

    #[tokio::test]
    async fn query_collects_repeated_parameters() {
        let (status, body) = call(Request::get("/q?id=1&id=2").body(Body::empty()).unwrap()).await;
        assert_eq!((status, body), (200, serde_json::json!([1, 2])));
    }

    #[tokio::test]
    async fn nul_in_keys_and_nested_arrays_is_validation_but_bad_json_stays_bad_request() {
        for (raw, field) in [
            (r#"{"name":"x","tags":["a","b\u0000c"]}"#, "tags"),
            (r#"{"name":"x","outer":{"no\u0000te":"x"}}"#, "note"),
        ] {
            let req = Request::post("/j")
                .header("content-type", "application/json")
                .body(Body::from(raw))
                .unwrap();
            let (status, body) = call(req).await;
            assert_eq!(status, 422);
            assert_eq!(body["fields"][0]["field"], field);
        }
        let malformed = Request::post("/j")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"name":"\u0000""#))
            .unwrap();
        assert_eq!(call(malformed).await.0, 400);
        let wrong_type = Request::post("/j")
            .header("content-type", "text/plain")
            .body(Body::from(r#"{"name":"\u0000"}"#))
            .unwrap();
        let (status, body) = call(wrong_type).await;
        assert_eq!(status, 415);
        assert_eq!(body["message"], "Проверьте тип содержимого запроса");
    }

    const GENERIC: &str = "Некорректный запрос. Проверьте параметры и формат данных";

    async fn reject_json(raw: &'static str) -> String {
        let req = Request::post("/j")
            .header("content-type", "application/json")
            .body(Body::from(raw))
            .unwrap();
        let (status, body) = call(req).await;
        assert_eq!(status, 400);
        assert_eq!(body["code"], "bad_request");
        body["message"].as_str().unwrap().into()
    }

    #[tokio::test]
    async fn unknown_api_names_remain_visible_but_values_are_not_echoed() {
        let msg = reject_json(r#"{"name":"x","zzz":1}"#).await;
        assert!(msg.starts_with("Некорректный запрос: "));
        assert!(msg.contains("unknown field `zzz`"));
        let msg = reject_json(r#"{"name":"x","sort":"device"}"#).await;
        assert!(msg.contains("sort: unknown variant `device`"));
        let (status, body) =
            call(Request::get("/q?sort=device").body(Body::empty()).unwrap()).await;
        assert_eq!(status, 400);
        assert!(
            body["message"]
                .as_str()
                .unwrap()
                .contains("sort: unknown variant `device`"),
            "{body}"
        );
        for raw in [
            r#"{"name":["PRIVATE-MARKER"]}"#,
            r#"{"count":"PRIVATE-MARKER unknown field `zzz`"}"#,
            r#"{"sort":"unknown field `zzz` PRIVATE-MARKER"}"#,
            r#"{"PRIVATE-MARKER":1}"#,
            r#"{"a` PRIVATE-MARKER":1}"#,
            r#"{"123":1}"#,
            r#"{"abcde012345678901234567890123456789012345":1}"#,
        ] {
            assert_eq!(reject_json(raw).await, GENERIC);
        }
    }

    #[tokio::test]
    async fn rejections_become_json_bad_requests() {
        let (status, body) = call(Request::get("/p/abc").body(Body::empty()).unwrap()).await;
        assert_eq!(
            (status, &body["code"]),
            (400, &serde_json::json!("bad_request"))
        );
        assert_eq!(body["message"], GENERIC);
        let bad_type = Request::post("/j")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"name": 5}"#))
            .unwrap();
        let (status, body) = call(bad_type).await;
        assert_eq!(
            (status, &body["code"]),
            (400, &serde_json::json!("bad_request"))
        );
    }
}

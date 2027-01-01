//! HTTP API MyWork2: Axum-роутер поверх `mw-core`.

mod auth;
mod contract;
mod dto;
mod error;
mod extract;
mod formats;
mod limiter;
mod middleware;
mod public_status;
mod routes;
mod state;
mod static_ui;
mod support;
pub mod support_store;
mod tickets;
pub mod transfer;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn;
use utoipa::openapi::schema::AdditionalProperties;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::openapi::{ContentBuilder, InfoBuilder, OpenApi, RefOr, ResponseBuilder, Schema};
use utoipa::{Modify, OpenApi as _, ToSchema};

pub use auth::{ACCOUNT_FAILURE_LIMIT, FAILURE_WINDOW_SECS, IP_FAILURE_LIMIT, OPEN_MODE_ACTOR};
pub use contract::export_typescript;
pub use dto::{
    AboutInfo, AssignmentListQuery, AssignmentPage, AttachmentNameQuery, AuditListQuery, AuditPage,
    BackupCreateQuery, BarcodeQuery, BlockCode, BlockCodeRequest, CaptionPatch,
    ChangePasswordRequest, ClientExportQuery, ClientListQuery, ClientPage, ClientSuggestionsQuery,
    ContactsExportQuery, CurrentUser, DeviceHistoryQuery, DeviceListQuery, DevicePage,
    DictionaryListQuery, DictionaryValue, DocumentBatch, DocumentFieldsQuery, DocumentFormat,
    DocumentPages, DocumentQuery, HandoffDetailsQuery, HandoffPage, HandoffReportQuery,
    HistoryQuery, IncludeArchived, LegacyImportCheck, LegacyImportStart, LoginRequest,
    LoginResponse, MovesReportQuery, NewServicePoint, NextOrderNumber, OrderCommentPage,
    OrderCommentQuery, OrderDeleteQuery, OrderExportQuery, OrderListQuery, OrderPage,
    OrderReportQuery, OrderSummaryQuery, OrderValuesQuery, PageQuery, PhoneQuery,
    ReceiptsReportQuery, ReorderRequest, ServerInfo, SetPasswordRequest, StatusChange,
    StockDeviceValuesQuery, StockListQuery, StockPage, StockRackQuery, SupportDetail, SupportQuery,
    SupportReport, TemplatePreview, VersionParam,
};
pub use error::{ErrorBody, ErrorCode, ErrorField};
pub use middleware::{buffered_upload, request_timeout};
pub use mw_core::documents::CellStickerRequest;
pub use state::ApiConfig;

use middleware::{
    method_not_allowed_fallback, not_found_fallback, request_log, require_json_content_type,
    require_local_host, security_headers, with_timeout,
};
use state::{AppState, ImportJobs};

/// Версия API (путь `/api/v1`).
pub const API_VERSION: u32 = 1;
/// Размер страницы списков по умолчанию.
pub const DEFAULT_PAGE_LIMIT: u64 = 50;
/// Срок обычного запроса; столько же остановка сервера ждёт запросы, которые ещё идут.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Только для неизменяемых оригиналов и миниатюр с проверенным типом изображения.
pub const IMMUTABLE_ATTACHMENT_CACHE: &str = "private, max-age=31536000, immutable";
/// Размер тела обычного запроса. Чтение файлов и предпросмотр имеют свои пределы.
const BODY_LIMIT: usize = 1 << 20;

const API_DESCRIPTION: &str = "\
HTTP API учёта сервисного центра MyWork 3.

**Вход.** `POST /api/v1/auth/login` выдаёт токен; дальше он передаётся в заголовке \
`Authorization: Bearer <токен>`. При прямом локальном подключении без прокси, если в базе нет \
пользователей, которые могут войти (учётная запись активна, вход разрешён — `can_sign_in` — и \
задан пароль), вход не нужен (режим без входа): запросы без токена выполняются с полными правами. Узнать это можно по `GET /api/v1/server-info` (`auth_required`).

**Диагностика.** Сервер возвращает `X-MW-Request-Id` из запроса (32 шестнадцатеричные цифры в нижнем регистре) \
или создаёт номер сам при отсутствии или ошибке формата. В `X-MW-Support-Scope` передаётся номер базы того же формата. \
Ни один из этих номеров не даёт прав доступа. Заголовок `X-MW-Support-Error: 1` указывает на сбой внутри успешного ответа, \
например при печати запасным шаблоном.

**Форматы.** Поля JSON — `snake_case`. Деньги — целое число копеек. Даты и время — местное \
время предприятия без смещения, `YYYY-MM-DDTHH:MM:SS` (в схемах `local-date-time`, \
смещения в них нет).

**Правки.** В теле `PATCH` непереданное поле не меняется; `null` очищает только те поля, \
которые бывают пустыми; `null` у остальных полей и неизвестные поля — ошибка 400.

**Версия записи.** Изменение заказов, клиентов, позиций склада, предложений, пользователей и ролей принимает параметр \
`version` — версию записи, которую видел клиент; устаревшая даёт 409 с `current_version`. \
409 без `current_version` — запись нельзя удалить, пока ею пользуются (например, роль с \
пользователями); причина — в `message`. Списание запчасти в заказ и её возврат \
(`/orders/{id}/parts`) версию заказа не меняют, а версию позиции склада — меняют.

**Тело запроса.** Каждый изменяющий запрос (POST, PUT, PATCH, DELETE) должен нести \
`Content-Type: application/json`, даже без тела (выход, выдача, удаление), иначе ответ 415. Исключение — загрузка вложений \
(`POST /orders/{id}/attachments`, `POST /clients/{id}/attachments`, `POST /intake-drafts/{key}/attachments`, `POST /stock/{id}/photos`, `POST /mobile/photos`): тело — байты файла, \
`Content-Type: application/octet-stream`, не больше 25 МБ; и загрузка логотипа (`PUT /settings/logo`): \
тело — байты картинки, `Content-Type: application/octet-stream`, не больше 5 МБ.
В папку заказа (`POST /orders/{id}/files`) оригиналы передаются потоком как `application/octet-stream` без ограничения в 25 МБ.
Входящие диагностики (`POST /diagnostics/import`) принимают один файл .mwdiag как `application/octet-stream` до 64 МиБ. \
Для просмотра и принятия нужно право `orders_edit`, для переноса дополнительно `orders_delete`.
Для чтения прайса (`POST /stock/load/read`) передавайте байты без имени файла, \
`Content-Type: application/octet-stream`, до 8 МиБ. Обычный JSON ограничен 1 МиБ, \
для настроек со значками ссылок (`PATCH /settings`) разрешено до 2 МиБ, \
для проверки всего списка (`POST /stock/load/preview`) разрешено до 16 МиБ JSON. \
Запись (`POST /stock/load/apply`) принимает до 500 строк и 1 МиБ за запрос.

**Этикетки.** Изображения (`POST /labels/images`) и фото проб (`POST /labels/measure`) принимаются как `application/octet-stream` до 10 МиБ.
Маршруты `/labels/executor/` предназначены для привязанного приложения. Оно использует отдельный ключ в заголовке `Authorization: Label <ключ>`.

**Ошибки.** Любая ошибка — JSON `ErrorBody` с полями `code`, `message` (по-русски), `fields`, \
`current_version`, `permission`, `retry_after_secs`, `diagnostics` (ошибки своего Typst-кода шаблона \
со строкой и знаком; у остальных ошибок пусто). Коды: `bad_request` (400, 405, 413 — превышен предел тела запроса, 415), \
`unauthenticated` и `invalid_credentials` (401), `forbidden` (403), `not_found` (404), \
`conflict` (409), `validation` (422), `too_many_attempts` (429), `unavailable` и `timeout` (503), \
`internal` (500).";

/// Общая часть документа: сведения, схема безопасности, ответ `default` и схемы ошибок.
struct CommonDoc;

impl Modify for CommonDoc {
    fn modify(&self, openapi: &mut OpenApi) {
        openapi.info = InfoBuilder::new()
            .title("MyWork 3 API")
            .version(mw_domain::product_version())
            .description(Some(API_DESCRIPTION))
            .build();

        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
        components.add_security_scheme(
            "label_executor",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                "Authorization",
                "Label и ключ привязанного рабочего места через пробел",
            ))),
        );
        let mut schemas: Vec<(String, RefOr<Schema>)> = Vec::new();
        ErrorBody::schemas(&mut schemas);
        schemas.push((
            ErrorBody::name().into_owned(),
            <ErrorBody as utoipa::PartialSchema>::schema(),
        ));
        for (name, schema) in schemas {
            components.schemas.entry(name).or_insert(schema);
        }

        // utoipa не переносит deny_unknown_fields перечисления на объекты вариантов.
        // У вариантов с собственными полями разрешаем только эти поля.
        for name in [
            "DiagnosticDecision",
            "LabelPurpose",
            "LabelSource",
            "LabelService",
            "DiagnosticOrder",
            "StockOperation",
            "StockLoadOfferChoice",
            "StockLoadItemChoice",
            "StockLoadCategoryChoice",
        ] {
            let Some(RefOr::T(Schema::OneOf(operations))) = components.schemas.get_mut(name) else {
                continue;
            };
            for variant in &mut operations.items {
                if let RefOr::T(Schema::Object(object)) = variant
                    && !object.properties.is_empty()
                {
                    object.additional_properties =
                        Some(Box::new(AdditionalProperties::FreeForm(false)));
                }
            }
        }

        components
            .schemas
            .values_mut()
            .for_each(formats::local_dates);
        let error_response = || {
            ResponseBuilder::new()
                .description("Ошибка")
                .content(
                    "application/json",
                    ContentBuilder::new()
                        .schema(Some(utoipa::openapi::Ref::from_schema_name("ErrorBody")))
                        .build(),
                )
                .build()
        };
        for item in openapi.paths.paths.values_mut() {
            let operations = [
                &mut item.get,
                &mut item.put,
                &mut item.post,
                &mut item.delete,
                &mut item.patch,
            ];
            for operation in operations.into_iter().flatten() {
                for parameter in operation.parameters.iter_mut().flatten() {
                    if let RefOr::T(param) = parameter
                        && let Some(schema) = &mut param.schema
                    {
                        formats::local_dates(schema);
                    }
                }
                if let Some(RefOr::T(body)) = &mut operation.request_body {
                    for (mime, media) in &mut body.content {
                        formats::media(mime, media);
                    }
                }
                for response in operation.responses.responses.values_mut() {
                    if let RefOr::T(response) = response {
                        for (mime, media) in &mut response.content {
                            formats::media(mime, media);
                        }
                    }
                }
                operation
                    .responses
                    .responses
                    .entry("default".to_owned())
                    .or_insert_with(|| error_response().into());
            }
        }
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    mw_domain::dictionary::DictionaryKind,
    mw_core::AssignmentPeriod,
    mw_core::AssignmentScope,
    mw_core::IssuedFilter,
    mw_core::OrderSortField,
    mw_core::ClientSortField,
    mw_core::ClientSuggestionField,
    mw_core::ContactsFormat,
    mw_core::StockSortField,
    mw_core::OrderValueField,
    mw_domain::documents::DocumentKind,
    dto::DocumentFormat,
    mw_core::HandoffSide,
    mw_core::ReportGroupBy
)))]
struct ApiDoc;

/// Маршруты и документ; единый источник для `router` и `openapi`.
fn build() -> (Router<AppState>, OpenApi) {
    let (router, mut api) = utoipa_axum::router::OpenApiRouter::with_openapi(ApiDoc::openapi())
        .merge(routes::api_routes())
        .split_for_parts();
    CommonDoc.modify(&mut api);
    (router, api)
}

/// Документ OpenAPI всего API.
pub fn openapi() -> OpenApi {
    build().1
}

/// Готовый роутер со всеми слоями защиты.
pub fn router(core: mw_core::Core, config: ApiConfig) -> Router {
    let (routes, api) = build();
    let openapi_json = Bytes::from(serde_json::to_vec(&api).unwrap_or_else(|e| {
        tracing::error!(error = %e, "не удалось сериализовать документ OpenAPI");
        b"{}".to_vec()
    }));
    // Слои перечислены изнутри наружу. Сжатие ставим последним на сетевом адресе.
    let routes = match config.ui_dir() {
        Some(dir) => routes.fallback(static_ui::handler(dir)),
        None => routes.fallback(not_found_fallback),
    };
    let support = support::archive(&core);
    let mut app = routes
        .route("/status", axum::routing::get(public_status::page))
        .method_not_allowed_fallback(method_not_allowed_fallback)
        .layer(axum::middleware::from_fn_with_state(
            (core.clone(), support.clone()),
            middleware::guard_database_access,
        ))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(from_fn(security_headers))
        .layer(from_fn(require_json_content_type));
    let loopback = config.loopback();
    if loopback {
        app = app.layer(from_fn(require_local_host));
    }
    let app = with_timeout(app, REQUEST_TIMEOUT, loopback, transfer::TRANSFER_SILENCE)
        .layer(axum::middleware::from_fn_with_state(
            core.clone(),
            request_log,
        ))
        .with_state(AppState {
            support,
            core,
            config,
            openapi_json,
            downloads: Arc::default(),
            order_tickets: Arc::default(),
            import: Arc::new(ImportJobs::default()),
        });
    if loopback {
        app
    } else {
        middleware::compress(app)
    }
}

/// Рабочее место показывает только установленный интерфейс. Удалённые ответы
/// принимаются обработчиком API, остальные пути обслуживаются из папки программы.
pub fn workstation_router(dir: &std::path::Path, api: axum::routing::MethodRouter) -> Router {
    Router::new()
        .route("/api/v1/{*path}", api)
        .fallback(static_ui::handler(dir))
        .layer(from_fn(security_headers))
        .layer(from_fn(require_json_content_type))
        .layer(from_fn(require_local_host))
}

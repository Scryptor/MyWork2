//! Контракт API: `openapi.json` и `bindings/*.ts` должны совпадать с кодом.
//! `MW_UPDATE_CONTRACT=1` перезаписывает их вместо сравнения.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

// Строим маршруты один раз. Все проверки читают тот же документ из рабочего кода,
// который сравнивается с openapi.json или записывается при MW_UPDATE_CONTRACT=1.
static OPENAPI_JSON: LazyLock<String> =
    LazyLock::new(|| mw_api::openapi().to_pretty_json().unwrap() + "\n");
static OPENAPI: LazyLock<serde_json::Value> =
    LazyLock::new(|| serde_json::from_str(&OPENAPI_JSON).unwrap());

const STALE: &str = "контракт API устарел: выполните `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract` и закоммитьте openapi.json и bindings/";

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn updating() -> bool {
    std::env::var("MW_UPDATE_CONTRACT").is_ok_and(|v| v == "1")
}

/// Новая пустая папка во временном каталоге.
fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("mw-api-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn check_or_update_file(path: &Path, expected: &str) {
    if updating() {
        fs::write(path, expected).unwrap();
        return;
    }
    let actual = fs::read_to_string(path).unwrap_or_default();
    assert!(actual == expected, "{STALE} ({})", path.display());
}

/// Все `*.ts` папки: относительный путь (через `/`) -> содержимое.
fn read_tree(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if path.extension().is_some_and(|e| e == "ts") {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.insert(rel, fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn check_or_update_tree(committed: &Path, fresh: &Path) {
    if updating() {
        let _ = fs::remove_dir_all(committed);
        for (rel, text) in read_tree(fresh) {
            let target = committed.join(&rel);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, text).unwrap();
        }
        return;
    }
    let (old, new) = (read_tree(committed), read_tree(fresh));
    let missing: Vec<_> = new.keys().filter(|k| !old.contains_key(*k)).collect();
    let extra: Vec<_> = old.keys().filter(|k| !new.contains_key(*k)).collect();
    let changed: Vec<_> = new
        .iter()
        .filter(|(k, v)| old.get(*k).is_some_and(|o| o != *v))
        .map(|(k, _)| k)
        .collect();
    assert!(
        missing.is_empty() && extra.is_empty() && changed.is_empty(),
        "{STALE}\nнет в bindings/: {missing:?}\nлишние в bindings/: {extra:?}\nизменились: {changed:?}"
    );
}

#[test]
fn master_rate_change_specifies_seconds_percent_range_and_defaults() {
    let fields = &OPENAPI["components"]["schemas"]["MasterRateChange"]["properties"];
    assert_eq!(fields["percent"]["maximum"], 100);
    assert_eq!(
        fields["effective_at"]["pattern"],
        r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.0{1,9})?$"
    );
    for flag in ["delete", "confirm_past"] {
        assert_eq!(fields[flag]["default"], false);
    }
}

#[test]
fn cash_opening_documents_point_and_page_bounds() {
    let params = OPENAPI["paths"]["/api/v1/cash/opening"]["get"]["parameters"]
        .as_array()
        .unwrap();
    let schema = |name: &str| &params.iter().find(|p| p["name"] == name).unwrap()["schema"];
    assert_eq!(schema("point_id")["minimum"], 0);
    assert_eq!(schema("limit")["minimum"], 1);
    assert_eq!(schema("limit")["maximum"], 500);
    assert_eq!(schema("offset")["minimum"], 0);
    assert_eq!(schema("offset")["maximum"], i64::MAX);
}

// Внутренний тег должен входить в ту же схему, что и поля движения. Иначе
// additionalProperties: false в allOf запретит даже корректную операцию.
#[test]
fn cash_operation_tag_is_allowed_with_its_fields() {
    let operations = OPENAPI["components"]["schemas"]["CashOperation"]["oneOf"]
        .as_array()
        .unwrap();
    for kind in ["expense", "income"] {
        let variant = operations
            .iter()
            .find(|schema| schema["properties"]["kind"]["enum"][0] == kind)
            .unwrap();
        for field in [
            "kind", "method", "day", "point_id", "amount", "category", "contact", "note",
        ] {
            assert!(variant["properties"].get(field).is_some(), "{field}");
        }
    }
}

#[test]
fn stock_operations_expose_only_inputs_for_the_chosen_action() {
    let variants = OPENAPI["components"]["schemas"]["StockOperation"]["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(variants.len(), 9);
    for (kind, field) in [
        ("purchase", "payment"),
        ("supplier_return", "lot"),
        ("refund", "return_id"),
        ("reverse", "operation_id"),
    ] {
        let schema = variants
            .iter()
            .find(|v| v["properties"]["kind"]["enum"][0] == kind)
            .unwrap();
        assert!(schema["properties"].get(field).is_some(), "{kind}");
        assert_eq!(schema["additionalProperties"], false);
    }
}

#[test]
fn operation_ids_are_unique() {
    let mut ids = BTreeMap::new();
    for (path, item) in OPENAPI["paths"].as_object().unwrap() {
        for operation in item.as_object().unwrap().values() {
            if let Some(id) = operation["operationId"].as_str() {
                assert!(
                    ids.insert(id, path).is_none(),
                    "Повтор operationId {id} в {path}"
                );
            }
        }
    }
}

#[test]
fn openapi_json_is_up_to_date() {
    check_or_update_file(&manifest_dir().join("openapi.json"), &OPENAPI_JSON);
}

#[test]
fn typescript_bindings_are_up_to_date() {
    let fresh = temp_dir("bindings");
    mw_api::export_typescript(&fresh).unwrap();
    check_or_update_tree(&manifest_dir().join("bindings"), &fresh);
    let _ = fs::remove_dir_all(&fresh);
}

#[test]
fn every_openapi_schema_has_a_typescript_type() {
    let bindings = manifest_dir().join("bindings");
    for name in OPENAPI["components"]["schemas"].as_object().unwrap().keys() {
        assert!(
            bindings.join(format!("{name}.ts")).exists(),
            "нет TS-типа для схемы {name}"
        );
    }
}

#[test]
fn every_schema_reference_resolves() {
    // utoipa-axum собирает схемы из тел и ответов, но не из параметров пути и запроса:
    // такие схемы (DictionaryKind, IssuedFilter, OrderSortField, OrderValueField) регистрируются в #[openapi(components(schemas(…)))].
    let schemas = OPENAPI["components"]["schemas"].as_object().unwrap();
    for (i, m) in OPENAPI_JSON.match_indices("#/components/schemas/") {
        let name = OPENAPI_JSON[i + m.len()..].split('"').next().unwrap();
        assert!(
            schemas.contains_key(name),
            "ссылка на несуществующую схему {name}"
        );
    }
}

#[test]
fn parameters_match_their_paths() {
    const REQUIRED_QUERY: [&str; 8] = [
        "ticket", "version", "phone", "code", "field", "name", "format", "q",
    ];
    for (path, item) in OPENAPI["paths"].as_object().unwrap() {
        let placeholders: Vec<&str> = path
            .split('/')
            .filter_map(|s| s.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
            .collect();
        for (method, op) in item.as_object().unwrap() {
            let params = op["parameters"].as_array().cloned().unwrap_or_default();
            let at = format!("{method} {path}");
            let mut path_names = Vec::new();
            for p in &params {
                let name = p["name"].as_str().unwrap();
                match p["in"].as_str().unwrap() {
                    "path" => {
                        assert!(placeholders.contains(&name), "{at}: нет {{{name}}} в пути");
                        assert_eq!(p["required"], true, "{at}: параметр пути {name}");
                        path_names.push(name);
                    }
                    "query" => {
                        let required = p["required"].as_bool().unwrap_or(false);
                        if path == "/api/v1/checklist-templates/usage" {
                            assert!(
                                required && matches!(name, "device_type" | "brand" | "model"),
                                "{at}: для подбора шаблона нужен параметр {name}"
                            );
                        } else if path == "/api/v1/labels/measure" {
                            assert!(
                                required && matches!(name, "id" | "version" | "rotate"),
                                "{at}: нужны принтер, версия и угол"
                            );
                        } else if path == "/api/v1/orders/frequent-works" {
                            assert!(required && name == "device_type", "{at}: нужен тип техники");
                        } else if path == "/api/v1/diagnostics/{id}/series" {
                            assert!(required && name == "channel", "{at}: нужен канал");
                        } else if path == "/api/v1/diagnostics/{id}/compare" {
                            assert!(
                                required && matches!(name, "after" | "order_id"),
                                "{at}: нужны второй снимок и заказ"
                            );
                        } else if (path == "/api/v1/cash/opening" && name == "day")
                            || (path == "/api/v1/reports/orders/details"
                                && matches!(name, "from" | "to"))
                            || (path == "/api/v1/reports/handoffs/details" && name == "person")
                        {
                            assert!(required, "{at}: для расшифровки нужен параметр {name}");
                        } else {
                            assert!(
                                !required || REQUIRED_QUERY.contains(&name),
                                "{at}: параметр запроса {name} обязателен"
                            );
                        }
                        let ty = &p["schema"]["type"];
                        let nullable = ty.as_array().is_some_and(|a| a.contains(&"null".into()))
                            || ty == "null"
                            || p["schema"]["nullable"] == true;
                        assert!(!nullable, "{at}: параметр запроса {name} допускает null");
                    }
                    other => panic!("{at}: неожиданное расположение {other}"),
                }
            }
            for ph in &placeholders {
                assert!(path_names.contains(ph), "{at}: нет параметра пути {ph}");
            }
        }
    }
}

/// Каждая строка «Карты API» описана в документе OpenAPI.
#[test]
fn documented_operations_match_the_api_map() {
    let mut ops: Vec<String> = Vec::new();
    for (path, item) in OPENAPI["paths"].as_object().unwrap() {
        for method in ["get", "post", "put", "patch", "delete"] {
            if item.get(method).is_some() {
                ops.push(format!("{} {path}", method.to_uppercase()));
            }
        }
    }
    assert_eq!(ops.len(), 270, "{ops:#?}");
    for expected in [
        "GET /api/v1/me/context-menus",
        "PUT /api/v1/me/context-menus",
        "GET /api/v1/orders/{id}/status-link",
        "GET /api/v1/labels/state",
        "PUT /api/v1/labels/state",
        "GET /api/v1/labels/catalog",
        "GET /api/v1/labels/icons",
        "POST /api/v1/labels/example",
        "POST /api/v1/labels/import",
        "GET /api/v1/labels/templates",
        "POST /api/v1/labels/templates",
        "DELETE /api/v1/labels/templates/{id}",
        "GET /api/v1/labels/rolls",
        "POST /api/v1/labels/rolls",
        "DELETE /api/v1/labels/rolls/{id}",
        "POST /api/v1/labels/images",
        "POST /api/v1/labels/measure",
        "GET /api/v1/labels/images/{id}",
        "DELETE /api/v1/labels/images/{id}",
        "POST /api/v1/labels/preview",
        "POST /api/v1/labels/preview/page",
        "POST /api/v1/labels/jobs",
        "GET /api/v1/labels/history",
        "DELETE /api/v1/labels/history",
        "POST /api/v1/labels/jobs/repeat",
        "POST /api/v1/labels/jobs/cancel",
        "POST /api/v1/labels/jobs/resume",
        "POST /api/v1/labels/queue",
        "GET /api/v1/labels/printers",
        "POST /api/v1/labels/printers",
        "DELETE /api/v1/labels/printers/{id}",
        "POST /api/v1/labels/pair",
        "POST /api/v1/labels/revoke",
        "POST /api/v1/labels/challenge",
        "POST /api/v1/labels/local",
        "POST /api/v1/labels/inspect",
        "POST /api/v1/labels/service",
        "POST /api/v1/labels/executor/pair",
        "POST /api/v1/labels/executor/enabled",
        "POST /api/v1/labels/executor/heartbeat",
        "POST /api/v1/labels/executor/prove",
        "POST /api/v1/labels/executor/reserve",
        "POST /api/v1/labels/executor/start",
        "POST /api/v1/labels/executor/finish",
        "POST /api/v1/labels/executor/service",
        "POST /api/v1/labels/executor/confirm",
        "POST /api/v1/stock/catalog/search",
        "GET /api/v1/stock/catalog/suppliers",
        "PATCH /api/v1/stock/catalog/{id}",
        "PUT /api/v1/stock/catalog/{id}/link",
        "POST /api/v1/stock/entries",
        "POST /api/v1/stock/load/read",
        "POST /api/v1/stock/load/preview",
        "POST /api/v1/stock/load/apply",
        "GET /api/v1/reports/stock",
        "GET /api/v1/stock/{id}/returns",
        "POST /api/v1/stock/{id}/operations",
        "GET /api/v1/cash",
        "GET /api/v1/cash/opening",
        "GET /api/v1/cash/legacy-review",
        "POST /api/v1/cash/legacy-review",
        "POST /api/v1/cash",
        "GET /api/v1/cash/xlsx",
        "GET /api/v1/master-rates",
        "PUT /api/v1/master-rates",
        "GET /api/v1/checklist-templates",
        "GET /api/v1/checklist-templates/usage",
        "PUT /api/v1/checklist-templates",
        "GET /api/v1/orders/{id}/checklist/{stage}/document",
        "GET /api/v1/orders/handoff-people",
        "GET /api/v1/orders/frequent-works",
        "GET /api/v1/reports/handoffs",
        "GET /api/v1/reports/handoffs/details",
        "GET /api/v1/clients/{id}/folders",
        "GET /api/v1/orders/{id}/files",
        "POST /api/v1/orders/{id}/files",
        "DELETE /api/v1/orders/{id}/files",
        "POST /api/v1/orders/{id}/folders",
        "POST /api/v1/orders/{id}/download",
        "GET /api/v1/orders/{id}/download",
        "GET /api/v1/clients/{id}/attachments",
        "POST /api/v1/clients/{id}/attachments",
        "POST /api/v1/dictionary-items/{id}/stock-preview",
        "GET /api/v1/stock/{id}/original",
        "GET /api/v1/assignments",
        "POST /api/v1/assignments",
        "GET /api/v1/assignments/{id}",
        "GET /api/v1/assignments/employees",
        "GET /api/v1/assignments/announcement",
        "PUT /api/v1/assignments/announcement",
        "PUT /api/v1/assignments/{id}/completion",
        "PUT /api/v1/assignments/{id}/steps/{index}",
        "GET /api/v1/server-info",
        "GET /api/v1/openapi.json",
        "POST /api/v1/auth/password",
        "POST /api/v1/mobile/tickets",
        "POST /api/v1/mobile/status",
        "POST /api/v1/mobile/login",
        "POST /api/v1/mobile/camera",
        "POST /api/v1/mobile/photos",
        "POST /api/v1/mobile/revoke",
        "PUT /api/v1/statuses/order",
        "DELETE /api/v1/dictionary-items/{id}",
        "GET /api/v1/clients/{id}/merged-into",
        "GET /api/v1/reports/receipts",
        "POST /api/v1/stock/{id}/restore",
        "GET /api/v1/clients/by-phone",
        "GET /api/v1/clients/suggestions",
        "GET /api/v1/reports/moves",
        "GET /api/v1/reports/debts",
        "POST /api/v1/clients/merge",
        "GET /api/v1/clients/{id}/similar",
        "GET /api/v1/orders/events",
        "POST /api/v1/orders/events",
        "POST /api/v1/orders/{id}/issue",
        "POST /api/v1/orders/{id}/settlement",
        "GET /api/v1/orders/{id}/history",
        "GET /api/v1/orders/{id}/comments",
        "POST /api/v1/orders/{id}/comments",
        "GET /api/v1/devices",
        "POST /api/v1/devices/tac-lookup",
        "GET /api/v1/orders/{id}/device",
        "POST /api/v1/orders/{id}/device",
        "POST /api/v1/orders/{id}/warranty-decision",
        "POST /api/v1/orders/{id}/warranty-case",
        "GET /api/v1/orders/{id}/warranty-cases",
        "PUT /api/v1/orders/next-number",
        "GET /api/v1/orders/next-number",
        "GET /api/v1/about",
        "GET /api/v1/vps/access",
        "POST /api/v1/support/diagnostics",
        "GET /api/v1/backups",
        "POST /api/v1/backups",
        "DELETE /api/v1/backups/{name}",
        "POST /api/v1/backups/restore",
        "DELETE /api/v1/backups/restore",
        "PATCH /api/v1/backups/settings",
        "POST /api/v1/backups/legacy",
        "GET /api/v1/statuses/usage",
        "GET /api/v1/service-points/usage",
        "GET /api/v1/dictionaries/{kind}/usage",
        "POST /api/v1/dictionary-items/{id}/rename",
        "POST /api/v1/dictionaries/{kind}/merge",
        "GET /api/v1/orders/summary",
        "GET /api/v1/orders/values",
        "PUT /api/v1/users/{id}/password",
        "POST /api/v1/users/merge",
        "PATCH /api/v1/roles/{id}",
        "DELETE /api/v1/roles/{id}",
        "GET /api/v1/masters",
        "GET /api/v1/audit",
        "GET /api/v1/stock",
        "GET /api/v1/reports/orders",
        "GET /api/v1/reports/orders/details",
        "POST /api/v1/reports/orders/finance/preview",
        "PUT /api/v1/reports/orders/finance",
        "GET /api/v1/reports/orders/xlsx",
        "GET /api/v1/exports/orders",
        "GET /api/v1/exports/clients",
        "POST /api/v1/stock",
        "GET /api/v1/stock/summary",
        "GET /api/v1/stock/device-values",
        "POST /api/v1/stock/assign-point",
        "PUT /api/v1/stock/{id}/balance",
        "POST /api/v1/stock/{id}/transfer",
        "GET /api/v1/stock/categories",
        "POST /api/v1/stock/categories",
        "PATCH /api/v1/stock/categories/{id}",
        "DELETE /api/v1/stock/categories/{id}",
        "GET /api/v1/stock/categories/distribution",
        "POST /api/v1/stock/categories/distribution",
        "GET /api/v1/stock/racks",
        "POST /api/v1/stock/racks",
        "PATCH /api/v1/stock/racks/{id}",
        "DELETE /api/v1/stock/racks/{id}",
        "PUT /api/v1/stock/racks/order",
        "GET /api/v1/stock/racks/{id}/stickers",
        "GET /api/v1/stock/racks/{id}/cells/{shelf}/{cell}/sticker",
        "GET /api/v1/stock/{id}",
        "PATCH /api/v1/stock/{id}",
        "DELETE /api/v1/stock/{id}",
        "GET /api/v1/stock/{id}/history",
        "POST /api/v1/stock/{id}/places",
        "POST /api/v1/stock/{id}/places/move",
        "DELETE /api/v1/stock/{id}/places/{rack_id}/{shelf}/{cell}",
        "GET /api/v1/stock/{id}/photos",
        "POST /api/v1/stock/{id}/photos",
        "GET /api/v1/orders/{id}/parts",
        "POST /api/v1/orders/{id}/parts",
        "DELETE /api/v1/orders/{id}/parts/{part_id}",
        "GET /api/v1/orders/{id}/payments",
        "POST /api/v1/orders/{id}/payments",
        "POST /api/v1/orders/{id}/payments/status",
        "DELETE /api/v1/orders/{id}/payments/{payment_id}",
        "POST /api/v1/orders/{id}/attachments",
        "GET /api/v1/diagnostics",
        "POST /api/v1/diagnostics/import",
        "GET /api/v1/diagnostics/{id}",
        "GET /api/v1/diagnostics/{id}/target",
        "POST /api/v1/diagnostics/{id}/decision",
        "GET /api/v1/diagnostics/{id}/original",
        "GET /api/v1/diagnostics/{id}/series",
        "GET /api/v1/diagnostics/{id}/compare",
        "GET /api/v1/attachments/{id}/thumb",
        "DELETE /api/v1/intake-drafts/{key}",
        "POST /api/v1/setup",
        "POST /api/v1/legacy-import/check",
        "POST /api/v1/legacy-import",
        "GET /api/v1/legacy-import/current",
        "GET /api/v1/legacy-imports",
        "GET /api/v1/legacy-imports/{id}",
        "GET /api/v1/legacy-import/stock",
        "POST /api/v1/legacy-import/stock",
        "GET /api/v1/orders/{id}/documents/{kind}",
        "GET /api/v1/documents/{kind}",
        "POST /api/v1/documents/{kind}/batch",
        "GET /api/v1/document-templates",
        "GET /api/v1/document-templates/{kind}",
        "PUT /api/v1/document-templates/{kind}",
        "POST /api/v1/document-templates/{kind}/preview",
        "POST /api/v1/document-templates/{kind}/block-code",
        "GET /api/v1/document-templates/{kind}/legacy",
        "GET /api/v1/document-templates/{kind}/file",
        "POST /api/v1/document-templates/{kind}/file",
        "GET /api/v1/document-fields",
        "GET /api/v1/document-terms",
        "GET /api/v1/settings/logo",
        "GET /api/v1/settings/logo/info",
        "PUT /api/v1/settings/logo",
        "DELETE /api/v1/settings/logo",
    ] {
        assert!(ops.iter().any(|o| o == expected), "нет операции {expected}");
    }
}

#[test]
fn editor_preview_keeps_the_ordinary_request_and_response_compatible() {
    let schemas = &OPENAPI["components"]["schemas"];
    let preview = &schemas["TemplatePreview"];
    assert_eq!(preview["required"], serde_json::json!(["template"]));
    assert_eq!(preview["properties"]["include_regions"]["default"], false);
    assert_eq!(
        schemas["DocumentPages"]["properties"]["editor_pages"]["type"],
        "array"
    );
    for name in ["TemplatePreview", "TermsDraft", "TermsValue"] {
        assert_eq!(schemas[name]["additionalProperties"], false, "{name}");
    }
}

#[test]
fn response_schemas_require_every_property() {
    // В обычных ответах пустое значение — null. Списки пропусков в разреженном
    // предпросмотре фиксируем отдельно, чтобы не увеличивать ответ на 50 000 строк.
    // У запросов (additionalProperties: false) обязательность задаётся по смыслу поля.
    let mut problems = Vec::new();
    for (name, schema) in OPENAPI["components"]["schemas"].as_object().unwrap() {
        let Some(properties) = schema["properties"].as_object() else {
            continue;
        };
        if schema["additionalProperties"] == serde_json::json!(false) {
            continue;
        }
        let required: std::collections::BTreeSet<&str> = schema["required"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let missing: Vec<&str> = properties
            .keys()
            .map(String::as_str)
            .filter(|k| !required.contains(k))
            .collect();
        let optional: &[&str] = match name.as_str() {
            "DocumentPages" => &["editor_pages"],
            "StockLoadExisting" => &[
                "brand",
                "category_path",
                "color",
                "device_type",
                "model",
                "name",
                "part_type",
                "price",
            ],
            "StockLoadReview" => &[
                "allowed",
                "choice",
                "conflict_with",
                "differences",
                "duplicate_of",
                "errors",
                "item_name",
                "item_price",
                "matches",
                "offer",
                "price",
                "similar",
                "target",
                "token",
            ],
            _ => &[],
        };
        if missing != optional {
            problems.push(format!("{name}: {missing:?}, ожидалось {optional:?}"));
        }
    }
    assert!(
        problems.is_empty(),
        "поля ответов не помечены обязательными:\n{}",
        problems.join("\n")
    );
}

#[test]
fn files_are_bytes_and_local_dates_have_no_utc_offset() {
    let paths = OPENAPI["paths"].as_object().unwrap();
    let mut files = 0;
    for (path, item) in paths {
        for op in item.as_object().unwrap().values() {
            for body in [&op["requestBody"], &op["responses"]["200"]] {
                if let Some(content) = body["content"].as_object() {
                    for (mime, media) in content {
                        if mime == "application/json" {
                            continue;
                        }
                        assert_eq!(media["schema"]["type"], "string", "{path} {mime}");
                        assert_eq!(media["schema"]["format"], "binary", "{path} {mime}");
                        files += 1;
                    }
                }
            }
        }
    }
    assert!(files >= 10);
    let at = &OPENAPI["components"]["schemas"]["Order"]["properties"]["received_at"];
    assert_eq!(at["format"], "local-date-time");
    assert!(at["pattern"].as_str().unwrap().ends_with('$'));
    assert!(!OPENAPI.to_string().contains(r#""format":"date-time""#));
}

#[test]
fn stock_load_has_strict_inputs_and_only_binary_read() {
    let read = &OPENAPI["paths"]["/api/v1/stock/load/read"]["post"];
    let content = read["requestBody"]["content"].as_object().unwrap();
    assert_eq!(content.len(), 1, "{content:?}");
    assert_eq!(
        content["application/octet-stream"]["schema"]["format"],
        "binary"
    );
    let names: Vec<_> = read["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["format", "sheet", "sheets_only", "encoding", "delimiter"]
    );
    let types = &OPENAPI["components"]["schemas"];
    for name in [
        "StockOfferQuery",
        "StockOfferPatch",
        "StockOfferLink",
        "StockItemRef",
        "StockOfferRef",
        "StockEntryCommand",
        "StockLoadInput",
        "StockLoadCell",
        "StockLoadOptions",
        "StockLoadRow",
        "StockLoadChoice",
        "StockLoadBatch",
        "StockLoadBatchRow",
        "StockSourceOptions",
    ] {
        assert_eq!(types[name]["additionalProperties"], false, "{name}");
    }
    for name in [
        "StockLoadOfferChoice",
        "StockLoadItemChoice",
        "StockLoadCategoryChoice",
    ] {
        for action in types[name]["oneOf"].as_array().unwrap() {
            if action.get("properties").is_some() {
                assert_eq!(action["additionalProperties"], false, "{name}");
            }
        }
    }
    assert_eq!(
        types["StockLoadBatch"]["properties"]["rows"]["maxItems"],
        500
    );
    assert_eq!(
        types["StockLoadInput"]["properties"]["rows"]["maxItems"],
        50_000
    );
}

#[test]
fn diagnostic_upload_and_download_are_binary_and_decisions_are_strict() {
    let paths = &OPENAPI["paths"];
    let import = &paths["/api/v1/diagnostics/import"]["post"]["requestBody"]["content"];
    let original =
        &paths["/api/v1/diagnostics/{id}/original"]["get"]["responses"]["200"]["content"];
    for media in [import, original] {
        assert_eq!(
            media["application/octet-stream"]["schema"]["format"],
            "binary"
        );
        assert_eq!(media.as_object().unwrap().len(), 1);
    }
    for name in ["DiagnosticDecision", "DiagnosticOrder"] {
        for choice in OPENAPI["components"]["schemas"][name]["oneOf"]
            .as_array()
            .unwrap()
        {
            assert_eq!(choice["additionalProperties"], false, "{name}");
        }
    }
    for (path, methods) in paths
        .as_object()
        .unwrap()
        .iter()
        .filter(|(p, _)| p.starts_with("/api/v1/diagnostics"))
    {
        for operation in methods.as_object().unwrap().values() {
            assert!(operation["security"][0]["bearer"].is_array(), "{path}");
        }
    }
}

#[test]
fn warranty_refund_has_preview_and_cash_operation() {
    assert!(OPENAPI["paths"]["/api/v1/cash/warranty-refund/{id}"]["get"].is_object());
    assert!(
        OPENAPI["components"]["schemas"]["CashOperation"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["properties"]["kind"]["enum"][0] == "warranty_refund")
    );
}

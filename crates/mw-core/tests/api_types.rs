//! Типы API: serde, TypeScript и OpenAPI согласованы между собой (без БД).
// Помощники ниже — не `#[test]`-функции, поэтому разрешение из clippy.toml на них не действует.
#![allow(clippy::unwrap_used)]

use std::fmt::Debug;

use mw_core::{
    AppSettings, AuditEntry, Client, ClientPatch, ClientRef, DictionaryItem, DictionaryMerge,
    DictionaryRename, IssueRequest, IssuedFilter, MasterUser, NewClient, NewOrder, NewOrderPayment,
    NewRole, NewStatus, NewStockRack, NewUser, Order, OrderListItem, OrderPatch, OrderSortField,
    ReportFilter, ReportGroupBy, RewriteResult, Role, RolePatch, ServicePoint, ServicePointPatch,
    SettingsPatch, Status, StatusPatch, StockCellRef, StockMove, StockPut, StockRackPatch, User,
    UserPatch,
};
use mw_domain::dictionary::DictionaryKind;
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use serde::de::DeserializeOwned;
use serde_json::json;
use ts_rs::TS;

fn cfg() -> ts_rs::Config {
    ts_rs::Config::new().with_large_int("number")
}

/// Текст типа поля `{field}?: …` в TS-объявлении: до ближайшей запятой.
fn ts_field_type(decl: &str, field: &str) -> String {
    let marker = format!("{field}?: ");
    let mut from = 0;
    while let Some(found) = decl[from..].find(&marker) {
        let at = from + found;
        let boundary = decl[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c == ' ' || c == '\n');
        if boundary {
            let rest = &decl[at + marker.len()..];
            let end = rest.find(',').unwrap_or(rest.len());
            return rest[..end].trim_end_matches(['}', ' ', '\n']).to_owned();
        }
        from = at + marker.len();
    }
    panic!("поле {field} не найдено в {decl}");
}

const NULLABLE: &[(&str, &str)] = &[
    ("SettingsPatch", "default_service_point_id"),
    ("SettingsPatch", "default_master_user_id"),
    ("OrderPatch", "service_point_id"),
    ("OrderPatch", "pickup_point_id"),
    ("OrderPatch", "storage_cell"),
    ("OrderPatch", "master_user_id"),
    ("OrderPatch", "issued_at"),
    ("OrderPatch", "client_part"),
    ("OrderPatch", "client_part_info"),
    ("OrderPatch", "partner_order_number"),
    ("OrderPatch", "serial_kind"),
    ("OrderPatch", "checklist"),
    ("OrderPatch", "outgoing_checklist"),
    ("OrderPatch", "estimate_from"),
    ("OrderPatch", "estimate_to"),
    ("OrderPatch", "final_price"),
    ("StockRackPatch", "service_point_id"),
];

/// serde, TypeScript и OpenAPI согласны по каждому полю правки: необязательно, можно ли `null`.
fn check_patch<T>()
where
    T: DeserializeOwned + TS + utoipa::ToSchema + Default + PartialEq + Debug,
{
    let name = <T as utoipa::ToSchema>::name();
    let schema = serde_json::to_value(<T as utoipa::PartialSchema>::schema()).unwrap();
    let decl = T::decl(&cfg());
    let props = schema["properties"].as_object().unwrap();
    assert!(!props.is_empty(), "{name}");
    assert_eq!(schema["additionalProperties"], json!(false), "{name}");
    assert!(
        schema.get("required").is_none(),
        "{name}: у правки нет обязательных полей"
    );
    for (field, prop) in props {
        let nullable = NULLABLE.contains(&(name.as_ref(), field.as_str()));
        let ts_type = ts_field_type(&decl, field);
        assert_eq!(
            ts_type.contains("| null"),
            nullable,
            "{name}.{field}: TS «{ts_type}»"
        );
        assert_eq!(
            prop.to_string().contains("\"null\""),
            nullable,
            "{name}.{field}: OpenAPI {prop}"
        );
        assert_eq!(
            serde_json::from_value::<T>(json!({ field.as_str(): null })).is_ok(),
            nullable,
            "{name}.{field}: serde"
        );
    }
    assert_eq!(
        serde_json::from_value::<T>(json!({})).unwrap(),
        T::default()
    );
    assert!(
        serde_json::from_value::<T>(json!({ "no_such_field": 1 })).is_err(),
        "{name}"
    );
}

#[test]
fn patches_agree_on_absent_null_and_unknown_fields() {
    check_patch::<SettingsPatch>();
    check_patch::<IssueRequest>();
    check_patch::<StatusPatch>();
    check_patch::<ServicePointPatch>();
    check_patch::<ClientPatch>();
    check_patch::<OrderPatch>();
    check_patch::<UserPatch>();
    check_patch::<RolePatch>();
    check_patch::<StockRackPatch>();
}

#[test]
fn report_filter_json_semantics() {
    let f: ReportFilter = serde_json::from_value(json!({ "brand": "Apple" })).unwrap();
    assert_eq!(f.brand.as_deref(), Some("Apple"));
    assert_eq!(
        f.group_by,
        ReportGroupBy::Master,
        "по умолчанию — по мастерам"
    );
    let f: ReportFilter =
        serde_json::from_value(json!({ "from": "2026-11-01", "group_by": "service_point" }))
            .unwrap();
    assert_eq!(f.from, chrono::NaiveDate::from_ymd_opt(2026, 11, 1));
    assert_eq!(f.group_by, ReportGroupBy::ServicePoint);
    assert!(serde_json::from_value::<ReportFilter>(json!({ "brandd": "x" })).is_err());
}

#[test]
fn order_patch_json_semantics() {
    let waiting = json!({"pending":true, "name":""});
    assert!(serde_json::from_value::<OrderPatch>(json!({"client_part_info":waiting})).is_ok());
    for invalid in [
        json!({"name":"Дисплей"}),
        json!({"pending":false}),
        json!({"pending":false,"name":"","price":1}),
    ] {
        assert!(serde_json::from_value::<OrderPatch>(json!({"client_part_info":invalid})).is_err());
    }
    let event = json!({"audit_id": 12, "at":"2026-11-10T19:50:00"});
    let parsed: OrderPatch = serde_json::from_value(json!({"status_date":event})).unwrap();
    assert_eq!(parsed.status_date.unwrap().audit_id, 12);
    for invalid in [
        json!(null),
        json!({"at":null,"audit_id":12}),
        json!({"audit_id": 12,"at": "2026-11-10T19:50:00","order":4}),
    ] {
        assert!(serde_json::from_value::<OrderPatch>(json!({"status_date":invalid})).is_err());
    }
    let p: OrderPatch = serde_json::from_value(
        json!({ "brand": "Apple", "estimate_from": null, "warranty": "30 дней" }),
    )
    .unwrap();
    assert_eq!(
        p,
        OrderPatch {
            brand: Some("Apple".into()),
            estimate_from: Some(None),
            warranty: Some("30 дней".into()),
            ..Default::default()
        }
    );
}

#[test]
fn codes_money_and_refs_on_the_wire() {
    assert_eq!(
        serde_json::to_value(Permission::OrderDatesEdit).unwrap(),
        json!("order_dates_edit")
    );
    assert_eq!(
        serde_json::to_value(DictionaryKind::ClientSource).unwrap(),
        json!("client_source")
    );
    assert_eq!(
        serde_json::to_value(StatusKind::Issued).unwrap(),
        json!("issued")
    );
    assert_eq!(
        serde_json::to_value(IssuedFilter::InService).unwrap(),
        json!("in_service")
    );
    assert_eq!(
        serde_json::to_value(OrderSortField::ClientName).unwrap(),
        json!("client_name")
    );
    assert_eq!(
        serde_json::to_value(Money::from_kopecks(650_050)).unwrap(),
        json!(650050)
    );
    assert_eq!(
        serde_json::from_value::<ClientRef>(json!({ "existing": 5 })).unwrap(),
        ClientRef::Existing(5)
    );
    assert!(
        serde_json::from_value::<NewClient>(json!({ "full_name": "А", "phones": [], "address": "",
            "note": "", "source": "", "blacklisted": false, "vip": true }))
        .is_err()
    );
    assert!(serde_json::from_value::<Permission>(json!("bogus")).is_err());
}

#[test]
fn response_types_are_complete_and_hide_secrets() {
    let c = cfg();
    for decl in [
        Order::decl(&c),
        OrderListItem::decl(&c),
        mw_core::DeviceSummary::decl(&c),
        mw_core::CashOpening::decl(&c),
        Client::decl(&c),
        User::decl(&c),
        Role::decl(&c),
        Status::decl(&c),
        AuditEntry::decl(&c),
        AppSettings::decl(&c),
        ServicePoint::decl(&c),
        DictionaryItem::decl(&c),
        RewriteResult::decl(&c),
        MasterUser::decl(&c),
    ] {
        assert!(!decl.contains("?:") && !decl.contains("bigint"), "{decl}");
    }
    // Признак «пароль задан» — не секрет; ни хэша, ни схемы пароля в ответе нет.
    let user = User::decl(&c);
    assert!(
        !user
            .replace("has_password: boolean", "")
            .contains("password"),
        "{user}"
    );
    assert!(!MasterUser::decl(&c).contains("login"));
    assert!(Order::decl(&c).contains("estimate_from: Money | null"));
}

#[test]
fn field_error_messages_are_russian() {
    for code in [
        "required",
        "invalid",
        "too_short",
        "duplicate",
        "out_of_range",
        "estimate_range",
        "deleted",
        "last_admin",
        "last_issued_status",
        "too_many",
        "too_long",
        "too_large",
        "no_room",
        "text_budget",
        "too_many_pages",
        "too_many_pixels",
        "requires_a4",
        "requires_a4_landscape",
        "not_allowed",
        "nested_columns",
        "fill_in_columns",
        "unsupported",
        "mismatch",
        "not_editable",
        "period_reversed",
        "folder_relative",
        "folder_missing",
        "folder_inside_data",
        "folder_read_only",
        "backup_missing",
        "backup_damaged",
        "backup_too_new",
        "backup_pending",
        "rack_code",
        "rack_too_big",
        "places_exceed",
        "no_such_place",
        "payment_day",
    ] {
        assert!(
            FieldError::new("x", code)
                .message_ru()
                .starts_with(char::is_uppercase),
            "{code}"
        );
    }
    assert_eq!(
        FieldError::new("x", "last_admin").message_ru(),
        "Нельзя оставить программу без администратора"
    );
    assert_eq!(
        FieldError::new("day", "payment_day").message_ru(),
        "День оплаты — не раньше приёма заказа и не позже сегодня"
    );
    assert_eq!(
        FieldError::new("x", "что-то новое").message_ru(),
        "Недопустимое значение"
    );
}

/// Обязательные поля тела запроса одинаковы во всех трёх представлениях.
fn check_new<T>(complete: serde_json::Value)
where
    T: DeserializeOwned + TS + utoipa::ToSchema,
{
    let name = <T as utoipa::ToSchema>::name();
    let schema = serde_json::to_value(<T as utoipa::PartialSchema>::schema()).unwrap();
    let props: std::collections::BTreeSet<String> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let required: std::collections::BTreeSet<String> = schema["required"]
        .as_array()
        .unwrap_or_else(|| panic!("{name}: нет списка required"))
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let mut expected = props.clone();
    let decl = T::decl(&cfg());
    if name == "NewOrder" {
        // Прежние клиенты API не передают тип номера, номер партнёра, чек-лист и отметку о запчасти.
        assert!(expected.remove("serial_kind"));
        assert_eq!(ts_field_type(&decl, "serial_kind"), "SerialKind | null");
        assert!(
            schema["properties"]["serial_kind"]
                .to_string()
                .contains("\"null\"")
        );
        assert!(expected.remove("partner_order_number"));
        assert_eq!(
            ts_field_type(&decl, "partner_order_number"),
            "string | null"
        );
        assert!(
            schema["properties"]["partner_order_number"]
                .to_string()
                .contains("\"null\"")
        );
        assert!(expected.remove("checklist"));
        assert_eq!(ts_field_type(&decl, "checklist"), "Checklist | null");
        assert!(
            schema["properties"]["checklist"]
                .to_string()
                .contains("\"null\"")
        );
        assert!(expected.remove("client_part"));
        assert_eq!(ts_field_type(&decl, "client_part"), "string | null");
        assert!(
            schema["properties"]["client_part"]
                .to_string()
                .contains("\"null\"")
        );
    }
    if name == "NewOrderPayment" {
        assert!(expected.remove("expected_decision"));
        assert_eq!(ts_field_type(&decl, "expected_decision"), "number | null");
        assert!(
            schema["properties"]["expected_decision"]
                .to_string()
                .contains("\"null\"")
        );
    }
    // Старые клиенты не передают эти поля. Явный null запрещён.
    let optional: &[(&str, &str)] = match name.as_ref() {
        "NewOrderPayment" => &[
            ("payment_point_id", "number"),
            ("expected_version", "number"),
            ("payment_method", "PaymentMethod"),
            ("payment_time", "string"),
            ("expected_paid", "Money"),
        ],
        "IssueSettlement" => &[("reason", "string")],
        "SettlementRequest" => &[("amount", "Money")],
        "DeviceSelection" => &[("related_version", "number")],
        "NewWarrantyCase" => &[("at", "string")],
        "NewOrder" => &[
            ("payment_point_id", "number"),
            ("device", "DeviceSelection"),
            ("received_at", "string"),
            ("payment_method", "PaymentMethod"),
            ("payment_time", "string"),
        ],
        "DictionaryRename" => &[("stock_preview", "string")],
        "StockPut" | "NewOrderPart" => &[("service_point_id", "number")],
        _ => &[],
    };
    for &(field, ty) in optional {
        assert!(expected.remove(field));
        assert_eq!(ts_field_type(&decl, field), ty);
        assert!(!schema["properties"][field].to_string().contains("\"null\""));
        let mut invalid = complete.clone();
        invalid[field] = json!(null);
        assert!(
            serde_json::from_value::<T>(invalid).is_err(),
            "{name}.{field}"
        );
    }
    assert_eq!(required, expected, "{name}: required в OpenAPI");
    assert_eq!(
        decl.matches("?:").count(),
        props.len() - expected.len(),
        "{name}: TS"
    );
    let body = complete.as_object().unwrap();
    let keys: std::collections::BTreeSet<String> = body.keys().cloned().collect();
    assert_eq!(keys, props, "{name}: полное тело должно содержать все поля");
    serde_json::from_value::<T>(complete.clone())
        .unwrap_or_else(|e| panic!("{name}: полное тело не разобрано: {e}"));
    for field in body.keys() {
        let mut partial = body.clone();
        partial.remove(field);
        assert_eq!(
            serde_json::from_value::<T>(serde_json::Value::Object(partial)).is_err(),
            expected.contains(field),
            "{name}.{field}: serde"
        );
    }
}

#[test]
fn payments_without_optional_details_round_trip() {
    let old = json!({
        "day": "2026-11-11", "amount": 150000, "received_by": "", "request_key": "k-1"
    });
    let payment: NewOrderPayment = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(payment).unwrap(), old);
    let order = serde_json::to_value(NewOrder::default()).unwrap();
    assert!(order.get("payment_time").is_none());
    assert!(order.get("payment_method").is_none());
    assert!(order.get("serial_kind").is_none());
    assert!(serde_json::from_value::<NewOrder>(order).is_ok());
}

#[test]
fn request_bodies_agree_on_required_fields() {
    check_new::<mw_core::StatusVisibilityPatch>(json!({"audit_id":17,"hidden":true}));
    check_new::<mw_core::IssueSettlement>(json!({"kind":"waived","reason":"Гарантия"}));
    check_new::<mw_core::BuyoutRequest>(
        json!({"amount":100,"reason":"Выкуп","diagnostic_price":0,"master_user_id":null}),
    );
    check_new::<mw_core::SettlementRequest>(
        json!({"kind":"verify_history","amount":100,"reason":"Квитанция","expected_paid":0,"expected_decision":null}),
    );
    check_new::<NewOrderPayment>(
        json!({ "day": "2026-11-11", "amount": 150000, "received_by": "", "request_key": "k-1",
                "payment_point_id": 7, "payment_method": "card", "payment_time": "12:45:00",
                "expected_version":1,"expected_paid":0,"expected_decision":null }),
    );
    check_new::<NewStatus>(json!({ "name": "А", "kind": "open", "color": "blue" }));
    check_new::<NewClient>(
        json!({ "full_name": "А", "phones": [], "address": "", "note": "",
        "source": "", "blacklisted": false }),
    );
    check_new::<NewUser>(
        json!({ "login": "a", "display_name": "А", "role_id": 1, "password": "pw12",
            "can_sign_in": true, "is_master": false }),
    );
    check_new::<NewRole>(json!({ "name": "А", "permissions": ["orders_create"] }));
    check_new::<DictionaryRename>(
        json!({ "value": "А", "in_orders": true, "stock_preview": "test" }),
    );
    check_new::<mw_core::WithoutRepair>(
        json!({ "outcome": "declined", "reason": "Срок", "diagnostic_price": 0, "master_user_id": null }),
    );
    check_new::<DictionaryMerge>(json!({ "target_id": 1, "source_ids": [2], "in_orders": false }));
    check_new::<NewStockRack>(
        json!({ "code": "B", "label": "", "shelves": 3, "cells_per_shelf": 5, "service_point_id": null }),
    );
    check_new::<StockCellRef>(json!({ "rack_id": 1, "shelf": 1, "cell": 1 }));
    check_new::<StockPut>(json!({
        "version": 1, "place": { "rack_id": 1, "shelf": 1, "cell": 1 }, "quantity": 1, "service_point_id": 0
    }));
    check_new::<mw_core::NewOrderPart>(json!({
        "stock_item_id": 1, "quantity": 1, "service_point_id": 1, "request_key": "p-1"
    }));
    check_new::<mw_core::StockBalanceUpdate>(json!({
        "version": 1, "service_point_id": 1, "quantity": 2, "restock_threshold": null
    }));
    check_new::<mw_core::StockTransfer>(json!({
        "version": 1, "from": 0, "to": 2, "quantity": 1
    }));
    check_new::<mw_core::StockPointAssignment>(json!({
        "items": [{ "id": 1, "version": 1 }], "service_point_id": 1
    }));
    check_new::<StockMove>(json!({
        "version": 1, "from": { "rack_id": 1, "shelf": 1, "cell": 1 },
        "to": { "rack_id": 1, "shelf": 1, "cell": 2 }, "quantity": 1 }));
    let device = json!({"device_id":"test","device_version":1,"confirm_open":false,"related_order_id":1,"related_version":2,"warranty":false});
    check_new::<mw_core::DeviceSelection>(device.clone());
    check_new::<mw_core::DeviceChange>(
        json!({"device_id":"test","device_version":1,"action":{"kind":"detach"}}),
    );
    check_new::<mw_core::WarrantyDecision>(json!({"state":"rejected","conclusion":"Залитие"}));
    check_new::<mw_core::NewWarrantyCase>(
        json!({"request_key":"request","device_id":"test","device_version":1,
        "confirm_open":false,"complaint":"Нет изображения","at":"2026-11-10T19:50:00"}),
    );
    check_new::<NewOrder>(json!({
        "device":device,
        "received_at":"2026-11-10T19:50:00",
        "client": { "existing": 1 }, "service_point_id": null, "status_id": null,
        "partner_order_number":null,
        "device_type": "", "brand": "", "model": "", "serial": "", "serial_kind":null, "color": "",
        "device_password": "", "device_pattern": "", "completeness": "", "device_condition": "", "client_part": null,
        "malfunction": "", "internal_comment": "", "master_user_id": null, "estimate_from": null,
        "estimate_to": null,
        "prepayment": 1000, "payment_point_id": 0, "payment_method": "cash", "payment_time": "11:15:00",
        "warranty": "30 дней", "need_call": false, "need_parts": false,
        "attachment_draft": null, "request_key": null, "checklist": null
    }));
}

#[test]
fn omitted_stock_point_round_trips_and_zero_explicitly_means_unassigned() {
    fn check<T: serde::Serialize + DeserializeOwned>(mut body: serde_json::Value) {
        let old: T = serde_json::from_value(body.clone()).unwrap();
        assert!(
            serde_json::to_value(old)
                .unwrap()
                .get("service_point_id")
                .is_none()
        );
        body["service_point_id"] = json!(0);
        let unassigned: T = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(unassigned).unwrap()["service_point_id"],
            0
        );
        body["service_point_id"] = json!(null);
        assert!(serde_json::from_value::<T>(body).is_err());
    }
    check::<mw_core::NewStockItem>(json!({ "name": "Матрица" }));
    let schema =
        serde_json::to_value(<mw_core::NewStockItem as utoipa::PartialSchema>::schema()).unwrap();
    assert_eq!(schema["properties"]["service_point_id"]["default"], 0);
    check::<StockPut>(json!({
        "version": 1, "place": { "rack_id": 1, "shelf": 1, "cell": 1 }, "quantity": 1
    }));
    check::<mw_core::NewOrderPart>(json!({
        "stock_item_id": 1, "quantity": 1, "request_key": "p-1"
    }));
}

/// Коды перечисления одинаковы в serde, TypeScript и OpenAPI, в порядке объявления.
fn check_code_enum<T>(all: &[T], codes: &[&str])
where
    T: serde::Serialize + TS + utoipa::ToSchema + Copy,
{
    let name = <T as utoipa::ToSchema>::name();
    let schema = serde_json::to_value(<T as utoipa::PartialSchema>::schema()).unwrap();
    println!("{name}: {schema}");
    assert_eq!(schema["enum"], json!(codes), "{name}: OpenAPI");
    assert_eq!(schema["type"], json!("string"), "{name}: OpenAPI type");
    let wire: Vec<_> = all
        .iter()
        .map(|v| serde_json::to_value(v).unwrap())
        .collect();
    assert_eq!(
        wire,
        json!(codes).as_array().unwrap().clone(),
        "{name}: serde"
    );
    let union = codes
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(" | ");
    assert_eq!(
        T::decl(&cfg()),
        format!("type {name} = {union};"),
        "{name}: TS"
    );
}

#[test]
fn code_enums_use_wire_codes_everywhere() {
    use mw_core::SerialKind;
    check_code_enum(&[SerialKind::Imei, SerialKind::Sn], &["imei", "sn"]);
    use mw_domain::cash::CashKind as C;
    check_code_enum(
        &[
            C::Payment,
            C::PaymentCancel,
            C::Income,
            C::Expense,
            C::Transfer,
            C::Reverse,
            C::Opening,
            C::LegacyAdjustment,
            C::Refund,
            C::ShiftOpen,
            C::ShiftClose,
        ],
        &[
            "payment",
            "payment_cancel",
            "income",
            "expense",
            "transfer",
            "reverse",
            "opening",
            "legacy_adjustment",
            "refund",
            "shift_open",
            "shift_close",
        ],
    );
    use mw_domain::warranty::WarrantyState as W;
    check_code_enum(
        &[W::Pending, W::Covered, W::Extras, W::Rejected, W::NoFault],
        &["pending", "covered", "extras", "rejected", "no_fault"],
    );
    use mw_core::NoRepairOutcome as Outcome;
    check_code_enum(
        &[Outcome::Declined, Outcome::Diagnostics, Outcome::Impossible],
        &["declined", "diagnostics", "impossible"],
    );
    use mw_domain::dictionary::DictionaryKind as K;
    let permissions: Vec<&str> = Permission::ALL.iter().map(|p| p.as_str()).collect();
    check_code_enum(&Permission::ALL, &permissions);
    check_code_enum(
        &[
            StatusKind::Open,
            StatusKind::Diagnostics,
            StatusKind::Ready,
            StatusKind::Issued,
        ],
        &["open", "diagnostics", "ready", "issued"],
    );
    check_code_enum(
        &[
            K::DeviceType,
            K::Brand,
            K::Color,
            K::PartType,
            K::ClientPart,
            K::Completeness,
            K::Condition,
            K::Malfunction,
            K::WorkDone,
            K::Master,
            K::ClientSource,
            K::Warranty,
            K::CashIncome,
            K::CashExpense,
        ],
        &[
            "device_type",
            "brand",
            "color",
            "part_type",
            "client_part",
            "completeness",
            "condition",
            "malfunction",
            "work_done",
            "master",
            "client_source",
            "warranty",
            "cash_income",
            "cash_expense",
        ],
    );
}

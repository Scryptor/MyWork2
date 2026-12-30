//! Проверка пакета, стирание старых данных и запись в одной транзакции.

use std::collections::{HashMap, HashSet};

use mw_db::entity::{
    assignment, assignment_notice, attachment, audit_log, client, client_phone, diagnostic,
    dictionary_item, legacy_import, legacy_row, order, order_comment, order_event_time,
    order_handoff, order_hidden_status, order_part, order_payment, order_rate_source,
    order_tracking, payment_request, returned_part_request, role, service_point, session, setting,
    status, stock_balance, stock_category, stock_compatibility, stock_entry_request, stock_item,
    stock_offer, stock_place, stock_rack, user,
};
use mw_db::ids::{IdTable, set_next_id};
use mw_domain::act_terms::initial_terms;
use mw_domain::dictionary::{DEFAULT_DICTIONARY, DictionaryKind};
use mw_domain::payment::PaymentStage;
use mw_domain::permission::Permission;
use mw_domain::phone::normalize_phone;
use mw_domain::search::normalize_search;
use mw_domain::status::StatusKind;
use mw_domain::stock::{MAX_STOCK_PRICE, MAX_STOCK_QUANTITY};
use mw_domain::validation::FieldError;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait, NotSet,
    PaginatorTrait, QueryFilter, Set,
};
use serde_json::{Value, json};

use super::{
    DatabaseKind, ImportBundle, ImportMode, ImportSummary, ImportTarget, ImportedClient,
    ImportedStock, LegacyTarget,
};
use crate::auth::PasswordScheme;
use crate::clients::validate_client;
use crate::orders::warranty_columns;
use crate::search_index::{
    SEARCH_INDEX_VERSION, client_directory_text, client_search_text, order_search_text,
    set_order_keys, set_stock_keys,
};
use crate::settings::{self, AppSettings, SettingsPatch, put};
use crate::{Actor, Core, CoreError};

/// Больше параметров на один запрос не отправляем (предел PostgreSQL — 65 535).
const MAX_BIND_PARAMS: usize = 30_000;

pub(super) fn bad(message: impl AsRef<str>) -> CoreError {
    CoreError::Internal(format!("импорт: {}", message.as_ref()))
}

/// Пустой ли список названий-дублей по `normalize_search`.
fn check_unique_names<'a>(
    what: &str,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<(), CoreError> {
    let mut seen = HashSet::new();
    for name in names {
        if normalize_search(name).is_empty() {
            return Err(bad(format!("пустое название: {what}")));
        }
        if !seen.insert(normalize_search(name)) {
            return Err(bad(format!("{what} с одинаковым названием")));
        }
    }
    Ok(())
}

/// Очищенные номера клиента пакета; нарушение правил — ошибка импорта.
fn clean_client_phones(c: &ImportedClient) -> Result<Vec<crate::ClientPhone>, CoreError> {
    if c.phones.iter().any(|p| p.country.is_some()) {
        return Err(bad(format!(
            "у клиента №{} в старой базе не задаётся код страны",
            c.id
        )));
    }
    if c.phones
        .iter()
        .any(|p| normalize_phone(&p.phone).is_empty())
    {
        return Err(bad(format!("у клиента №{} номер без цифр", c.id)));
    }
    validate_client(&c.full_name, &c.phones).map_err(|errors| {
        let list: Vec<String> = errors
            .iter()
            .map(|e| format!("{}: {}", e.field, e.code))
            .collect();
        bad(format!("клиент №{}: {}", c.id, list.join(", ")))
    })
}

/// Проверка пакета до любых записей; все нарушения — `Internal`.
fn validate_bundle(b: &ImportBundle) -> Result<(), CoreError> {
    check_unique_names("статусы", b.statuses.iter().map(|s| s.name.as_str()))?;
    if !b.statuses.iter().any(|s| s.kind == StatusKind::Issued) {
        return Err(bad("нет статуса вида «Выдан»"));
    }
    check_unique_names("точки", b.service_points.iter().map(String::as_str))?;
    check_unique_names("роли", b.roles.iter().map(|r| r.name.as_str()))?;

    let mut kinds = HashSet::new();
    for (kind, values) in &b.dictionary {
        if !kinds.insert(*kind) {
            return Err(bad(format!(
                "справочник {} встречается дважды",
                kind.as_str()
            )));
        }
        let mut seen = HashSet::new();
        if !values.iter().all(|v| seen.insert(v.as_str())) {
            return Err(bad(format!("повторы в справочнике {}", kind.as_str())));
        }
    }
    if DEFAULT_DICTIONARY.iter().any(|(k, _)| !kinds.contains(k)) {
        return Err(bad("в пакете не все справочники"));
    }
    if b.dictionary
        .iter()
        .any(|(k, values)| *k == DictionaryKind::Master && !values.is_empty())
    {
        return Err(bad("мастера в пакете — списком мастеров, не справочником"));
    }

    let role_names: HashSet<&str> = b.roles.iter().map(|r| r.name.as_str()).collect();
    let mut logins = HashSet::new();
    for u in &b.users {
        if normalize_search(&u.login).is_empty() || !logins.insert(normalize_search(&u.login)) {
            return Err(bad("логины пустые или совпадают без учёта регистра"));
        }
        if !role_names.contains(u.role.as_str()) {
            return Err(bad(format!("у пользователя нет роли «{}»", u.role)));
        }
    }
    if !b.users.is_empty()
        && !b.users.iter().any(|u| {
            b.roles
                .iter()
                .any(|r| r.name == u.role && r.permissions.contains(Permission::UsersManage))
        })
    {
        return Err(bad(
            "ни у одного пользователя нет права «Пользователи и права»",
        ));
    }

    let mut client_ids = HashSet::new();
    for c in &b.clients {
        if c.id <= 0 || !client_ids.insert(c.id) {
            return Err(bad(format!(
                "номер клиента {} неверен или повторяется",
                c.id
            )));
        }
        clean_client_phones(c)?;
    }
    let status_names: HashSet<&str> = b.statuses.iter().map(|s| s.name.as_str()).collect();
    let point_names: HashSet<&str> = b.service_points.iter().map(String::as_str).collect();
    let mut order_ids = HashSet::new();
    for o in &b.orders {
        if o.id <= 0 || !order_ids.insert(o.id) {
            return Err(bad(format!(
                "номер заказа {} неверен или повторяется",
                o.id
            )));
        }
        if !client_ids.contains(&o.client_id) {
            return Err(bad(format!(
                "заказ №{}: нет клиента №{}",
                o.id, o.client_id
            )));
        }
        if !status_names.contains(o.status.as_str()) {
            return Err(bad(format!("заказ №{}: нет такого статуса", o.id)));
        }
        if o.service_point
            .as_deref()
            .is_some_and(|p| !point_names.contains(p))
        {
            return Err(bad(format!("заказ №{}: нет такой точки", o.id)));
        }
    }

    let item_ids = validate_stock(&b.stock, &order_ids)?;

    for row in &b.legacy_rows {
        let ok = match &row.target {
            None => true,
            Some(LegacyTarget::Order(id)) => order_ids.contains(id),
            Some(LegacyTarget::Client(id)) => client_ids.contains(id),
            Some(LegacyTarget::Role(name)) => role_names.contains(name.as_str()),
            Some(LegacyTarget::User(login)) => b.users.iter().any(|u| &u.login == login),
            Some(LegacyTarget::StockItem(id)) => item_ids.contains(id),
        };
        if !ok {
            return Err(bad(format!(
                "след {}/{} указывает на несуществующую запись",
                row.source, row.source_key
            )));
        }
    }

    let values = &b.settings.values;
    if values.timezone.is_some()
        || values.default_service_point_id.is_some()
        || values.default_master_user_id.is_some()
    {
        return Err(bad(
            "часовой пояс, точка и мастер по умолчанию в пакете не задаются номером",
        ));
    }
    for (field, present) in [
        ("phone_country", values.phone_country.is_some()),
        ("ready_stale_days", values.ready_stale_days.is_some()),
        (
            "show_partner_order_number",
            values.show_partner_order_number.is_some(),
        ),
        ("firm_links", values.firm_links.is_some()),
        ("status_url", values.status_url.is_some()),
        (
            "client_part_warranty",
            values.client_part_warranty.is_some(),
        ),
        ("issue_required", values.issue_required.is_some()),
    ] {
        if present {
            return Err(bad(format!(
                "пакет импорта не поддерживает настройку {field}"
            )));
        }
    }
    if b.settings
        .default_service_point
        .as_deref()
        .is_some_and(|p| !point_names.contains(p))
    {
        return Err(bad("точки по умолчанию нет среди точек"));
    }
    settings::validate(values, true, true).map_err(|e| bad(format!("настройки: {e}")))?;

    if b.next_order_id <= order_ids.iter().copied().max().unwrap_or(0) {
        return Err(bad("следующий номер заказа не больше наибольшего"));
    }
    if b.next_client_id <= client_ids.iter().copied().max().unwrap_or(0) {
        return Err(bad("следующий номер клиента не больше наибольшего"));
    }
    Ok(())
}

/// Склад пакета: номера позиций больше нуля и не повторяются, количества и цены — в пределах
/// позиции склада, запчасти — к заказам и позициям пакета, следующий номер позиции (не меньше 1)
/// больше наибольшего. Возвращает номера позиций.
pub(super) fn validate_stock(
    stock: &ImportedStock,
    order_ids: &HashSet<i64>,
) -> Result<HashSet<i64>, CoreError> {
    let quantity_ok = |q: i64| (0..=MAX_STOCK_QUANTITY).contains(&q);
    let price_ok =
        |p: mw_domain::money::Money| (0..=MAX_STOCK_PRICE.kopecks()).contains(&p.kopecks());
    let mut item_ids = HashSet::new();
    for i in &stock.items {
        if i.id <= 0 || !item_ids.insert(i.id) {
            return Err(bad(format!(
                "номер позиции склада {} неверен или повторяется",
                i.id
            )));
        }
        if !quantity_ok(i.quantity) || !quantity_ok(i.restock_threshold) || !price_ok(i.price) {
            return Err(bad(format!(
                "позиция склада №{}: количество, порог или цена вне пределов",
                i.id
            )));
        }
    }
    for p in &stock.parts {
        if !order_ids.contains(&p.order_id) {
            return Err(bad(format!("запчасть: нет заказа №{}", p.order_id)));
        }
        if p.stock_item_id.is_some_and(|id| !item_ids.contains(&id)) {
            return Err(bad(format!(
                "запчасть заказа №{}: нет позиции склада",
                p.order_id
            )));
        }
        if !quantity_ok(p.quantity) || !price_ok(p.price) {
            return Err(bad(format!(
                "запчасть заказа №{}: количество или цена вне пределов",
                p.order_id
            )));
        }
    }
    // Склад по умолчанию (`ImportedStock::default()`) — номер 0: позиции начнутся с 1.
    if stock.next_stock_item_id.max(1) <= item_ids.iter().copied().max().unwrap_or(0) {
        return Err(bad("следующий номер позиции склада не больше наибольшего"));
    }
    Ok(item_ids)
}

/// Состояние приёмника: сколько в нём клиентов, заказов, пользователей и записей журнала.
async fn target_state(conn: &impl ConnectionTrait) -> Result<ImportTarget, CoreError> {
    Ok(ImportTarget {
        clients: client::Entity::find().count(conn).await?,
        orders: order::Entity::find().count(conn).await?,
        users: user::Entity::find().count(conn).await?,
        audit_entries: audit_log::Entity::find().count(conn).await?,
        cash_entries: mw_db::entity::cash_entry::Entity::find()
            .count(conn)
            .await?,
        stock_items: stock_item::Entity::find().count(conn).await?,
        stock_offers: stock_offer::Entity::find().count(conn).await?,
        assignments: assignment::Entity::find().count(conn).await?,
        diagnostics: diagnostic::Entity::find().count(conn).await?,
        assignment_notices: assignment_notice::Entity::find()
            .filter(assignment_notice::Column::Text.ne(""))
            .count(conn)
            .await?,
    })
}

/// Вставка пачками: на запрос не больше `MAX_BIND_PARAMS` параметров.
pub(super) async fn insert_chunked<E>(
    conn: &impl ConnectionTrait,
    rows: Vec<E::ActiveModel>,
) -> Result<(), CoreError>
where
    E: EntityTrait,
    E::ActiveModel: Send,
{
    // Каждая колонка получает параметр: считаем по сущности, а не вручную.
    let columns = <E::Column as sea_orm::Iterable>::iter().count();
    let size = (MAX_BIND_PARAMS / columns.max(1)).max(1);
    let mut rows = rows.into_iter();
    loop {
        let chunk: Vec<_> = rows.by_ref().take(size).collect();
        if chunk.is_empty() {
            return Ok(());
        }
        E::insert_many(chunk).exec_without_returning(conn).await?;
    }
}

async fn wipe(conn: &impl ConnectionTrait) -> Result<(), CoreError> {
    use sea_orm::sea_query::{Expr, ExprTrait};

    session::Entity::delete_many().exec(conn).await?;
    // Удаление квитанции очищает её двоичные части по внешнему ключу.
    diagnostic::Entity::delete_many().exec(conn).await?;
    attachment::Entity::delete_many().exec(conn).await?;
    legacy_row::Entity::delete_many().exec(conn).await?;
    legacy_import::Entity::delete_many().exec(conn).await?;
    order_tracking::Entity::delete_many().exec(conn).await?;
    order_event_time::Entity::delete_many().exec(conn).await?;
    order_hidden_status::Entity::delete_many()
        .exec(conn)
        .await?;
    order_handoff::Entity::delete_many().exec(conn).await?;
    audit_log::Entity::delete_many().exec(conn).await?;
    order_comment::Entity::delete_many().exec(conn).await?;
    // Запчасти и платежи держат заказы (запчасти — и позиции) внешними ключами: они стираются раньше.
    order_part::Entity::delete_many().exec(conn).await?;
    returned_part_request::Entity::delete_many()
        .exec(conn)
        .await?;
    mw_db::entity::stock_operation::Entity::delete_many()
        .exec(conn)
        .await?;
    mw_db::entity::cash_entry::Entity::delete_many()
        .exec(conn)
        .await?;
    payment_request::Entity::delete_many().exec(conn).await?;
    order_payment::Entity::delete_many().exec(conn).await?;
    stock_entry_request::Entity::delete_many()
        .exec(conn)
        .await?;
    stock_offer::Entity::delete_many().exec(conn).await?;
    stock_balance::Entity::delete_many().exec(conn).await?;
    stock_compatibility::Entity::delete_many()
        .exec(conn)
        .await?;
    stock_place::Entity::delete_many().exec(conn).await?;
    mw_db::entity::device_serial::Entity::delete_many()
        .exec(conn)
        .await?;
    mw_db::entity::order_device::Entity::delete_many()
        .exec(conn)
        .await?;
    mw_db::entity::device::Entity::delete_many()
        .exec(conn)
        .await?;
    order_rate_source::Entity::delete_many().exec(conn).await?;
    order::Entity::delete_many().exec(conn).await?;
    stock_item::Entity::delete_many().exec(conn).await?;
    stock_category::Entity::delete_many().exec(conn).await?;
    client_phone::Entity::delete_many().exec(conn).await?;
    client::Entity::delete_many().exec(conn).await?;
    assignment::Entity::delete_many().exec(conn).await?;
    assignment_notice::Entity::update_many()
        .col_expr(assignment_notice::Column::Text, Expr::value(""))
        .col_expr(
            assignment_notice::Column::Version,
            Expr::col(assignment_notice::Column::Version).add(1),
        )
        .filter(assignment_notice::Column::Text.ne(""))
        .exec(conn)
        .await?;
    user::Entity::delete_many().exec(conn).await?;
    role::Entity::delete_many().exec(conn).await?;
    status::Entity::delete_many().exec(conn).await?;
    dictionary_item::Entity::delete_many().exec(conn).await?;
    // Шкафы ссылаются на точки обслуживания.
    stock_rack::Entity::delete_many().exec(conn).await?;
    service_point::Entity::delete_many().exec(conn).await?;
    setting::Entity::delete_many()
        .filter(setting::Column::Key.is_not_in(["timezone", crate::labels::ENABLED_KEY]))
        .exec(conn)
        .await?;
    // После импорта тот же номер сотрудника может принадлежать другому человеку.
    // Его личный принтер и автопечать должны выбираться заново.
    crate::labels::assign_scope(conn).await?;
    Ok(())
}

/// Справочники первого порядка: статусы, точки, справочники; возвращает карты название → номер.
async fn write_catalogs(
    conn: &impl ConnectionTrait,
    b: &ImportBundle,
) -> Result<(HashMap<String, i64>, HashMap<String, i64>), CoreError> {
    let statuses = b
        .statuses
        .iter()
        .enumerate()
        .map(|(i, s)| status::ActiveModel {
            id: NotSet,
            name: Set(s.name.clone()),
            kind: Set(s.kind.as_str().to_owned()),
            color: Set(s.color.clone()),
            warranty_intake: Set(crate::statuses::warranty_name(&s.name)),
            sort_order: Set(i as i32),
            archived: Set(false),
        })
        .collect();
    insert_chunked::<status::Entity>(conn, statuses).await?;
    let points = b
        .service_points
        .iter()
        .enumerate()
        .map(|(i, name)| service_point::ActiveModel {
            id: NotSet,
            name: Set(name.clone()),
            sort_order: Set(i as i32),
            archived: Set(false),
            ..Default::default()
        })
        .collect();
    insert_chunked::<service_point::Entity>(conn, points).await?;
    let items = b
        .dictionary
        .iter()
        .flat_map(|(kind, values)| {
            values
                .iter()
                .enumerate()
                .map(move |(i, value)| dictionary_item::ActiveModel {
                    id: NotSet,
                    kind: Set(kind.as_str().to_owned()),
                    value: Set(value.clone()),
                    sort_order: Set(i as i32),
                    archived: Set(false),
                })
        })
        .collect();
    insert_chunked::<dictionary_item::Entity>(conn, items).await?;

    let status_ids = status::Entity::find()
        .all(conn)
        .await?
        .into_iter()
        .map(|s| (s.name, s.id))
        .collect();
    let point_ids = service_point::Entity::find()
        .all(conn)
        .await?
        .into_iter()
        .map(|p| (p.name, p.id))
        .collect();
    Ok((status_ids, point_ids))
}

/// Роли и пользователи по одному (нужны номера); возвращает карты название → номер и логин → номер.
async fn write_access(
    core: &Core,
    conn: &impl ConnectionTrait,
    b: &ImportBundle,
) -> Result<(HashMap<String, i64>, HashMap<String, i64>), CoreError> {
    let mut role_ids = HashMap::new();
    for r in &b.roles {
        let permissions =
            serde_json::to_string(&r.permissions).map_err(|e| bad(format!("права роли: {e}")))?;
        let m = role::ActiveModel {
            id: NotSet,
            name: Set(r.name.clone()),
            permissions: Set(permissions),
            version: Set(1),
        }
        .insert(conn)
        .await?;
        role_ids.insert(r.name.clone(), m.id);
    }
    let now = core.now();
    let mut user_ids = HashMap::new();
    for u in &b.users {
        let m = user::ActiveModel {
            id: NotSet,
            login: Set(u.login.clone()),
            login_key: Set(normalize_search(&u.login)),
            display_name: Set(u.login.clone()),
            role_id: Set(role_ids[&u.role]),
            password_hash: Set(u.legacy_sha1.clone()),
            password_scheme: Set(PasswordScheme::LegacySha1.as_str().to_owned()),
            active: Set(true),
            created_at: Set(now),
            updated_at: Set(now),
            version: Set(1),
            can_sign_in: Set(true),
            is_master: Set(false),
        }
        .insert(conn)
        .await?;
        user_ids.insert(u.login.clone(), m.id);
    }
    Ok((role_ids, user_ids))
}

/// Клиенты и их номера; возвращает число номеров.
async fn write_clients(conn: &impl ConnectionTrait, b: &ImportBundle) -> Result<u64, CoreError> {
    let mut clients = Vec::with_capacity(b.clients.len());
    let mut phones = Vec::new();
    for c in &b.clients {
        let list = clean_client_phones(c)?;
        let numbers: Vec<String> = list.iter().map(|p| p.phone.clone()).collect();
        let main = numbers.first().cloned().unwrap_or_default();
        clients.push(client::ActiveModel {
            id: Set(c.id),
            full_name: Set(c.full_name.clone()),
            phone_key: Set(list
                .first()
                .map(crate::ClientPhone::key)
                .unwrap_or_default()),
            phone: Set(main),
            address: Set(c.address.clone()),
            note: Set(c.note.clone()),
            source: Set(c.source.clone()),
            blacklisted: Set(c.blacklisted),
            discount: Set(0),
            discount_bps: Set(None),
            merged_into_id: Set(None),
            created_at: Set(c.created_at),
            updated_at: Set(c.created_at),
            deleted_at: Set(None),
            version: Set(1),
            search_text: Set(client_search_text(&c.full_name, &numbers)),
            directory_text: Set(client_directory_text(
                &c.address,
                &c.note,
                &c.source,
                &list,
                c.blacklisted,
            )),
            name_key: Set(mw_domain::search::normalize_search(&c.full_name)),
        });
        for (i, p) in list.iter().enumerate() {
            phones.push(client_phone::ActiveModel {
                id: NotSet,
                client_id: Set(c.id),
                position: Set(i as i32),
                phone_key: Set(p.key()),
                country: Set(None),
                phone: Set(p.phone.clone()),
                note: Set(p.note.clone()),
            });
        }
    }
    let phone_count = phones.len() as u64;
    insert_chunked::<client::Entity>(conn, clients).await?;
    insert_chunked::<client_phone::Entity>(conn, phones).await?;
    Ok(phone_count)
}

/// Заказы, трек-номера и платежи из предоплаты; возвращает число трек-номеров и платежей.
async fn write_orders(
    conn: &impl ConnectionTrait,
    b: &ImportBundle,
    status_ids: &HashMap<String, i64>,
    point_ids: &HashMap<String, i64>,
) -> Result<(u64, u64), CoreError> {
    let mut orders = Vec::with_capacity(b.orders.len());
    let mut tracking = Vec::new();
    let mut payments = Vec::new();
    let issued: HashSet<_> = b
        .statuses
        .iter()
        .filter(|s| s.kind == StatusKind::Issued)
        .map(|s| s.name.as_str())
        .collect();
    for o in &b.orders {
        let (warranty_text, warranty_days, warranty_months) = warranty_columns(&o.warranty);
        let legacy_issue = issued.contains(o.status.as_str());
        let mut m = order::Model {
            id: o.id,
            client_id: o.client_id,
            partner_order_number: None,
            partner_order_number_key: String::new(),
            service_point_id: o.service_point.as_ref().map(|p| point_ids[p]),
            pickup_point_id: None,
            storage_rack_id: None,
            storage_shelf: None,
            storage_cell: None,
            status_id: status_ids[&o.status],
            status_token: Some(crate::orders::new_status_token()?),
            received_at: o.received_at,
            issued_at: o.issued_at,
            legacy_issue,
            settlement_kind: if legacy_issue { "historical" } else { "open" }.into(),
            settlement_waiver: 0,
            settlement_debt: 0,
            settlement_paid: 0,
            settlement_payment_id: 0,
            settlement_buyout: 0,
            settlement_reason: String::new(),
            settlement_decision_id: None,
            settlement_history: legacy_issue,
            settlement_snapshot: None,
            // Предоплата переезжает в платёж ниже; поле заказа больше не пишется.
            prepaid_at: None,
            device_type: o.device_type.clone(),
            brand: o.brand.clone(),
            model: o.model.clone(),
            serial: o.serial.clone(),
            serial_kind: None,
            color: o.color.clone(),
            device_password: String::new(),
            // В MyWork 2 графического ключа не было.
            device_pattern: String::new(),
            completeness: o.completeness.clone(),
            device_condition: o.device_condition.clone(),
            client_part: None,
            client_part_pending: false,
            checklist: None,
            outgoing_checklist: None,
            malfunction: o.malfunction.clone(),
            work_done: o.work_done.clone(),
            internal_comment: o.internal_comment.clone(),
            master: o.master.clone(),
            barcode: o.barcode.clone(),
            estimate_from: o.estimate_from.map(|m| m.kopecks()),
            estimate_to: o.estimate_to.map(|m| m.kopecks()),
            final_price: o.final_price.map(|m| m.kopecks()),
            prepayment: o.prepayment.kopecks(),
            extra_costs: o.extra_costs.kopecks(),
            discount: o.discount.kopecks(),
            discount_bps: None,
            urgency_fee: 0,
            urgency_bps: None,
            warranty_days,
            warranty_text,
            warranty_months,
            need_call: o.need_call,
            need_parts: o.need_parts,
            created_at: o.received_at,
            updated_at: o.received_at,
            deleted_at: o.deleted_at,
            version: 1,
            search_text: String::new(),
            status_changed_at: None,
            device_type_key: String::new(),
            brand_key: String::new(),
            model_key: String::new(),
            master_key: String::new(),
            request_key: None,
            master_user_id: None,
        };
        m.search_text = order_search_text(&m);
        set_order_keys(&mut m);
        orders.push(order::ActiveModel::from(m).reset_all());
        if o.prepayment.kopecks() > 0 {
            // Как в миграции данных: день и время — дата предоплаты, а без неё — приёма.
            let stamp = o.prepaid_at.unwrap_or(o.received_at);
            payments.push(order_payment::ActiveModel {
                id: NotSet,
                order_id: Set(o.id),
                day: Set(stamp.date()),
                payment_time: Set(None),
                payment_method: Set(None),
                amount: Set(o.prepayment.kopecks()),
                received_by: Set(String::new()),
                stage: Set(PaymentStage::BeforeIssue.as_str().to_owned()),
                added_by_id: Set(None),
                added_by_name: Set(String::new()),
                added_at: Set(stamp),
                legacy: Set(true),
                request_key: Set(None),
                reversal_of: Set(None),
            });
        }
        for (i, (number, description)) in o.tracking.iter().enumerate() {
            tracking.push(order_tracking::ActiveModel {
                id: NotSet,
                order_id: Set(o.id),
                position: Set(i as i32),
                number: Set(number.clone()),
                description: Set(description.clone()),
            });
        }
    }
    let tracking_count = tracking.len() as u64;
    let payment_count = payments.len() as u64;
    insert_chunked::<order::Entity>(conn, orders).await?;
    mw_db::backfill::devices(conn).await?;
    insert_chunked::<order_tracking::Entity>(conn, tracking).await?;
    insert_chunked::<order_payment::Entity>(conn, payments).await?;
    mw_db::backfill::cash_entries(conn).await?;
    Ok((tracking_count, payment_count))
}

/// Настройки: стандартные значения, поверх них пакет, часовой пояс прежний.
async fn write_settings(
    conn: &impl ConnectionTrait,
    b: &ImportBundle,
    point_ids: &HashMap<String, i64>,
    default_master_user_id: Option<i64>,
    timezone: String,
) -> Result<(), CoreError> {
    // Полный разбор полей обязателен. Новая настройка должна получить явное
    // правило переноса или отказ в validate_bundle.
    let SettingsPatch {
        currency_symbol,
        master_percent,
        diagnostics_overdue_days,
        default_warranty,
        intake_required_fields,
        firm_name,
        firm_phone,
        firm_details,
        firm_legal_details,
        intake_terms,
        issue_terms,
        intake_terms_guard: _,
        issue_terms_guard: _,
        timezone: _,
        phone_country: _,
        default_service_point_id: _,
        default_master_user_id: _,
        ready_stale_days: _,
        show_partner_order_number: _,
        firm_links: _,
        status_url: _,
        client_part_warranty: _,
        issue_required: _,
    } = b.settings.values.clone();
    let intake_terms = initial_terms(intake_terms.as_deref());
    let issue_terms = initial_terms(issue_terms.as_deref());
    let defaults = AppSettings::default();
    let s = AppSettings {
        timezone,
        default_service_point_id: b
            .settings
            .default_service_point
            .as_ref()
            .map(|p| point_ids[p]),
        default_master_user_id,
        currency_symbol: currency_symbol.unwrap_or(defaults.currency_symbol),
        master_percent: master_percent.unwrap_or(defaults.master_percent),
        diagnostics_overdue_days: diagnostics_overdue_days
            .unwrap_or(defaults.diagnostics_overdue_days),
        default_warranty: default_warranty.unwrap_or(defaults.default_warranty),
        intake_required_fields: intake_required_fields.unwrap_or(defaults.intake_required_fields),
        firm_name: firm_name.unwrap_or(defaults.firm_name),
        firm_phone: firm_phone.unwrap_or(defaults.firm_phone),
        firm_details: firm_details.unwrap_or(defaults.firm_details),
        firm_legal_details: firm_legal_details.unwrap_or(defaults.firm_legal_details),
        intake_terms: intake_terms.text,
        intake_terms_formatted: intake_terms.formatted,
        issue_terms: issue_terms.text,
        issue_terms_formatted: issue_terms.formatted,
        ..defaults
    };
    let Value::Object(map) =
        serde_json::to_value(&s).map_err(|e| bad(format!("настройки: {e}")))?
    else {
        return Err(bad("настройки не превратились в объект"));
    };
    for (key, value) in &map {
        put(conn, key, value).await?;
    }
    put(conn, "search_index_version", &json!(SEARCH_INDEX_VERSION)).await?;
    // Импорт заменяет начальную настройку.
    put(conn, crate::setup::SETUP_DONE_KEY, &json!(true)).await?;
    Ok(())
}

/// Склад: позиции со своими номерами и ключами поиска, затем запчасти заказов — перенесённые,
/// без автора; время — время импорта.
pub(super) async fn write_stock(
    conn: &impl ConnectionTrait,
    stock: &ImportedStock,
    now: chrono::NaiveDateTime,
) -> Result<(), CoreError> {
    let items = stock
        .items
        .iter()
        .map(|i| {
            let mut m = stock_item::Model {
                id: i.id,
                category_id: None,
                name: i.name.clone(),
                device_type: i.device_type.clone(),
                part_type: i.part_type.clone(),
                brand: i.brand.clone(),
                model: i.model.clone(),
                brand_key: String::new(),
                model_key: String::new(),
                color: i.color.clone(),
                note: i.note.clone(),
                quantity: i.quantity,
                price: i.price.kopecks(),
                restock_threshold: i.restock_threshold,
                search_text: String::new(),
                name_key: String::new(),
                created_at: now,
                updated_at: now,
                deleted_at: None,
                version: 1,
            };
            set_stock_keys(&mut m, &[]);
            stock_item::ActiveModel::from(m).reset_all()
        })
        .collect();
    insert_chunked::<stock_item::Entity>(conn, items).await?;
    let parts = stock
        .parts
        .iter()
        .map(|p| order_part::ActiveModel {
            id: NotSet,
            order_id: Set(p.order_id),
            stock_item_id: Set(p.stock_item_id),
            service_point_id: Set(None),
            name: Set(p.name.clone()),
            price: Set(p.price.kopecks()),
            quantity: Set(p.quantity),
            added_by_id: Set(None),
            added_by_name: Set(String::new()),
            added_at: Set(now),
            legacy: Set(true),
            request_key: Set(None),
        })
        .collect();
    insert_chunked::<order_part::Entity>(conn, parts).await?;
    Ok(())
}

/// Строки таблицы должны совпасть с пакетом.
pub(super) async fn expect_count<E: EntityTrait>(
    conn: &impl ConnectionTrait,
    what: &str,
    expected: u64,
) -> Result<(), CoreError>
where
    E::Model: Send + Sync,
{
    let actual = E::find().count(conn).await?;
    if actual == expected {
        Ok(())
    } else {
        Err(bad(format!(
            "сверка не сошлась: {what}: в базе {actual}, в пакете {expected}"
        )))
    }
}

impl Core {
    /// Права, нужные для импорта (`settings_manage`, затем `users_manage`); проверяются до копирования файлов.
    pub fn check_import_rights(&self, actor: &Actor) -> Result<(), CoreError> {
        actor.require(Permission::SettingsManage)?;
        actor.require(Permission::UsersManage)
    }

    /// Какая СУБД под `Core`.
    pub fn database_kind(&self) -> DatabaseKind {
        match self.db.get_database_backend() {
            DatabaseBackend::Postgres => DatabaseKind::Postgres,
            _ => DatabaseKind::Sqlite,
        }
    }

    /// Какие данные потребуют замены при полном импорте MyWork 2.
    pub async fn import_target_state(&self) -> Result<ImportTarget, CoreError> {
        target_state(&self.db).await
    }

    /// Записывает пакет из MyWork 2 в одной транзакции: или всё, или ничего.
    /// `Replace` под блокировкой писателя снимает копию базы и вложений, затем стирает и пишет заново.
    pub async fn import_bundle(
        &self,
        actor: &Actor,
        bundle: ImportBundle,
        mode: ImportMode,
    ) -> Result<ImportSummary, CoreError> {
        let (summary, _guard) = self
            .import_bundle_for_placement(actor, bundle, mode)
            .await?;
        Ok(summary)
    }

    /// При переносе из папки держим запрет на автокопирование до установки файлов.
    /// Иначе в копию могли бы попасть новая база и вложения прежних заказов.
    pub async fn import_bundle_for_placement(
        &self,
        actor: &Actor,
        bundle: ImportBundle,
        mode: ImportMode,
    ) -> Result<(ImportSummary, crate::backups::BackupGuard), CoreError> {
        self.check_import_rights(actor)?;
        if bundle.include_prepayments_in_cash.is_some() {
            self.check_cash_review_rights(actor)?;
        }
        validate_bundle(&bundle)?;
        let guard = self.backup_guard().await?;
        let tx = self.begin_write().await?;
        match self.write_bundle(&tx, actor, &bundle, &mode).await {
            Ok(summary) => {
                let loaded = settings::load(&tx).await;
                let loaded = match loaded {
                    Ok(l) => l,
                    Err(e) => {
                        tx.rollback().await.ok();
                        return Err(e);
                    }
                };
                self.commit_with_settings(tx, Some(loaded)).await?;
                self.clear_label_runtime();
                Ok((summary, guard))
            }
            Err(e) => {
                tx.rollback().await.ok();
                Err(e)
            }
        }
    }

    async fn write_bundle(
        &self,
        tx: &sea_orm::DatabaseTransaction,
        actor: &Actor,
        b: &ImportBundle,
        mode: &ImportMode,
    ) -> Result<ImportSummary, CoreError> {
        if matches!(mode, ImportMode::IntoEmpty) && !target_state(tx).await?.is_empty() {
            return Err(CoreError::Validation(vec![FieldError::new(
                "database",
                "not_empty",
            )]));
        }
        // Копия снимается под блокировкой писателя: между копией и стиранием база не меняется.
        // В SQLite другое соединение читает последнее зафиксированное состояние (WAL).
        if let ImportMode::Replace {
            backup_dir,
            attachments_dir,
        } = mode
        {
            self.backup_before_import(tx, backup_dir, attachments_dir)
                .await?;
            mw_db::transfer::reset_replaced_labels(tx).await?;
        }
        let timezone = settings::load(tx).await?.timezone;
        wipe(tx).await?;

        let (status_ids, point_ids) = write_catalogs(tx, b).await?;
        let (role_ids, user_ids) = write_access(self, tx, b).await?;
        // Стирание убрало и готовые роли: тех, что нет в пакете, добавляем заново.
        let builtin_roles = mw_db::roles::ensure_builtin_roles(tx).await?.len() as u64;
        let phone_count = write_clients(tx, b).await?;
        let (tracking_count, payment_count) = write_orders(tx, b, &status_ids, &point_ids).await?;

        let now = self.now();
        write_stock(tx, &b.stock, now).await?;
        // Мастера — пользователи: имена из файла мастеров, мастер по умолчанию и имена из заказов.
        let default_master = b.settings.default_master.clone().unwrap_or_default();
        let mut master_names = b.masters.clone();
        master_names.push(default_master.clone());
        let masters = mw_db::masters::masters_to_users(tx, &master_names, now).await?;
        let mode_code = match mode {
            ImportMode::IntoEmpty => "into_empty",
            ImportMode::Replace { .. } => "replace",
        };
        let import_id = legacy_import::ActiveModel {
            id: NotSet,
            imported_at: Set(now),
            source_path: Set(b.source_path.clone()),
            mode: Set(mode_code.to_owned()),
            report: Set(b.report.to_string()),
        }
        .insert(tx)
        .await?
        .id;

        // Записи пакета идут со своим временем и автором; `legacy.imported` — от `actor`.
        let mut entries: Vec<audit_log::ActiveModel> = b
            .history
            .iter()
            .map(|h| audit_log::ActiveModel {
                id: NotSet,
                at: Set(h.at),
                user_id: Set(None),
                user_name: Set(h.user_name.clone()),
                action: Set(h.action.clone()),
                order_id: Set(h.order_id),
                client_id: Set(h.client_id),
                summary: Set(h.summary.clone()),
                details: Set(h.details.as_ref().map(Value::to_string)),
                stock_item_id: Set(None),
            })
            .collect();
        // Пользователь `actor` мог быть стёрт заменой: тогда ссылки на него нет.
        let actor_user = match actor.user_id() {
            Some(id) => user::Entity::find_by_id(id).one(tx).await?.map(|u| u.id),
            None => None,
        };
        entries.push(audit_log::ActiveModel {
            id: NotSet,
            at: Set(now),
            user_id: Set(actor_user),
            user_name: Set(actor.name().to_owned()),
            action: Set("legacy.imported".to_owned()),
            order_id: Set(None),
            client_id: Set(None),
            summary: Set(format!(
                "Импорт из MyWork 2: заказов {}, клиентов {}",
                b.orders.len(),
                b.clients.len()
            )),
            details: Set(Some(json!({ "import_id": import_id, "include_prepayments_in_cash": b.include_prepayments_in_cash }).to_string())),
            stock_item_id: Set(None),
        });
        insert_chunked::<audit_log::Entity>(tx, entries).await?;
        mw_db::backfill::status_changed_at(tx).await?;

        let rows = b
            .legacy_rows
            .iter()
            .map(|r| {
                let target = match &r.target {
                    None => (None, None),
                    Some(LegacyTarget::Order(id)) => (Some("orders"), Some(*id)),
                    Some(LegacyTarget::Client(id)) => (Some("clients"), Some(*id)),
                    Some(LegacyTarget::Role(name)) => (Some("roles"), Some(role_ids[name])),
                    Some(LegacyTarget::User(login)) => (Some("users"), Some(user_ids[login])),
                    Some(LegacyTarget::StockItem(id)) => (Some("stock_items"), Some(*id)),
                };
                legacy_row::ActiveModel {
                    id: NotSet,
                    import_id: Set(import_id),
                    source: Set(r.source.clone()),
                    source_key: Set(r.source_key.clone()),
                    target_table: Set(target.0.map(str::to_owned)),
                    target_id: Set(target.1),
                    raw: Set(r.raw.to_string()),
                }
            })
            .collect();
        insert_chunked::<legacy_row::Entity>(tx, rows).await?;
        mw_db::backfill::legacy_client_files(tx).await?;
        mw_db::backfill::legacy_stock_photos(tx).await?;

        write_settings(
            tx,
            b,
            &point_ids,
            masters.user_for(&default_master),
            timezone,
        )
        .await?;

        if let Some(include) = b.include_prepayments_in_cash {
            crate::cash::import_cash_choice(tx, actor, import_id, now, include).await?;
        }

        let dictionary_items: u64 = b.dictionary.iter().map(|(_, v)| v.len() as u64).sum();
        expect_count::<status::Entity>(tx, "статусы", b.statuses.len() as u64).await?;
        expect_count::<service_point::Entity>(tx, "точки", b.service_points.len() as u64).await?;
        expect_count::<dictionary_item::Entity>(tx, "справочники", dictionary_items).await?;
        let roles = b.roles.len() as u64 + builtin_roles + u64::from(masters.role_created);
        expect_count::<role::Entity>(tx, "роли", roles).await?;
        let users = (b.users.len() + masters.created.len()) as u64;
        expect_count::<user::Entity>(tx, "пользователи", users).await?;
        expect_count::<client::Entity>(tx, "клиенты", b.clients.len() as u64).await?;
        expect_count::<client_phone::Entity>(tx, "телефоны", phone_count).await?;
        expect_count::<order::Entity>(tx, "заказы", b.orders.len() as u64).await?;
        expect_count::<order_tracking::Entity>(tx, "трек-номера", tracking_count).await?;
        expect_count::<order_payment::Entity>(tx, "платежи", payment_count).await?;
        let stock_items = b.stock.items.len() as u64;
        let order_parts = b.stock.parts.len() as u64;
        expect_count::<stock_item::Entity>(tx, "позиции склада", stock_items).await?;
        expect_count::<order_part::Entity>(tx, "запчасти заказов", order_parts).await?;
        expect_count::<audit_log::Entity>(tx, "журнал", b.history.len() as u64 + 1).await?;
        expect_count::<legacy_row::Entity>(tx, "следы", b.legacy_rows.len() as u64).await?;
        expect_count::<legacy_import::Entity>(tx, "импорты", 1).await?;

        let summary = ImportSummary {
            import_id,
            statuses: b.statuses.len() as u64,
            service_points: b.service_points.len() as u64,
            dictionary_items,
            roles,
            users: b.users.len() as u64,
            clients: b.clients.len() as u64,
            client_phones: phone_count,
            orders: b.orders.len() as u64,
            deleted_orders: b.orders.iter().filter(|o| o.deleted_at.is_some()).count() as u64,
            tracking_numbers: tracking_count,
            history: b.history.len() as u64,
            legacy_rows: b.legacy_rows.len() as u64,
            next_order_id: b.next_order_id,
            next_client_id: b.next_client_id,
            masters_created: masters.created.len() as u64,
            masters_marked: masters.marked.len() as u64,
            stock_items,
            order_parts,
        };
        // Сводка записанного — в отчёт импорта: по ней строится список прошлых импортов.
        let mut report = b.report.clone();
        if let Value::Object(map) = &mut report {
            let value = serde_json::to_value(&summary).map_err(|e| bad(format!("сводка: {e}")))?;
            map.insert("summary".to_owned(), value);
        }
        legacy_import::ActiveModel {
            id: Set(import_id),
            report: Set(report.to_string()),
            ..Default::default()
        }
        .update(tx)
        .await?;

        // Последним: `setval` в PostgreSQL не откатывается вместе с транзакцией.
        set_next_id(tx, IdTable::Orders, b.next_order_id).await?;
        set_next_id(tx, IdTable::Clients, b.next_client_id).await?;
        set_next_id(tx, IdTable::StockItems, b.stock.next_stock_item_id.max(1)).await?;
        Ok(summary)
    }
}

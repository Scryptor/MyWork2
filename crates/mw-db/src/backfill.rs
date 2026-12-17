//! Пересчёт производных колонок по журналу.

use sea_orm::{ConnectionTrait, DbErr, Statement};

/// Однократный перенос старых положительных платежей при обновлении или полном импорте.
pub async fn cash_entries(conn: &impl ConnectionTrait) -> Result<u64, DbErr> {
    let sql = "INSERT INTO cash_entries
        (kind, day, payment_time, point_id, method, amount, contact, employee,
         user_id, received_by, created_at, order_id, payment_id, estimated)
        SELECT 'payment', p.day, p.payment_time, COALESCE(o.service_point_id,0),
               p.payment_method, p.amount, c.full_name, p.added_by_name, p.added_by_id,
               p.received_by, p.added_at, p.order_id, p.id, TRUE
        FROM order_payments p JOIN orders o ON o.id = p.order_id
        JOIN clients c ON c.id = o.client_id
        WHERE o.deleted_at IS NULL AND p.reversal_of IS NULL AND p.amount > 0
          AND NOT EXISTS (SELECT 1 FROM cash_entries e WHERE e.payment_id = p.id)
        ORDER BY p.id";
    Ok(conn
        .execute_raw(Statement::from_string(conn.get_database_backend(), sql))
        .await?
        .rows_affected())
}

/// `orders.status_changed_at` = время последней смены статуса из журнала (в том числе
/// записи импорта `legacy.status`); без записей — пусто. Возвращает число обновлённых строк.
pub async fn status_changed_at(conn: &impl ConnectionTrait) -> Result<u64, DbErr> {
    let sql = "UPDATE orders SET status_changed_at = (SELECT MAX(a.at) FROM audit_log a \
               WHERE a.order_id = orders.id AND a.action IN ('order.status_changed', 'legacy.status'))";
    let res = conn
        .execute_raw(Statement::from_string(conn.get_database_backend(), sql))
        .await?;
    Ok(res.rows_affected())
}

/// Расширения, которые считаются фотографиями.
const PHOTO_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "bmp"];

/// Вид и тип содержимого по имени файла: `("photo" | "file", mime)`.
pub fn classify_file(name: &str) -> (&'static str, String) {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    let kind = if PHOTO_EXTENSIONS.contains(&extension.as_str()) {
        "photo"
    } else {
        "file"
    };
    let content_type = mime_guess::from_path(name)
        .first_raw()
        .unwrap_or("application/octet-stream")
        .to_owned();
    (kind, content_type)
}

/// Вложения по следам файлов старой программы (`legacy_rows`: `ClientFiles` → `orders`).
/// Время вложения — время импорта. Повторный запуск не дублирует (по `path`); следы без
/// `stored_as` пропускаются. Возвращает число добавленных вложений.
///
/// Вызывается из выпущенной миграции, поэтому не зависит от набора колонок сущностей:
/// читает и пишет только перечисленные здесь колонки.
pub async fn legacy_client_files(conn: &impl ConnectionTrait) -> Result<u64, DbErr> {
    legacy_files(
        conn,
        "ClientFiles",
        "orders",
        "order_id",
        None,
        classify_file,
    )
    .await
}

/// Фото позиций склада по следам файлов старой программы (`legacy_rows`: `Stock.Photo` →
/// `stock_items`), как `legacy_client_files`; позиция должна существовать. У позиции — только фото:
/// вид всегда «фото», даже если имя без расширения (MyWork 2 брала последние четыре знака имени
/// за расширение: «фотоjpeg»); тип содержимого — по имени.
pub async fn legacy_stock_photos(conn: &impl ConnectionTrait) -> Result<u64, DbErr> {
    use sea_orm::{EntityTrait, QuerySelect};

    use crate::entity::stock_item;

    let items: std::collections::HashSet<i64> = stock_item::Entity::find()
        .select_only()
        .column(stock_item::Column::Id)
        .into_tuple::<i64>()
        .all(conn)
        .await?
        .into_iter()
        .collect();
    let photo = |name: &str| ("photo", classify_file(name).1);
    legacy_files(
        conn,
        "Stock.Photo",
        "stock_items",
        "stock_item_id",
        Some(&items),
        photo,
    )
    .await
}

/// Вложения по следам `source` с целью `target_table`: владелец (номер цели) — в колонке `owner`;
/// `owners` — какие номера есть (`None` — не проверять); `kind_of` — вид и тип по имени файла.
async fn legacy_files(
    conn: &impl ConnectionTrait,
    source: &str,
    target_table: &str,
    owner: &str,
    owners: Option<&std::collections::HashSet<i64>>,
    kind_of: impl Fn(&str) -> (&'static str, String),
) -> Result<u64, DbErr> {
    use std::collections::{HashMap, HashSet};

    use sea_orm::sea_query::{Alias, Query};
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

    use crate::entity::{attachment, legacy_import, legacy_row};

    type Trace = (i64, Option<i64>, String);
    let rows: Vec<Trace> = legacy_row::Entity::find()
        .select_only()
        .column(legacy_row::Column::ImportId)
        .column(legacy_row::Column::TargetId)
        .column(legacy_row::Column::Raw)
        .filter(legacy_row::Column::Source.eq(source))
        .filter(legacy_row::Column::TargetTable.eq(target_table))
        .order_by_asc(legacy_row::Column::Id)
        .into_tuple()
        .all(conn)
        .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut known: HashSet<String> = attachment::Entity::find()
        .select_only()
        .column(attachment::Column::Path)
        .into_tuple::<String>()
        .all(conn)
        .await?
        .into_iter()
        .collect();
    let imported_at: HashMap<i64, sea_orm::entity::prelude::DateTime> =
        legacy_import::Entity::find()
            .select_only()
            .column(legacy_import::Column::Id)
            .column(legacy_import::Column::ImportedAt)
            .into_tuple()
            .all(conn)
            .await?
            .into_iter()
            .collect();

    let mut pending: Vec<[sea_orm::sea_query::SimpleExpr; 9]> = Vec::new();
    for (import_id, target_id, raw) in rows {
        let (Some(owner_id), Some(at)) = (target_id, imported_at.get(&import_id)) else {
            continue;
        };
        if owners.is_some_and(|ids| !ids.contains(&owner_id)) {
            continue;
        }
        let Ok(raw) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let Some(path) = raw.get("stored_as").and_then(|v| v.as_str()) else {
            continue;
        };
        if !known.insert(path.to_owned()) {
            continue;
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        let (kind, content_type) = kind_of(&name);
        pending.push([
            owner_id.into(),
            kind.into(),
            name.into(),
            "".into(),
            content_type.into(),
            raw.get("size").and_then(|v| v.as_i64()).unwrap_or(0).into(),
            path.to_owned().into(),
            true.into(),
            (*at).into(),
        ]);
    }
    let added = pending.len() as u64;
    for chunk in pending.chunks(500) {
        let mut insert = Query::insert();
        insert.into_table(Alias::new("attachments")).columns([
            Alias::new(owner),
            Alias::new("kind"),
            Alias::new("name"),
            Alias::new("caption"),
            Alias::new("content_type"),
            Alias::new("size"),
            Alias::new("path"),
            Alias::new("legacy"),
            Alias::new("created_at"),
        ]);
        for values in chunk {
            insert.values_panic(values.clone());
        }
        conn.execute(&insert).await?;
    }
    Ok(added)
}

/// Внутренний номер карточки не зависит от номера заказа, клиента и серийного номера.
pub fn device_id() -> Result<String, DbErr> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| DbErr::Custom(e.to_string()))?;
    Ok(hex::encode(bytes))
}

/// Сохраняем исходную строку в заказе. Ограничиваем только индекс, чтобы длинная запись
/// старой программы не превысила допустимый размер ключа PostgreSQL.
pub fn device_serial_key(serial: &str) -> String {
    mw_domain::search::normalize_search(serial)
        .chars()
        .take(256)
        .collect()
}

/// И при обновлении, и при импорте одноимённые аппараты остаются независимыми.
pub async fn devices(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    use sea_orm::sea_query::{Alias, Expr, ExprTrait, Order, Query};
    let a = Alias::new;
    let mut last = None::<i64>;
    loop {
        let mut q = Query::select();
        q.columns([a("id"), a("serial")])
            .from(a("orders"))
            .and_where(
                Expr::col(a("id")).not_in_subquery(
                    Query::select()
                        .column(a("order_id"))
                        .from(a("order_devices"))
                        .to_owned(),
                ),
            )
            .order_by(a("id"), Order::Asc)
            .limit(256);
        if let Some(id) = last {
            q.and_where(Expr::col(a("id")).gt(id));
        }
        let rows = db.query_all(&q).await?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut devices = Query::insert();
        devices.into_table(a("devices")).columns([a("id")]);
        let mut links = Query::insert();
        links
            .into_table(a("order_devices"))
            .columns([a("order_id"), a("device_id")]);
        let mut serials = Query::insert();
        serials.into_table(a("device_serials")).columns([
            a("order_id"),
            a("serial_key"),
            a("serial"),
        ]);
        let mut any_serial = false;
        for row in rows {
            let id: i64 = row.try_get_by_index(0)?;
            let serial: String = row.try_get_by_index(1)?;
            let device = device_id()?;
            devices
                .values([device.clone().into()])
                .map_err(|e| DbErr::Migration(e.to_string()))?;
            links
                .values([id.into(), device.into()])
                .map_err(|e| DbErr::Migration(e.to_string()))?;
            let key = device_serial_key(&serial);
            if !key.is_empty() {
                serials
                    .values([id.into(), key.into(), serial.trim().into()])
                    .map_err(|e| DbErr::Migration(e.to_string()))?;
                any_serial = true;
            }
            last = Some(id);
        }
        db.execute(&devices).await?;
        db.execute(&links).await?;
        if any_serial {
            db.execute(&serials).await?;
        }
    }
}

//! Предварительное распределение свободных позиций. Подтверждение заново строит
//! тот же список под блокировкой записи. Клиент передаёт только выбор групп.
use std::collections::{BTreeMap, HashMap, HashSet};

use mw_db::entity::{stock_category, stock_item};
use mw_domain::permission::Permission;
use mw_domain::search::normalize_search;
use mw_domain::stock::{StockNameParts, display_name};
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{Expr, ExprTrait};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{NewStockCategory, categories};
use crate::audit::write_audit_batch;
use crate::{Actor, Core, CoreError, NewAuditEntry};

#[derive(Debug, Clone, Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockDistribution {
    pub token: String,
    pub uncategorized: u64,
    pub groups: Vec<StockDistributionGroup>,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockDistributionGroup {
    /// Номер первой позиции группы в этом просмотре.
    pub id: i64,
    pub device_type: String,
    pub part_type: String,
    /// Уже существующая ветка по обоим полям, если есть.
    #[schema(required = true)]
    pub category_id: Option<i64>,
    pub items: Vec<StockDistributionItem>,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockDistributionItem {
    pub id: i64,
    pub version: i64,
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockDistributionRequest {
    pub token: String,
    pub targets: Vec<StockDistributionTarget>,
}

#[derive(Debug, Clone, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockDistributionTarget {
    pub group_id: i64,
    /// Указанная вручную категория. При отсутствии — предложенный путь.
    pub category_id: Option<i64>,
}

type Branches = HashMap<(Option<i64>, String), i64>;

fn validate_access(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::StockView)?;
    actor.require(Permission::StockEdit)
}

async fn preview(conn: &impl ConnectionTrait) -> Result<(StockDistribution, Branches), CoreError> {
    use stock_item::Column as C;
    let mut digest = Sha256::new();
    let mut branches = Branches::new();
    for c in stock_category::Entity::find()
        .order_by_asc(stock_category::Column::Id)
        .all(conn)
        .await?
    {
        digest.update(c.id.to_be_bytes());
        digest.update(c.version.to_be_bytes());
        digest.update(c.parent_id.unwrap_or_default().to_be_bytes());
        digest.update((c.name.len() as u64).to_be_bytes());
        digest.update(c.name.as_bytes());
        branches.insert((c.parent_id, normalize_search(&c.name)), c.id);
    }
    digest.update(b"stock-items");
    let rows = stock_item::Entity::find()
        .select_only()
        .columns([
            C::Id,
            C::Version,
            C::Name,
            C::DeviceType,
            C::PartType,
            C::Brand,
            C::Model,
            C::Color,
        ])
        .filter(C::DeletedAt.is_null())
        .filter(C::CategoryId.is_null())
        .order_by_asc(C::Id)
        .into_tuple::<(i64, i64, String, String, String, String, String, String)>()
        .all(conn)
        .await?;
    let uncategorized = rows.len() as u64;
    let mut groups = BTreeMap::new();
    for (id, version, name, device_type, part_type, brand, model, color) in rows {
        digest.update(id.to_be_bytes());
        digest.update(version.to_be_bytes());
        let device = device_type.trim();
        let part = part_type.trim();
        if categories::validate_name(device).is_err() || categories::validate_name(part).is_err() {
            continue;
        }
        let root = normalize_search(device);
        let leaf = normalize_search(part);
        let category_id = branches
            .get(&(None, root.clone()))
            .and_then(|parent| branches.get(&(Some(*parent), leaf.clone())))
            .copied();
        let g = groups
            .entry((root, leaf))
            .or_insert_with(|| StockDistributionGroup {
                id,
                device_type: device.to_owned(),
                part_type: part.to_owned(),
                category_id,
                items: Vec::new(),
            });
        let parts = StockNameParts {
            device_type: &device_type,
            part_type: &part_type,
            brand: &brand,
            model: &model,
            color: &color,
        };
        g.items.push(StockDistributionItem {
            id,
            version,
            display_name: display_name(&name, &parts, id),
        });
    }
    Ok((
        StockDistribution {
            token: hex::encode(digest.finalize()),
            uncategorized,
            groups: groups.into_values().collect(),
        },
        branches,
    ))
}

impl Core {
    pub async fn stock_distribution(&self, actor: &Actor) -> Result<StockDistribution, CoreError> {
        validate_access(actor)?;
        Ok(preview(&self.db).await?.0)
    }

    pub async fn distribute_stock(
        &self,
        actor: &Actor,
        request: StockDistributionRequest,
    ) -> Result<(), CoreError> {
        validate_access(actor)?;
        let tx = self.begin_write().await?;
        let (snapshot, mut branches) = preview(&tx).await?;
        if snapshot.token != request.token {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "token",
                "stale",
                "Состав склада или категории изменились. Обновите список перед распределением.",
            )]));
        }
        let existing: HashSet<_> = branches.values().copied().collect();
        let mut groups: HashMap<_, _> = snapshot.groups.into_iter().map(|g| (g.id, g)).collect();
        let invalid = || CoreError::Validation(vec![FieldError::new("targets", "invalid")]);
        if request.targets.is_empty() {
            return Err(invalid());
        }
        let now = self.now();
        let mut assignments: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for target in request.targets {
            let group = groups.remove(&target.group_id).ok_or_else(invalid)?;
            let id = if let Some(id) = target.category_id {
                if !existing.contains(&id) {
                    return Err(invalid());
                }
                id
            } else {
                let mut parent_id = None;
                for name in [group.device_type, group.part_type] {
                    let key = (parent_id, normalize_search(&name));
                    let id = if let Some(id) = branches.get(&key) {
                        *id
                    } else {
                        let new = NewStockCategory { parent_id, name };
                        let created = categories::insert_validated(&tx, actor, now, new).await?;
                        branches.insert(key, created.id);
                        created.id
                    };
                    parent_id = Some(id);
                }
                parent_id.ok_or_else(invalid)?
            };
            assignments
                .entry(id)
                .or_default()
                .extend(group.items.into_iter().map(|item| item.id));
        }
        // Версии и состав уже сверены под блокировкой писателя. Меняем только
        // категорию, сохраняя поисковые ключи, остатки и размещение. На строку
        // журнала нужно 9 параметров, на пакет — до 900.
        use stock_item::Column as C;
        for (category, ids) in assignments {
            for batch in ids.chunks(100) {
                let result = stock_item::Entity::update_many()
                    .col_expr(C::CategoryId, Expr::value(category))
                    .col_expr(C::UpdatedAt, Expr::value(now))
                    .col_expr(C::Version, Expr::col(C::Version).add(1))
                    .filter(C::Id.is_in(batch.iter().copied()))
                    .filter(C::CategoryId.is_null())
                    .filter(C::DeletedAt.is_null())
                    .exec(&tx)
                    .await?;
                if result.rows_affected != batch.len() as u64 {
                    return Err(invalid());
                }
                let entries = batch.iter().map(|id| NewAuditEntry {
                    action: "stock.updated",
                    stock_item_id: Some(*id),
                    order_id: None,
                    client_id: None,
                    summary: "Изменено: категория (распределение)".into(),
                    details: Some(serde_json::json!({"changes":{"category_id":[null, category]}})),
                });
                write_audit_batch(&tx, now, actor, entries).await?;
            }
        }
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(())
    }
}

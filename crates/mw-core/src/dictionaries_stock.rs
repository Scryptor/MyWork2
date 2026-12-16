//! Общие с заказами справочники. Выбор склада независим от выбора заказов.

use mw_db::entity::{stock_compatibility, stock_item};
use mw_domain::dictionary::DictionaryKind;
use mw_domain::search::normalize_search;
use mw_domain::stock::{StockNameParts, display_name};
use mw_domain::validation::FieldError;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, QueryTrait,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Actor, Core, CoreError, EditVia, StockItemPatch};

/// Позиции, которые изменит замена значения в справочнике.
#[derive(Debug, Clone, Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DictionaryStockPreview {
    /// Значение в справочнике на момент просмотра.
    pub from: String,
    /// Только неудалённые позиции, где действительно изменится текст.
    pub items: Vec<DictionaryStockMatch>,
    /// Передать в stock_preview при подтверждении замены на складе.
    pub token: String,
}

/// Позиция в предварительном просмотре замены.
#[derive(Debug, Clone, Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DictionaryStockMatch {
    pub id: i64,
    pub version: i64,
    pub display_name: String,
}

fn unsupported() -> CoreError {
    CoreError::Validation(vec![FieldError::new("stock_preview", "unsupported")])
}

pub(crate) async fn preview(
    conn: &impl ConnectionTrait,
    id: i64,
    kind: DictionaryKind,
    from: &str,
    to: &str,
) -> Result<DictionaryStockPreview, CoreError> {
    use stock_item::Column as C;
    if !matches!(
        kind,
        DictionaryKind::DeviceType | DictionaryKind::Brand | DictionaryKind::Color
    ) {
        return Err(unsupported());
    }
    let key = normalize_search(from);
    let mut select = stock_item::Entity::find().filter(C::DeletedAt.is_null());
    if kind == DictionaryKind::Brand {
        use stock_compatibility::Column as D;
        let extra = stock_compatibility::Entity::find()
            .select_only()
            .column(D::StockItemId)
            .filter(D::BrandKey.eq(key.clone()))
            .filter(D::Brand.ne(to))
            .into_query();
        select = select.filter(
            Condition::any()
                .add(
                    Condition::all()
                        .add(C::BrandKey.eq(key.clone()))
                        .add(C::Brand.ne(to)),
                )
                .add(C::Id.in_subquery(extra)),
        );
    }
    // Не загружаем примечания, индекс поиска и остатки. Ключ поля сравниваем так же, как у заказов.
    let rows = select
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
        .order_by_asc(C::Id)
        .into_tuple::<(i64, i64, String, String, String, String, String, String)>()
        .all(conn)
        .await?;
    let mut items = Vec::new();
    for (id, version, name, device_type, part_type, brand, model, color) in rows {
        let applies = match kind {
            DictionaryKind::DeviceType => {
                device_type != to && normalize_search(&device_type) == key
            }
            DictionaryKind::Brand => true, // Обе разновидности пар уже проверены в SQL.
            DictionaryKind::Color => color != to && normalize_search(&color) == key,
            _ => return Err(unsupported()),
        };
        if applies && !key.is_empty() {
            items.push(DictionaryStockMatch {
                id,
                version,
                display_name: display_name(
                    &name,
                    &StockNameParts {
                        device_type: &device_type,
                        part_type: &part_type,
                        brand: &brand,
                        model: &model,
                        color: &color,
                    },
                    id,
                ),
            });
        }
    }
    // Включаем и исходное написание. Список мог измениться между просмотром и подтверждением.
    let mut digest = Sha256::new();
    digest.update(serde_json::json!([id, kind, from, to]).to_string());
    for item in &items {
        digest.update(item.id.to_be_bytes());
        digest.update(item.version.to_be_bytes());
    }
    Ok(DictionaryStockPreview {
        from: from.to_owned(),
        items,
        token: hex::encode(digest.finalize()),
    })
}

impl DictionaryStockPreview {
    pub(crate) async fn apply(
        self,
        core: &Core,
        tx: &DatabaseTransaction,
        actor: &Actor,
        kind: DictionaryKind,
        to: &str,
        token: &str,
    ) -> Result<u64, CoreError> {
        if self.token != token {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "stock_preview",
                "stale",
                "Список позиций изменился. Проверьте его ещё раз.",
            )]));
        }
        let key = normalize_search(&self.from);
        let patch = |current: &stock_item::Model, pairs: &[crate::StockCompatibleDevice]| {
            let mut patch = StockItemPatch::default();
            match kind {
                DictionaryKind::DeviceType => patch.device_type = Some(to.to_owned()),
                DictionaryKind::Color => patch.color = Some(to.to_owned()),
                DictionaryKind::Brand => {
                    if current.brand_key == key {
                        patch.brand = Some(to.to_owned());
                    }
                    let mut devices = pairs.to_vec();
                    for d in &mut devices {
                        if normalize_search(&d.brand) == key {
                            d.brand = to.to_owned();
                        }
                    }
                    patch.compatibility = Some(devices);
                }
                _ => {}
            }
            patch
        };
        let mut changed = 0;
        for item in self.items {
            let (_, edited) = core
                .update_stock_item_with(
                    tx,
                    actor,
                    item.id,
                    item.version,
                    patch,
                    Some(EditVia::Dictionary),
                )
                .await?;
            changed += u64::from(edited);
        }
        Ok(changed)
    }
}

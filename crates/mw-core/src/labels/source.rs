//! Перепроверяем первичные данные внутри транзакции выдачи. Рендер в эту транзакцию не входит.
use super::*;
use crate::{auth::sessions::token_hash, stock::racks};
use mw_db::entity::{
    attachment, client, document_template, order, service_point, stock_item, stock_place,
    stock_rack,
};
use mw_domain::{documents::DocumentKind, stock_place::cell_code};
use sea_orm::QueryOrder;
use std::collections::{BTreeMap, HashSet};

impl LabelSource {
    pub(super) fn probe(&self) -> bool {
        matches!(self, Self::Form{spec} if spec.template=="probe")
    }

    pub(super) fn access(&self, actor: &Actor, printing: bool) -> Result<()> {
        match self {
            Self::Form { .. } if self.probe() => actor.require(Permission::LabelsManage),
            Self::Form { .. } if !printing => actor.require_any(USE),
            Self::Form { .. } | Self::Orders { .. } => actor.require(Permission::LabelsPrint),
            Self::Cells { .. } | Self::Stock { .. } => {
                actor.require(Permission::LabelsPrint)?;
                actor.require(Permission::StockView)
            }
        }
    }
}

impl Core {
    pub(super) async fn label_stamp(
        &self,
        db: &impl ConnectionTrait,
        source: &LabelSource,
    ) -> Result<String> {
        let mut points = HashSet::<i64>::new();
        let (kind, data) = match source {
            LabelSource::Form { .. } => return Ok(String::new()),
            LabelSource::Stock {
                item_id,
                place,
                price,
                ..
            } => {
                let item = stock_item::Entity::find_by_id(*item_id)
                    .filter(stock_item::Column::DeletedAt.is_null())
                    .one(db)
                    .await?
                    .ok_or_else(|| not_found("позиция", *item_id))?;
                if let Some(code) = place {
                    let places = stock_place::Entity::find()
                        .filter(stock_place::Column::StockItemId.eq(*item_id))
                        .all(db)
                        .await?;
                    let racks = stock_rack::Entity::find()
                        .filter(stock_rack::Column::Id.is_in(places.iter().map(|p| p.rack_id)))
                        .all(db)
                        .await?;
                    if !places.iter().any(|p| {
                        racks.iter().any(|r| {
                            r.id == p.rack_id
                                && cell_code(&r.code, racks::grid(r), p.shelf, p.cell) == *code
                        })
                    }) {
                        return Err(invalid("Позиции нет в выбранной ячейке"));
                    }
                }
                let currency = if price.is_some() {
                    Some(crate::settings::load(db).await?.currency_symbol)
                } else {
                    None
                };
                return Ok(token_hash(&encode(&(item.version, currency))?));
            }
            LabelSource::Orders { order_ids, .. } => {
                let rows = order::Entity::find()
                    .filter(order::Column::Id.is_in(order_ids.iter().copied()))
                    .filter(order::Column::DeletedAt.is_null())
                    .order_by_asc(order::Column::Id)
                    .all(db)
                    .await?;
                if rows.len() != order_ids.len() {
                    return Err(invalid("Заказ удалён или не найден"));
                }
                let ids: HashSet<_> = rows.iter().map(|r| r.client_id).collect();
                let clients = client::Entity::find()
                    .filter(client::Column::Id.is_in(ids.iter().copied()))
                    .filter(client::Column::DeletedAt.is_null())
                    .order_by_asc(client::Column::Id)
                    .all(db)
                    .await?;
                if clients.len() != ids.len() {
                    return Err(invalid("Клиент заказа недоступен"));
                }
                let versions: Vec<_> = clients.into_iter().map(|c| (c.id, c.version)).collect();
                let devices: BTreeMap<_, _> = crate::orders::devices::references(db, order_ids)
                    .await?
                    .into_iter()
                    .collect();
                let sums = crate::orders::payment_sums_by_order(db, order_ids).await?;
                let orders: Vec<_> = rows
                    .into_iter()
                    .map(|r| {
                        points.extend(r.service_point_id);
                        (
                            r.id,
                            r.version,
                            r.client_id,
                            r.service_point_id,
                            r.status_token,
                            sums.get(&r.id).map(|s| (s.paid, s.prepayment)),
                        )
                    })
                    .collect();
                (DocumentKind::Sticker, encode(&(orders, versions, devices))?)
            }
            LabelSource::Cells { rack_id, .. } => {
                let r = racks::load(db, *rack_id).await?;
                points.extend(r.service_point_id);
                (
                    DocumentKind::CellSticker,
                    encode(&(
                        r.code,
                        r.label,
                        r.shelves,
                        r.cells_per_shelf,
                        r.service_point_id,
                    ))?,
                )
            }
        };
        let offices: Vec<_> = service_point::Entity::find()
            .filter(service_point::Column::Id.is_in(points))
            .order_by_asc(service_point::Column::Id)
            .all(db)
            .await?
            .into_iter()
            .map(|r| (r.id, r.name, r.address, r.hours, r.phone, r.archived))
            .collect();
        let template = document_template::Entity::find_by_id(kind.as_str().to_owned())
            .one(db)
            .await?
            .map(|r| r.version);
        let logo = attachment::Entity::find()
            .filter(attachment::Column::Kind.eq(crate::attachments::LOGO_KIND))
            .one(db)
            .await?
            .map(|m| m.id);
        let settings = crate::settings::load(db).await?;
        Ok(token_hash(&encode(&(
            data,
            offices,
            template,
            logo,
            settings,
            self.now().date(),
        ))?))
    }
}

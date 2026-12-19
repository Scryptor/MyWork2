//! Одиночная запись и защита от повторной отправки команд склада.
//! Проверка прежнего результата и запись нового идут под одной блокировкой.
use chrono::NaiveDateTime;
use mw_db::entity::{stock_entry_request as request, stock_offer, user};
use mw_domain::permission::{
    Permission::{StockCreate, StockView},
    PermissionSet,
};
use mw_domain::validation::FieldError;
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, SelectExt, Set};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use ts_rs::TS;
use utoipa::ToSchema;

use super::{NewStockItem, StockItemRef, StockOfferLink, items::insert_item};
use crate::auth::{
    sessions::{actor_for, current_permissions},
    signs_in_condition,
};
use crate::{Actor, Core, CoreError, attachments::valid_key, import::legacy_stock_state_in};

/// Версия предложения, выбранного при создании позиции.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockOfferRef {
    pub id: i64,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StockEntryCommand {
    pub item: NewStockItem,
    /// Пропуск — создать без связи с предложением.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub offer: Option<StockOfferRef>,
    #[schema(min_length = 1, max_length = 64, pattern = "^[A-Za-z0-9-]+$")]
    pub request_key: String,
    /// Подтверждение закрытия отложенного переноса конкретного старого склада.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub acknowledged_import_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockEntryResult {
    pub id: i64,
}

/// За время ожидания писателя сотрудник мог потерять доступ или сменить роль.
/// Новых прав поверх тех, с которыми пришёл запрос, не выдаём.
pub(super) async fn current_actor(
    tx: &DatabaseTransaction,
    actor: &Actor,
) -> Result<Actor, CoreError> {
    let Some(id) = actor.user_id() else {
        return Ok(actor.clone());
    };
    let user = user::Entity::find_by_id(id)
        .filter(signs_in_condition())
        .one(tx)
        .await?
        .ok_or(CoreError::Unauthenticated)?;
    let current = current_permissions(tx, user.role_id).await?;
    let mut permissions = PermissionSet::empty();
    for p in actor.permissions().iter().filter(|&p| current.contains(p)) {
        permissions.insert(p);
    }
    Ok(actor_for(&user, permissions))
}

pub(super) fn check_import(
    pending: Option<i64>,
    acknowledged: Option<i64>,
) -> Result<(), CoreError> {
    if pending.is_some() && pending != acknowledged {
        return Err(CoreError::Validation(vec![FieldError::with_message(
            "acknowledged_import_id",
            "required",
            "После добавления позиций перенести старый склад отдельно уже нельзя. Подтвердите добавление позиций.",
        )]));
    }
    Ok(())
}

/// SQLite принимает нулевой символ, а PostgreSQL не сможет сохранить такой
/// текст ни при добавлении, ни при последующем переносе базы.
fn check_item_text(item: &NewStockItem) -> Result<(), CoreError> {
    let fields = [
        ("name", &item.name),
        ("part_type", &item.part_type),
        ("device_type", &item.device_type),
        ("brand", &item.brand),
        ("model", &item.model),
        ("color", &item.color),
        ("note", &item.note),
    ];
    let devices = item.compatibility.iter().flat_map(|device| {
        [
            ("compatibility", &device.brand),
            ("compatibility", &device.model),
        ]
    });
    for (field, text) in fields.into_iter().chain(devices) {
        if text.contains('\0') {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                field,
                "invalid",
                "Удалите нулевой символ из текста",
            )]));
        }
    }
    Ok(())
}

/// Отпечаток типизированного содержимого без ключа и автора. При объединении
/// сотрудников автор меняется вместе с остальными ссылками на пользователя.
pub(super) struct Request {
    key: String,
    user_id: Option<i64>,
    kind: &'static str,
    fingerprint: String,
}

impl Request {
    pub(super) fn new(
        actor: &Actor,
        key: String,
        kind: &'static str,
        fields: impl Serialize,
    ) -> Result<Self, CoreError> {
        if !valid_key(&key) {
            return Err(CoreError::Validation(vec![FieldError::new(
                "request_key",
                "invalid",
            )]));
        }
        let data = serde_json::to_vec(&fields)
            .map_err(|_| CoreError::Internal("Не удалось проверить команду склада".into()))?;
        Ok(Self {
            key,
            user_id: actor.user_id(),
            kind,
            fingerprint: hex::encode(Sha256::digest(data)),
        })
    }

    pub(super) async fn previous<T: DeserializeOwned>(
        &self,
        tx: &DatabaseTransaction,
    ) -> Result<Option<T>, CoreError> {
        let Some(old) = request::Entity::find_by_id(&self.key).one(tx).await? else {
            return Ok(None);
        };
        if old.user_id != self.user_id
            || old.kind != self.kind
            || old.fingerprint != self.fingerprint
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "request_key",
                "duplicate",
            )]));
        }
        let result = serde_json::from_str(&old.result_json).map_err(|_| {
            CoreError::Internal("Не удалось прочитать сохранённый результат команды склада".into())
        })?;
        Ok(Some(result))
    }

    pub(super) async fn save(
        self,
        tx: &DatabaseTransaction,
        now: NaiveDateTime,
        result: &impl Serialize,
    ) -> Result<(), CoreError> {
        let result_json = serde_json::to_string(result).map_err(|_| {
            CoreError::Internal("Не удалось сохранить результат команды склада".into())
        })?;
        request::Entity::insert(request::ActiveModel {
            request_key: Set(self.key),
            user_id: Set(self.user_id),
            kind: Set(self.kind.to_owned()),
            fingerprint: Set(self.fingerprint),
            result_json: Set(result_json),
            created_at: Set(now),
        })
        .exec_without_returning(tx)
        .await?;
        Ok(())
    }
}

impl Core {
    /// Новая позиция с необязательной привязкой к свободному предложению.
    pub async fn create_stock_entry(
        &self,
        actor: &Actor,
        cmd: StockEntryCommand,
    ) -> Result<StockEntryResult, CoreError> {
        let StockEntryCommand {
            item,
            offer,
            request_key,
            acknowledged_import_id,
        } = cmd;
        let tx = self.begin_write().await?;
        let actor = current_actor(&tx, actor).await?;
        actor.require(StockView)?;
        actor.require(StockCreate)?;
        let request = Request::new(
            &actor,
            request_key,
            "entry",
            (&item, offer, acknowledged_import_id),
        )?;
        if let Some(result) = request.previous(&tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        check_item_text(&item)?;
        if let Some(selected) = offer {
            use stock_offer::Column as C;
            // Не различаем скрытое, уже связанное и устаревшее предложение.
            if !stock_offer::Entity::find_by_id(selected.id)
                .filter(C::Version.eq(selected.version))
                .filter(C::Hidden.eq(false))
                .filter(C::StockItemId.is_null())
                .exists(&tx)
                .await?
            {
                return Err(CoreError::Validation(vec![FieldError::with_message(
                    "offer",
                    "stale",
                    "Предложение изменилось или недоступно. Выберите его заново.",
                )]));
            }
        }
        let state = legacy_stock_state_in(&tx).await?;
        check_import(
            state.import_id.filter(|_| state.available),
            acknowledged_import_id,
        )?;
        let now = self.now();
        let item = insert_item(&tx, &actor, now, item).await?;
        if let Some(selected) = offer {
            self.set_stock_offer_link_in(
                &tx,
                &actor,
                selected.id,
                StockOfferLink {
                    version: selected.version,
                    target: Some(StockItemRef {
                        id: item.id,
                        version: item.version,
                    }),
                },
            )
            .await?;
        }
        let result = StockEntryResult { id: item.id };
        request.save(&tx, now, &result).await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(result)
    }
}

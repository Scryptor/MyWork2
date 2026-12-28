use chrono::{SubsecRound, Timelike};
use mw_db::entity::{attachment, order, service_point, status};
use mw_domain::barcode::order_barcode;
use mw_domain::money::Money;
use mw_domain::pattern::validate_pattern;
use mw_domain::payment::{PaymentStage, money_in_range};
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, NotSet, QueryFilter, QueryOrder,
    Set,
};
use serde_json::json;

use super::handoff_write::record;
use super::handoffs::with_handoffs;
use super::master::{available_master, master_unavailable, require_master_assignment};
use super::payments::{PaymentRow, insert_payment, payment_details, received_by_of};
use super::types::warranty_columns;
use crate::attachments::valid_key;
use crate::audit::write_audit_id;
use crate::clients::{find_live, insert_client};
use crate::money_text::MoneyText;
use crate::search_index::{order_search_text, set_order_keys};
use crate::{Actor, ClientRef, Core, CoreError, HandoffKind, NewAuditEntry, NewOrder, Order};

fn trimmed(s: &str) -> String {
    s.trim().to_owned()
}

async fn default_status_id(conn: &impl ConnectionTrait) -> Result<Option<i64>, CoreError> {
    for kind in [StatusKind::Diagnostics, StatusKind::Open] {
        let found = status::Entity::find()
            .filter(status::Column::Kind.eq(kind.as_str()))
            .filter(status::Column::Archived.eq(false))
            .filter(status::Column::WarrantyIntake.eq(false))
            .order_by_asc(status::Column::SortOrder)
            .order_by_asc(status::Column::Id)
            .one(conn)
            .await?;
        if let Some(s) = found {
            return Ok(Some(s.id));
        }
    }
    Ok(None)
}

impl Core {
    /// Список действующих заказов доступен каждому вошедшему пользователю. Несколько приёмов
    /// могут дать один сигнал: подписчик перечитывает свой список со своими фильтрами и правами.
    pub fn subscribe_order_creations(&self, _actor: &Actor) -> tokio::sync::watch::Receiver<()> {
        self.order_creations.subscribe()
    }

    /// Приём устройства: клиент, заказ, штрихкод и запись журнала в одной транзакции.
    /// Повтор с тем же `request_key` возвращает уже созданный заказ.
    pub async fn create_order(&self, actor: &Actor, new: NewOrder) -> Result<Order, CoreError> {
        self.create_order_marked(actor, new).await.map(|(o, _)| o)
    }

    /// То же, что `create_order`, плюс признак повтора: `true`, если вернулся заказ,
    /// созданный раньше с тем же `request_key`.
    pub async fn create_order_marked(
        &self,
        actor: &Actor,
        new: NewOrder,
    ) -> Result<(Order, bool), CoreError> {
        actor.require(Permission::OrdersCreate)?;
        if new.device.as_ref().is_some_and(|s| s.warranty) {
            actor.require(Permission::OrdersEdit)?;
            if new.request_key.is_none() {
                return Err(CoreError::Validation(vec![FieldError::required(
                    "request_key",
                )]));
            }
        }
        if new.received_at.is_some() {
            actor.require(Permission::OrderDatesEdit)?;
        }
        if new.prepayment > Money::ZERO {
            actor.require(Permission::Cash)?;
            if new.request_key.is_none() {
                return Err(CoreError::Validation(vec![FieldError::required(
                    "request_key",
                )]));
            }
        }
        for (field, key) in [
            ("request_key", &new.request_key),
            ("attachment_draft", &new.attachment_draft),
        ] {
            if key.as_deref().is_some_and(|k| !valid_key(k)) {
                return Err(CoreError::Validation(vec![FieldError::new(
                    field, "invalid",
                )]));
            }
        }
        let key = new.request_key.clone();
        let selection = new.device.clone();
        let result = self.create_order_once(actor, new).await;
        // Связь с БД могла прерваться при подтверждении уже записанного приёма.
        if let (Err(CoreError::Db(_)), Some(key)) = (&result, key) {
            let tx = crate::core::read_snapshot(&self.db).await?;
            let found = Self::order_by_request_key(&tx, &key).await?;
            tx.rollback().await?;
            if let Some(order) = found {
                super::devices::warranty::check_replay(selection.as_ref(), &order)?;
                return Ok((order, true));
            }
        }
        result
    }

    /// Заказ по ключу приёма. Удалённый заказ держит ключ: повтор не возвращает его
    /// и не создаёт новый, а просит начать приём заново.
    async fn order_by_request_key(
        conn: &impl ConnectionTrait,
        key: &str,
    ) -> Result<Option<Order>, CoreError> {
        let found = order::Entity::find()
            .filter(order::Column::RequestKey.eq(key))
            .one(conn)
            .await?;
        match found {
            Some(m) if m.deleted_at.is_some() => {
                Err(CoreError::Validation(vec![FieldError::with_message(
                    "request_key",
                    "invalid",
                    "Этот приём уже был удалён — начните новый",
                )]))
            }
            Some(m) => with_handoffs(conn, m.into()).await.map(Some),
            None => Ok(None),
        }
    }

    async fn create_order_once(
        &self,
        actor: &Actor,
        new: NewOrder,
    ) -> Result<(Order, bool), CoreError> {
        let tx = self.begin_write().await?;
        // Первый запрос мог перенести все фото из черновика, пока второй ждал
        // блокировку. Ищем повтор внутри транзакции до проверки вложений.
        if let Some(key) = new.request_key.as_deref()
            && let Some(found) = Self::order_by_request_key(&tx, key).await?
        {
            super::devices::warranty::check_replay(new.device.as_ref(), &found)?;
            tx.commit().await?;
            return Ok((found, true));
        }
        if new.master_user_id.is_some() {
            require_master_assignment(actor, None, new.master_user_id)?;
        }
        let required = self.settings().intake_required_fields;
        let device_type = trimmed(&new.device_type);
        let brand = trimmed(&new.brand);
        let model = trimmed(&new.model);
        let malfunction = trimmed(&new.malfunction);
        let device_pattern = trimmed(&new.device_pattern);

        let mut errors: Vec<FieldError> = Vec::new();
        if required {
            for (field, value) in [
                ("device_type", &device_type),
                ("brand", &brand),
                ("model", &model),
                ("malfunction", &malfunction),
            ] {
                if value.is_empty() {
                    errors.push(FieldError::required(field));
                }
            }
        }
        for (field, value) in [
            ("estimate_from", new.estimate_from),
            ("estimate_to", new.estimate_to),
            ("prepayment", Some(new.prepayment)),
        ] {
            if value.is_some_and(|v| !money_in_range(v)) {
                errors.push(FieldError::new(field, "out_of_range"));
            }
        }
        if let (Some(from), Some(to)) = (new.estimate_from, new.estimate_to)
            && from > to
        {
            errors.push(FieldError::new("estimate_to", "estimate_range"));
        }
        if let Err(message) = validate_pattern(&device_pattern) {
            errors.push(FieldError::with_message(
                "device_pattern",
                "invalid",
                message,
            ));
        }
        let mut discount = Money::ZERO;
        let mut discount_bps = None;
        match &new.client {
            ClientRef::Existing(id) => {
                if let Some(client) = find_live(&tx, *id).await? {
                    discount = Money::from_kopecks(client.discount);
                    discount_bps = client.discount_bps;
                } else {
                    errors.push(FieldError::new("client_id", "invalid"));
                }
            }
            ClientRef::New(c) => {
                if let Err(e) = crate::clients::validate_client(&c.full_name, &c.phones) {
                    errors.extend(e);
                }
            }
        }
        if let Some(id) = new.service_point_id {
            let ok = service_point::Entity::find_by_id(id)
                .one(&tx)
                .await?
                .is_some_and(|p| !p.archived);
            if !ok {
                errors.push(FieldError::new("service_point_id", "invalid"));
            }
        }
        let master = match new.master_user_id {
            Some(id) => available_master(&tx, id).await?.unwrap_or_else(|| {
                errors.push(master_unavailable("master_user_id"));
                String::new()
            }),
            None => String::new(),
        };
        let now = self.now();
        let received_at = new.received_at.map_or(now, |at| at.trunc_subsecs(0));
        let warranty = new.device.as_ref().is_some_and(|s| s.warranty);
        let status_id = if warranty {
            // Назначение скидки на прежнем ремонте не должно образовать отрицательную цену.
            discount = Money::ZERO;
            discount_bps = None;
            super::devices::warranty::intake_status(&tx, &new, received_at).await?
        } else {
            if let Some(selected) = &new.device
                && let Some(id) = selected.related_order_id
            {
                super::devices::warranty::check_source(&tx, selected, id, received_at).await?;
            }
            match new.status_id {
                Some(id) => {
                    let ok = status::Entity::find_by_id(id)
                        .one(&tx)
                        .await?
                        .is_some_and(|s| {
                            !s.archived
                                && !s.warranty_intake
                                && s.kind != StatusKind::Issued.as_str()
                        });
                    if !ok {
                        errors.push(FieldError::new("status_id", "invalid"));
                    }
                    id
                }
                None => match default_status_id(&tx).await? {
                    Some(id) => id,
                    None => {
                        errors.push(FieldError::new("status_id", "invalid"));
                        0
                    }
                },
            }
        };
        if !money_in_range(discount) {
            errors.push(FieldError::with_message(
                "discount_rule",
                "out_of_range",
                "Проверьте размер скидки в карточке клиента",
            ));
        }
        if !errors.is_empty() {
            return Err(CoreError::Validation(errors));
        }

        if let Some(checklist) = &new.checklist {
            checklist
                .check(
                    self,
                    &tx,
                    "checklist",
                    crate::checklists::PhotoOwner::Draft(new.attachment_draft.as_deref()),
                )
                .await?;
        }
        if received_at.with_second(0) > now.with_second(0) {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "received_at",
                "future",
                "Время приёма не может быть в будущем",
            )]));
        }
        let client_id = match new.client {
            ClientRef::Existing(id) => id,
            ClientRef::New(c) => insert_client(&tx, now, c).await?.id,
        };
        let prepayment = new.prepayment.kopecks();
        let serial = trimmed(&new.serial);
        let serial_kind = new.serial_kind.filter(|_| !serial.is_empty());
        let (warranty_text, warranty_days, warranty_months) = warranty_columns(&new.warranty);
        let inserted = order::ActiveModel {
            id: NotSet,
            client_id: Set(client_id),
            partner_order_number: Set(super::partner_order_number(new.partner_order_number)),
            partner_order_number_key: Set(String::new()),
            service_point_id: Set(new.service_point_id),
            pickup_point_id: Set(None),
            storage_rack_id: Set(None),
            storage_shelf: Set(None),
            storage_cell: Set(None),
            status_id: Set(status_id),
            status_token: Set(Some(crate::orders::new_status_token()?)),
            received_at: Set(received_at),
            issued_at: Set(None),
            legacy_issue: Set(false),
            settlement_kind: NotSet,
            settlement_waiver: NotSet,
            settlement_debt: NotSet,
            settlement_paid: NotSet,
            settlement_payment_id: NotSet,
            settlement_buyout: NotSet,
            settlement_reason: NotSet,
            settlement_decision_id: NotSet,
            settlement_history: NotSet,
            settlement_snapshot: NotSet,
            prepaid_at: Set(None),
            device_type: Set(device_type),
            brand: Set(brand),
            model: Set(model),
            serial: Set(serial),
            serial_kind: Set(super::types::serial_kind_code(serial_kind)),
            color: Set(trimmed(&new.color)),
            device_password: Set(trimmed(&new.device_password)),
            device_pattern: Set(device_pattern),
            completeness: Set(trimmed(&new.completeness)),
            device_condition: Set(trimmed(&new.device_condition)),
            client_part: Set(new.client_part.as_deref().map(trimmed)),
            client_part_pending: Set(false),
            checklist: Set(new
                .checklist
                .as_ref()
                .map(|c| c.snapshot(actor, now))
                .transpose()?),
            outgoing_checklist: Set(None),
            malfunction: Set(malfunction),
            work_done: Set(String::new()),
            internal_comment: Set(trimmed(&new.internal_comment)),
            master: Set(master),
            barcode: Set(String::new()),
            estimate_from: Set(new.estimate_from.map(Money::kopecks)),
            estimate_to: Set(new.estimate_to.map(Money::kopecks)),
            final_price: Set(None),
            prepayment: Set(prepayment),
            extra_costs: Set(0),
            discount: Set(discount.kopecks()),
            discount_bps: Set(discount_bps),
            urgency_fee: Set(0),
            urgency_bps: Set(None),
            warranty_days: Set(warranty_days),
            warranty_text: Set(warranty_text),
            warranty_months: Set(warranty_months),
            need_call: Set(new.need_call),
            need_parts: Set(new.need_parts),
            created_at: Set(now),
            updated_at: Set(now),
            deleted_at: Set(None),
            version: Set(1),
            search_text: Set(String::new()),
            status_changed_at: Set(None),
            device_type_key: Set(String::new()),
            brand_key: Set(String::new()),
            model_key: Set(String::new()),
            master_key: Set(String::new()),
            request_key: Set(new.request_key.clone()),
            master_user_id: Set(new.master_user_id),
        }
        .insert(&tx)
        .await?;

        let barcode = order_barcode(inserted.id).ok_or_else(|| {
            CoreError::Validation(vec![FieldError::new("order_id", "out_of_range")])
        })?;
        let mut model = inserted;
        model.barcode = barcode;
        model.search_text = order_search_text(&model);
        set_order_keys(&mut model);
        order::ActiveModel {
            id: Set(model.id),
            barcode: Set(model.barcode.clone()),
            search_text: Set(model.search_text.clone()),
            partner_order_number_key: Set(model.partner_order_number_key.clone()),
            device_type_key: Set(model.device_type_key.clone()),
            brand_key: Set(model.brand_key.clone()),
            model_key: Set(model.model_key.clone()),
            master_key: Set(model.master_key.clone()),
            ..Default::default()
        }
        .update(&tx)
        .await?;

        super::devices::attach(&tx, &model, new.device.as_ref()).await?;
        let mut summary = format!("Заказ № {} принят", model.id);
        let mut details = json!({ "order_id": model.id, "client_id": client_id });
        if let Some(number) = &model.partner_order_number {
            details["partner_order_number"] = json!(number);
        }
        if let Some(source) = new.device.as_ref().and_then(|d| d.related_order_id) {
            details["related_order_id"] = json!(source);
            details["warranty"] = json!(warranty);
            summary.push_str(&if warranty {
                format!(" на проверку гарантии по заказу № {source}")
            } else {
                format!(", повтор неисправности из заказа № {source}")
            });
        }
        if new.received_at.is_some() {
            details["received_at"] = json!(received_at);
        }
        if let Some(checklist) = &new.checklist {
            summary.push_str(", заполнен чек-лист при приёме");
            details["checklist"] = json!(checklist);
        }
        if prepayment > 0 {
            let payment = insert_payment(
                &tx,
                now,
                actor,
                model.id,
                PaymentRow {
                    payment_point_id: new.payment_point_id,
                    day: received_at.date(),
                    payment_method: new.payment_method,
                    payment_time: new.payment_time.or_else(|| {
                        new.received_at
                            .and_then(|_| received_at.time().with_second(0))
                    }),
                    amount: new.prepayment,
                    received_by: received_by_of(actor),
                    stage: PaymentStage::BeforeIssue,
                    legacy: false,
                    request_key: None,
                },
            )
            .await?;
            summary.push_str(&format!(
                ", предоплата {}",
                self.money_text(new.prepayment, MoneyText::Short)
            ));
            details["payment"] = payment_details(&payment);
        }
        let audit_id = write_audit_id(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.created",
                order_id: Some(model.id),
                client_id: Some(client_id),
                stock_item_id: None,
                summary,
                details: Some(details),
            },
        )
        .await?;
        let (kind, at) = if warranty {
            (HandoffKind::Warranty, received_at)
        } else {
            (HandoffKind::Intake, now)
        };
        record(&tx, audit_id, &model, kind, at).await?;
        let moved = match &new.attachment_draft {
            Some(key) => {
                let rows = attachment::Entity::find()
                    .filter(attachment::Column::DraftKey.eq(key.as_str()))
                    .filter(attachment::Column::OrderId.is_null())
                    .all(&tx)
                    .await?;
                if !rows.is_empty() {
                    attachment::Entity::update_many()
                        .col_expr(attachment::Column::OrderId, Expr::value(model.id))
                        .col_expr(
                            attachment::Column::DraftKey,
                            Expr::value(Option::<String>::None),
                        )
                        .filter(attachment::Column::DraftKey.eq(key.as_str()))
                        .filter(attachment::Column::OrderId.is_null())
                        .exec(&tx)
                        .await?;
                }
                self.close_mobile_draft(key);
                rows
            }
            None => Vec::new(),
        };
        let created = with_handoffs(&tx, model.into()).await?;
        tx.commit().await?;
        self.order_creations.send_replace(());
        if new.device.is_some() {
            self.order_updates.send_replace(());
        }
        if !moved.is_empty() {
            self.move_draft_files(created.id, moved).await;
        }
        Ok((created, false))
    }

    /// Заказ по номеру, включая удалённый (с `deleted_at`).
    pub async fn get_order(&self, _actor: &Actor, id: i64) -> Result<Order, CoreError> {
        let tx = crate::core::read_snapshot(&self.db).await?;
        let model = super::update::load(&tx, id).await?;
        let order = with_handoffs(&tx, model.into()).await?;
        tx.rollback().await?;
        Ok(order)
    }

    /// Для печати нужен ещё ключ статуса. В открытом типе Order его нет.
    pub(crate) async fn get_order_model(
        &self,
        _actor: &Actor,
        id: i64,
    ) -> Result<order::Model, CoreError> {
        super::update::load(&self.db, id).await
    }
}

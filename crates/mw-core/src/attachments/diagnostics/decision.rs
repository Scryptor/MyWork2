//! Принятие и перенос меняют привязку квитанции и журнал в общей транзакции.
use super::{
    Actor, Core, CoreError, DiagnosticDecision as Decision, DiagnosticReceipt, DiagnosticStage,
    DiagnosticState, DiagnosticWarning, ENTITY, Permission, damaged, invalid, not_found, review,
    store,
};
use crate::{NewAuditEntry, error::check_version, orders::live_order, write_audit};
use mw_db::entity::{audit_log, diagnostic as d, order};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, Set};
use serde_json::json;

fn explanation(field: &'static str, text: &str) -> Result<Option<String>, CoreError> {
    let value = text.trim();
    if value.chars().count() > 500 || value.chars().any(|c| c.is_control() && c != '\n') {
        return Err(invalid(
            field,
            "invalid",
            "Введите до 500 знаков без управляющих символов",
        ));
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

struct Previous {
    id: i64,
    version: i64,
    reason: String,
}

struct Assignment {
    version: i64,
    order_id: i64,
    order_version: i64,
    reviewed: Vec<DiagnosticWarning>,
    note: Option<String>,
    previous: Option<Previous>,
}

impl Assignment {
    fn new(decision: Decision) -> Result<Self, CoreError> {
        Ok(match decision {
            Decision::Accept {
                version,
                order_id,
                order_version,
                reviewed,
                note,
            } => Self {
                version,
                order_id,
                order_version,
                reviewed,
                note: explanation("note", &note)?,
                previous: None,
            },
            Decision::Move {
                version,
                from_order_id,
                from_order_version,
                order_id,
                order_version,
                reviewed,
                reason,
            } => {
                if from_order_id == order_id {
                    return Err(invalid("order_id", "same", "Выберите другой заказ"));
                }
                let reason = explanation("reason", &reason)?
                    .ok_or_else(|| invalid("reason", "required", "Укажите причину переноса"))?;
                Self {
                    version,
                    order_id,
                    order_version,
                    reviewed,
                    note: None,
                    previous: Some(Previous {
                        id: from_order_id,
                        version: from_order_version,
                        reason,
                    }),
                }
            }
            Decision::Reject { .. } => return Err(damaged()),
        })
    }

    // Один и тот же заказ назначения ещё не означает повтор переноса.
    // Идентификатор учитывает сотрудника, обе сверенные версии и причину,
    // не зависит от формулировки сообщения в истории.
    fn move_key(&self, id: i64, actor: &Actor, from: &Previous) -> String {
        let fields = json!([
            id,
            self.version,
            actor.user_id(),
            actor.name(),
            from.id,
            from.version,
            self.order_id,
            self.order_version,
            self.reviewed,
            from.reason
        ]);
        store::digest(fields.to_string().as_bytes())
    }

    async fn repeated(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        receipt: &DiagnosticReceipt,
    ) -> Result<bool, CoreError> {
        if receipt.order_id != Some(self.order_id)
            || self.version.checked_add(1) != Some(receipt.version)
        {
            return Ok(false);
        }
        let Some(from) = &self.previous else {
            return Ok(self.version == 1 && self.note == receipt.note);
        };
        let key = self.move_key(receipt.id, actor, from);
        Ok(audit_log::Entity::find()
            .filter(audit_log::Column::OrderId.eq(self.order_id))
            .filter(audit_log::Column::Action.eq("order.diagnostic_moved"))
            .filter(audit_log::Column::Details.contains(&key))
            .one(tx)
            .await?
            .is_some())
    }

    fn check(&self, checked: &review::Review) -> Result<(), CoreError> {
        let row = checked.selected.as_ref().ok_or_else(damaged)?;
        check_version("заказ", row.id, row.version, self.order_version)?;
        match (&self.previous, &checked.current) {
            (Some(from), Some(order)) if from.id == order.id => {
                check_version("заказ", from.id, order.version, from.version)?;
            }
            (None, None) => {}
            _ => {
                return Err(invalid(
                    "order_id",
                    "changed",
                    "Привязка изменилась. Обновите отчёт",
                ));
            }
        }
        if checked.view.warnings != self.reviewed {
            return Err(invalid(
                "reviewed",
                "mismatch",
                "Обновите данные и подтвердите сверку всех расхождений",
            ));
        }
        Ok(())
    }

    fn audit(
        &self,
        receipt: &DiagnosticReceipt,
        card: &order::Model,
        actor: &Actor,
    ) -> Result<NewAuditEntry, CoreError> {
        let stage = receipt.summary.as_ref().ok_or_else(damaged)?.stage;
        let label = match stage {
            DiagnosticStage::Before => "до ремонта",
            DiagnosticStage::After => "после ремонта",
            DiagnosticStage::Standalone => "отдельная проверка",
        };
        let report = format!("Диагностика ПК, {label}, редакция {}", receipt.revision);
        let (action, summary) = match &self.previous {
            Some(from) => (
                "order.diagnostic_moved",
                format!(
                    "{report}. Перенос из заказа № {} в № {}. {}",
                    from.id, self.order_id, from.reason
                ),
            ),
            None => (
                "order.diagnostic_accepted",
                format!("{report}. Отчёт принят"),
            ),
        };
        let mut details = json!({"diagnostic_id":receipt.id,"revision":receipt.revision,"stage":stage,
            "previous_order_id":self.previous.as_ref().map(|p|p.id),"accepted_order_id":self.order_id,
            "reviewed":self.reviewed});
        if let Some(from) = &self.previous {
            details["move_key"] = self.move_key(receipt.id, actor, from).into();
        }
        Ok(NewAuditEntry {
            action,
            summary,
            order_id: Some(card.id),
            client_id: Some(card.client_id),
            stock_item_id: None,
            details: Some(details),
        })
    }

    async fn save(
        &self,
        core: &Core,
        tx: &DatabaseTransaction,
        actor: &Actor,
        receipt: DiagnosticReceipt,
    ) -> Result<DiagnosticReceipt, CoreError> {
        check_version(ENTITY, receipt.id, receipt.version, self.version)?;
        let checked = review::review(core, tx, receipt, Some(self.order_id)).await?;
        self.check(&checked)?;
        let receipt = &checked.view.receipt;
        let at = core.now();
        let mut row = d::ActiveModel {
            id: Set(receipt.id),
            order_id: Set(Some(self.order_id)),
            version: Set(receipt.version + 1),
            ..Default::default()
        };
        if let Some(old) = checked.current.as_ref() {
            write_audit(tx, at, actor, self.audit(receipt, old, actor)?).await?;
        } else {
            row.state = Set("accepted".to_owned());
            row.decided_at = Set(Some(at));
            row.decided_utc = Set(Some(store::receipt_utc(core)));
            row.decided_by = Set(Some(actor.name().to_owned()));
            row.note = Set(self.note.clone());
        }
        let selected = checked.selected.as_ref().ok_or_else(damaged)?;
        write_audit(tx, at, actor, self.audit(receipt, selected, actor)?).await?;
        row.update(tx).await?.try_into()
    }
}

impl Core {
    pub async fn decide_diagnostic(
        &self,
        actor: &Actor,
        id: i64,
        decision: Decision,
    ) -> Result<DiagnosticReceipt, CoreError> {
        self.check_diagnostics_access(actor)?;
        if matches!(decision, Decision::Move { .. }) {
            actor.require(Permission::OrdersDelete)?;
        }
        let tx = self.begin_write().await?;
        let row = d::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| not_found(id))?;
        if row.state == "pending" && row.received_utc <= (self.now_utc() - store::TTL).naive_utc() {
            return Err(not_found(id));
        }
        let receipt = DiagnosticReceipt::try_from(row)?;
        if let Decision::Reject { version } = decision {
            let result = match receipt.state {
                DiagnosticState::Rejected if version.checked_add(1) == Some(receipt.version) => {
                    receipt
                }
                DiagnosticState::Pending => {
                    check_version(ENTITY, id, receipt.version, version)?;
                    store::reject(self, &tx, id, version).await?.try_into()?
                }
                _ => {
                    return Err(invalid(
                        "version",
                        "changed",
                        "По отчёту уже принято решение",
                    ));
                }
            };
            tx.commit().await?;
            return Ok(result);
        }
        if receipt.state == DiagnosticState::Rejected {
            return Err(not_found(id));
        }
        let assignment = Assignment::new(decision)?;
        if assignment.repeated(&tx, actor, &receipt).await? {
            live_order(&tx, assignment.order_id).await?;
            tx.commit().await?;
            return Ok(receipt);
        }
        let saved = assignment.save(self, &tx, actor, receipt).await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(saved)
    }
}

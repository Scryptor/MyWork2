#![allow(clippy::unwrap_used)]
use crate::common::{self, admin, cores, sample_new_order};
use mw_core::CoreError;
use mw_core::health::verify;
use mw_db::entity::cash_entry;
use mw_domain::money::Money;
use sea_orm::{ConnectionTrait, EntityTrait};

#[tokio::test]
async fn inconsistent_cash_payment_is_reported_without_repair() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let mut order = sample_new_order();
        order.prepayment = Money::from_rubles(100);
        order.request_key = Some(uuid::Uuid::new_v4().to_string());
        t.core.create_order(&admin(), order).await.unwrap();
        verify(t.core.db(), dir.path()).await.unwrap();
        let db = t.core.db();
        for sql in [
            "UPDATE cash_entries SET amount=1",
            "DELETE FROM cash_entries",
        ] {
            assert_eq!(db.execute_unprepared(sql).await.unwrap().rows_affected(), 1);
            let before = cash_entry::Entity::find().all(db).await.unwrap();
            assert!(
                matches!(
                    verify(db, dir.path()).await,
                    Err(CoreError::Unavailable(
                        "Не совпадают операции кассы и платежи заказов"
                    ))
                ),
                "{}: {sql}",
                t.label
            );
            assert_eq!(
                cash_entry::Entity::find().all(db).await.unwrap(),
                before,
                "{}: {sql}",
                t.label
            );
        }
    }
}

#[tokio::test]
async fn inconsistent_prepayment_is_reported_without_repair() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let mut order = sample_new_order();
        order.prepayment = Money::from_rubles(100);
        order.request_key = Some(uuid::Uuid::new_v4().to_string());
        let id = t.core.create_order(&admin(), order).await.unwrap().id;
        verify(t.core.db(), dir.path()).await.unwrap();
        // Имитируем рассогласование в синтетической базе.
        t.core
            .db()
            .execute_unprepared("UPDATE orders SET prepayment = 0")
            .await
            .unwrap();
        assert!(
            verify(t.core.db(), dir.path()).await.is_err(),
            "{}",
            t.label
        );
        assert_eq!(
            t.core.get_order(&admin(), id).await.unwrap().prepayment,
            Money::ZERO
        );
        assert_eq!(
            t.core
                .list_order_payments(&admin(), id)
                .await
                .unwrap()
                .payments
                .len(),
            1
        );
    }
}

#[tokio::test]
async fn missing_payment_request_is_detected_before_restore() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let order = t
            .core
            .create_order(&admin(), sample_new_order())
            .await
            .unwrap();
        let payment = mw_core::NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
            day: order.received_at.date(),
            amount: Money::from_rubles(10),
            received_by: String::new(),
            payment_time: None,
            payment_method: None,
            request_key: "synthetic".into(),
        };
        t.core
            .add_order_payment(&admin(), order.id, payment)
            .await
            .unwrap();
        verify(t.core.db(), dir.path()).await.unwrap();
        // Имитируем потерю строки в синтетической копии.
        t.core
            .db()
            .execute_unprepared("DELETE FROM payment_requests")
            .await
            .unwrap();
        assert!(
            verify(t.core.db(), dir.path()).await.is_err(),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn cash_payment_needs_its_order_payment_or_a_matching_cancellation() {
    for t in cores().await {
        let c = &t.core;
        let dir = tempfile::tempdir().unwrap();
        let issued = common::settlements::waive_balance(c).await.unwrap();
        let payment = c
            .list_order_payments(&admin(), issued.id)
            .await
            .unwrap()
            .payments
            .pop()
            .unwrap();
        c.remove_order_payment(&admin(), issued.id, payment.id)
            .await
            .unwrap();
        // У исходной строки payment_id уже NULL, но штатная отмена полностью компенсирует её.
        verify(c.db(), dir.path()).await.unwrap();
        // Повреждение копии не должно выглядеть как штатная отмена платежа.
        c.db()
            .execute_unprepared("UPDATE cash_entries SET amount=-1 WHERE kind='payment_cancel'")
            .await
            .unwrap();
        assert!(verify(c.db(), dir.path()).await.is_err(), "{}", t.label);
        c.db()
            .execute_unprepared("DELETE FROM cash_entries WHERE kind='payment_cancel'")
            .await
            .unwrap();
        assert!(verify(c.db(), dir.path()).await.is_err(), "{}", t.label);
    }
}

#[tokio::test]
async fn missing_issue_payment_leaves_an_unmatched_cash_entry() {
    for t in cores().await {
        let c = &t.core;
        let dir = tempfile::tempdir().unwrap();
        common::settlements::waive_balance(c).await.unwrap();
        verify(c.db(), dir.path()).await.unwrap();
        // При потере оплаты на выдаче исходная предоплата остаётся верной.
        c.db()
            .execute_unprepared("DELETE FROM order_payments WHERE stage='at_issue'")
            .await
            .unwrap();
        assert!(verify(c.db(), dir.path()).await.is_err(), "{}", t.label);
    }
}

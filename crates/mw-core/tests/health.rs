#![allow(clippy::unwrap_used)]
mod common;

use common::{admin, cores, sample_new_order};
use mw_core::health::verify;
use mw_domain::money::Money;
use sea_orm::ConnectionTrait;

#[tokio::test]
async fn inconsistent_cash_payment_is_reported_without_repair() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let mut order = sample_new_order();
        order.prepayment = Money::from_rubles(100);
        t.core.create_order(&admin(), order).await.unwrap();
        verify(t.core.db(), dir.path()).await.unwrap();
        t.core
            .db()
            .execute_unprepared("UPDATE cash_entries SET amount=1")
            .await
            .unwrap();
        assert!(verify(t.core.db(), dir.path()).await.is_err());
        t.core
            .db()
            .execute_unprepared("DELETE FROM cash_entries")
            .await
            .unwrap();
        assert!(verify(t.core.db(), dir.path()).await.is_err());
    }
}

#[tokio::test]
async fn inconsistent_prepayment_is_reported_without_repair() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let mut order = sample_new_order();
        order.prepayment = Money::from_rubles(100);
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

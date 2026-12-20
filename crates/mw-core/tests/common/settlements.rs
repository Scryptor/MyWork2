//! Общие сценарии для сравнения отчётов, выгрузки и печати.
use super::{admin, make_master, sample_new_order};
use mw_core::{
    BuyoutRequest, Core, CoreError, IssueDecision, IssueRequest, IssueSettlement, Order,
    OrderPatch, SettlementAction, SettlementRequest,
};
use mw_domain::money::Money;

pub fn buyout_request(price: Money, master: Option<i64>) -> IssueRequest {
    IssueRequest {
        expected_paid: Some(Money::ZERO),
        payment: (price > Money::ZERO).then_some(price),
        buyout: Some(BuyoutRequest {
            amount: Money::from_rubles(4000),
            diagnostic_price: price,
            master_user_id: master,
            reason: "Согласовано с клиентом".into(),
        }),
        ..Default::default()
    }
}

pub async fn buyout(core: &Core, price: Money) -> Result<Order, CoreError> {
    let order = core.create_order(&admin(), sample_new_order()).await?;
    let master = if price > Money::ZERO {
        Some(make_master(core, "Мастер диагностики").await)
    } else {
        None
    };
    core.issue_order_with(
        &admin(),
        order.id,
        order.version,
        buyout_request(price, master),
    )
    .await
}

pub async fn waive_balance(core: &Core) -> Result<Order, CoreError> {
    let rub = Money::from_rubles;
    let mut new = sample_new_order();
    new.prepayment = rub(500);
    new.request_key = Some(uuid::Uuid::new_v4().to_string());
    new.master_user_id = Some(make_master(core, "Мастер ремонта").await);
    let order = core.create_order(&admin(), new).await?;
    let order = core
        .update_order(
            &admin(),
            order.id,
            order.version,
            OrderPatch {
                final_price: Some(Some(rub(3600))),
                discount: Some(rub(100)),
                work_done: Some("Замена экрана".into()),
                ..Default::default()
            },
        )
        .await?;
    core.issue_order_with(
        &admin(),
        order.id,
        order.version,
        IssueRequest {
            expected_paid: Some(rub(500)),
            payment: Some(rub(1000)),
            settlement: Some(IssueSettlement {
                kind: IssueDecision::Waived,
                reason: Some("Гарантия".into()),
            }),
            ..Default::default()
        },
    )
    .await
}

/// № 5 из sample_bundle, 1 500 ₽ с предоплатой 500 ₽. При сверке осталось получить 800 ₽.
pub async fn verify_history(core: &Core) -> Result<Order, CoreError> {
    let order = core.get_order(&admin(), 5).await?;
    core.resolve_order_settlement(
        &admin(),
        5,
        order.version,
        SettlementRequest {
            kind: SettlementAction::VerifyHistory,
            amount: Some(Money::from_rubles(800)),
            reason: "Сверено по квитанции".into(),
            expected_paid: Money::from_rubles(500),
            expected_decision: None,
        },
    )
    .await
}

pub async fn pay_after_verification(core: &Core) -> Result<(), CoreError> {
    core.add_order_payment(
        &admin(),
        5,
        mw_core::NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            day: core.now().date(),
            amount: Money::from_rubles(300),
            expected_paid: Some(Money::from_rubles(500)),
            expected_decision: Some(
                core.get_order(&admin(), 5)
                    .await?
                    .settlement
                    .unwrap()
                    .decision_id,
            ),
            payment_time: None,
            payment_method: None,
            received_by: String::new(),
            request_key: "after-verification".into(),
        },
    )
    .await?;
    Ok(())
}

/// Явное согласие на долг только при положительном остатке. В остальных случаях
/// выдача остаётся без решения и проверяется прежним методом.
pub async fn issue_on_credit(
    core: &Core,
    actor: &mw_core::Actor,
    id: i64,
    version: i64,
) -> Result<Order, CoreError> {
    let order = core.get_order(actor, id).await?;
    let paid = order.paid;
    let totals = mw_core::OrderSettlement::default().totals(
        order.final_price,
        order.urgency_fee,
        order.discount,
        paid,
    )?;
    if totals.balance.is_none_or(|balance| balance <= Money::ZERO) {
        return core.issue_order(actor, id, version).await;
    }
    core.issue_order_with(
        actor,
        id,
        version,
        IssueRequest {
            expected_paid: Some(paid),
            settlement: Some(IssueSettlement {
                kind: IssueDecision::Collectible,
                reason: None,
            }),
            ..Default::default()
        },
    )
    .await
}

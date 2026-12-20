//! Расчёт в копейках. Цена услуги, касса и подтверждённый долг независимы.
use crate::money::Money;

code_enum! {
    /// Решение для текущей выдачи.
    #[derive(Default)]
    SettlementKind {
        #[default]
        Open => "open",
        Historical => "historical",
        Previous => "previous",
        Settled => "settled",
        Collectible => "collectible",
        Waived => "waived",
        Review => "review",
        VerifiedHistory => "verified_history",
        Buyout => "buyout",
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SettlementInput {
    pub kind: SettlementKind,
    pub price: Option<Money>,
    pub urgency_fee: Money,
    pub discount: Money,
    pub paid: Money,
    pub payment: Money,
    pub waiver: Money,
    pub verified_debt: Money,
    pub verified_paid: Money,
}

#[derive(Debug, PartialEq, Eq, Default)]
pub struct SettlementTotals {
    /// Применённая скидка. Пока цены нет, в акте и выгрузке показываем заданную сумму.
    pub discount: Money,
    pub service_revenue: Option<Money>,
    pub balance: Option<Money>,
    pub debt: Money,
    pub needs_review: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("Сумма расчёта не помещается в число")]
pub struct SettlementError;

impl SettlementTotals {
    /// «К оплате» в акте и выгрузке учитывает только платежи до выдачи.
    pub fn due(&self, prepayment: Money) -> Result<Option<Money>, SettlementError> {
        self.service_revenue
            .map(|price| price.checked_sub(prepayment).ok_or(SettlementError))
            .transpose()
    }
}

/// В старых заказах скидка может превышать цену. Если срочность покрывает
/// разницу, сохраняем прежний итог, чтобы у оплаченного заказа не возник долг.
pub fn applied_discount(gross: Money, discount: Money) -> Money {
    discount.min(gross.max(Money::ZERO))
}

pub fn calculate_settlement(input: SettlementInput) -> Result<SettlementTotals, SettlementError> {
    use SettlementKind::*;
    let Some(price) = input.price else {
        return Ok(SettlementTotals {
            discount: input.discount,
            needs_review: !matches!(input.kind, Open | Historical),
            ..Default::default()
        });
    };
    let add = |a: Money, b: Money| a.checked_add(b).ok_or(SettlementError);
    let sub = |a: Money, b: Money| a.checked_sub(b).ok_or(SettlementError);
    let gross = add(price, input.urgency_fee)?;
    let discount = applied_discount(gross, input.discount);
    let revenue = sub(sub(gross, discount)?, input.waiver)?;
    let paid = add(input.paid, input.payment)?;
    let mut totals = SettlementTotals {
        discount,
        service_revenue: Some(revenue),
        ..Default::default()
    };
    let balance = match input.kind {
        Historical => return Ok(totals),
        VerifiedHistory => sub(add(input.verified_debt, input.verified_paid)?, paid)?,
        _ => sub(revenue, paid)?,
    };
    totals.balance = Some(balance);
    totals.needs_review =
        input.kind == Review || (matches!(input.kind, Settled | Waived) && balance > Money::ZERO);
    if matches!(input.kind, Collectible | VerifiedHistory | Previous) {
        totals.debt = balance.max(Money::ZERO);
    }
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Money as M;
    use SettlementKind::*;

    fn rub(n: i64) -> M {
        M::from_rubles(n)
    }

    #[test]
    fn old_discount_is_limited_to_price_with_urgency() -> Result<(), SettlementError> {
        let input = SettlementInput {
            price: Some(rub(300)),
            discount: rub(500),
            ..Default::default()
        };
        for urgency_fee in [M::ZERO, rub(100)] {
            let totals = calculate_settlement(SettlementInput {
                urgency_fee,
                ..input
            })?;
            assert_eq!(totals.service_revenue, Some(M::ZERO));
            assert_eq!(totals.balance, Some(M::ZERO));
        }
        let paid = calculate_settlement(SettlementInput {
            kind: Settled,
            urgency_fee: rub(500),
            paid: rub(300),
            ..input
        })?;
        assert_eq!(paid.service_revenue, Some(rub(300)));
        assert_eq!(paid.balance, Some(M::ZERO));
        assert!(!paid.needs_review);
        Ok(())
    }

    #[test]
    fn due_before_issue_keeps_prepayment_separate() -> Result<(), SettlementError> {
        let totals = calculate_settlement(SettlementInput {
            kind: Waived,
            price: Some(rub(3600)),
            discount: rub(100),
            waiver: rub(2000),
            paid: rub(1500),
            ..Default::default()
        })?;
        assert_eq!(totals.due(rub(500))?, Some(rub(1000)));
        assert_eq!(totals.balance, Some(M::ZERO));
        assert_eq!(totals.due(rub(2000))?, Some(rub(-500)));
        assert_eq!(SettlementTotals::default().due(rub(500))?, None);
        assert!(
            SettlementTotals {
                service_revenue: Some(M::from_kopecks(i64::MIN)),
                ..Default::default()
            }
            .due(rub(1))
            .is_err()
        );
        Ok(())
    }

    // Те же примеры в apps/ui/src/lib/orders/view.test.ts. Суммы в рублях.
    #[test]
    fn settlement_balance_and_review_match_the_order_card() -> Result<(), SettlementError> {
        for (kind, price, paid, balance, review) in [
            (Open, None, 0, None, false),
            (Historical, Some(5000), 0, None, false),
            (Settled, Some(3500), 1000, Some(2500), true),
            (Settled, Some(3500), 3500, Some(0), false),
            (Collectible, Some(3500), 1000, Some(2500), false),
            (Collectible, None, 0, None, true),
            (Previous, None, 0, None, true),
            (Waived, None, 0, None, true),
            (Buyout, None, 0, None, true),
            (Review, Some(3500), 3500, Some(0), true),
            (Open, Some(1000), 1500, Some(-500), false),
        ] {
            let totals = calculate_settlement(SettlementInput {
                kind,
                price: price.map(rub),
                paid: rub(paid),
                ..Default::default()
            })?;
            assert_eq!(
                totals.balance,
                balance.map(rub),
                "{kind:?}, {price:?}, {paid}"
            );
            assert_eq!(totals.needs_review, review, "{kind:?}, {price:?}, {paid}");
        }
        Ok(())
    }

    #[test]
    fn settlement_cases() -> Result<(), SettlementError> {
        let input = SettlementInput {
            kind: Collectible,
            price: Some(rub(3500)),
            urgency_fee: rub(50),
            discount: rub(50),
            paid: rub(500),
            payment: rub(1000),
            ..Default::default()
        };
        let totals = calculate_settlement(input)?;
        assert_eq!(totals.debt, rub(2000));
        let waived = calculate_settlement(SettlementInput {
            kind: Waived,
            waiver: rub(2000),
            ..input
        })?;
        assert_eq!(
            (waived.service_revenue, waived.debt),
            (Some(rub(1500)), M::ZERO)
        );
        for kind in [Open, Historical, Settled, Review, Buyout] {
            let result = calculate_settlement(SettlementInput { kind, ..input })?;
            assert_eq!(result.debt, M::ZERO);
            assert_eq!(result.needs_review, matches!(kind, Settled | Review));
        }
        let history = SettlementInput {
            kind: VerifiedHistory,
            price: Some(rub(5000)),
            verified_debt: rub(800),
            verified_paid: rub(100),
            paid: rub(400),
            ..Default::default()
        };
        let result = calculate_settlement(history)?;
        assert_eq!(
            (result.service_revenue, result.debt),
            (Some(rub(5000)), rub(500))
        );
        let extra = calculate_settlement(SettlementInput {
            paid: rub(1100),
            ..history
        })?;
        assert_eq!((extra.balance, extra.debt), (Some(rub(-200)), M::ZERO));
        assert_eq!(
            calculate_settlement(SettlementInput {
                kind: Historical,
                ..history
            })?
            .balance,
            None
        );
        let unknown = calculate_settlement(SettlementInput {
            price: None,
            ..input
        })?;
        assert!(unknown.needs_review);
        assert_eq!(unknown.balance, None);
        assert_eq!(
            calculate_settlement(SettlementInput {
                price: Some(M::from_kopecks(1)),
                kind: Previous,
                ..Default::default()
            })?
            .debt,
            M::from_kopecks(1)
        );
        assert!(
            calculate_settlement(SettlementInput {
                price: Some(M::from_kopecks(i64::MAX)),
                ..input
            })
            .is_err()
        );
        Ok(())
    }
}

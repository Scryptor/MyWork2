//! Платежи по заказу: этап относительно выдачи и границы суммы. Чистые функции без ввода-вывода.

use crate::money::Money;

code_enum! {
    /// Этап платежа относительно выдачи заказа.
    PaymentStage {
        BeforeIssue => "before_issue",
        AtIssue => "at_issue",
        AfterIssue => "after_issue",
    }
}

code_enum! {
    /// Способ приёма платежа. У платежа без сведений о способе хранится пустое значение.
    PaymentMethod {
        Cash => "cash",
        Card => "card",
        Transfer => "transfer",
    }
}

impl PaymentMethod {
    /// Подпись способа оплаты в кассе и в выгрузке.
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Cash => "Наличные",
            Self::Card => "Карта",
            Self::Transfer => "Перевод",
        }
    }
}

/// Наибольшая сумма одного платежа: 999 999 999,99 ₽.
pub const MAX_PAYMENT: Money = Money::from_kopecks(99_999_999_999);

/// Наибольшая длина поля «Принял».
pub const MAX_RECEIVED_BY_CHARS: usize = 100;

/// Допустимая сумма в полях заказа, в том числе нулевая.
pub fn money_in_range(m: Money) -> bool {
    (Money::ZERO..=MAX_PAYMENT).contains(&m)
}

/// Сумма платежа — от одной копейки до [`MAX_PAYMENT`].
pub fn amount_in_range(m: Money) -> bool {
    m != Money::ZERO && money_in_range(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn stages_have_stable_codes() {
        for (stage, code) in [
            (PaymentStage::BeforeIssue, "before_issue"),
            (PaymentStage::AtIssue, "at_issue"),
            (PaymentStage::AfterIssue, "after_issue"),
        ] {
            assert_eq!(stage.as_str(), code);
            assert_eq!(PaymentStage::from_str(code), Ok(stage));
            assert_eq!(
                serde_json::to_string(&stage).unwrap(),
                format!("\"{code}\"")
            );
            assert_eq!(
                serde_json::from_str::<PaymentStage>(&format!("\"{code}\"")).unwrap(),
                stage
            );
        }
        assert!(PaymentStage::from_str("later").is_err());
    }

    #[test]
    fn payment_methods_have_russian_labels() {
        assert_eq!(PaymentMethod::Cash.label_ru(), "Наличные");
        assert_eq!(PaymentMethod::Card.label_ru(), "Карта");
        assert_eq!(PaymentMethod::Transfer.label_ru(), "Перевод");
    }

    #[test]
    fn amounts_are_from_one_kopeck_to_the_limit() {
        assert!(!amount_in_range(Money::ZERO));
        assert!(!amount_in_range(Money::from_kopecks(-1)));
        assert!(amount_in_range(Money::from_kopecks(1)));
        assert!(amount_in_range(MAX_PAYMENT));
        assert!(!amount_in_range(Money::from_kopecks(
            MAX_PAYMENT.kopecks() + 1
        )));
    }
}

//! Виды операций кассы. Знак хранится один раз, с точки зрения отправителя.
code_enum! {
    /// Вид записи в журнале денег.
    CashKind {
        Payment => "payment",
        PaymentCancel => "payment_cancel",
        Income => "income",
        Expense => "expense",
        Transfer => "transfer",
        Reverse => "reverse",
        Opening => "opening",
        LegacyAdjustment => "legacy_adjustment",
        Refund => "refund",
        ShiftOpen => "shift_open",
        ShiftClose => "shift_close",
    }
}

impl CashKind {
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Payment => "Оплата заказа",
            Self::PaymentCancel => "Отмена платежа",
            Self::Income => "Приход",
            Self::Expense => "Расход",
            Self::Transfer => "Перемещение",
            Self::Reverse => "Отмена операции",
            Self::Opening => "Начальный остаток",
            Self::LegacyAdjustment => "Сверка предоплат MyWork 2",
            Self::Refund => "Возврат клиенту",
            Self::ShiftOpen => "Открытие смены",
            Self::ShiftClose => "Закрытие смены",
        }
    }

    pub fn reversible(self) -> bool {
        matches!(
            self,
            Self::Income | Self::Expense | Self::Transfer | Self::Refund
        )
    }
}

//! Что должно быть заполнено в заказе перед выдачей (настройка «Обязательно при выдаче»).

code_enum! {
    /// Поле заказа, обязательное при выдаче.
    IssueRequirement {
        FinalPrice => "final_price",
        WorkDone => "work_done",
        Master => "master",
        Warranty => "warranty",
    }
}

code_enum! {
    /// Причина выдачи устройства без ремонта.
    NoRepairOutcome {
        Declined => "declined",
        Diagnostics => "diagnostics",
        Impossible => "impossible",
    }
}

impl NoRepairOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Declined => "Отказ клиента",
            Self::Diagnostics => "Только диагностика",
            Self::Impossible => "Ремонт невозможен",
        }
    }

    pub fn needs_master(self, diagnostic_price: crate::money::Money) -> bool {
        self != Self::Declined || diagnostic_price > crate::money::Money::ZERO
    }
}

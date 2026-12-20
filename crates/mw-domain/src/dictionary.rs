code_enum! {
    /// Вид справочника. `master` закрыт: мастера — пользователи с отметкой «Мастер»; прежние
    /// значения хранятся в архиве (их можно удалить, но не добавить, не переименовать и не вернуть).
    DictionaryKind {
        DeviceType => "device_type",
        Brand => "brand",
        Color => "color",
        PartType => "part_type",
        ClientPart => "client_part",
        Completeness => "completeness",
        Condition => "condition",
        Malfunction => "malfunction",
        WorkDone => "work_done",
        Master => "master",
        ClientSource => "client_source",
        Warranty => "warranty",
        CashIncome => "cash_income",
        CashExpense => "cash_expense",
    }
}

impl DictionaryKind {
    /// Название справочника для людей.
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::DeviceType => "Типы устройств",
            Self::Brand => "Бренды",
            Self::Color => "Цвета",
            Self::PartType => "Типы запчастей",
            Self::ClientPart => "Запчасти от клиентов",
            Self::Completeness => "Комплектность",
            Self::Condition => "Состояние",
            Self::Malfunction => "Неисправности",
            Self::WorkDone => "Выполненные работы",
            Self::Master => "Мастера",
            Self::ClientSource => "Откуда узнали",
            Self::Warranty => "Гарантия",
            Self::CashIncome => "Статьи прихода",
            Self::CashExpense => "Статьи расхода",
        }
    }
}

/// Значения справочников по умолчанию (справочник мастеров пуст и закрыт: мастера — пользователи).
pub const DEFAULT_DICTIONARY: &[(DictionaryKind, &[&str])] = &[
    (
        DictionaryKind::DeviceType,
        &[
            "Телефон",
            "Планшет",
            "Ноутбук",
            "Компьютер",
            "Телевизор",
            "Игровая приставка",
            "Часы",
            "Наушники",
        ],
    ),
    (
        DictionaryKind::Brand,
        &[
            "Apple", "Samsung", "Xiaomi", "Huawei", "Honor", "Realme", "Lenovo", "Asus", "HP",
            "Sony",
        ],
    ),
    (
        DictionaryKind::Color,
        &[
            "Чёрный",
            "Белый",
            "Серый",
            "Серебристый",
            "Золотой",
            "Синий",
            "Красный",
            "Зелёный",
        ],
    ),
    (
        DictionaryKind::PartType,
        &[
            "Дисплей",
            "Аккумулятор",
            "Разъём зарядки",
            "Шлейф",
            "Камера",
            "Динамик",
            "Микрофон",
            "Корпус",
            "Стекло",
            "Кнопка",
            "Плата",
        ],
    ),
    (DictionaryKind::ClientPart, &["Дисплей", "Аккумулятор"]),
    (
        DictionaryKind::Completeness,
        &[
            "Устройство",
            "Чехол",
            "Зарядка",
            "Кабель",
            "Сим-карта",
            "Карта памяти",
            "Коробка",
        ],
    ),
    (
        DictionaryKind::Condition,
        &[
            "Без видимых повреждений",
            "Царапины",
            "Сколы",
            "Трещина экрана",
            "Следы влаги",
        ],
    ),
    (
        DictionaryKind::Malfunction,
        &[
            "Не включается",
            "Не заряжается",
            "Разбит экран",
            "Залит",
            "Нет звука",
            "Не ловит сеть",
            "Быстро разряжается",
        ],
    ),
    (
        DictionaryKind::WorkDone,
        &[
            "Диагностика",
            "Замена дисплея",
            "Замена аккумулятора",
            "Замена разъёма зарядки",
            "Чистка",
            "Прошивка",
        ],
    ),
    (DictionaryKind::Master, &[]),
    (
        DictionaryKind::CashIncome,
        &["Прочие поступления", "Продажа", "Внесение средств"],
    ),
    (
        DictionaryKind::CashExpense,
        &[
            "Закупка запчастей",
            "Аренда",
            "Зарплата",
            "Доставка",
            "Расходники",
            "Реклама",
            "Прочие расходы",
        ],
    ),
    (
        DictionaryKind::ClientSource,
        &[
            "Рекомендация",
            "Интернет",
            "Авито",
            "Вывеска",
            "Повторное обращение",
        ],
    ),
    (
        DictionaryKind::Warranty,
        &[
            "Без гарантии",
            "14 дней",
            "30 дней",
            "3 месяца",
            "6 месяцев",
            "1 год",
        ],
    ),
];

/// Пункты поля-списка заказа (комплектность, состояние, неисправности, выполненные работы): через
/// запятую, края обрезаны, пустые пропущены. Так поле делят при подсчёте использования
/// и переименовании. При импорте MyWork 2 десятичная запятая обрабатывается отдельно.
pub fn list_items(text: &str) -> impl Iterator<Item = &str> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_items_split_by_comma_and_skip_empty() {
        assert_eq!(
            list_items(" Чехол,, АКБ ,Зарядка,").collect::<Vec<_>>(),
            ["Чехол", "АКБ", "Зарядка"]
        );
        assert_eq!(list_items(" , ").count(), 0);
        assert_eq!(list_items("Чехол; АКБ").collect::<Vec<_>>(), ["Чехол; АКБ"]);
    }

    #[test]
    fn dictionary_kind_labels_are_russian() {
        let labels: Vec<_> = [
            DictionaryKind::DeviceType,
            DictionaryKind::Brand,
            DictionaryKind::Color,
            DictionaryKind::PartType,
            DictionaryKind::ClientPart,
            DictionaryKind::Completeness,
            DictionaryKind::Condition,
            DictionaryKind::Malfunction,
            DictionaryKind::WorkDone,
            DictionaryKind::Master,
            DictionaryKind::ClientSource,
            DictionaryKind::Warranty,
        ]
        .map(DictionaryKind::label_ru)
        .to_vec();
        assert_eq!(
            labels,
            [
                "Типы устройств",
                "Бренды",
                "Цвета",
                "Типы запчастей",
                "Запчасти от клиентов",
                "Комплектность",
                "Состояние",
                "Неисправности",
                "Выполненные работы",
                "Мастера",
                "Откуда узнали",
                "Гарантия"
            ]
        );
    }

    #[test]
    fn dictionary_kinds_roundtrip_and_defaults_are_unique() {
        for (code, item) in [
            ("cash_expense", "Закупка запчастей"),
            ("cash_income", "Прочие поступления"),
        ] {
            assert!(
                DEFAULT_DICTIONARY
                    .iter()
                    .any(|(k, values)| k.as_str() == code && values.contains(&item))
            );
        }
        for (kind, values) in DEFAULT_DICTIONARY {
            assert_eq!(kind.as_str().parse::<DictionaryKind>().unwrap(), *kind);
            let mut v = values.to_vec();
            v.sort();
            v.dedup();
            assert_eq!(v.len(), values.len(), "{kind:?}");
        }
    }
}

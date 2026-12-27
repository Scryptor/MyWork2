//! Денежный тип проекта: сумма в копейках (`i64`), без чисел с плавающей точкой.

use crate::payment::money_in_range;
use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Сумма денег в копейках.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    ts_rs::TS,
    utoipa::ToSchema,
)]
#[serde(transparent)]
pub struct Money(i64);

/// Скидка или наценка. Процент задаётся в сотых долях (1250 = 12,5 %).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PriceAdjustment {
    Amount(Money),
    PercentBps(i32),
}

/// У скидки есть верхняя граница в 100 %, наценка может быть больше.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AdjustmentKind {
    Discount,
    Urgency,
}

impl PriceAdjustment {
    pub fn from_parts(amount: Money, bps: Option<i32>) -> Self {
        bps.map_or(Self::Amount(amount), Self::PercentBps)
    }

    /// Обе доли считаются независимо от исходной цены. Полкопейки округляется вверх.
    /// До назначения цены сохраняем ставку с нулевой расчётной суммой.
    pub fn resolve(
        self,
        price: Option<Money>,
        kind: AdjustmentKind,
    ) -> Option<(Money, Option<i32>)> {
        match self {
            Self::Amount(v) if money_in_range(v) => Some((v, None)),
            Self::PercentBps(bps)
                if bps >= 0 && (kind == AdjustmentKind::Urgency || bps <= 10_000) =>
            {
                let base = price.unwrap_or_default().kopecks().max(0);
                let rounded = (i128::from(base) * i128::from(bps) + 5_000) / 10_000;
                let amount = Money::from_kopecks(i64::try_from(rounded).ok()?);
                money_in_range(amount).then_some((amount, Some(bps)))
            }
            _ => None,
        }
    }
}

/// Ошибка разбора суммы, введённой человеком.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MoneyParseError {
    #[error("сумма не указана")]
    Empty,
    #[error("некорректная сумма")]
    Invalid,
    #[error("сумма не может быть отрицательной")]
    Negative,
    #[error("копеек может быть не больше двух знаков")]
    TooManyDecimals,
    #[error("слишком большая сумма")]
    Overflow,
}

impl Money {
    pub const ZERO: Money = Money(0);

    pub const fn from_kopecks(kopecks: i64) -> Money {
        Money(kopecks)
    }

    /// Создаёт сумму из целых рублей. При переполнении `i64` результат
    /// насыщается до границы диапазона (паники нет).
    pub const fn from_rubles(rubles: i64) -> Money {
        Money(rubles.saturating_mul(100))
    }

    pub const fn kopecks(self) -> i64 {
        self.0
    }

    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }

    pub fn checked_mul(self, quantity: i64) -> Option<Self> {
        self.0.checked_mul(quantity).map(Self)
    }

    /// Целое число копеек можно точно передать в JavaScript через JSON.
    pub const fn is_json_safe(self) -> bool {
        self.0.unsigned_abs() <= 9_007_199_254_740_991
    }

    /// Разбирает сумму в русских форматах: `6500`, `6 500`, `6\u{a0}500,50`,
    /// `6500.5`, с суффиксом `₽` / `р` / `р.` / `руб` / `руб.`.
    pub fn parse(input: &str) -> Result<Money, MoneyParseError> {
        let compact: String = input
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '\u{a0}' && *c != '\u{202f}')
            .flat_map(char::to_lowercase)
            .collect();
        let mut text = compact.as_str();
        for suffix in ["руб.", "руб", "р.", "р", "₽"] {
            if let Some(rest) = text.strip_suffix(suffix) {
                text = rest;
                break;
            }
        }
        if text.is_empty() {
            return Err(MoneyParseError::Empty);
        }
        if text.starts_with('-') {
            return Err(MoneyParseError::Negative);
        }

        let mut separators = text.match_indices([',', '.']);
        let (int_part, frac_part) = match (separators.next(), separators.next()) {
            (None, _) => (text, ""),
            (Some((at, _)), None) => (&text[..at], &text[at + 1..]),
            _ => return Err(MoneyParseError::Invalid),
        };
        let all_digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
        if int_part.is_empty()
            || !all_digits(int_part)
            || !all_digits(frac_part)
            || (text.len() > int_part.len() && frac_part.is_empty())
        {
            return Err(MoneyParseError::Invalid);
        }
        if frac_part.len() > 2 {
            return Err(MoneyParseError::TooManyDecimals);
        }

        let rubles: i64 = int_part.parse().map_err(|_| MoneyParseError::Overflow)?;
        let frac: i64 = match frac_part.len() {
            0 => 0,
            1 => {
                frac_part
                    .parse::<i64>()
                    .map_err(|_| MoneyParseError::Invalid)?
                    * 10
            }
            _ => frac_part.parse().map_err(|_| MoneyParseError::Invalid)?,
        };
        rubles
            .checked_mul(100)
            .and_then(|k| k.checked_add(frac))
            .map(Money)
            .ok_or(MoneyParseError::Overflow)
    }

    /// Сумма без знака: тысячи через `separator`, копейки после запятой — по правилу `kopecks`.
    fn unsigned_text(self, separator: char, kopecks: Kopecks) -> String {
        let abs = self.0.unsigned_abs();
        let (rubles, cents) = (abs / 100, abs % 100);
        let mut out = group_digits(&rubles.to_string(), separator);
        if kopecks == Kopecks::Always || cents != 0 {
            out.push_str(&format!(",{cents:02}"));
        }
        out
    }

    /// Сумма текстом: «-» у отрицательной, тысячи через `separator`, копейки после запятой — по
    /// правилу `kopecks` («4 000,00» или «4 000»).
    pub fn grouped(self, separator: char, kopecks: Kopecks) -> String {
        let mut out = String::new();
        if self.0 < 0 {
            out.push('-');
        }
        out.push_str(&self.unsigned_text(separator, kopecks));
        out
    }

    /// Форматирует для показа: тысячи через неразрывный пробел, запятая
    /// перед копейками; копейки опускаются, если их нет.
    pub fn format_ru(self) -> String {
        self.grouped('\u{a0}', Kopecks::IfAny)
    }
}

/// Копейки в тексте суммы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kopecks {
    /// Только если они есть: «6 500», «6 500,50».
    IfAny,
    /// Всегда: «6 500,00».
    Always,
}

/// Цифры `digits` группами по три справа через `separator`: «1 000 000». Отдельно от `Money` — для
/// сумм, которые считаются шире `i64` (сумма запчастей заказа при переносе склада).
pub fn group_digits(digits: &str, separator: char) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 * separator.len_utf8());
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(ch);
    }
    out
}

/// Знаки валют, которых нет в шрифте документов, и чем они печатаются (тест покрытия шрифта — в
/// `mw-core`, `tests/documents/documents.rs`).
pub const DOC_CURRENCY_REPLACEMENTS: [(&str, &str); 3] = [("₽", "руб."), ("₸", "тг"), ("₴", "грн")];

/// Текст для печатного документа: каждый знак из [`DOC_CURRENCY_REPLACEMENTS`] — словом, остальное
/// как есть. В словах замен знаков нет, так что повторный вызов ничего не меняет.
pub fn doc_text(text: &str) -> Cow<'_, str> {
    if !DOC_CURRENCY_REPLACEMENTS
        .iter()
        .any(|(sign, _)| text.contains(sign))
    {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        let mut buf = [0; 4];
        let sign = &*c.encode_utf8(&mut buf);
        match DOC_CURRENCY_REPLACEMENTS.iter().find(|(s, _)| *s == sign) {
            Some((_, word)) => out.push_str(word),
            None => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// Сумма для печатного документа: как `formatMoney` в `apps/ui/src/lib/format/money.ts` (примеры в
/// тестах обеих сторон общие), но знак из [`DOC_CURRENCY_REPLACEMENTS`] заменяется словом
/// ([`doc_text`]); пустой `symbol` — без знака.
pub fn format_money_doc(m: Money, symbol: &str) -> String {
    let mut text = String::new();
    if m.kopecks() < 0 {
        text.push('\u{2212}');
    }
    text.push_str(&m.unsigned_text('\u{202f}', Kopecks::IfAny));
    if !symbol.is_empty() {
        text.push('\u{a0}');
        text.push_str(&doc_text(symbol));
    }
    text
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_ru())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_checked_arithmetic_refuses_overflow() {
        let k = Money::from_kopecks;
        assert_eq!(k(i64::MAX).checked_add(k(1)), None);
        assert_eq!(k(i64::MIN).checked_sub(k(1)), None);
        assert_eq!(k(i64::MAX).checked_mul(2), None);
        assert_eq!(k(-1).checked_add(k(2)), Some(k(1)));
        assert_eq!(k(-1).checked_sub(k(2)), Some(k(-3)));
        assert_eq!(k(3).checked_mul(-2), Some(k(-6)));
        for sign in [1, -1] {
            assert!(k(sign * 9_007_199_254_740_991).is_json_safe());
            assert!(!k(sign * 9_007_199_254_740_992).is_json_safe());
        }
        assert!(!k(i64::MIN).is_json_safe());
    }

    #[test]
    fn adjustment_respects_the_amount_limit_even_for_percentages() {
        use crate::payment::MAX_PAYMENT;
        use AdjustmentKind::{Discount, Urgency};
        use PriceAdjustment::{Amount, PercentBps};

        let too_much = Money::from_kopecks(MAX_PAYMENT.kopecks() + 1);
        assert_eq!(Amount(too_much).resolve(None, Discount), None);
        assert_eq!(
            PercentBps(i32::MAX).resolve(Some(MAX_PAYMENT), Urgency),
            None
        );
        let discount = Money::from_rubles(500);
        assert_eq!(
            Amount(discount).resolve(None, Discount),
            Some((discount, None))
        );
        assert_eq!(
            Amount(MAX_PAYMENT).resolve(None, Urgency),
            Some((MAX_PAYMENT, None))
        );
    }

    #[test]
    fn parse_accepts_russian_formats() {
        assert_eq!(Money::parse("6500").unwrap().kopecks(), 650_000);
        assert_eq!(Money::parse("6 500").unwrap().kopecks(), 650_000);
        assert_eq!(Money::parse("6\u{a0}500,50").unwrap().kopecks(), 650_050);
        assert_eq!(Money::parse("6\u{202f}500.5").unwrap().kopecks(), 650_050);
        assert_eq!(Money::parse(" 6 500 ₽ ").unwrap().kopecks(), 650_000);
        assert_eq!(Money::parse("6500 р.").unwrap().kopecks(), 650_000);
        assert_eq!(Money::parse("6500руб").unwrap().kopecks(), 650_000);
        assert_eq!(Money::parse("0").unwrap(), Money::ZERO);
    }

    #[test]
    fn parse_rejects_bad_input() {
        assert_eq!(Money::parse(""), Err(MoneyParseError::Empty));
        assert_eq!(Money::parse("  ₽ "), Err(MoneyParseError::Empty));
        assert_eq!(Money::parse("-100"), Err(MoneyParseError::Negative));
        assert_eq!(
            Money::parse("6500.555"),
            Err(MoneyParseError::TooManyDecimals)
        );
        assert_eq!(Money::parse("6,500.50"), Err(MoneyParseError::Invalid));
        assert_eq!(Money::parse("abc"), Err(MoneyParseError::Invalid));
        assert_eq!(
            Money::parse("99999999999999999999"),
            Err(MoneyParseError::Overflow)
        );
    }

    #[test]
    fn format_ru_groups_thousands_with_nbsp() {
        assert_eq!(Money::from_kopecks(650_000).format_ru(), "6\u{a0}500");
        assert_eq!(Money::from_kopecks(650_050).format_ru(), "6\u{a0}500,50");
        assert_eq!(Money::from_kopecks(5).format_ru(), "0,05");
        assert_eq!(
            Money::from_kopecks(12_345_678_900).format_ru(),
            "123\u{a0}456\u{a0}789"
        );
    }

    #[test]
    fn grouped_takes_the_separator_and_the_kopecks_rule() {
        let m = |k| Money::from_kopecks(k);
        assert_eq!(m(400_000).grouped(' ', Kopecks::Always), "4 000,00");
        assert_eq!(m(29_950).grouped(' ', Kopecks::Always), "299,50");
        assert_eq!(m(5).grouped(' ', Kopecks::Always), "0,05");
        assert_eq!(m(0).grouped(' ', Kopecks::Always), "0,00");
        assert_eq!(
            m(-123_456_700).grouped(' ', Kopecks::Always),
            "-1 234 567,00"
        );
        assert_eq!(m(400_000).grouped('\u{a0}', Kopecks::IfAny), "4\u{a0}000");
        assert_eq!(
            m(400_010).grouped('\u{a0}', Kopecks::IfAny),
            "4\u{a0}000,10"
        );
        assert_eq!(m(-50_000).grouped(' ', Kopecks::IfAny), "-500");
        for k in [0, 5, 650_050, -650_000, 12_345_678_900] {
            assert_eq!(m(k).format_ru(), m(k).grouped('\u{a0}', Kopecks::IfAny));
        }
    }

    #[test]
    fn group_digits_counts_groups_from_the_right() {
        assert_eq!(group_digits("", ' '), "");
        assert_eq!(group_digits("7", ' '), "7");
        assert_eq!(group_digits("999", ' '), "999");
        assert_eq!(group_digits("1000", ' '), "1 000");
        assert_eq!(group_digits("1234567", '\u{a0}'), "1\u{a0}234\u{a0}567");
        assert_eq!(
            group_digits("170141183460469231731687303715884105727", ' '),
            "170 141 183 460 469 231 731 687 303 715 884 105 727"
        );
    }

    /// Общие примеры с `formatMoney` (`apps/ui/src/lib/format/money.test.ts`): знаки, которые есть в
    /// шрифте документов, печатаются как в интерфейсе.
    const FORMAT_MONEY_EXAMPLES: [(i64, &str, &str); 7] = [
        (650_000, "$", "6\u{202f}500\u{a0}$"),
        (650_050, "$", "6\u{202f}500,50\u{a0}$"),
        (0, "€", "0\u{a0}€"),
        (5, "$", "0,05\u{a0}$"),
        (12_345_678_900, "$", "123\u{202f}456\u{202f}789\u{a0}$"),
        (-50_000, "$", "\u{2212}500\u{a0}$"),
        (650_000, "", "6\u{202f}500"),
    ];

    #[test]
    fn format_money_doc_matches_the_interface() {
        for (kopecks, symbol, shown) in FORMAT_MONEY_EXAMPLES {
            let m = Money::from_kopecks(kopecks);
            assert_eq!(format_money_doc(m, symbol), shown, "{kopecks} {symbol}");
        }
    }

    #[test]
    fn format_money_doc_replaces_signs_the_font_lacks() {
        let m = Money::from_rubles(1500);
        assert_eq!(format_money_doc(m, "₽"), "1\u{202f}500\u{a0}руб.");
        assert_eq!(format_money_doc(m, "₸"), "1\u{202f}500\u{a0}тг");
        assert_eq!(format_money_doc(m, "₴"), "1\u{202f}500\u{a0}грн");
        assert_eq!(format_money_doc(m, "руб."), "1\u{202f}500\u{a0}руб.");
        assert_eq!(format_money_doc(m, "Br"), "1\u{202f}500\u{a0}Br");
    }

    #[test]
    fn doc_text_replaces_every_sign_the_font_lacks_and_only_once() {
        assert_eq!(
            doc_text("Оплата 500 ₽, 2000 ₸ или 70₴."),
            "Оплата 500 руб., 2000 тг или 70грн."
        );
        assert_eq!(doc_text("₽₽"), "руб.руб.");
        for text in ["Без знаков: $ € руб.", "", "₽ и ₸", "₴"] {
            let once = doc_text(text);
            assert_eq!(doc_text(&once), once, "{text:?}");
        }
        assert!(matches!(doc_text("1 500 $"), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn serde_is_plain_kopecks() {
        assert_eq!(
            serde_json::to_string(&Money::from_kopecks(650_050)).unwrap(),
            "650050"
        );
        assert_eq!(
            serde_json::from_str::<Money>("650050").unwrap(),
            Money::from_kopecks(650_050)
        );
    }
}

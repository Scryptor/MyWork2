//! Нормализация телефонных номеров для поиска и сопоставления.

mod metadata;
pub use metadata::{calling_code, national_start, split_code, valid_number};

/// Оставляет в строке только цифры.
pub fn normalize_phone(input: &str) -> String {
    input.chars().filter(char::is_ascii_digit).collect()
}

/// У мобильного номера с префиксом 7 или 8 национальная часть начинается с 9.
/// Работает и с началом номера при наборе.
pub fn mobile_without_code(digits: &str) -> Option<&str> {
    digits
        .strip_prefix(['7', '8'])
        .filter(|part| part.starts_with('9'))
}

/// Старые российские номера имеют ключ из десяти цифр. Все остальные полные номера
/// сравниваем целиком. «+» отличает международные от местных («=» при длине от 10).
pub fn key(input: &str, country: Option<&str>) -> String {
    let digits = normalize_phone(input);
    if digits.is_empty() {
        return digits;
    }
    match country {
        None if digits.len() == 10 => digits,
        None if digits.len() == 11 && digits.starts_with(['7', '8']) => digits[1..].to_owned(),
        None | Some("none") if digits.len() >= 10 => format!("={digits}"),
        None | Some("none") => digits,
        Some(_) if digits.len() == 11 && digits.starts_with('7') => digits[1..].to_owned(),
        Some(_) => format!("+{digits}"),
    }
}

/// Историческое правило импорта MyWork 2 для разбора склеенных групп цифр
/// и привязки исходных строк. Для записей рабочей базы используется [key].
pub fn phone_key(input: &str) -> String {
    let digits = normalize_phone(input);
    digits[digits.len().saturating_sub(10)..].to_owned()
}

pub fn dial_number(input: &str, country: Option<&str>) -> String {
    let digits = normalize_phone(input);
    if digits.is_empty() {
        return digits;
    }
    match country {
        None if digits.len() == 10 => format!("+7{digits}"),
        None if digits.len() == 11 && digits.starts_with(['7', '8']) => {
            format!("+7{}", &digits[1..])
        }
        None | Some("none") => digits,
        Some(_) => format!("+{digits}"),
    }
}

pub fn display(digits: &str, country: Option<&str>) -> String {
    match country {
        None => format_phone(digits),
        Some("none") => digits.to_owned(),
        Some(_) if digits.is_empty() || !digits.bytes().all(|n| n.is_ascii_digit()) => {
            digits.to_owned()
        }
        Some(_) => metadata::international(digits),
    }
}

/// Номер для показа и печати: российский (10 цифр, 11 с 7 или 8 в начале) — «+7 921 123-45-67»,
/// городской из 6 цифр — «12-34-56», остальное как есть. То же, что `formatPhone` в
/// `apps/ui/src/lib/format/phone.ts`; примеры в тестах обеих сторон общие.
pub fn format_phone(digits: &str) -> String {
    let all: Vec<char> = digits.chars().collect();
    let mut d = all.as_slice();
    if d.len() == 11 && matches!(d.first(), Some('7' | '8')) {
        d = &d[1..];
    }
    let text = |part: &[char]| part.iter().collect::<String>();
    if d.len() == 10 {
        return format!(
            "+7 {} {}-{}-{}",
            text(&d[..3]),
            text(&d[3..6]),
            text(&d[6..8]),
            text(&d[8..])
        );
    }
    if all.len() == 6 {
        return format!(
            "{}-{}-{}",
            text(&all[..2]),
            text(&all[2..4]),
            text(&all[4..])
        );
    }
    digits.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_full_foreign_digits_do_not_collide_with_a_russian_number() {
        assert_ne!(key("12025550143", None), key("72025550143", None));
        assert_eq!(phone_key("10009211234567"), phone_key("89211234567"));
    }

    #[test]
    fn country_is_preserved_in_display_dial_and_comparison() {
        for (number, country, shown, dial) in [
            ("12025550143", "US", "+1 202 555-0143", "+12025550143"),
            ("375290000000", "BY", "+375 29 000 00 00", "+375290000000"),
            ("77010000000", "KZ", "+7 701 000-00-00", "+77010000000"),
            ("390212345678", "IT", "+39 02 1234 5678", "+390212345678"),
            ("0123456789", "none", "0123456789", "0123456789"),
            (
                "88812345678901",
                "intl",
                "+888 123 456 78901",
                "+88812345678901",
            ),
        ] {
            assert!(valid_number(number, country));
            assert_eq!(display(number, Some(country)), shown);
            assert_eq!(dial_number(number, Some(country)), dial);
        }
        assert_eq!(key("79000000000", Some("RU")), key("89000000000", None));
        assert_ne!(key("12025550143", Some("US")), key("12025550143", None));
        assert_ne!(
            key("12025550143", Some("US")),
            key("72025550143", Some("RU"))
        );
        assert_ne!(key("0123456789", Some("none")), key("0123456789", None));
        assert_eq!(key("812345", Some("none")), key("812345", None));
        for (number, country) in [
            ("1", "US"),
            ("12025550143", "BY"),
            ("37529", "BY"),
            ("12345", "ZZ"),
            ("1234", "none"),
            ("99999999999", "intl"),
        ] {
            assert!(!valid_number(number, country));
        }
    }

    /// Общие примеры с `formatPhone` (`apps/ui/src/lib/format/phone.test.ts`).
    const FORMAT_PHONE_EXAMPLES: [(&str, &str); 8] = [
        ("89211234567", "+7 921 123-45-67"),
        ("79211234567", "+7 921 123-45-67"),
        ("9211234567", "+7 921 123-45-67"),
        ("123456", "12-34-56"),
        ("12345", "12345"),
        ("19211234567", "19211234567"),
        ("4951234567890", "4951234567890"),
        ("", ""),
    ];

    #[test]
    fn format_phone_matches_the_interface() {
        for (digits, shown) in FORMAT_PHONE_EXAMPLES {
            assert_eq!(format_phone(digits), shown, "{digits}");
        }
    }

    #[test]
    fn phone_key_matches_7_8_and_short_forms() {
        assert_eq!(normalize_phone("+7 (921) 123-45-67"), "79211234567");
        assert_eq!(phone_key("+7 (921) 123-45-67"), "9211234567");
        assert_eq!(phone_key("8 921 123 45 67"), "9211234567");
        assert_eq!(phone_key("9211234567"), "9211234567");
        assert_eq!(phone_key("12-34-5"), "12345");
        assert_eq!(phone_key(""), "");
    }
}

//! Графический ключ устройства. Номера идут по строкам слева направо, начиная с 1.
//! Сетка 3×3 сохраняет прежнюю запись «1596». На больших сетках указываем размер и
//! отделяем номера запятыми, например «4:1,6,11,16». Пустая строка означает отсутствие ключа.

pub const PATTERN_MIN_POINTS: usize = 4;
const INVALID: &str = "Укажите номера точек выбранной сетки без повторов";

/// Возвращает сторону сетки и проверенные номера в порядке ввода.
fn parse_pattern(text: &str) -> Result<(u8, Vec<u8>), &'static str> {
    let (side, numbers) = match text.split_once(':') {
        Some(("4", numbers)) => (4u8, numbers),
        Some(("5", numbers)) => (5, numbers),
        Some(_) => return Err(INVALID),
        None => (3, text),
    };
    let max = side * side;
    let mut points = Vec::new();
    let mut push = |n: u8| {
        if n == 0 || n > max {
            return Err(INVALID);
        }
        if points.contains(&n) {
            return Err("Точка графического ключа не повторяется");
        }
        points.push(n);
        Ok(())
    };
    if side == 3 {
        for b in numbers.bytes() {
            push(b.saturating_sub(b'0'))?;
        }
    } else {
        for token in numbers.split(',') {
            if token.len() > 2 || token.starts_with(['0', '+']) {
                return Err(INVALID);
            }
            push(token.parse().map_err(|_| INVALID)?)?;
        }
    }
    if !text.is_empty() && points.len() < PATTERN_MIN_POINTS {
        return Err("В графическом ключе не меньше 4 точек");
    }
    Ok((side, points))
}

/// Допустим пустой ключ или хотя бы четыре разные точки своей сетки.
pub fn validate_pattern(text: &str) -> Result<(), &'static str> {
    parse_pattern(text).map(|_| ())
}

/// Поле шаблона содержит размер большой сетки, даже если все номера однозначные.
pub fn pattern_text(text: &str) -> String {
    let Ok((side, points)) = parse_pattern(text) else {
        return String::new();
    };
    let mut parts = Vec::new();
    if side != 3 {
        parts.push(format!("{side}×{side}"));
    }
    parts.extend(points.iter().map(u8::to_string));
    parts.join(" · ")
}

/// Восстанавливает сетку для рисунка из значения текстового поля документа.
pub fn pattern_from_text(label: &str) -> Option<(u8, Vec<u8>)> {
    let value = if let Some(rest) = label.strip_prefix("4×4 · ") {
        format!("4:{}", rest.replace(" · ", ","))
    } else if let Some(rest) = label.strip_prefix("5×5 · ") {
        format!("5:{}", rest.replace(" · ", ","))
    } else {
        label.replace(" · ", "")
    };
    parse_pattern(&value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_four_to_nine_distinct_points_are_valid() {
        for ok in ["", "1589", "123456789"] {
            assert_eq!(validate_pattern(ok), Ok(()), "{ok:?}");
        }
    }

    #[test]
    fn short_repeated_foreign_and_long_patterns_are_invalid() {
        // 3 точки, повтор, `0`, буква, 10 знаков.
        for bad in ["158", "1123", "1580", "a123", "1234567891"] {
            assert!(validate_pattern(bad).is_err(), "{bad:?}");
        }
        assert_eq!(PATTERN_MIN_POINTS, 4);
    }

    #[test]
    fn larger_grids_keep_the_side_and_whole_point_numbers() {
        for (value, label) in [
            ("4:1,6,11,16", "4×4 · 1 · 6 · 11 · 16"),
            ("5:1,7,13,19,25", "5×5 · 1 · 7 · 13 · 19 · 25"),
            ("5:1,2,3,4", "5×5 · 1 · 2 · 3 · 4"),
        ] {
            assert_eq!(validate_pattern(value), Ok(()));
            assert_eq!(pattern_text(value), label);
        }
        for size in [4, 5] {
            let all = (1..=size * size)
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(validate_pattern(&format!("{size}:{all}")), Ok(()));
        }
    }

    #[test]
    fn rejects_ambiguous_malformed_or_duplicate_points() {
        for bad in [
            "3:1,2,3,4",
            "6:1,2,3,4",
            "4:",
            "4:1234",
            "4:1,6,11",
            "5:11,23,25",
            "4:1,6,11,17",
            "5:1,7,13,26",
            "5:1,11,21,11",
            "4:0,1,2,3",
            "4:1,,6,11,16",
            "4:01,6,11,16",
            "5:1,2,3,+4",
            "5:1,2,3,4,",
            "5:1, 2,3,4",
        ] {
            assert!(validate_pattern(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn pattern_prints_its_points_joined_by_middle_dots() {
        assert_eq!(pattern_text("158963"), "1 · 5 · 8 · 9 · 6 · 3");
        assert_eq!(pattern_text(""), "");
    }
}

//! Общие договоры мастерской и ссылки на их части из печатных бланков.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

/// Текст версии 1 для начального заполнения. Не менять после выпуска миграции.
pub const TERMS_V1: &str = include_str!("act_terms_v1.txt");
pub const TERMS_HEADING: &str = "Условия обслуживания";
pub const TERMS_CONSENT: &str = "С комплектацией, описанием неисправностей и повреждений, условиями ремонта оборудования ознакомлен(а) и согласен(а).";

code_enum! { TermsGroup {
    Intake => "intake",
    Issue => "issue",
}}

code_enum! { TermsPartKind {
    Heading => "heading",
    Body => "body",
    Consent => "consent",
}}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TermsPart {
    pub group: TermsGroup,
    pub part: TermsPartKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TermsValue {
    pub text: String,
    pub formatted: bool,
}

/// Только для первичного заполнения и импорта из MyWork 2. Существующий
/// текст, включая разметку и пробелы, принадлежит мастерской.
pub fn initial_terms(source: Option<&str>) -> TermsValue {
    match source {
        Some(text) if !text.trim().is_empty() => TermsValue {
            text: text.to_owned(),
            formatted: false,
        },
        _ => TermsValue {
            text: TERMS_V1.to_owned(),
            formatted: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn act_terms_v1_verbatim() {
        assert_eq!(TERMS_HEADING, "Условия обслуживания");
        assert_eq!(TERMS_V1.lines().count(), 13);
        assert_eq!(TERMS_V1, TERMS_V1.trim());
        for (index, line) in TERMS_V1.lines().enumerate() {
            assert!(line.starts_with(&format!("{}. ", index + 1)), "{line}");
        }
        assert!(
            TERMS_V1
                .lines()
                .nth(9)
                .unwrap()
                .contains(" *Правила бытового обслуживания")
        );
        assert_eq!(
            TERMS_CONSENT,
            "С комплектацией, описанием неисправностей и повреждений, условиями ремонта оборудования ознакомлен(а) и согласен(а)."
        );
    }
}

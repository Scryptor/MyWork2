//! Ручное подтверждение функций в рамках одного осмотра.
use crate::{
    Check, CheckDetails, CheckId, CheckStatus, DeviceId, Method, Outcome,
    report::fields::manual_features,
};

// Для отдельной попытки начало отсчёта — 0. В осмотре номер и время ставит сеанс.
pub fn record_attempt(device: Option<DeviceId>, check: CheckId, outcome: Outcome) -> Check {
    Check {
        id: check,
        device,
        method: Method::Manual,
        attempt: 1,
        at_ms: 0,
        status: outcome.status,
        details: outcome.details,
        note: outcome.note,
    }
}

pub fn port(id: CheckId) -> bool {
    matches!(id, CheckId::UsbData | CheckId::UsbPower | CheckId::UsbVideo)
}

pub fn supported(id: CheckId) -> bool {
    port(id) || !manual_features(id).is_empty()
}

pub fn mark(details: &mut CheckDetails, id: CheckId, feature: &str, passed: Option<bool>) {
    if !manual_features(id).contains(&feature) {
        return;
    }
    for (field, yes) in [(&mut details.passed, true), (&mut details.failed, false)] {
        let items = field.get_or_insert_default();
        items.retain(|name| name != feature);
        if passed == Some(yes) {
            items.push(feature.to_owned());
            items.sort();
        }
    }
}

pub fn result(details: &CheckDetails) -> Option<CheckStatus> {
    if details.failed.as_ref().is_some_and(|f| !f.is_empty()) {
        Some(CheckStatus::Failed)
    } else if details.passed.as_ref().is_some_and(|f| !f.is_empty()) {
        Some(CheckStatus::Passed)
    } else {
        None
    }
}

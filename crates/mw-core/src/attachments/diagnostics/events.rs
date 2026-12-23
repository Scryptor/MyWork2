//! События прогона хранят время от начала осмотра, включая подготовку.
use super::DiagnosticEvent;
use pcd::{Report, Scalar, ui::presentation as labels};
use std::collections::HashMap;

fn text(s: &str) -> &str {
    match s {
        "device_added" => "Устройство подключено",
        "device_removed" => "Устройство отключено",
        "sample_missing" => "Пропало показание",
        "sample_resumed" => "Показания восстановились",
        "power_change" => "Смена питания",
        "throttle_start" => "Начало ограничения производительности",
        "throttle_end" => "Конец ограничения производительности",
        "protection" => "Сработала защита",
        "calculation_error" => "Ошибка вычислений",
        "phase_change" => "Смена фазы",
        "workers_stopped" => "Нагрузка завершена",
        "stop_unconfirmed" => "Остановка не подтверждена",
        "recording_limit" => "Достигнут предел записи",
        "temperature" => "Температура",
        "sensor_lost" => "Потеря датчика",
        "device_lost" => "Потеря устройства",
        "worker_lost" => "Потеря исполнителя",
        "window_timeout" => "Окно не отвечает",
        "sleep" => "Переход в сон",
        "limit" => "Достигнут предел",
        "manual" => "Остановка мастером",
        "crash" => "Сбой программы",
        "thermal" => "По температуре",
        "power_limit" => "По мощности",
        "current_limit" => "По току",
        "denied" => "Нет доступа",
        "timeout" => "Время ожидания истекло",
        "unsupported" => "Не поддерживается",
        "absent" => "Отсутствует",
        "error" => "Ошибка",
        "unknown" => "Нет сведений",
        "ac" => labels::power(pcd::Power::Ac),
        "battery" => labels::power(pcd::Power::Battery),
        "idle" => labels::phase(pcd::PhaseKind::Idle),
        "load" => labels::phase(pcd::PhaseKind::Load),
        "cooldown" => labels::phase(pcd::PhaseKind::Cooldown),
        "observe" => labels::phase(pcd::PhaseKind::Observe),
        _ => s,
    }
}

fn reading(v: &Scalar) -> String {
    match v {
        Scalar::Flag(true) => "Да".into(),
        Scalar::Flag(false) => "Нет".into(),
        Scalar::Text(s) => text(s).into(),
        Scalar::Signed(n) => n.to_string(),
        Scalar::Unsigned(n) => n.to_string(),
        Scalar::Number(n) => n.to_string().replace('.', ","),
    }
}

pub(super) fn events(report: &Report) -> Vec<DiagnosticEvent> {
    let mut names = HashMap::new();
    for (i, d) in report.devices.iter().enumerate() {
        names.insert(d.id.as_str(), format!("№{} · {}", i + 1, d.name));
    }
    for (i, c) in report.channels.iter().enumerate() {
        names.insert(&c.id, format!("Канал {} · {}", i + 1, c.id));
    }
    report
        .events
        .iter()
        .map(|event| {
            let details = [
                event
                    .target
                    .as_deref()
                    .and_then(|id| names.get(id))
                    .cloned(),
                event.cause.as_deref().map(|s| text(s).into()),
                event.code.map(|n| format!("Код {n}")),
                event.value.as_ref().map(reading),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            DiagnosticEvent {
                at_ms: event.at_ms,
                label: text(&event.kind).into(),
                details,
            }
        })
        .collect()
}

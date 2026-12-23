use super::*;
use crate::{
    GroupState,
    ui::{scene::*, start::stage},
};

fn button(scene: &mut Scene, rect: Rect, label: &str, action: SendAction, style: Style) {
    scene.button(rect, label, Action::Delivery(action), style);
}

fn line(s: &mut Scene, b: Rect, text: impl Into<String>, color: Color) {
    s.label(
        b,
        text,
        if s.compact { 14 } else { 16 },
        color,
        false,
        Align::Left,
    );
}

fn order(value: Option<&Order>) -> String {
    match value {
        Some(Order::Number(n)) => format!("№ {n}"),
        Some(Order::Barcode(s)) => format!("Штрихкод {s}"),
        None => "Без заказа".into(),
    }
}

fn describe(w: &Workshop) -> String {
    format!("{}   ·   {}", w.address, w.label())
}

fn selected(v: &ViewState) -> String {
    if let Some(w) = &v.delivery.selected {
        return describe(w);
    }
    if v.delivery.search.is_some() {
        return "Ищем мастерские…".into();
    }
    match &v.delivery.results {
        None => "Мастерская не выбрана".into(),
        Some(Ok(rows)) if rows.is_empty() => "Ничего не найдено. Укажите адрес вручную.".into(),
        Some(Ok(rows)) => format!("Найдено мастерских {} · выберите адрес", rows.len()),
        Some(Err(())) => "Поиск недоступен. Укажите адрес вручную.".into(),
    }
}

fn binding(v: &ViewState) -> String {
    let report = v.report().unwrap();
    if v.conflict() {
        format!(
            "В отчёте {} · выбран {}",
            order(report.order.as_ref()),
            order(v.order())
        )
    } else {
        format!("{}   ·   {}", stage(report.stage), order(v.order()))
    }
}

fn auto(v: &ViewState) -> Option<&'static str> {
    match v.session().and_then(Session::consent)? {
        Milestone::InventoryReady => Some("После автоматического сбора"),
        Milestone::InspectionCompleted => Some("После завершения осмотра"),
        Milestone::RunEnded => None,
    }
}

fn home(s: &mut Scene, v: &ViewState, b: Rect) {
    let h = ((b.h - 50) / 4).min(if s.compact { 46 } else { 64 });
    let folder = v
        .files
        .folder
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or("Не выбрана".into());
    for (i, (label, text, action)) in [
        ("Мастерская", selected(v), SendAction::Workshops),
        (
            if v.running() {
                "Этап и заказ"
            } else {
                "№ заказа / штрихкод"
            },
            binding(v),
            SendAction::Order,
        ),
        ("Папка", folder, SendAction::Folder),
    ]
    .into_iter()
    .enumerate()
    {
        let row = b.row(i as i32 * h, h - 4);
        button(s, row.part(0, 200), label, action, Style::Normal);
        line(
            s,
            row.part(216, row.w - 218),
            text,
            if i == 1 && v.conflict() { RED } else { LIGHT },
        );
    }
    let status = b.row(3 * h, h);
    if let Some(label) = auto(v) {
        line(
            s,
            status.part(0, status.w - 190),
            format!("Автоотправка · {label}"),
            AQUA,
        );
        button(
            s,
            status.part(status.w - 184, 184),
            "Отменить",
            SendAction::CancelAuto,
            Style::Link,
        );
    } else if let Some((text, color)) = v.delivery.status() {
        line(s, status, text, color);
    } else {
        line(
            s,
            status,
            if v.opened.is_some() && v.order().is_none() {
                "Без заказа · укажите номер для очереди. Файл останется без изменений."
            } else {
                "Приём пока недоступен. Можно сохранить отчёт и отложить отправку."
            },
            AMBER,
        );
    }
    let row = b.row(b.h - 42, 39);
    button(
        s,
        row.column(0, 3, 8),
        "Ввести адрес",
        SendAction::Address,
        Style::Normal,
    );
    button(
        s,
        row.column(1, 3, 8),
        "Очередь",
        SendAction::Queue,
        Style::Normal,
    );
    button(
        s,
        row.column(2, 3, 8),
        "Предпросмотр",
        SendAction::Preview,
        Style::Primary,
    );
}

fn pages(s: &mut Scene, v: &ViewState, r: Rect, count: usize) -> usize {
    let index = v.delivery.page.min(count.saturating_sub(1));
    button(
        s,
        r.part(0, 53),
        "‹",
        SendAction::Previous,
        if index > 0 {
            Style::Normal
        } else {
            Style::Disabled
        },
    );
    button(
        s,
        r.part(r.w - 53, 53),
        "›",
        SendAction::Next,
        if index + 1 < count {
            Style::Normal
        } else {
            Style::Disabled
        },
    );
    s.label(
        r.part(54, r.w - 108),
        format!("{} из {}", index + 1, count.max(1)),
        14,
        MUTED,
        false,
        Align::Center,
    );
    index
}

fn workshops(s: &mut Scene, v: &ViewState, b: Rect) {
    let row = b.row(b.h - 42, 39);
    let list = v.delivery.workshops();
    let h = if s.compact { 38 } else { 50 };
    let per_page = ((b.h - 48) / h).max(1) as usize;
    let page = pages(
        s,
        v,
        row.part(row.w - 207, 207),
        list.len().div_ceil(per_page),
    );
    if v.delivery.search.is_some() || list.is_empty() {
        let msg = if v.delivery.search.is_some() {
            "Ищем мастерские…"
        } else if v.delivery.results.is_none() {
            "Нажмите «Найти мастерскую» или укажите адрес вручную."
        } else if matches!(v.delivery.results, Some(Err(_))) {
            "Не удалось начать поиск. Проверьте подключение к локальной сети."
        } else {
            "Мастерские не найдены. Проверьте сеть или укажите адрес вручную."
        };
        line(s, b.row(0, 42), msg, SOFT);
        line(
            s,
            b.row(44, 40),
            "Без адресата можно сохранить отчёт отдельно.",
            MUTED,
        );
    } else {
        for (i, w) in list.iter().skip(page * per_page).take(per_page).enumerate() {
            let r = b.row(h * i as i32, h - 5);
            let current = v
                .delivery
                .selected
                .as_ref()
                .is_some_and(|x| x.address == w.address);
            s.block(
                r,
                if current { RAISED } else { CARD },
                if current { TEAL } else { BORDER },
                6,
            );
            s.register(r, Action::Delivery(SendAction::Choose(w.address)), true);
            line(s, r.part(13, 220), w.address.to_string(), AQUA);
            line(s, r.part(241, r.w - 248), w.label(), LIGHT);
        }
    }
    button(
        s,
        row.part(0, 208),
        if v.delivery.results.is_some() {
            "Повторить поиск"
        } else {
            "Найти мастерскую"
        },
        SendAction::Discover,
        if v.delivery.search.is_none() {
            Style::Primary
        } else {
            Style::Disabled
        },
    );
    button(
        s,
        row.part(218, 198),
        "Ввести адрес",
        SendAction::Address,
        Style::Normal,
    );
}

fn completeness(r: &Report) -> String {
    if r.collection.mode == CollectionMode::Selected {
        return "Отдельные проверки".into();
    }
    let groups = &r.collection.groups;
    let ok = groups
        .values()
        .filter(|&&state| state == GroupState::Complete)
        .count();
    let msg = if groups.values().any(|g| g.waiting()) {
        "Идёт сбор"
    } else if ok == groups.len() {
        "Сбор завершён"
    } else {
        "Неполный сбор"
    };
    format!("{msg} · групп {ok}/{}", groups.len())
}

fn preview(s: &mut Scene, v: &ViewState, b: Rect) {
    let r = v.report().unwrap();
    let h = ((b.h - 47) / 5).min(42);
    let slot = |i| b.row(i * h, h);
    line(s, slot(0).column(0, 2, 12), selected(v), LIGHT);
    line(
        s,
        slot(0).column(1, 2, 12),
        binding(v),
        if v.conflict() { RED } else { LIGHT },
    );
    line(
        s,
        slot(1),
        format!(
            "{}   ·   Устройств {}   ·   Проверок {}   ·   Точек {}",
            completeness(r),
            r.devices.len(),
            r.checks.len(),
            r.samples.len()
        ),
        SOFT,
    );
    line(
        s,
        slot(2).column(0, 2, 12),
        format!(
            "Модель · {}",
            r.machine.model.as_deref().unwrap_or("нет данных")
        ),
        SOFT,
    );
    line(
        s,
        slot(2).column(1, 2, 12),
        format!(
            "Серийный номер · {}",
            r.machine.serial.as_deref().unwrap_or("нет данных")
        ),
        SOFT,
    );
    let note =
        r.checks.iter().filter(|c| !c.note.is_empty()).count() + usize::from(!r.note.is_empty());
    button(
        s,
        slot(3).part(0, 226),
        "Состав и замечания",
        SendAction::Contents,
        Style::Link,
    );
    line(
        s,
        slot(3).part(234, b.w - 234),
        format!("Технические идентификаторы · замечаний {note}"),
        AMBER,
    );
    let target = v.target().is_some();
    let msg = if v.conflict() {
        "Сверьте заказ при импорте. Подготовка приостановлена."
    } else if !target {
        "Без мастерской и заказа сохранится только файл."
    } else if !v.running() {
        "Готовый файл · заказ для отправки хранится отдельно."
    } else if let Some(msg) = auto(v) {
        msg
    } else if r.collection.mode == CollectionMode::Full && r.collection.auto_at_ms.is_some() {
        "Первичный сбор завершён. Текущий снимок можно отложить по кнопке."
    } else {
        "Автоотправка выключена. Можно выбрать одно предстоящее событие."
    };
    line(s, slot(4), msg, if v.conflict() { RED } else { SOFT });
    let row = b.row(b.h - 42, 39);
    let can_finish = v.can_arm(Milestone::InspectionCompleted);
    let can_inventory = v.can_arm(Milestone::InventoryReady);
    let count = 1 + i32::from(can_finish) + i32::from(can_inventory);
    let mut index = 0;
    for (enabled, event, label) in [
        (
            can_inventory,
            Milestone::InventoryReady,
            "После автоматического сбора",
        ),
        (
            can_finish,
            Milestone::InspectionCompleted,
            "После завершения осмотра",
        ),
    ] {
        if enabled {
            button(
                s,
                row.column(index, count, 6),
                label,
                SendAction::Auto(event),
                if target {
                    Style::Normal
                } else {
                    Style::Disabled
                },
            );
            index += 1;
        }
    }
    button(
        s,
        row.column(index, count, 6),
        if target {
            "Отложить сейчас"
        } else {
            "Сохранить только файл"
        },
        SendAction::Now,
        if v.conflict() {
            Style::Disabled
        } else {
            Style::Primary
        },
    );
}

fn contents(s: &mut Scene, v: &ViewState, b: Rect) {
    let report = v.report().unwrap();
    let h = if s.compact { 25 } else { 33 };
    let per_page = ((b.h - 48) / h).max(1) as usize;
    let mut rows = vec![];
    let mut add = |value: &str| {
        let chars = value.chars().collect::<Vec<_>>();
        rows.extend(chars.chunks(40).map(|c| c.iter().collect::<String>()));
    };
    add(&selected(v));
    add(&binding(v));
    add(&format!(
        "Модель · {}",
        report.machine.model.as_deref().unwrap_or("нет данных")
    ));
    add(&format!(
        "Серийный номер · {}",
        report.machine.serial.as_deref().unwrap_or("нет данных")
    ));
    add("Идентификаторы оборудования, драйверы, результаты проверок и графики");
    if !report.note.is_empty() {
        add(&format!("Заметка · {}", report.note));
    }
    for c in report.checks.iter().filter(|c| !c.note.is_empty()) {
        add(&format!(
            "{} · попытка {} · {}",
            start::tool(c.id).0,
            c.attempt,
            c.note
        ));
    }
    let page = pages(
        s,
        v,
        b.row(b.h - 43, 39).part(b.w - 230, 230),
        rows.len().div_ceil(per_page),
    );
    for (i, text) in rows.iter().skip(page * per_page).take(per_page).enumerate() {
        line(s, b.row(i as i32 * h, h), text, LIGHT);
    }
}

fn queue(s: &mut Scene, v: &ViewState, b: Rect) {
    let h = ((b.h - 46) / 5).min(43);
    let row = |i| b.row(h * i, h);
    let entry = v.delivery.entry();
    let (msg, color) = v.delivery.message(entry).unwrap_or((
        "Откройте сохранённый файл, чтобы проверить очередь.".into(),
        MUTED,
    ));
    line(s, row(0), msg, color);
    if v.delivery.history.len() > 1 {
        pages(
            s,
            v,
            b.row(b.h - 42, 39).part(b.w - 230, 230),
            v.delivery.history.len(),
        );
    }
    let Some(entry) = entry else {
        return;
    };
    let status = &entry.status;
    let file = status.file();
    if let Some((target, original_stage)) = status.destination() {
        line(s, row(1), describe(&target.workshop), LIGHT);
        line(
            s,
            row(2),
            format!(
                "{} · {} · ред. {}",
                stage(original_stage),
                order(Some(&target.target_order)),
                file.key.revision
            ),
            LIGHT,
        );
        if v.differs(target) {
            line(
                s,
                row(3),
                "Сверьте заказ и мастерскую. Автоматическое перенаправление исключено.",
                RED,
            );
        } else {
            let msg = match (&v.delivery.search, &v.delivery.results) {
                (Some(_), _) => "Ищем мастерскую…",
                (None, Some(Ok(rows)))
                    if rows.iter().any(|w| w.address == target.workshop.address) =>
                {
                    "Мастерская найдена · Приём пока недоступен"
                }
                (None, Some(Ok(_))) => "Мастерская не ответила. Выбранный адрес сохранён.",
                (None, Some(Err(_))) => "Не удалось повторить поиск. Выбранный адрес сохранён.",
                _ => "Повтор проверяет исходный файл. Приём в MyWork пока недоступен.",
            };
            line(s, row(3), msg, AMBER);
        }
    }
    line(s, row(4), file.path.to_string_lossy(), SOFT);
    if matches!(status, Status::Only(_)) {
        return;
    }
    button(
        s,
        b.row(b.h - 42, 39).part(0, 252),
        "Повторить проверку",
        SendAction::Retry,
        if !v.retry_busy(entry) {
            Style::Primary
        } else {
            Style::Disabled
        },
    );
}

pub(in crate::ui) fn draw(s: &mut Scene, v: &ViewState, b: Rect, panel: Panel) {
    match panel {
        Panel::Send => home(s, v, b),
        Panel::Workshops => workshops(s, v, b),
        Panel::Address => {
            line(
                s,
                b.row(0, 30),
                "Укажите IPv4 и порт через двоеточие.",
                SOFT,
            );
            s.field(b.row(34, 48));
            line(
                s,
                b.row(90, 32),
                "Адрес используется только для локальной очереди.",
                AMBER,
            );
            s.button(
                b.row(b.h - 43, 39).part(b.w - 235, 235),
                "Выбрать мастерскую",
                Action::Apply,
                Style::Primary,
            );
        }
        Panel::SendPreview => preview(s, v, b),
        Panel::Contents => contents(s, v, b),
        Panel::Queue => queue(s, v, b),
        _ => (),
    }
}

use super::{scene::*, *};
use crate::{CheckId, CollectionMode};
use CheckId::*;

const TOOLS: [CheckId; 15] = [
    KeyboardKeys,
    CameraPreview,
    AudioLeft,
    MicrophoneLevel,
    WifiConnection,
    DisplayColors,
    TouchpadGestures,
    PointerMotion,
    BluetoothConnection,
    EthernetLink,
    UsbData,
    UsbPower,
    UsbVideo,
    PowerCharge,
    PowerWake,
];

pub(super) fn tool(id: CheckId) -> (&'static str, Icon) {
    match id {
        KeyboardKeys => ("Клавиатура", Icon::Keyboard),
        CameraPreview => ("Камера", Icon::Camera),
        AudioLeft | AudioRight => ("Звук", Icon::Sound),
        MicrophoneLevel => ("Микрофон", Icon::Mic),
        WifiConnection => ("Wi-Fi", Icon::Wifi),
        DisplayColors => ("Экран", Icon::Display),
        TouchpadGestures => ("Тачпад", Icon::Pointer),
        PointerMotion => ("Мышь", Icon::Pointer),
        BluetoothConnection => ("Bluetooth", Icon::Bluetooth),
        EthernetLink => ("Ethernet", Icon::Network),
        UsbData => ("USB · данные", Icon::Usb),
        UsbPower => ("USB · питание", Icon::Power),
        UsbVideo => ("USB · видео", Icon::Display),
        PowerCharge => ("Зарядка", Icon::Power),
        PowerWake => ("Сон и выход", Icon::Power),
        CpuCompute => ("Процессор", Icon::Scan),
        GpuCompute => ("Видеокарта", Icon::Scan),
        MemoryPattern => ("Оперативная память", Icon::Scan),
        StorageRead => ("Чтение диска", Icon::Scan),
    }
}

fn tile(s: &mut Scene, r: Rect, item: Option<CheckId>) {
    let (label, icon) = item.map(tool).unwrap_or(("Все проверки", Icon::Grid));
    let large = !s.compact && r.h >= 76;
    let size = if large { 26 } else { 20 };
    let inset = if r.w > 205 { 18 } else { 11 };
    s.block(r, CARD, BORDER, 9);
    s.register(r, item.map(Action::Check).unwrap_or(Action::All), true);
    s.icon(
        Rect::new(r.x + inset, r.y + (r.h - size) / 2, size, size),
        icon,
        if item.is_none() { AQUA } else { SOFT },
    );
    let left = inset + size + 11;
    s.label(
        r.part(left, r.w - left - 6),
        label,
        if large { 19 } else { 15 },
        if item.is_none() { AQUA } else { LIGHT },
        true,
        Align::Left,
    );
}

pub(super) fn home(s: &mut Scene, view: &ViewState) {
    let b = s.body;
    let compact = s.compact;
    if matches!(view.mode, LaunchMode::View(_)) || view.reading {
        let r = b.inset(12);
        s.title(
            r.row(8, 48),
            if view.reading {
                "Читаем отчёт…"
            } else {
                "Просмотр отчёта"
            },
        );
        s.label(
            r.row(64, 34),
            view.error
                .as_deref()
                .unwrap_or("Здесь можно открыть файл .mwdiag без опроса этого компьютера."),
            16,
            if view.error.is_some() { RED } else { SOFT },
            false,
            Align::Left,
        );
        s.command(
            r.row(114, 45).part(0, 240),
            "Открыть отчёт",
            Action::Open,
            if view.reading {
                Style::Disabled
            } else {
                Style::Primary
            },
            Some(Icon::Folder),
        );
        return;
    }
    let heading = if compact { 38 } else { 57 };
    let hero_y = heading + if compact { 5 } else { 16 };
    let banner_h = if compact { 55 } else { 77 };
    let banner_y = b.h - banner_h;
    let usable = banner_y - hero_y;
    let hero_h = (usable / 3).clamp(50, 132);
    s.title(b.row(0, heading), "Диагностика компьютера");
    s.button(
        b.row(1, heading - 2).part(b.w - 244, 244),
        "Восстановить осмотр",
        Action::Recover,
        Style::Link,
    );
    for (i, (label, hint, icon, action)) in [
        (
            "Полный осмотр",
            "Состав ПК, драйверы и состояние устройств",
            Icon::Scan,
            Action::Full,
        ),
        (
            "Открыть отчёт",
            "Просмотр сохранённого файла .mwdiag",
            Icon::Folder,
            Action::Open,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let card = b
            .row(hero_y, hero_h)
            .column(i as i32, 2, if compact { 10 } else { 16 });
        let primary = i == 0;
        let fg = if primary { INK } else { LIGHT };
        s.block(
            card,
            if primary { TEAL } else { RAISED },
            if primary { TEAL } else { BORDER },
            11,
        );
        s.register(card, action, true);
        let side = if compact { 23 } else { 31 };
        let inset = if compact { 14 } else { 22 };
        let start = side + inset * 2;
        let area = card.part(start, card.w - start - 30);
        s.icon(
            Rect::new(card.x + inset, card.y + (hero_h - side) / 2, side, side),
            icon,
            fg,
        );
        s.icon(
            Rect::new(card.x + card.w - 32, card.y + hero_h / 2 - 9, 18, 18),
            Icon::Arrow,
            fg,
        );
        let hint_visible = hero_h >= 74 && area.w >= 335;
        let label_rect = if hint_visible {
            area.row(hero_h / 2 - 30, 33)
        } else {
            area
        };
        s.label(
            label_rect,
            label,
            if compact { 19 } else { 23 },
            fg,
            true,
            Align::Left,
        );
        if hint_visible {
            s.label(
                area.row(hero_h / 2 + 6, 25),
                hint,
                15,
                if primary { INK } else { SOFT },
                false,
                Align::Left,
            );
        }
    }
    let section = if compact { 34 } else { 54 };
    let tile_y = hero_y + hero_h + section;
    s.label(
        b.row(tile_y - section, section),
        "Проверить отдельно",
        if compact { 17 } else { 21 },
        LIGHT,
        true,
        Align::Left,
    );
    let gap = if compact { 7 } else { 12 };
    s.button(
        b.row(tile_y - section + 1, section - 2)
            .part(b.w - 214, 214),
        "Графики и нагрузка",
        Action::Charts,
        Style::Link,
    );
    let tile_h = (banner_y - tile_y - gap * 3) / 2;
    for i in 0..8 {
        let r = b
            .row(tile_y + (tile_h + gap) * (i / 4), tile_h)
            .column(i % 4, 4, gap);
        tile(
            s,
            r,
            if i == 7 {
                None
            } else {
                Some(TOOLS[i as usize])
            },
        );
    }
    let banner = b.row(banner_y, banner_h);
    s.block(banner.row(0, 1), BORDER, BORDER, 0);
    if let Some(error) = &view.error {
        s.label(banner, error, 15, RED, false, Align::Left);
    } else if view.access.limited() {
        let message = if view.access.can_retry() {
            s.button(
                banner.part(b.w - 180, 180).row((banner_h - 38) / 2 + 1, 38),
                "Повторить запрос",
                Action::RetryAccess,
                Style::Normal,
            );
            banner.part(0, b.w - 190)
        } else {
            banner
        };
        s.label(
            message.row(4, banner_h / 2),
            view.access.reason(),
            if compact { 15 } else { 17 },
            AMBER,
            true,
            Align::Left,
        );
        s.label(
            message.row(banner_h / 2, banner_h / 2),
            "Часть датчиков недоступна. Можно начать осмотр без них.",
            if compact { 14 } else { 16 },
            SOFT,
            false,
            Align::Left,
        );
    } else {
        s.label(
            banner,
            "Выберите проверку. Заказ и папку можно указать позже.",
            16,
            SOFT,
            false,
            Align::Left,
        );
    }
}

pub(super) fn all(s: &mut Scene, view: &ViewState) {
    let b = s.body;
    let top = if s.compact { 44 } else { 63 };
    s.title(b.row(0, top).part(0, b.w - 316), "Все проверки");
    s.button(
        b.row(2, top - 6).part(b.w - 302, 184),
        "Чтение диска",
        Action::Check(StorageRead),
        if view.disk_busy() {
            Style::Disabled
        } else {
            Style::Normal
        },
    );
    s.button(
        b.row(2, top - 6).part(b.w - 108, 108),
        "Назад",
        Action::Back,
        Style::Link,
    );
    let gap = if s.compact { 7 } else { 12 };
    let h = ((b.h - top - gap * 3) / 4).min(106);
    s.button(
        b.row(top + 3 * (h + gap), h).column(3, 4, gap),
        "Графики и нагрузка",
        Action::Charts,
        Style::Selected,
    );
    for (i, id) in TOOLS.into_iter().enumerate() {
        let i = i as i32;
        tile(
            s,
            b.row(top + (h + gap) * (i / 4), h).column(i % 4, 4, gap),
            Some(id),
        );
    }
}

pub(super) fn test(s: &mut Scene, view: &ViewState, id: CheckId) {
    if id == KeyboardKeys {
        return keyboard::draw(s, view);
    }
    let b = s.body;
    let (label, icon) = tool(id);
    let active = view.active_check.and_then(|i| {
        let report = view.report()?;
        Some((report, report.checks.get(i)?))
    });
    let title = active
        .filter(|(_, c)| c.device.is_some())
        .map_or_else(|| label.to_owned(), |(r, c)| summary::check_title(r, c));
    let source_width = if view.instrument.selected.is_some() {
        (b.w / 3).min(410)
    } else {
        0
    };
    s.title(b.row(0, 44).part(0, b.w - 194 - source_width), title);
    s.button(
        b.row(4, 36).part(b.w - 184, 184),
        "Этап и заказ",
        Action::Settings,
        Style::Normal,
    );
    if id == StorageRead {
        return disk::draw(s, view);
    }
    let area = b.row(51, b.h - 108);
    if crate::checks::manual::supported(id) {
        return ports::draw(s, view, id);
    }
    if checks::supported(id) {
        checks::draw(s, view, id);
        return;
    }
    s.block(area, CARD, BORDER, 9);
    let size = if s.compact { 36 } else { 55 };
    s.icon(
        Rect::new(area.x + 24, area.y + area.h / 2 - size / 2, size, size),
        icon,
        AQUA,
    );
    let content = area.part(size + 50, area.w - size - 66);
    s.label(
        content.row(content.h / 2 - 33, 29),
        "Инструмент пока недоступен в этой сборке",
        if s.compact { 18 } else { 22 },
        LIGHT,
        true,
        Align::Left,
    );
    s.label(
        content.row(content.h / 2, 36),
        active
            .map(|(_, c)| c.note.as_str())
            .filter(|note| !note.is_empty())
            .unwrap_or("Можно оставить замечание и отметить пропуск."),
        16,
        SOFT,
        false,
        Align::Left,
    );
    let row = b.row(b.h - 46, 41);
    s.button(
        row.part(0, 222),
        "Замечание мастера",
        Action::CheckNote,
        Style::Normal,
    );
    s.button(
        row.part(row.w - 243, 243),
        "Пропустить проверку",
        Action::Skip,
        Style::Normal,
    );
}

pub(super) fn result(s: &mut Scene, view: &ViewState, index: usize) {
    let Some(report) = view.report() else { return };
    let Some(check) = report.checks.get(index) else {
        return;
    };
    let b = s.body;
    let (_, icon) = tool(check.id);
    s.title(
        b.row(0, 46).part(0, b.w - 168),
        summary::check_title(report, check),
    );
    s.button(
        b.row(5, 36).part(b.w - 158, 158),
        "Этап и заказ",
        Action::Settings,
        Style::Normal,
    );
    let box_rect = b.row(55, b.h - 116);
    s.block(box_rect, CARD, BORDER, 10);
    s.icon(
        Rect::new(box_rect.x + 20, box_rect.y + box_rect.h / 2 - 16, 32, 32),
        icon,
        AQUA,
    );
    let (message, color) = summary::check_status(check.status);
    let message_rect = box_rect.part(71, box_rect.w - 93);
    if check.id == KeyboardKeys {
        keyboard::result(s, check, message_rect);
    } else if let Some((primary, other)) = view.audio_pair
        && primary == index
        && let Some(partner) = report.checks.get(other)
    {
        let (left, right) = if check.id == AudioLeft {
            (check, partner)
        } else {
            (partner, check)
        };
        let swapped = left.details.heard == Some(crate::Heard::Right)
            && right.details.heard == Some(crate::Heard::Left);
        let middle = message_rect.h / 2;
        for (c, offset, channel) in [(left, -50, "Левый"), (right, -15, "Правый")] {
            let (outcome, color) = summary::check_status(c.status);
            let line = message_rect.row(middle + offset, 33);
            s.label(line.part(0, 100), channel, 18, LIGHT, true, Align::Left);
            s.label(line.part(108, 186), outcome, 18, color, true, Align::Left);
            s.label(
                line.part(300, line.w - 300),
                checks::observation(c),
                16,
                SOFT,
                false,
                Align::Left,
            );
        }
        let note = if swapped {
            "Каналы перепутаны"
        } else {
            &check.note
        };
        s.label(
            message_rect.row(middle + 24, 28),
            note,
            16,
            if swapped { AMBER } else { SOFT },
            swapped,
            Align::Left,
        );
    } else {
        let observation = checks::observation(check);
        let both = !observation.is_empty() && !check.note.is_empty();
        let top = box_rect.h / 2 - if both { 48 } else { 34 };
        s.label(
            message_rect.row(top, 34),
            message,
            21,
            color,
            true,
            Align::Left,
        );
        s.label(
            message_rect.row(top + 38, 30),
            if !observation.is_empty() {
                &observation
            } else if check.note.is_empty() {
                "Результат добавлен в текущий осмотр."
            } else {
                &check.note
            },
            16,
            SOFT,
            false,
            Align::Left,
        );
        if both {
            s.label(
                message_rect.row(top + 68, 28),
                &check.note,
                16,
                SOFT,
                false,
                Align::Left,
            );
        }
    }
    let row = b.row(b.h - 49, 42);
    s.button(
        row.column(0, 4, 8),
        "Повторить",
        Action::Repeat,
        if check.id == StorageRead && view.disk_busy() {
            Style::Disabled
        } else {
            Style::Normal
        },
    );
    s.button(
        row.column(1, 4, 8),
        "Добавить проверку",
        Action::All,
        Style::Selected,
    );
    s.button(
        row.column(2, 4, 8),
        "Сводка",
        Action::Tab(Tab::Overview),
        Style::Normal,
    );
    if report.collection.mode == CollectionMode::Selected {
        s.button(
            row.column(3, 4, 8),
            "Полный осмотр",
            Action::Full,
            Style::Normal,
        );
    } else {
        s.button(
            row.column(3, 4, 8),
            "Замечание",
            Action::Note,
            Style::Normal,
        );
    }
}

pub(super) fn stage(stage: Stage) -> &'static str {
    match stage {
        Stage::Before => "До ремонта",
        Stage::After => "После ремонта",
        Stage::Standalone => "Без привязки к этапу",
    }
}

pub(super) fn panel(s: &mut Scene, view: &ViewState, panel: Panel) {
    use Panel::*;
    let b = s.body;
    let title = match panel {
        Location => "Добавить позицию",
        Verdict => "Итог проверки клавиатуры",
        Peer => "Обмен с известным узлом",
        Settings => "Этап и заказ",
        Note => "Заметка к осмотру",
        CheckNote => "Замечание к проверке",
        Open => "Открыть отчёт",
        Compare => "Сравнить с другим отчётом",
        RepeatProfile => "Повторить профиль",
        Folder => "Папка для отчётов",
        Recover => "Восстановить осмотр",
        Send => "Передача в MyWork",
        SendPreview => "Предпросмотр отчёта",
        VerifyWorkshop => "Сверка с MyWork",
        Address => "Адрес мастерской",
        Workshops => "Мастерские в локальной сети",
        SendOrder => "Этап и заказ",
        SendFolder => "Папка для отчёта и очереди",
        Contents => "Состав отчёта и замечания",
        Queue => "Очередь отправки",
        Close => "Закрыть программу?",
        EndRun
            if view
                .report()
                .is_some_and(|r| r.run.mode == crate::RunMode::Monitor) =>
        {
            "Остановить запись и завершить осмотр?"
        }
        EndRun => "Остановить нагрузку и завершить осмотр?",
        Finished => "Осмотр завершён",
        Cleanup => "Удалить рабочую копию?",
    };
    s.title(b.row(0, 42), title);
    s.button(
        b.row(2, 36).part(b.w - 125, 125),
        "Назад",
        Action::Back,
        Style::Link,
    );
    let body = b.row(47, b.h - 47);
    let row = body.row(body.h - 45, 40);
    let height = if s.compact { 36 } else { 44 };
    let gap = if s.compact { 6 } else { 14 };
    let tip = |s: &mut Scene, y, text: &str, color| {
        s.label(
            body.row(y, 29),
            text,
            if s.compact { 15 } else { 17 },
            color,
            false,
            Align::Left,
        )
    };
    let primary = |s: &mut Scene, label: &str| {
        s.button(
            row.part(row.w - 224, 224),
            label,
            Action::Apply,
            Style::Primary,
        )
    };
    match panel {
        Verdict => keyboard::verdict(s, view, body),
        Location => {
            tip(
                s,
                0,
                "Укажите расположение, например «USB-C слева у края».",
                SOFT,
            );
            s.field(body.row(34, height + 9));
            tip(
                s,
                92,
                "Подпись войдёт в отчёт. Не указывайте личные данные.",
                AMBER,
            );
            primary(s, "Добавить");
        }
        Peer => {
            tip(
                s,
                0,
                "Укажите IPv4 испытательного хоста MyWork в подсети выбранного адаптера.",
                SOFT,
            );
            s.field(body.row(34, height + 9));
            tip(
                s,
                92,
                "Один запрос UDP на порт 37409. Адрес в отчёт не попадёт.",
                MUTED,
            );
            primary(s, "Проверить обмен");
        }
        Settings | SendOrder => {
            if view.running() {
                for (i, value) in [Stage::Before, Stage::After, Stage::Standalone]
                    .into_iter()
                    .enumerate()
                {
                    s.button(
                        body.row(0, height).column(i as i32, 3, 8),
                        stage(value),
                        Action::Stage(value),
                        if view.stage == value {
                            Style::Selected
                        } else {
                            Style::Normal
                        },
                    );
                }
            } else {
                tip(
                    s,
                    0,
                    &format!(
                        "{} · {}",
                        stage(view.stage),
                        summary::order(view.report().unwrap())
                    ),
                    LIGHT,
                );
            }
            tip(
                s,
                height + gap,
                if !view.running() {
                    "Предлагаемый заказ останется в очереди. Исходный файл не изменится."
                } else if view.stage == Stage::After {
                    "Заказ необязателен. Можно открыть предыдущий отчёт для сравнения."
                } else {
                    "Если заказа нет, оставьте поле пустым."
                },
                SOFT,
            );
            let line = body.row(height + 2 * gap + 28, height + 6);
            for (i, label) in ["Номер заказа", "Штрихкод"].into_iter().enumerate()
            {
                s.button(
                    line.part(i as i32 * 152, 144),
                    label,
                    Action::Barcode(i == 1),
                    if view.barcode == (i == 1) {
                        Style::Selected
                    } else {
                        Style::Normal
                    },
                );
            }
            s.field(line.part(308, line.w - 308));
            if panel == Settings && view.stage == Stage::After && view.active_check.is_none() {
                s.button(
                    row.part(0, 245),
                    "Сравнить с прежним",
                    Action::Compare,
                    Style::Normal,
                );
            }
            primary(s, "Применить");
        }
        Note | CheckNote => {
            tip(
                s,
                0,
                "Текст войдёт в отчёт. Не указывайте личные данные и пароли.",
                AMBER,
            );
            s.field(body.row(34, (body.h - 93).min(170)));
            primary(s, "Применить");
        }
        RepeatProfile => compare::repeat_panel(s, view, body),
        Folder | SendFolder | Open | Recover | Compare => {
            tip(
                s,
                0,
                match panel {
                    Open | Compare => "Выберите файл .mwdiag или введите полный путь.",
                    Recover => "Выберите папку с рабочими копиями. Проверки не запустятся.",
                    SendFolder => "Выберите локальную папку или введите полный путь.",
                    _ => "Укажите папку. После проверки записи здесь сохранится отчёт.",
                },
                SOFT,
            );
            let line = body.row(34, height + 9);
            s.field(line.part(0, line.w - 167));
            s.button(
                line.part(line.w - 156, 156),
                "Обзор…",
                Action::Browse,
                if view.picker.is_none() {
                    Style::Normal
                } else {
                    Style::Disabled
                },
            );
            if view.report().is_none() {
                if let Some(error) = &view.error {
                    tip(s, 90, error, RED);
                } else if view.reading {
                    tip(s, 90, "Идёт чтение…", MUTED);
                }
            }
            primary(
                s,
                match panel {
                    Open => "Открыть",
                    Compare => "Сравнить",
                    Recover => "Найти копии",
                    SendFolder => "Подтвердить",
                    _ => "Сохранить отчёт",
                },
            );
        }
        EndRun => {
            tip(s, 0, "В отчёт войдут результаты до остановки.", AMBER);
            primary(s, "Остановить и завершить");
        }
        Send | Workshops | Address | SendPreview | Queue | Contents | VerifyWorkshop => {
            send::draw(s, view, body, panel)
        }
        Finished | Close | Cleanup => {
            let file = view.saved();
            let text = match panel {
                Close if view.saving() => {
                    "Запись ещё идёт. Дождитесь результата или закройте без сохранения."
                }
                Close if view.running() => {
                    "Можно завершить осмотр или сохранить его как прерванный."
                }
                Close | Finished if !view.current_saved() => {
                    "Есть несохранённые результаты. Сохраните отчёт перед закрытием."
                }
                Close | Finished => {
                    "Последняя редакция сохранена. Файл можно перенести на другой компьютер."
                }
                _ => {
                    "Удалится только рабочая копия этого осмотра. Файлы .mwdiag и очередь сохранятся."
                }
            };
            tip(s, 0, text, if view.current_saved() { AQUA } else { AMBER });
            if let Some(report) = view.report() {
                tip(
                    s,
                    34,
                    &format!(
                        "{}   ·   {}   ·   Устройств {}   ·   Проверок {}",
                        stage(report.stage),
                        summary::order(report),
                        report.devices.len(),
                        report.checks.len()
                    ),
                    SOFT,
                );
            }
            if let Some(file) = file {
                tip(s, 68, &file.path.to_string_lossy(), LIGHT);
            } else {
                tip(s, 68, "Нет сохранённой копии", MUTED);
            }
            if panel == Finished
                && let Some(workshop) = view.delivery.selected()
            {
                tip(
                    s,
                    102,
                    &format!("Мастерская · {} · {}", workshop.address, workshop.label()),
                    SOFT,
                );
            }
            match panel {
                Cleanup => primary(s, "Удалить копию"),
                Close | Finished => {
                    if panel == Finished {
                        s.button(
                            row.part(258, 156),
                            "Сравнить",
                            Action::Compare,
                            Style::Normal,
                        );
                    }
                    if !view.current_saved() || view.saving() || view.running() {
                        s.button(
                            row.part(0, 250),
                            "Закрыть без сохранения",
                            Action::Discard,
                            Style::Danger,
                        );
                    }
                    if view.can_cleanup() {
                        s.button(
                            row.part(0, 250),
                            "Удалить рабочую копию",
                            Action::Cleanup,
                            Style::Normal,
                        );
                    }
                    if panel == Close && !view.saving() && (view.running() || !view.current_saved())
                    {
                        s.button(
                            row.part(row.w - 242, 242),
                            "Сохранить и закрыть",
                            Action::Suspend,
                            Style::Normal,
                        );
                    } else if view.current_saved() && !view.saving() {
                        s.button(
                            row.part(row.w - 210, 210),
                            "Закрыть",
                            Action::Close,
                            Style::Normal,
                        );
                    }
                }
                _ => (),
            }
        }
    }
}

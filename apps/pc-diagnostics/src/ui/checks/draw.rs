use super::*;
use crate::{Scan, ui::scene::*};

fn command(s: &mut Scene, r: Rect, text: &str, c: Control, style: Style) {
    s.button(r, text, Action::Control(c), style);
}
fn enabled(active: bool) -> Style {
    if active {
        Style::Normal
    } else {
        Style::Disabled
    }
}
fn selected(active: bool) -> Style {
    if active {
        Style::Selected
    } else {
        Style::Normal
    }
}
fn primary(active: bool) -> Style {
    if active {
        Style::Primary
    } else {
        Style::Disabled
    }
}
fn label(s: &mut Scene, r: Rect, text: impl Into<String>, color: Color) {
    s.label(
        r,
        text,
        if s.compact { 15 } else { 17 },
        color,
        false,
        Align::Left,
    );
}

pub(in crate::ui) fn draw(s: &mut Scene, v: &ViewState, id: CheckId) {
    let m = &v.instrument;
    let Some(c) = v.current_check() else { return };
    let b = s.body;
    let bottom = b.row(b.h - 40, 38);
    let at = |i| bottom.column(i, 4, 8);
    s.button(at(0), "Замечание мастера", Action::CheckNote, Style::Normal);
    if m.choosing || m.sources.is_empty() {
        command(
            s,
            at(1),
            "Обновить список",
            Control::Reload,
            enabled(!v.probe_pending()),
        );
    } else {
        command(s, at(1), "Выбрать другое", Control::Choose, Style::Normal);
    }
    s.button(at(2), "Пропустить", Action::Skip, Style::Normal);
    command(
        s,
        at(3),
        "Завершить проверку",
        Control::Done,
        primary(m.can_finish(id)),
    );
    let area = b.row(46, b.h - 94);
    s.block(area, CARD, BORDER, 8);
    let r = area.inset(if s.compact { 7 } else { 14 });
    if matches!(m.task(), Some(Task::Enumerate(_))) {
        label(s, r, "Получаем список устройств…", MUTED);
        return;
    }
    if m.task() == Some(Task::VerifyOutput) {
        label(s, r, "Проверяем выбранный выход…", MUTED);
        return;
    }
    if m.choosing && !m.sources.is_empty() {
        return choices(s, v, r);
    }
    if let Some(i) = m.selected {
        let text = &m.sources[i].caption;
        let width = (b.w / 3).min(410);
        label(
            s,
            b.row(3, 36).part(b.w - width - 194, width - 8),
            text,
            AQUA,
        );
    }
    if let Some(f) = m.failure {
        let h = r.h / 2;
        s.label(
            r.row(h - 37, 34),
            failure(f, id, m.selected.is_some()),
            if s.compact { 18 } else { 22 },
            AMBER,
            true,
            Align::Center,
        );
        s.label(r.row(h, 32), advice(f, id), 15, SOFT, false, Align::Center);
        return;
    }
    match id {
        AudioLeft | AudioRight => speaker(s, m, r),
        CameraPreview | MicrophoneLevel => capture(s, m, c, r),
        WifiConnection | EthernetLink => network(s, m, c, r),
        BluetoothConnection => bluetooth(s, c, r),
        _ => (),
    }
}

fn failure(f: Failure, id: CheckId, selected: bool) -> &'static str {
    use Failure::*;
    match f {
        Absent if id == WifiConnection => "Адаптер Wi-Fi не обнаружен",
        Absent if id == CameraPreview => "Камера не обнаружена",
        Absent => "Устройство не обнаружено",
        Busy => "Устройство занято",
        Denied => "Windows запретила доступ",
        Disabled => "Устройство выключено",
        NoDriver => "Нет драйвера",
        Unsupported if id == CameraPreview => "Источник видео или Media Foundation недоступны",
        Unsupported if audio(id) => {
            "Формат выхода не поддерживает проверку левого и правого каналов"
        }
        Unsupported => "Этот режим недоступен",
        Mono => "Выбран монофонический выход",
        Muted => "Звук выключен или громкость равна нулю",
        Timeout if id == CameraPreview && selected => "Камера не передаёт новые кадры",
        Timeout => "Время ожидания истекло",
        Service => "Служба Windows недоступна",
        Invalidated | Disconnected => "Устройство стало недоступно",
        WrongPeer => "Адрес вне подсети выбранного адаптера",
        Error => "Не удалось выполнить проверку",
    }
}

fn advice(f: Failure, id: CheckId) -> &'static str {
    match f {
        Failure::Busy => "Закройте приложение, которое использует устройство. Повторите проверку.",
        Failure::Denied if id == WifiConnection => {
            "Проверьте разрешение на использование местоположения в Windows."
        }
        Failure::Denied => "Проверьте разрешения Windows для классических приложений.",
        Failure::Mono => "Стерео проверить нельзя. Выберите другой выход.",
        Failure::Muted => "Проверьте выбранный выход и громкость Windows.",
        Failure::Absent => {
            "Подключите устройство и обновите список. Проверьте драйвер в полном осмотре."
        }
        _ => "Завершите эту попытку и повторите проверку или выберите другое устройство.",
    }
}

fn choices(s: &mut Scene, v: &ViewState, r: Rect) {
    let m = &v.instrument;
    let n = ((r.h - 40) / 40).max(1) as usize;
    let pages = m.sources.len().div_ceil(n).max(1);
    let page = v.page_number.min(pages - 1);
    s.page_number = page;
    let head = r.row(0, 32);
    label(
        s,
        head.part(0, r.w - 300),
        format!("Выберите устройство   ·   {} из {pages}", page + 1),
        LIGHT,
    );
    if pages > 1 {
        s.button(
            head.part(r.w - 280, 136),
            "Назад",
            Action::PreviousPage,
            enabled(page > 0),
        );
        s.button(
            head.part(r.w - 138, 136),
            "Вперёд",
            Action::NextPage,
            enabled(page + 1 < pages),
        );
    }
    for (i, source) in m.sources.iter().enumerate().skip(page * n).take(n) {
        let number = v.session().and_then(|session| {
            let id = session.device_id(&source.found.key)?;
            session.view().devices.iter().position(|d| d.id == *id)
        });
        let name = number.map_or_else(
            || format!("{}  ·  {}", i + 1, source.caption),
            |d| format!("№{}  ·  {}", d + 1, source.caption),
        );
        command(
            s,
            r.row(39 + 40 * (i % n) as i32, 35),
            &name,
            Control::Select(i),
            selected(Some(i) == m.selected),
        );
    }
}

fn meter(s: &mut Scene, r: Rect, value: f32) {
    let bar = r.part(0, r.w - 68).row(r.h / 2 - 5, 10);
    s.block(bar, RAISED, BORDER, 5);
    let w = (bar.w as f32 * value.clamp(0., 100.) / 100.).round() as i32;
    if w > 0 {
        s.block(bar.part(0, w), TEAL, TEAL, 4)
    }
    s.label(
        r.part(r.w - 65, 65),
        format!("{value:.0} %"),
        16,
        LIGHT,
        true,
        Align::Right,
    );
}
fn speaker(s: &mut Scene, m: &Instrument, r: Rect) {
    let playing = m.worker.is_some();
    let h = (r.h / 4).min(72);
    let top = (r.h - 4 * h) / 2;
    let row = |i| r.row(top + i * h, h - 4);
    let at = |i| row(0).column(i, 4, 6);
    command(
        s,
        at(0),
        "Оба канала",
        Control::Play(None),
        primary(!playing),
    );
    command(
        s,
        at(1),
        "Только левый",
        Control::Play(Some(Side::Left)),
        enabled(!playing),
    );
    command(
        s,
        at(2),
        "Только правый",
        Control::Play(Some(Side::Right)),
        enabled(!playing),
    );
    command(
        s,
        at(3),
        "Остановить звук",
        Control::Stop,
        if playing {
            Style::Danger
        } else {
            Style::Disabled
        },
    );
    let swapped =
        m.feedback[0].heard == Some(Heard::Right) && m.feedback[1].heard == Some(Heard::Left);
    let text = match m.side {
        Some(Side::Left) => "Сигнал слева",
        Some(Side::Right) => "Сигнал справа",
        None if playing => "Пауза",
        None if swapped => "Каналы перепутаны",
        _ => "Где слышен каждый сигнал?",
    };
    let mid = row(1);
    label(
        s,
        mid.part(0, mid.w / 2),
        text,
        if swapped { AMBER } else { AQUA },
    );
    meter(s, mid.part(mid.w / 2, mid.w / 2), m.level);
    for side in [Side::Left, Side::Right] {
        let line = row(2 + side.index() as i32);
        let f = &m.feedback[side.index()];
        let at = |i| line.column(i, 6, 6);
        if m.side == Some(side) {
            s.block(at(0), TEAL, TEAL, 7);
        }
        s.label(
            at(0),
            if side == Side::Left {
                "Левый"
            } else {
                "Правый"
            },
            16,
            if m.side == Some(side) { INK } else { LIGHT },
            true,
            Align::Center,
        );
        for (i, (heard, title)) in [
            (Heard::Left, "Слева"),
            (Heard::Right, "Справа"),
            (Heard::Both, "Оба"),
            (Heard::None, "Не слышно"),
        ]
        .into_iter()
        .enumerate()
        {
            command(
                s,
                at(i as i32 + 1),
                title,
                Control::Heard(side, heard),
                if f.submitted {
                    selected(f.heard == Some(heard))
                } else {
                    Style::Disabled
                },
            );
        }
        command(
            s,
            at(5),
            "Искажения",
            Control::Distortion(side),
            if f.submitted {
                selected(f.distortion)
            } else {
                Style::Disabled
            },
        );
    }
}

fn capture(s: &mut Scene, m: &Instrument, c: &Check, r: Rect) {
    let camera = c.id == CameraPreview;
    let running = m.worker.is_some();
    let controls = if camera {
        let left = r.part(0, r.w / 2 - 15);
        s.block(left, BACK, BORDER, 5);
        if let Some(image) = &m.preview {
            s.shapes
                .push(Shape::Preview(left.inset(2), Arc::downgrade(image)));
        } else {
            s.icon(
                Rect::new(left.x + left.w / 2 - 18, left.y + left.h / 2 - 18, 36, 36),
                Icon::Camera,
                MUTED,
            );
        }
        r.part(r.w / 2, r.w / 2)
    } else {
        r
    };
    let h = (controls.h / 4).min(68);
    let row = |n| controls.row((controls.h - 4 * h) / 2 + h * n, h - 3);
    let title = if camera {
        "Открыть камеру"
    } else {
        "Проверить микрофон"
    };
    if running {
        command(s, row(0), "Остановить", Control::Stop, Style::Danger);
    } else {
        command(s, row(0), title, Control::Start, Style::Primary);
    }
    if camera {
        let d = &c.details;
        let line = match (d.width, d.height) {
            (Some(w), Some(h)) => format!(
                "{w} × {h}  ·  {}",
                d.fps
                    .map_or_else(|| "Первый кадр".into(), |fps| format!("{fps:.1} кадр/с"))
            ),
            _ if running => "Ждём изображение…".into(),
            _ => "Откройте шторку камеры.".into(),
        };
        label(s, row(1), line, AQUA);
    } else {
        meter(s, row(1), m.level);
    }
    let hint = match m.result {
        Some(Status::Passed) => "Проверка пройдена",
        Some(Status::Failed) => "Отмечено замечание к работе",
        _ if camera => "Проведите рукой перед камерой.",
        _ if c.details.muted == Some(true) => "Микрофон отключён. Проверьте кнопку отключения.",
        _ if c.details.peak_percent == Some(0.) => {
            "Тишина. Проверьте выбранный вход, отключение и разрешения Windows."
        }
        _ => "Скажите несколько слов, затем помолчите. Шкала реагирует на голос?",
    };
    label(s, row(2), hint, SOFT);
    let got = if camera {
        m.preview.is_some()
    } else {
        c.details.peak_percent.is_some() && c.details.muted != Some(true) && running
    };
    let positive = if camera {
        c.details.fps.is_some()
    } else {
        c.details.peak_percent.is_some_and(|p| p > 0.)
    };
    let columns = if camera { 3 } else { 2 };
    command(
        s,
        row(3).column(0, columns, 6),
        if camera {
            "В норме"
        } else {
            "Реагирует"
        },
        Control::Confirm(true),
        primary(got && positive),
    );
    command(
        s,
        row(3).column(1, columns, 6),
        if camera {
            "Зависает"
        } else {
            "Не реагирует"
        },
        Control::Confirm(false),
        enabled(got),
    );
    if camera {
        command(
            s,
            row(3).column(2, columns, 6),
            "Искажения",
            Control::VideoDistortion,
            enabled(got && positive),
        );
    }
}

fn bluetooth(s: &mut Scene, c: &Check, r: Rect) {
    let h = (r.h / 3).min(62);
    let row = |i| r.row((r.h - 3 * h) / 2 + h * i, h - 5);
    let d = &c.details;
    label(
        s,
        row(0),
        "Подключите тестовое устройство в Windows и проверьте его работу.",
        LIGHT,
    );
    command(
        s,
        row(1).column(0, 2, 6),
        "Не подключается",
        Control::Disconnected,
        selected(d.connected == Some(false)),
    );
    command(
        s,
        row(1).column(1, 2, 6),
        "Есть соединение",
        Control::Connected,
        selected(d.connected == Some(true)),
    );
    command(
        s,
        row(2).column(0, 2, 6),
        "Работает",
        Control::Confirm(true),
        selected(d.transfer_ok == Some(true)),
    );
    command(
        s,
        row(2).column(1, 2, 6),
        "Связь есть, функция не работает",
        Control::Confirm(false),
        selected(d.transfer_ok == Some(false)),
    );
}

fn network(s: &mut Scene, m: &Instrument, c: &Check, r: Rect) {
    let h = (r.h / 4).min(56);
    let row = |i| r.row((r.h - 4 * h) / 2 + h * i, h - 3);
    if matches!(m.task(), Some(Task::Wifi | Task::Ethernet)) {
        label(
            s,
            r,
            "Проверяем адаптер. При необходимости дождёмся окончания поиска сетей…",
            SOFT,
        );
        return;
    }
    let details = &c.details;
    label(s, row(0), observation(c), LIGHT);
    if c.id == EthernetLink {
        let errors = m.errors.map_or_else(
            || "Счётчики ошибок недоступны".to_owned(),
            |(rx, tx)| format!("Ошибки приёма  {rx}   ·   передачи  {tx}"),
        );
        label(s, row(1), errors, SOFT);
    } else {
        label(s, row(1), wireless_metrics(details, m.link_reason), SOFT);
    }
    let info = match m.exchange {
        _ if matches!(m.task(), Some(Task::Exchange(_))) => "Ждём ответа выбранного узла…",
        Some(Ok(())) => "Обмен с испытательным узлом подтверждён",
        Some(Err(Failure::WrongPeer)) => {
            "Запрос не отправлен. Укажите другой узел в подсети адаптера."
        }
        Some(Err(Failure::Timeout)) => {
            "Нет ответа от узла. Проверьте адрес и доступность испытательного хоста."
        }
        Some(Err(_)) => "Не удалось подтвердить обмен с испытательным узлом.",
        None => "Обмен с испытательным узлом не проверен",
    };
    label(s, row(2), info, AQUA);
    if c.id == WifiConnection && details.connected != Some(true) {
        command(
            s,
            row(3),
            "Повторить поиск",
            Control::RetrySearch,
            enabled(m.can_finish(c.id)),
        );
        return;
    }
    command(
        s,
        row(3),
        "Проверить обмен с узлом",
        Control::Exchange,
        enabled(details.connected == Some(true) && m.worker.is_none()),
    );
}

pub(in crate::ui) fn wireless_metrics(d: &CheckDetails, reason: Option<CheckReason>) -> String {
    if reason == Some(CheckReason::Denied) {
        return "Нет доступа к деталям. Проверьте разрешение Windows на местоположение.".into();
    }
    if d.connected != Some(true) {
        return match d.radio_on {
            Some(false) => "Включите Wi-Fi в Windows для поиска сетей.",
            Some(true) => "Повторите поиск рядом с работающей точкой доступа.",
            None => "Состояние радио неизвестно. Проверьте адаптер и службу Wi-Fi.",
        }
        .into();
    }
    let rate =
        |v: Option<u64>| v.map_or_else(|| "—".into(), |n| format!("{:.1}", n as f64 / 1000.));
    format!(
        "Сигнал  {}   ·   Приём  {}   ·   Передача  {} Мбит/с",
        d.signal_percent
            .map_or_else(|| "—".into(), |n| format!("{n:.0} %")),
        rate(d.rx_kbps),
        rate(d.tx_kbps)
    )
}

pub(in crate::ui) fn observation(c: &Check) -> String {
    let d = &c.details;
    if matches!(c.id, StorageRead | CpuCompute | GpuCompute | MemoryPattern) {
        let mut parts = vec![];
        if let Some(n) = d.tested_bytes {
            parts.push(format!("{n} байт"));
        }
        if let Some(n) = d.verified_blocks {
            parts.push(format!("Проверено блоков {n}"));
        }
        if let Some(n) = d.duration_ms {
            parts.push(format!("{n} мс"));
        }
        if let Some(n) = d.errors {
            parts.push(format!("Ошибок {n}"));
        }
        if let Some(reason) = d.reason {
            parts.push(
                match reason {
                    CheckReason::Timeout => "Время истекло",
                    CheckReason::Denied => "Нет доступа",
                    CheckReason::DeviceLost => "Устройство изменилось или отключено",
                    CheckReason::Error => "Сбой проверки",
                    _ => "Проверка недоступна",
                }
                .to_owned(),
            );
        }
        return parts.join(" · ");
    }
    if d.reason == Some(CheckReason::DeviceLost) {
        return "Потерян выбранный источник. Проверка прервана.".into();
    }
    if audio(c.id) && c.status == Status::Interrupted && d.reason.is_some() && d.heard.is_some() {
        return "Выход не подтверждён".into();
    }
    if d.mono == Some(true) {
        return "Моно · стерео не проверено".into();
    }
    let mut line: String = match c.id {
        WifiConnection => match (d.connected, d.radio_on, d.scan) {
            (Some(true), ..) => "Wi-Fi подключён".into(),
            (_, Some(false), _) => "Wi-Fi выключен".into(),
            (_, _, Some(Scan::Complete)) if d.networks_seen == Some(0) => "Сети не найдены".into(),
            (_, _, Some(Scan::Complete)) => d.networks_seen.map_or_else(
                || "Число сетей неизвестно".into(),
                |count| format!("Видит сети  ·  {count}"),
            ),
            (_, _, Some(Scan::Denied)) => "Поиск запрещён".into(),
            (_, _, Some(Scan::Timeout)) => "Поиск не завершился вовремя".into(),
            (_, _, Some(Scan::Error)) => "Сбой поиска сетей".into(),
            _ => "Состояние соединения не определено".into(),
        },
        EthernetLink => {
            let link = match d.connected {
                Some(true) => "Кабель подключён",
                Some(false) => "Нет соединения по кабелю",
                _ => "Состояние кабеля неизвестно",
            };
            format!(
                "{link}   ·   {}",
                d.speed_mbps
                    .map_or_else(|| "Скорость неизвестна".into(), |n| format!("{n} Мбит/с"))
            )
        }
        AudioLeft | AudioRight => match d.heard {
            Some(h) => format!(
                "{}{}",
                match h {
                    Heard::Left => "Слышно слева",
                    Heard::Right => "Слышно справа",
                    Heard::Both => "Слышно с обеих сторон",
                    Heard::None => "Не слышно",
                },
                if d.distortion == Some(true) {
                    " · искажения"
                } else {
                    ""
                }
            ),
            None => "Канал не подтверждён".into(),
        },
        MicrophoneLevel => {
            if d.muted == Some(true) {
                "Микрофон выключен".into()
            } else {
                d.peak_percent.map_or_else(
                    || "Нет измерений".into(),
                    |peak| format!("Пик сигнала  {peak:.1} %"),
                )
            }
        }
        CameraPreview => match (d.width, d.height) {
            (Some(w), Some(h)) => format!(
                "{w} × {h}{}",
                d.fps
                    .map_or_else(String::new, |fps| format!("  ·  {fps:.1} кадр/с"))
            ),
            _ => "Нет изображения".into(),
        },
        BluetoothConnection => match d.connected {
            Some(true) => match d.transfer_ok {
                Some(true) => "Есть соединение · Функция проверена",
                Some(false) => "Есть соединение · Функция не работает",
                None => "Есть соединение · Функция не проверена",
            },
            Some(false) => "Нет соединения",
            None => "Соединение не проверено",
        }
        .into(),
        id if crate::checks::manual::supported(id) => crate::ui::ports::observation(c),
        _ => String::new(),
    };
    if matches!(c.id, WifiConnection | EthernetLink)
        && !c.status.unfinished()
        && d.connected == Some(true)
    {
        line.push_str(match (c.status, d.transfer_ok, d.reason) {
            (_, _, Some(CheckReason::Timeout)) => " · Нет ответа от узла",
            (_, Some(false), _) => " · Обмен не подтверждён",
            (Status::Passed, ..) | (_, Some(true), _) => " · Обмен подтверждён",
            _ => " · Обмен не проверен",
        });
    }
    line
}

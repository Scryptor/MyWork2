//! Машина состояний GE330. Владелец соединения выполняет операции последовательно.
use crate::{Bitmap, LabelMode, LabelProfile, Result, build_job, media_commands};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const ON: &[u8] = b"^XSET,IMMEDIATE,1\r\n";
const OFF: &[u8] = b"^XSET,IMMEDIATE,0\r\n";
const POLL: Duration = Duration::from_millis(300);
const SILENT: &str = "Принтер не ответил";

pub trait Transport {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    /// Возвращает собранный ответ до паузы. Нет сообщения — пустой вектор, обрыв — ошибка.
    fn read(&mut self, wait: Duration, idle: Duration) -> Result<Vec<u8>>;
    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    pub code: u8,
    pub queued: u32,
}
impl Status {
    pub fn parse(raw: &str) -> Result<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return Err(SILENT.into());
        }
        let bad = || "Не удалось прочитать очередь принтера".to_owned();
        let (c, n) = s.split_once(',').ok_or_else(bad)?;
        if c.len() != 2 || n.len() != 5 || !c.bytes().chain(n.bytes()).all(|v| v.is_ascii_digit()) {
            return Err(bad());
        }
        Ok(Self {
            code: c.parse().map_err(|_| bad())?,
            queued: n.parse().map_err(|_| bad())?,
        })
    }
    pub fn ready(self) -> bool {
        self.code == 0 && self.queued == 0
    }
    pub fn message(self) -> &'static str {
        match self.code {
            0 if self.queued > 0 => "В очереди принтера есть этикетки",
            0 => "Готов",
            1 | 2 => "Нет бумаги или замятие",
            3 => "Кончился риббон",
            4 => "Открыта печатающая головка",
            5 => "Переполнен намотчик",
            6 => "Память заполнена",
            7 => "Файл не найден",
            8 => "Имя уже занято",
            9 => "Ошибка команды",
            10 => "Замятие резака",
            11 => "Нет расширенной памяти",
            20 => "Пауза",
            21 => "Режим настройки",
            22 => "Режим клавиатуры",
            50 => "Печатает",
            60 => "Обрабатывает данные",
            _ => "Неизвестное состояние принтера",
        }
    }
    pub fn require_ready(self) -> Result<()> {
        if self.ready() {
            Ok(())
        } else {
            Err(self.message().into())
        }
    }
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Configuration {
    pub model: String,
    pub firmware: String,
    pub serial: Option<String>,
    pub mode: Option<LabelMode>,
    pub width: Option<u16>,
    pub q_length: Option<u16>,
    pub q_gap: Option<u16>,
    pub speed: Option<u8>,
    pub darkness: Option<u8>,
    pub stop: Option<u8>,
    pub left_margin: Option<u16>,
    pub vertical_offset: Option<i16>,
    pub sensor: Option<String>,
}
fn after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.split_once(key)?.1.split_whitespace().next()
}
fn number<T: std::str::FromStr>(s: &str) -> Option<T> {
    let i = s
        .char_indices()
        .take_while(|&(i, c)| c.is_ascii_digit() || (i == 0 && matches!(c, '+' | '-')))
        .count();
    s.get(..i)?.parse().ok()
}
impl Configuration {
    pub fn parse(text: &str) -> Self {
        let mut head = text.split_whitespace();
        let q = after(text, "^Q").and_then(|s| s.split_once(','));
        Self {
            model: head.next().unwrap_or_default().into(),
            firmware: head.next().unwrap_or_default().into(),
            serial: after(text, "S/N:").map(String::from),
            mode: after(text, "^A").and_then(|s| match s.as_bytes().first() {
                Some(b'T') => Some(LabelMode::Transfer),
                Some(b'D') => Some(LabelMode::Direct),
                _ => None,
            }),
            width: after(text, "^W").and_then(number),
            q_length: q.and_then(|(v, _)| v.parse().ok()),
            q_gap: q.and_then(|(_, v)| number(v)),
            speed: after(text, "^S").and_then(number),
            darkness: after(text, "^H").and_then(number),
            stop: after(text, "^E").and_then(number),
            left_margin: after(text, "^R").and_then(number),
            vertical_offset: after(text, "~Q").and_then(number),
            sensor: if text.contains("See.:") {
                Some("На просвет".into())
            } else if text.contains("Ref.:") {
                Some("На отражение".into())
            } else {
                None
            },
        }
    }
    pub fn check(&self, p: &LabelProfile) -> Result<()> {
        for (bad, key) in [
            (self.mode != Some(p.mode), "режим риббона"),
            (self.width != Some(p.window_mm), "окно печати"),
            (self.q_length != Some(p.q_length), "длину"),
            (self.q_gap != Some(p.q_gap), "зазор"),
            (p.speed.is_some() && p.speed != self.speed, "скорость"),
            (
                p.darkness.is_some() && p.darkness != self.darkness,
                "плотность",
            ),
        ] {
            if bad {
                return Err(format!("Принтер не подтвердил {key}"));
            }
        }
        Ok(())
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    Darkness,
    Speed,
    Stop,
    LeftMargin,
    VerticalOffset,
    FeedKey,
    Autosense,
    Buzzer,
}
impl Setting {
    pub fn command(self, value: i16) -> Result<String> {
        let (name, allowed) = match self {
            Self::Darkness => ("^H", 0..=19),
            Self::Speed => ("^S", 2..=4),
            Self::Stop => ("^E", 0..=40),
            Self::LeftMargin => ("^R", 0..=399),
            Self::VerticalOffset => ("~Q", -100..=100),
            Self::FeedKey => ("^XSET,FEEDTYPE,", 0..=2),
            Self::Autosense => ("^XSET,WHENTOSENSING,", 0..=3),
            Self::Buzzer => ("^XSET,BUZZER,", 0..=1),
        };
        if !allowed.contains(&value) {
            return Err("Значение за пределами допустимого диапазона".into());
        }
        Ok(if matches!(self, Self::VerticalOffset) {
            format!("{name}{value:+}\r\n")
        } else {
            format!("{name}{value}\r\n")
        })
    }
}

#[derive(Debug)]
pub struct DeliveryError {
    pub uncertain: bool,
    pub reason: String,
}
pub struct Device<T: Transport> {
    port: T,
}
impl<T: Transport> Drop for Device<T> {
    fn drop(&mut self) {
        let _ = self.port.write(OFF);
    }
}
impl<T: Transport> Device<T> {
    pub fn transport(&self) -> &T {
        &self.port
    }
    pub fn connect(mut port: T) -> Result<Self> {
        port.write(ON)?;
        Ok(Self { port })
    }
    fn query(&mut self, cmd: &[u8], first: Duration, idle: Duration) -> Result<String> {
        let flush = Duration::from_millis(40);
        self.port.read(flush, flush)?;
        self.port.write(cmd)?;
        let bytes = self.port.read(first, idle)?;
        if bytes.is_empty() {
            return Err(SILENT.into());
        }
        Ok(bytes.into_iter().map(char::from).collect())
    }
    pub fn status(&mut self) -> Result<Status> {
        Status::parse(&self.query(b"~S,STATUS\r\n", Duration::from_secs(1), POLL)?)
    }
    pub fn config(&mut self) -> Result<Configuration> {
        let text = self.query(
            b"^XGET,CONFIG\r\n",
            Duration::from_secs(3),
            Duration::from_millis(1500),
        )?;
        Ok(Configuration::parse(&text))
    }
    pub fn change_setting(&mut self, key: Setting, value: i16) -> Result<()> {
        let command = key.command(value)?;
        self.status()?.require_ready()?;
        self.port.write(command.as_bytes())?;
        self.status()?.require_ready()
    }
    fn wait(&mut self, seconds: u64, sensing: bool) -> Result<()> {
        let start = Instant::now();
        let mut previous_ready = false;
        while start.elapsed() < Duration::from_secs(seconds) {
            self.port.pause(POLL);
            let status = match self.status() {
                Err(e) if sensing && e == SILENT => {
                    // Ответы могут отключиться при поиске зазора. Повторно двигать ленту нельзя.
                    self.port.write(ON)?;
                    previous_ready = false;
                    continue;
                }
                result => result?,
            };
            if !matches!(status.code, 0 | 50 | 60)
                || (sensing && status.code == 0 && status.queued > 0)
            {
                return Err(status.message().into());
            }
            if status.ready() && previous_ready {
                return Ok(());
            }
            previous_ready = status.ready();
        }
        Err("Истекло время ожидания принтера".into())
    }

    pub fn print(
        &mut self,
        p: &LabelProfile,
        labels: &[Bitmap],
        copies: u16,
    ) -> std::result::Result<(), DeliveryError> {
        let before = |reason| DeliveryError {
            reason,
            uncertain: false,
        };
        let bytes = build_job(p, labels, copies).map_err(before)?;
        self.status()
            .and_then(Status::require_ready)
            .map_err(before)?;
        self.port
            .write(&bytes)
            .and_then(|_| self.wait(60 + 5 * labels.len() as u64 * u64::from(copies), false))
            .map_err(|reason| DeliveryError {
                reason,
                uncertain: true,
            })
    }
    pub fn feed(&mut self) -> Result<()> {
        self.status()?.require_ready()?;
        self.port.write(b"~S,FEED\r\n")?;
        self.wait(20, false)
    }

    /// До вызова этой операции владелец сохраняет признак незавершённой настройки.
    pub fn configure(&mut self, p: &LabelProfile, sense: bool) -> Result<Configuration> {
        let bytes = media_commands(p)?;
        let mut st = self.status()?;
        if matches!(st.code, 1..=3) && st.queued == 0 {
            self.port.write(b"~S,CANCEL\r\n")?;
            self.port.pause(POLL);
            st = self.status()?;
        }
        st.require_ready()?;
        self.port.write(&bytes)?;
        if sense && p.q_gap > 0 {
            self.status()?.require_ready()?;
            self.port.write(b"~S,SENSOR\r\n")?;
            self.wait(60, true)?;
            self.port.write(&bytes)?;
        }
        let cfg = self.config()?;
        self.status()?.require_ready()?;
        cfg.check(p)?;
        Ok(cfg)
    }
}

/// Эмулятор принимает те же кадры и считает записи, без хранения текста и изображений.
#[derive(Default)]
pub struct Emulator {
    pub feeds: u64,
    pub senses: u64,
    pub jobs: u64,
    pub printed: u64,
    values: std::collections::BTreeMap<String, String>,
    pending: Vec<u8>,
    active: bool,
}

impl Transport for &mut Emulator {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        match data {
            ON => self.active = true,
            OFF => self.active = false,
            b"~S,STATUS\r\n" if self.active => self.pending = b"00,00000\r\n".to_vec(),
            b"^XGET,CONFIG\r\n" => {
                self.pending = format!(
                    "GE330 emulator\r\n{}\r\n",
                    self.values.values().cloned().collect::<Vec<_>>().join(" ")
                )
                .into_bytes()
            }
            b"~S,SENSOR\r\n" => self.senses += 1,
            b"~S,FEED\r\n" => self.feeds += 1,
            _ => {
                let bad = || "Повреждён формат печати".to_string();
                let mut rest = data;
                let mut copies = 0;
                let mut labels = 0;
                while !rest.is_empty() {
                    let pos = rest.windows(2).position(|s| s == b"\r\n").ok_or_else(bad)?;
                    let line = std::str::from_utf8(&rest[..pos]).map_err(|_| bad())?;
                    rest = &rest[pos + 2..];
                    if let Some(n) = line.strip_prefix("^P") {
                        copies = n.parse::<u64>().map_err(|_| bad())?;
                    } else if let Some(parts) = line.strip_prefix("Q0,0,") {
                        let (w, h) = parts.split_once(',').ok_or_else(bad)?;
                        let size = w
                            .parse::<usize>()
                            .ok()
                            .and_then(|w| w.checked_mul(h.parse().ok()?))
                            .ok_or_else(bad)?;
                        rest = rest
                            .get(size..)
                            .and_then(|r| r.strip_prefix(b"\r\nE\r\n"))
                            .ok_or_else(bad)?;
                        labels += copies;
                    } else if line.starts_with(['^', '~']) && !line.starts_with("^XSET") {
                        self.values
                            .insert(line.chars().take(2).collect(), line.into());
                    }
                }
                if labels > 0 {
                    self.jobs += 1;
                    self.printed += labels;
                }
            }
        }
        Ok(())
    }
    fn read(&mut self, _: Duration, _: Duration) -> Result<Vec<u8>> {
        Ok(std::mem::take(&mut self.pending))
    }
    fn pause(&self, _: Duration) {}
}

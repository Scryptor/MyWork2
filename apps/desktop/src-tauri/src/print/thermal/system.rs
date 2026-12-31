//! Готовый растр для драйвера ОС. Очередь не поддерживает команд GoDEX.
use super::{http, transport::digest};
use crate::print::{PrinterInfo, known_printer, platform};
use mw_core::labels::LabelOutcome;
use mw_thermal::{Bitmap, LabelProfile, Result};
use std::{io::Write, path::Path, sync::Arc};

/// Одинаковое имя у двух компьютеров не означает общий принтер. Идентификатор
/// сохраняется один раз для всех подключений MyWork в этой папке данных.
pub(super) fn identity(dir: &Path, name: &str, expected: Option<&str>) -> Result<String> {
    const BAD_STATION: &str =
        "Не удалось прочитать идентификатор рабочего места. Проверьте права на папку данных MyWork";
    let path = dir.join("station");
    if !path.exists() && expected.is_none() {
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| BAD_STATION)?;
        file.write_all(http::random_secret()?.as_bytes())
            .map_err(|_| BAD_STATION)?;
        if let Err(e) = file.persist_noclobber(&path)
            && e.error.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(BAD_STATION.into());
        }
    }
    let station = std::fs::read_to_string(path).map_err(|_| BAD_STATION)?;
    if station.len() != 64 || !station.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BAD_STATION.into());
    }
    let id = digest(format!("system|{station}|{name}"));
    if expected.is_some_and(|prior| prior != id) {
        return Err(
            "Изменилась очередь или рабочее место. Сверьте принтер и подключите его заново".into(),
        );
    }
    Ok(id)
}

pub(super) trait Spool: Send + Sync {
    fn printers(&self) -> Result<Vec<PrinterInfo>>;
    fn check_media(&self, name: &str, media: (f32, f32)) -> Result<()>;
    fn submit(&self, name: &str, batch: &Batch<'_>) -> Result<()>;
}

pub(super) struct Native;

impl Spool for Native {
    fn printers(&self) -> Result<Vec<PrinterInfo>> {
        platform::printers()
    }
    fn check_media(&self, name: &str, media: (f32, f32)) -> Result<()> {
        #[cfg(windows)]
        {
            platform::check_label_media(name, media)
        }
        #[cfg(not(windows))]
        {
            let _ = (name, media);
            Ok(())
        }
    }
    fn submit(&self, name: &str, batch: &Batch<'_>) -> Result<()> {
        platform::print_labels(name, batch)
    }
}

pub(super) struct Queue {
    name: String,
    spool: Arc<dyn Spool>,
}

impl Queue {
    pub fn open(name: &str, spool: Arc<dyn Spool>) -> Result<Self> {
        let queue = Self {
            name: name.into(),
            spool,
        };
        queue.check()?;
        Ok(queue)
    }

    pub fn check(&self) -> Result<()> {
        let list = self
            .spool
            .printers()
            .map_err(|err| format!("{err}. Проверьте службу печати и обновите список принтеров"))?;
        known_printer(&self.name, &list).map_err(|err| format!("{err}. Проверьте подключение и точное имя в списке принтеров ОС. Другая очередь не используется"))
    }

    pub fn preflight(&self, media: (f32, f32)) -> Result<Option<LabelOutcome>> {
        self.check()?;
        if self.spool.check_media(&self.name, media).is_err() {
            // За время открытия драйвера очередь могла исчезнуть. Нельзя
            // разрешать продолжение старого задания на новой очереди.
            self.check()?;
            return Ok(Some(LabelOutcome::MediaMismatch));
        }
        Ok(None)
    }

    pub fn print(
        &self,
        batch: &Batch<'_>,
        stop: &tokio_util::sync::CancellationToken,
    ) -> Result<LabelOutcome> {
        // Повторно сверяем имя после ответа сервера о разрешении на передачу.
        self.check()?;
        if stop.is_cancelled() {
            return Ok(LabelOutcome::Unknown);
        }
        match self.spool.submit(&self.name, batch) {
            Ok(()) => Ok(LabelOutcome::Complete),
            Err(_) => {
                // Отличаем исчезновение очереди от потери ответа драйвера.
                // Само задание в обоих случаях повторять нельзя.
                self.check()?;
                Ok(LabelOutcome::Unknown)
            }
        }
    }
}

pub(in crate::print) struct Batch<'a> {
    pub media: (f32, f32),
    pub copies: u16,
    width: usize,
    height: usize,
    frames: &'a [Bitmap],
}

pub(in crate::print) struct Page {
    pub width: usize,
    pub height: usize,
    pub bits: Vec<u8>,
}

impl<'a> Batch<'a> {
    pub fn new(profile: &LabelProfile, frames: &'a [Bitmap], copies: u16) -> Result<Self> {
        mw_thermal::check_batch(frames.len(), copies, profile)?;
        let (width, height) = profile.dimensions()?;
        for frame in frames {
            frame.validate(profile)?;
            if frame.exceeds_width(width) {
                return Err("Сдвиг выводит изображение за правый край этикетки".into());
            }
        }
        Ok(Self {
            media: (profile.width_mm as f32, profile.height_mm as f32),
            copies,
            width: width as usize,
            height: height as usize,
            frames,
        })
    }

    /// Поворот и калибровка применены на сервере. Убираем пустой запас справа,
    /// добавляем последнюю пустую строку и сохраняем порядок битов от старшего.
    pub fn pages(&self) -> impl ExactSizeIterator<Item = Page> + '_ {
        let (width, height) = (self.width, self.height);
        let stride = width.div_ceil(8);
        self.frames.iter().map(move |frame| {
            let mut bits = vec![0; stride * height];
            for (line, src) in bits
                .chunks_exact_mut(stride)
                .zip(frame.data.chunks_exact(frame.stride))
            {
                line.copy_from_slice(&src[..stride]);
            }
            Page {
                width,
                height,
                bits,
            }
        })
    }
}

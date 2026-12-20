//! Копии файлов старой папки: сначала в промежуточную папку, на место — только после успешной записи в базу.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use mw_core::ImportedLegacyRow;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::LegacyError;
use crate::convert::PlannedFile;
use crate::folder::LegacyFolder;
use crate::progress::{ImportStage, Progress, StepProgress};
use crate::report::{FileStats, WarningCode, Warnings};

/// Папки внутри `attachments`, которые занимает импорт.
pub(crate) const IMPORT_DIRS: [&str; 3] = ["orders", "stock", "legacy"];

/// При полной замене эти папки прежней базы больше не нужны.
const REPLACED_DIRS: [&str; 2] = ["clients", "logo"];

/// Начало имени промежуточной папки: `attachments/.import-<время>`.
const STAGING_PREFIX: &str = ".import-";

/// Отметка промежуточной папки (`StagingMark`): ставится перед записью базы.
pub(crate) const MARK: &str = ".import-mark.json";

/// Ход и отмена копирования.
#[derive(Clone, Default)]
pub(crate) struct Control {
    pub(crate) progress: Option<Progress>,
    pub(crate) cancel: Option<CancellationToken>,
}

impl Control {
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }
}

/// Отметка промежуточной папки. Без номера импорта — предварительная (перед записью базы): записана ли
/// база, решает имя папки в отчёте последнего импорта (`staging`). С номером — база записана.
///
/// Какие прежние папки унести в копию, решает только отметка, а не то, что сейчас на диске: после
/// обрыва в `attachments` могли появиться файлы, загруженные уже после импорта.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct StagingMark {
    /// Папка копии перед заменой.
    backup: Option<PathBuf>,
    /// Новая версия сохраняет вложения до записи базы. Старые отметки без этого
    /// поля по-прежнему требуют перенести исходные папки в копию.
    full_backup: bool,
    /// Прежние папки из `IMPORT_DIRS` и `REPLACED_DIRS`, которые были на месте перед записью базы (только при замене).
    previous: Vec<String>,
    /// Из них уже унесены в копию; дописывается после каждого переноса.
    moved: Vec<String>,
    import_id: Option<i64>,
}

/// Промежуточная папка `attachments/.import-<время>` со скопированными файлами.
#[derive(Debug)]
pub(crate) struct Staging {
    dir: PathBuf,
    /// Папку убирает `Drop`, пока не вызваны `abort`, `mark_written` или `commit`.
    armed: bool,
    mark: Option<StagingMark>,
}

fn io_error(context: String) -> impl FnOnce(std::io::Error) -> LegacyError {
    move |source| LegacyError::Io { context, source }
}

/// Первая из папок `orders`, `stock`, `legacy` в `attachments_dir`, которая не пуста: в неё нельзя
/// поставить файлы импорта в пустую базу.
pub(crate) fn occupied_import_dir(attachments_dir: &Path) -> Option<PathBuf> {
    IMPORT_DIRS
        .iter()
        .map(|name| attachments_dir.join(name))
        .find(|dir| dir_has_entries(dir))
}

/// Папка не пуста (или не читается: тогда считаем занятой).
pub(crate) fn dir_has_entries(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_some(),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Путь внутри `attachments`: только обычные сегменты.
fn is_plain_relative(path: &Path) -> bool {
    path.components().count() > 0 && path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Свободное имя в наборе: при совпадении к имени файла добавляется « (2)», « (3)».
fn unique_dest(dest: &Path, used: &mut BTreeSet<String>) -> PathBuf {
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    if used.insert(key(dest)) {
        return dest.to_path_buf();
    }
    let stem = dest
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = dest
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let parent = dest.parent().map(Path::to_path_buf).unwrap_or_default();
    for n in 2.. {
        let candidate = parent.join(format!("{stem} ({n}){extension}"));
        if used.insert(key(&candidate)) {
            return candidate;
        }
    }
    unreachable!("бесконечный перебор суффиксов")
}

enum Copied {
    Done { size: u64, sha256: String },
    Unreadable(std::io::Error),
}

/// Копирует файл, считая размер и sha256. Ошибка чтения источника — не фатальна, записи — фатальна.
fn copy_hashing(from: &Path, to: &Path) -> Result<Copied, LegacyError> {
    let mut input = match std::fs::File::open(from) {
        Ok(f) => f,
        Err(e) => return Ok(Copied::Unreadable(e)),
    };
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(io_error(format!(
            "Не удалось создать папку {}",
            parent.display()
        )))?;
    }
    let mut output = std::fs::File::create(to).map_err(io_error(format!(
        "Не удалось создать файл {}",
        to.display()
    )))?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(output);
                std::fs::remove_file(to).ok();
                return Ok(Copied::Unreadable(e));
            }
        };
        hasher.update(&buffer[..n]);
        output.write_all(&buffer[..n]).map_err(io_error(format!(
            "Не удалось записать файл {}",
            to.display()
        )))?;
        size += n as u64;
    }
    output.sync_all().map_err(io_error(format!(
        "Не удалось записать файл {}",
        to.display()
    )))?;
    Ok(Copied::Done {
        size,
        sha256: hex::encode(hasher.finalize()),
    })
}

/// Где лежит файл плана в старой папке; `None` — не найден или место назначения не внутри `attachments`.
fn locate(folder: &LegacyFolder, file: &PlannedFile) -> Option<PathBuf> {
    let found = file
        .source
        .to_str()
        .and_then(|relative| folder.find_file(relative))?;
    is_plain_relative(&file.dest).then_some(found)
}

/// Сколько файлов плана найдено и их общий размер в байтах (только чтение).
pub(crate) fn measure(folder: &LegacyFolder, files: &[PlannedFile]) -> (u64, u64) {
    files
        .iter()
        .filter_map(|file| locate(folder, file))
        .filter_map(|path| std::fs::metadata(path).ok())
        .fold((0, 0), |(count, bytes), m| (count + 1, bytes + m.len()))
}

/// Копирует файлы в `attachments_dir/.import-<stamp>`; возвращает следы для базы и счётчики.
/// Ход — этап `Copying` по числу файлов; между файлами проверяется отмена (тогда папка удаляется).
///
/// Источник каждый раз заново ищется через `LegacyFolder::find_file`: путь не выходит за пределы старой папки.
pub(crate) fn stage(
    folder: &LegacyFolder,
    files: &[PlannedFile],
    attachments_dir: &Path,
    stamp: &str,
    warnings: &mut Warnings,
    control: &Control,
) -> Result<(Staging, Vec<ImportedLegacyRow>, FileStats), LegacyError> {
    std::fs::create_dir_all(attachments_dir).map_err(io_error(format!(
        "Не удалось создать папку {}",
        attachments_dir.display()
    )))?;
    let mut dir = attachments_dir.join(format!("{STAGING_PREFIX}{stamp}"));
    let mut n = 1;
    while dir.exists() {
        n += 1;
        dir = attachments_dir.join(format!("{STAGING_PREFIX}{stamp}-{n}"));
    }
    std::fs::create_dir(&dir).map_err(io_error(format!(
        "Не удалось создать папку {}",
        dir.display()
    )))?;
    let staging = Staging {
        dir,
        armed: true,
        mark: None,
    };
    let mut step = StepProgress::new(control.progress.as_ref(), ImportStage::Copying, files.len());
    match copy_all(folder, files, &staging, warnings, control, &mut step) {
        Ok((rows, stats)) => Ok((staging, rows, stats)),
        Err(e) => {
            staging.abort();
            Err(e)
        }
    }
}

fn copy_all(
    folder: &LegacyFolder,
    files: &[PlannedFile],
    staging: &Staging,
    warnings: &mut Warnings,
    control: &Control,
    step: &mut StepProgress,
) -> Result<(Vec<ImportedLegacyRow>, FileStats), LegacyError> {
    let mut rows = Vec::new();
    let mut stats = FileStats::default();
    let mut used = BTreeSet::new();
    #[cfg(unix)]
    let mut directories = BTreeSet::new();
    for file in files {
        #[cfg(feature = "testing")]
        crate::testing::pause(&folder.root, ImportStage::Copying);
        if control.cancelled() {
            return Err(LegacyError::Cancelled);
        }
        step.step();
        let shown = file.source.display().to_string();
        let Some(from) = locate(folder, file) else {
            warnings.push(
                WarningCode::FileMissing,
                "file",
                &file.legacy_key,
                file.legacy_source,
                &shown,
                "Файл не найден в старой папке и не перенесён.",
            );
            stats.missing += 1;
            continue;
        };
        let dest = unique_dest(&file.dest, &mut used);
        match copy_hashing(&from, &staging.dir.join(&dest))? {
            Copied::Done { size, sha256 } => {
                #[cfg(unix)]
                directories.extend(dest.ancestors().skip(1).map(|p| staging.dir.join(p)));
                stats.copied += 1;
                stats.bytes += size;
                let stored_as =
                    format!("attachments/{}", dest.to_string_lossy().replace('\\', "/"));
                rows.push(ImportedLegacyRow {
                    source: file.legacy_source.to_owned(),
                    source_key: file.legacy_key.clone(),
                    target: file.target.clone(),
                    raw: json!({ "stored_as": stored_as, "size": size, "sha256": sha256 }),
                });
            }
            Copied::Unreadable(e) => {
                stats.missing += 1;
                warnings.push(
                    WarningCode::FileUnreadable,
                    "file",
                    &file.legacy_key,
                    file.legacy_source,
                    &shown,
                    &format!("Файл не прочитан и не перенесён: {e}."),
                );
            }
        }
    }
    // Сначала вложенные папки, затем их родители.
    #[cfg(unix)]
    for dir in directories.into_iter().rev() {
        sync_dir(&dir);
    }
    Ok((rows, stats))
}

/// Переносит папку. Только на границе устройств и в точке монтирования
/// переименование заменяем копированием. При занятом файле исходник должен остаться целиком.
fn move_dir(from: &Path, to: &Path) -> Result<Option<String>, LegacyError> {
    use std::io::ErrorKind;
    match std::fs::rename(from, to) {
        Ok(()) => return Ok(None),
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::CrossesDevices | ErrorKind::ResourceBusy
            ) => {}
        Err(e) => {
            return Err(io_error(format!(
                "Не удалось перенести папку {}",
                from.display()
            ))(e));
        }
    }
    copy_for_move(from, to)?;
    Ok(std::fs::remove_dir_all(from).err().map(|e| {
        format!(
            "Папка {} перенесена, но не удалена на старом месте: {e}.",
            from.display()
        )
    }))
}

/// Пустую точку монтирования нельзя переименовать. Во всех остальных случаях
/// сначала собираем соседнюю папку, чтобы обрыв не оставил половину файлов на месте.
fn copy_for_move(from: &Path, to: &Path) -> Result<(), LegacyError> {
    if !missing_or_empty(to) {
        return Err(LegacyError::AttachmentsNotEmpty(to.to_owned()));
    }
    let failure = || {
        io_error(format!(
            "Не удалось скопировать папку {} в {}",
            from.display(),
            to.display()
        ))
    };
    if present(to) {
        return copy_dir(from, to).map_err(failure());
    }
    let partial = to.with_extension("partial");
    if present(&partial) {
        std::fs::remove_dir_all(&partial).map_err(failure())?;
    }
    std::fs::create_dir(&partial).map_err(failure())?;
    copy_dir(from, &partial).map_err(failure())?;
    std::fs::rename(&partial, to).map_err(failure())?;
    Ok(())
}

/// Записываем только новые файлы. При ошибке убираем только то, что создали сами.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut created = Vec::new();
    let result = (|| {
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let target = to.join(entry.file_name());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                std::fs::create_dir(&target)?;
                created.push(target.clone());
                copy_dir(&entry.path(), &target)?;
            } else if kind.is_file() {
                let mut input = std::fs::File::open(entry.path())?;
                let mut output = std::fs::File::create_new(&target)?;
                created.push(target);
                std::io::copy(&mut input, &mut output)?;
                output.sync_all()?;
            } else {
                return Err(std::io::Error::other(
                    "В папке обнаружена ссылка или специальный файл",
                ));
            }
        }
        sync_dir(to);
        Ok(())
    })();
    if result.is_err() {
        for path in created {
            if path.is_dir() {
                std::fs::remove_dir_all(path).ok();
            } else {
                std::fs::remove_file(path).ok();
            }
        }
    }
    result
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Err(e) = std::fs::File::open(dir).and_then(|f| f.sync_all()) {
        tracing::warn!(error = %e, path = %dir.display(), "импорт: не удалось сбросить папку на диск");
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.armed
            && let Err(e) = std::fs::remove_dir_all(&self.dir)
        {
            tracing::debug!(error = %e, "промежуточная папка не удалена");
        }
    }
}

fn cleanup_warning(warnings: &mut Warnings, path: &Path, message: &str) {
    warnings.push(
        WarningCode::FileUnreadable,
        "file",
        &path.display().to_string(),
        "",
        "",
        message,
    );
}

impl Staging {
    pub(crate) fn path(&self) -> &Path {
        &self.dir
    }

    /// Имя папки (`.import-<время>`): пишется в отчёт импорта, по нему запуск сервера узнаёт свою папку.
    pub(crate) fn name(&self) -> String {
        self.dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// При неизвестном исходе записи оставить папку для следующего запуска.
    pub(crate) fn keep(mut self) -> PathBuf {
        self.armed = false;
        self.dir.clone()
    }

    /// Удаляет промежуточную папку со всем содержимым.
    pub(crate) fn abort(mut self) {
        self.armed = false;
        std::fs::remove_dir_all(&self.dir).ok();
    }

    /// Предварительная отметка перед записью базы. При замене (`backup`) в ней — какие прежние папки
    /// `attachments_dir` сейчас на месте: только их установка сможет заменить.
    pub(crate) fn mark_pending(
        &mut self,
        attachments_dir: &Path,
        backup: Option<&Path>,
    ) -> Result<(), LegacyError> {
        let previous = match backup {
            Some(_) => IMPORT_DIRS
                .iter()
                .chain(REPLACED_DIRS.iter())
                .filter(|name| attachments_dir.join(name).exists())
                .map(|name| (*name).to_owned())
                .collect(),
            None => Vec::new(),
        };
        let mark = StagingMark {
            backup: backup.map(Path::to_path_buf),
            full_backup: backup.is_some(),
            previous,
            moved: Vec::new(),
            import_id: None,
        };
        write_mark(&self.dir, &mark)?;
        sync_dir(attachments_dir);
        self.mark = Some(mark);
        Ok(())
    }

    /// База записана: папку больше не удаляет `Drop`, в отметку пишется номер импорта. Неудача записи
    /// не мешает установке: её доведёт запуск сервера по предварительной отметке и имени папки в базе.
    pub(crate) fn mark_written(&mut self, import_id: i64) -> Result<(), LegacyError> {
        self.armed = false;
        let mut mark = self.mark.clone().unwrap_or_default();
        mark.import_id = Some(import_id);
        write_mark(&self.dir, &mark)?;
        self.mark = Some(mark);
        Ok(())
    }

    /// Ставит файлы на место; при замене убирает только прежние папки из отметки.
    /// Ошибка — файлы не поставлены (остаются в промежуточной папке); неудачная уборка — только предупреждение.
    pub(crate) fn commit(
        mut self,
        attachments_dir: &Path,
        warnings: &mut Warnings,
    ) -> Result<(), LegacyError> {
        // База уже записана: промежуточную папку после этого не удаляем, пока файлы не на месте.
        self.armed = false;
        let mut mark = self.mark.take().unwrap_or_default();
        place(&self.dir, attachments_dir, &mut mark, warnings)
    }
}

/// Есть ли что-то по этому пути (ссылка не раскрывается).
fn present(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Пишет отметку через временный файл: оборванная запись не оставляет испорченную отметку.
fn write_mark(dir: &Path, mark: &StagingMark) -> Result<(), LegacyError> {
    let path = dir.join(MARK);
    let context = || format!("Не удалось записать отметку {}", path.display());
    let text = serde_json::to_vec(mark).map_err(|e| LegacyError::Io {
        context: context(),
        source: std::io::Error::other(e),
    })?;
    mw_core::backups::write_synced(&path, &text).map_err(io_error(context()))?;
    sync_dir(dir);
    Ok(())
}

/// Отметка папки: `Ok(None)` — отметки нет, `Err` — есть, но не читается.
fn read_mark(dir: &Path) -> Result<Option<StagingMark>, String> {
    match std::fs::read(dir.join(MARK)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Нет ничего или пустая папка: сюда можно поставить папку из промежуточной.
fn missing_or_empty(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(m) if m.is_dir() => std::fs::read_dir(path).is_ok_and(|mut e| e.next().is_none()),
        Ok(_) => false,
    }
}

/// Ставит папки из промежуточной папки `dir` на место; годится и для продолжения оборванной установки.
///
/// При замене убираются только прежние папки, отмеченные в `mark.previous` и ещё не унесённые
/// (`mark.moved` дописывается в отметку после каждого переноса). Отмеченной папки уже нет — она
/// унесена до обрыва; в копии такая папка уже есть — ошибка, ничего не сливается.
/// Папка ставится, только если на её месте ничего нет или пусто; иначе — ошибка, `dir` остаётся.
/// Пустая папка в `dir` (файлы перенесены руками) пропускается. После установки сначала удаляется
/// отметка, потом сама `dir`: если папку удалить не вышло, без отметки её уберёт следующий запуск.
fn place(
    dir: &Path,
    attachments_dir: &Path,
    mark: &mut StagingMark,
    warnings: &mut Warnings,
) -> Result<(), LegacyError> {
    if let Some(backup) = mark.backup.clone() {
        // Полную копию уже опубликовали до записи базы. Старые папки временно
        // убираем внутрь промежуточной, откуда их удалит успешная установка.
        let saved = if mark.full_backup {
            dir.join(".previous")
        } else {
            backup.join("attachments")
        };
        for name in mark.previous.clone() {
            if REPLACED_DIRS.contains(&name.as_str()) || mark.moved.contains(&name) {
                continue;
            }
            let old = attachments_dir.join(&name);
            if present(&old) {
                if mark.full_backup
                    && !mw_core::attachments::matches_backup(
                        &old,
                        &backup.join("attachments").join(&name),
                    )
                {
                    return Err(LegacyError::AttachmentsNotEmpty(old));
                }
                let to = saved.join(&name);
                if present(&to) {
                    return Err(LegacyError::AttachmentsNotEmpty(to));
                }
                std::fs::create_dir_all(&saved).map_err(io_error(format!(
                    "Не удалось создать папку {}",
                    saved.display()
                )))?;
                if let Some(note) = move_dir(&old, &to)? {
                    cleanup_warning(warnings, &old, &note);
                }
            }
            if !missing_or_empty(&old) {
                return Err(LegacyError::AttachmentsNotEmpty(old));
            }
            mark.moved.push(name);
            // Не записалось — не повод бросать установку: прежней папки на месте уже нет, а запуск
            // сервера считает отмеченную, но отсутствующую папку унесённой.
            if let Err(e) = write_mark(dir, mark) {
                tracing::warn!("импорт: отметка промежуточной папки не обновлена: {e}");
            }
        }
    }
    for name in IMPORT_DIRS {
        let from = dir.join(name);
        if !from.is_dir() {
            continue;
        }
        if std::fs::read_dir(&from).is_ok_and(|mut e| e.next().is_none()) {
            std::fs::remove_dir(&from).ok();
            continue;
        }
        let target = attachments_dir.join(name);
        if !missing_or_empty(&target) {
            return Err(LegacyError::AttachmentsNotEmpty(target));
        }
        // Пустую папку можно заменить.
        if target.is_dir() {
            std::fs::remove_dir(&target).ok();
        }
        if let Some(note) = move_dir(&from, &target)? {
            cleanup_warning(warnings, &from, &note);
        }
    }
    if let Some(backup) = &mark.backup
        && mark.full_backup
    {
        for name in REPLACED_DIRS {
            let old = attachments_dir.join(name);
            if !mark.previous.iter().any(|n| n == name)
                || mark.moved.iter().any(|n| n == name)
                || !present(&old)
            {
                continue;
            }
            let saved = dir.join(".previous");
            let to = saved.join(name);
            // Клиенты и логотип не мешают новым файлам. При сомнении сохраняем
            // обе версии, а установку заказов считаем завершённой.
            if present(&to)
                || !mw_core::attachments::matches_backup(
                    &old,
                    &backup.join("attachments").join(name),
                )
            {
                cleanup_warning(
                    warnings,
                    &old,
                    &format!(
                        "Содержимое папки {} изменилось после создания копии. Папка сохранена.",
                        old.display()
                    ),
                );
                continue;
            }
            match std::fs::create_dir_all(&saved)
                .map_err(io_error(format!(
                    "Не удалось создать папку {}",
                    saved.display()
                )))
                .and_then(|_| move_dir(&old, &to))
            {
                Ok(None) => {}
                Ok(Some(note)) => cleanup_warning(warnings, &old, &note),
                Err(e) => cleanup_warning(warnings, &old, &e.to_string()),
            }
        }
    }
    sync_dir(attachments_dir);
    match std::fs::remove_file(dir.join(MARK)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => cleanup_warning(
            warnings,
            dir,
            &format!("Отметка промежуточной папки не удалена: {e}."),
        ),
    }
    if let Err(e) = std::fs::remove_dir_all(dir) {
        cleanup_warning(
            warnings,
            dir,
            &format!("Промежуточная папка не удалена: {e}."),
        );
    }
    Ok(())
}

/// Последний импорт в базе: номер и имя его промежуточной папки (`staging` в отчёте).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LatestImport {
    pub(crate) id: i64,
    pub(crate) staging: Option<String>,
}

/// На остановленном сервере промежуточной папки быть не должно. Её файлы могут
/// относиться к последней записи в базе и ещё не попасть в дерево для копирования.
pub(crate) fn check_previous_import(dir: &Path) -> Result<(), LegacyError> {
    let error = |source| LegacyError::Io {
        context: "Не удалось проверить папку вложений перед заменой".into(),
        source,
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(error(e)),
    };
    for entry in entries {
        let entry = entry.map_err(error)?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX)
            && entry.file_type().map_err(error)?.is_dir()
        {
            return Err(LegacyError::PendingImport);
        }
    }
    Ok(())
}

/// Итог уборки промежуточных папок при запуске.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StagingCleanup {
    /// Номер переноса, у которого совпали запись базы и отметка на диске.
    pub interrupted_id: Option<i64>,
    /// Удалены: импорт оборвался до записи базы или его уже заменил более новый.
    pub removed: Vec<PathBuf>,
    /// Файлы последнего импорта поставлены на место, папка удалена.
    pub placed: Vec<PathBuf>,
    /// Оставлены: место занято, файлы не переносятся, отметка не читается или папку не удалить.
    pub kept: Vec<PathBuf>,
}

/// Разбирает промежуточные папки `attachments/.import-*`, оставшиеся после оборванного импорта.
/// Без отметки — удаляется (обрыв до записи базы). С отметкой: если это папка последнего импорта
/// в базе (`latest`), установка доводится до конца; если нет — база её не знает (не записана или
/// заменена более новым импортом), папка удаляется.
pub(crate) fn finish_staging(
    attachments_dir: &Path,
    latest: Option<&LatestImport>,
) -> StagingCleanup {
    let mut cleanup = StagingCleanup::default();
    let Ok(entries) = std::fs::read_dir(attachments_dir) else {
        return cleanup;
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(STAGING_PREFIX))
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    found.sort();
    for dir in found {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mark = match read_mark(&dir) {
            Ok(mark) => mark,
            Err(e) => {
                tracing::warn!(error = %e, path = %dir.display(), "отметка промежуточной папки не читается");
                cleanup.kept.push(dir);
                continue;
            }
        };
        let current = mark.as_ref().filter(|m| {
            latest.is_some_and(|l| {
                l.staging.as_deref() == Some(name.as_str())
                    && m.import_id.is_none_or(|id| id == l.id)
            })
        });
        let Some(mut mark) = current.cloned() else {
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => cleanup.removed.push(dir),
                Err(e) => {
                    tracing::warn!(error = %e, path = %dir.display(), "промежуточная папка не удалена");
                    cleanup.kept.push(dir);
                }
            }
            continue;
        };
        cleanup.interrupted_id = latest.map(|record| record.id);
        let mut notes = Warnings::default();
        match place(&dir, attachments_dir, &mut mark, &mut notes) {
            Ok(()) => cleanup.placed.push(dir),
            Err(e) => {
                tracing::warn!(error = %e, path = %dir.display(), "файлы прерванного импорта не поставлены на место");
                cleanup.kept.push(dir);
            }
        }
        for note in notes.list() {
            tracing::warn!("{}", note.message);
        }
    }
    cleanup
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::FixtureVersion::V32;
    use crate::folder::scan_folder;
    use crate::test_support::fixture;

    fn planned(source: &str, dest: &str) -> PlannedFile {
        PlannedFile {
            source: PathBuf::from(source),
            dest: PathBuf::from(dest),
            legacy_source: "ClientFiles",
            legacy_key: source.to_owned(),
            target: None,
        }
    }

    #[tokio::test]
    async fn staging_is_removed_on_abort() {
        let src = fixture(V32).await;
        let folder = scan_folder(src.path()).unwrap();
        let attachments = tempfile::tempdir().unwrap();
        let mut w = Warnings::default();
        let files = [
            planned("ClientFiles/1/1/photo.jpg", "orders/1/photo.jpg"),
            planned("ClientFiles/2/3/video.mp4", "orders/3/video.mp4"),
        ];
        let (staging, rows, stats) = stage(
            &folder,
            &files,
            attachments.path(),
            "20261111-090000",
            &mut w,
            &Control::default(),
        )
        .unwrap();
        assert_eq!((rows.len(), stats.copied, stats.missing), (2, 2, 0));
        assert!(staging.dir.join("orders/1/photo.jpg").exists());
        staging.abort();
        assert_eq!(std::fs::read_dir(attachments.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn clashes_get_a_suffix_and_missing_files_are_reported() {
        let src = fixture(V32).await;
        let folder = scan_folder(src.path()).unwrap();
        let attachments = tempfile::tempdir().unwrap();
        let mut w = Warnings::default();
        let files = [
            planned("ClientFiles/1/1/photo.jpg", "orders/1/a.jpg"),
            planned("ClientFiles/1/1/docs/act.pdf", "orders/1/A.jpg"),
            planned("ClientFiles/nope.txt", "orders/1/n.txt"),
            planned("../outside", "orders/1/o.txt"),
        ];
        let (staging, rows, stats) = stage(
            &folder,
            &files,
            attachments.path(),
            "x",
            &mut w,
            &Control::default(),
        )
        .unwrap();
        assert_eq!((stats.copied, stats.missing), (2, 2));
        assert_eq!(rows[1].raw["stored_as"], "attachments/orders/1/A (2).jpg");
        assert_eq!(w.list().len(), 2);
        staging.abort();
    }

    #[tokio::test]
    async fn commit_replaces_empty_folder_and_reports_conflicts() {
        let src = fixture(V32).await;
        let folder = scan_folder(src.path()).unwrap();
        let files = [planned("ClientFiles/1/1/photo.jpg", "orders/1/photo.jpg")];

        let attachments = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(attachments.path().join("orders")).unwrap();
        let mut w = Warnings::default();
        let (staging, _, _) = stage(
            &folder,
            &files,
            attachments.path(),
            "a",
            &mut w,
            &Control::default(),
        )
        .unwrap();
        staging.commit(attachments.path(), &mut w).unwrap();
        assert!(attachments.path().join("orders/1/photo.jpg").exists());
        assert!(w.list().is_empty());
        assert!(!attachments.path().join(".import-a").exists());

        let attachments = tempfile::tempdir().unwrap();
        let (staging, _, _) = stage(
            &folder,
            &files,
            attachments.path(),
            "b",
            &mut w,
            &Control::default(),
        )
        .unwrap();
        std::fs::create_dir_all(attachments.path().join("orders/keep")).unwrap();
        std::fs::write(attachments.path().join("orders/keep/f"), b"x").unwrap();
        let err = staging.commit(attachments.path(), &mut w).unwrap_err();
        assert!(matches!(err, LegacyError::AttachmentsNotEmpty(_)));
        // Файлы остались в промежуточной папке.
        assert!(
            attachments
                .path()
                .join(".import-b/orders/1/photo.jpg")
                .exists()
        );
    }

    /// Папка `.import-<name>` с файлом в `orders` и (если задана) отметкой.
    fn staged_dir(att: &Path, name: &str, mark: Option<&StagingMark>) -> PathBuf {
        let dir = att.join(format!(".import-{name}"));
        std::fs::create_dir_all(dir.join("orders/1")).unwrap();
        std::fs::write(dir.join("orders/1/new.jpg"), name).unwrap();
        if let Some(mark) = mark {
            write_mark(&dir, mark).unwrap();
        }
        dir
    }

    fn mark(import_id: Option<i64>) -> StagingMark {
        StagingMark {
            backup: None,
            full_backup: false,
            previous: Vec::new(),
            moved: Vec::new(),
            import_id,
        }
    }

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn replace_mark(att: &Path, previous: &[&str], moved: &[&str]) -> StagingMark {
        StagingMark {
            backup: Some(att.join("backup")),
            full_backup: false,
            previous: previous.iter().map(|s| (*s).to_owned()).collect(),
            moved: moved.iter().map(|s| (*s).to_owned()).collect(),
            import_id: Some(1),
        }
    }

    #[test]
    fn start_places_only_the_latest_import_and_removes_the_rest() {
        let att = tempfile::tempdir().unwrap();
        let unmarked = staged_dir(att.path(), "a", None);
        let pending_lost = staged_dir(att.path(), "b", Some(&mark(None)));
        let superseded = staged_dir(att.path(), "c", Some(&mark(Some(4))));
        let broken = att.path().join(".import-d");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join(MARK), b"{").unwrap();
        // База записана, а отметка с номером — нет: решает имя папки в отчёте импорта.
        let pending_written = staged_dir(att.path(), "e", Some(&mark(None)));
        let latest = LatestImport {
            id: 5,
            staging: Some(".import-e".into()),
        };
        let cleanup = finish_staging(att.path(), Some(&latest));
        assert_eq!(cleanup.removed, [unmarked, pending_lost, superseded]);
        assert_eq!(cleanup.kept, [broken]);
        assert_eq!(cleanup.placed, std::slice::from_ref(&pending_written));
        assert_eq!(
            std::fs::read(att.path().join("orders/1/new.jpg")).unwrap(),
            b"e"
        );
        assert!(!pending_written.exists());

        // Тот же номер, но папка другого импорта (номера в SQLite могут повториться после замены).
        let att = tempfile::tempdir().unwrap();
        let other = staged_dir(att.path(), "f", Some(&mark(Some(5))));
        let cleanup = finish_staging(att.path(), Some(&latest));
        assert_eq!(cleanup.removed, [other]);
        let cleanup = finish_staging(att.path(), None);
        assert_eq!(cleanup, StagingCleanup::default());
    }

    #[test]
    fn replace_moves_only_the_old_folders_recorded_in_the_mark() {
        // Перед записью базы были прежние `orders` и `legacy`; `stock` создан позже (загрузки).
        let att = tempfile::tempdir().unwrap();
        let att = att.path();
        write(att.join("orders/1/old.jpg"), "old");
        write(att.join("legacy/ClientFiles/old.txt"), "old");
        write(att.join("stock/9/user.jpg"), "user");
        let staging = att.join(".import-x");
        write(staging.join("orders/1/new.jpg"), "new");
        let mut m = replace_mark(att, &["orders", "legacy"], &[]);
        write_mark(&staging, &m).unwrap();
        place(&staging, att, &mut m, &mut Warnings::default()).unwrap();
        let saved = att.join("backup/attachments");
        assert!(saved.join("orders/1/old.jpg").exists());
        assert!(saved.join("legacy/ClientFiles/old.txt").exists());
        assert!(!saved.join("stock").exists() && att.join("stock/9/user.jpg").exists());
        assert!(att.join("orders/1/new.jpg").exists() && !att.join("legacy").exists());
        assert!(!staging.exists());
    }

    #[test]
    fn copied_folder_replaces_only_a_stale_partial_and_keeps_other_files() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let target = temp.path().join("target");
        let partial = target.with_extension("partial");
        write(source.join("1/new.bin"), "new");
        write(partial.join("old.bin"), "old");
        copy_for_move(&source, &target).unwrap();
        assert!(!partial.exists());
        assert!(!target.join("old.bin").exists());
        assert_eq!(std::fs::read(target.join("1/new.bin")).unwrap(), b"new");
        write(target.join("user.bin"), "user");
        assert!(copy_for_move(&source, &target).is_err());
        assert!(target.join("user.bin").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_does_not_publish_a_partial_or_remove_the_mount() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let target = temp.path().join("target");
        write(source.join("1/new.bin"), "new");
        std::os::unix::fs::symlink(temp.path().join("missing"), source.join("2")).unwrap();
        assert!(copy_for_move(&source, &target).is_err());
        assert!(!target.exists());
        std::fs::create_dir(&target).unwrap();
        assert!(copy_for_move(&source, &target).is_err());
        assert!(target.is_dir());
        assert!(!dir_has_entries(&target));
        assert!(source.join("1/new.bin").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_locked_old_folder_is_retried_at_the_next_start() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let att = temp.path();
        let old = att.join("orders");
        write(old.join("1/old.jpg"), "old");
        write(att.join("backup/attachments/orders/1/old.jpg"), "old");
        let mut m = replace_mark(att, &["orders"], &[]);
        m.full_backup = true;
        let staging = staged_dir(att, "x", Some(&m));
        let permissions = std::fs::metadata(&old).unwrap().permissions();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o555)).unwrap();
        if std::fs::write(old.join("probe"), b"").is_ok() {
            std::fs::set_permissions(&old, permissions).unwrap();
            return;
        }
        let result = place(&staging, att, &mut m, &mut Warnings::default());
        std::fs::set_permissions(&old, permissions).unwrap();
        assert!(result.is_err());
        assert!(old.join("1/old.jpg").exists());
        assert!(!staging.join(".previous/orders").exists());
        assert!(m.moved.is_empty());
        assert!(read_mark(&staging).unwrap().unwrap().moved.is_empty());
        let latest = LatestImport {
            id: 1,
            staging: Some(".import-x".into()),
        };
        let cleanup = finish_staging(att, Some(&latest));
        assert_eq!(cleanup.placed, [staging]);
        assert!(old.join("1/new.jpg").exists());
        assert!(!old.join("1/old.jpg").exists());
    }

    #[test]
    fn changed_client_files_survive_and_do_not_block_new_orders() {
        let temp = tempfile::tempdir().unwrap();
        let att = temp.path();
        write(att.join("clients/1/old.jpg"), "old");
        write(att.join("backup/attachments/clients/1/old.jpg"), "old");
        let mut m = replace_mark(att, &["clients"], &[]);
        m.full_backup = true;
        let staging = staged_dir(att, "x", Some(&m));
        write(att.join("clients/1/upload.jpg"), "user");
        let mut warnings = Warnings::default();
        place(&staging, att, &mut m, &mut warnings).unwrap();
        assert!(att.join("orders/1/new.jpg").exists());
        assert!(att.join("clients/1/old.jpg").exists());
        assert!(att.join("clients/1/upload.jpg").exists());
        assert_eq!(warnings.list().len(), 1);
        assert!(warnings.list()[0].message.contains("clients"));
    }

    #[test]
    fn resume_never_moves_folders_written_after_the_import() {
        let att = tempfile::tempdir().unwrap();
        let att = att.path();
        let saved = att.join("backup/attachments");
        // Прежние `orders` уже в копии (отмечено), после обрыва в `orders` появились загрузки.
        write(saved.join("orders/1/old.jpg"), "old");
        write(att.join("orders/5/upload.jpg"), "upload");
        let staging = att.join(".import-x");
        write(staging.join("orders/1/new.jpg"), "new");
        let mut m = replace_mark(att, &["orders"], &["orders"]);
        let r = place(&staging, att, &mut m, &mut Warnings::default());
        assert!(
            matches!(r, Err(LegacyError::AttachmentsNotEmpty(_))),
            "{r:?}"
        );
        assert!(
            att.join("orders/5/upload.jpg").exists() && staging.join("orders/1/new.jpg").exists()
        );
        assert!(!saved.join("orders/5").exists());

        // Унесено в копию, а отметка не обновилась, и потом появились загрузки: копия не сливается.
        let mut m = replace_mark(att, &["orders"], &[]);
        let r = place(&staging, att, &mut m, &mut Warnings::default());
        assert!(
            matches!(r, Err(LegacyError::AttachmentsNotEmpty(_))),
            "{r:?}"
        );
        assert!(att.join("orders/5/upload.jpg").exists() && !saved.join("orders/5").exists());

        // Отмеченной прежней папки уже нет (унесена до обрыва): считается унесённой.
        std::fs::remove_dir_all(att.join("orders")).unwrap();
        let mut m = replace_mark(att, &["orders"], &[]);
        place(&staging, att, &mut m, &mut Warnings::default()).unwrap();
        assert!(att.join("orders/1/new.jpg").exists() && saved.join("orders/1/old.jpg").exists());
    }

    #[test]
    fn placement_removes_the_mark_before_the_folder_and_skips_emptied_folders() {
        let att = tempfile::tempdir().unwrap();
        let att = att.path();
        // Файлы перенесены руками: в промежуточной папке пустая `orders`, на месте — объединённая.
        write(att.join("orders/1/merged.jpg"), "merged");
        let staging = att.join(".import-x");
        std::fs::create_dir_all(staging.join("orders")).unwrap();
        write(staging.join("stock/1/new.jpg"), "new");
        let mut m = mark(Some(1));
        write_mark(&staging, &m).unwrap();
        place(&staging, att, &mut m, &mut Warnings::default()).unwrap();
        assert!(att.join("orders/1/merged.jpg").exists() && att.join("stock/1/new.jpg").exists());
        assert!(!staging.exists());
        assert_eq!(read_mark(&staging), Ok(None));
    }

    #[test]
    fn a_failed_mark_update_after_moving_an_old_folder_still_places_the_files() {
        let att = tempfile::tempdir().unwrap();
        let att = att.path();
        write(att.join("orders/1/old.jpg"), "old");
        let staging = att.join(".import-x");
        write(staging.join("orders/1/new.jpg"), "new");
        let mut m = replace_mark(att, &["orders"], &[]);
        write_mark(&staging, &m).unwrap();
        // На месте временного файла отметки — папка: запись отметки не удаётся.
        std::fs::create_dir(staging.join(MARK).with_extension("tmp")).unwrap();
        place(&staging, att, &mut m, &mut Warnings::default()).unwrap();
        assert!(att.join("backup/attachments/orders/1/old.jpg").exists());
        assert!(att.join("orders/1/new.jpg").exists());
        assert!(!staging.exists());
    }

    #[test]
    fn marks_written_by_earlier_builds_still_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(MARK), br#"{"backup":null,"import_id":7}"#).unwrap();
        let mark = read_mark(dir.path()).unwrap().unwrap();
        assert_eq!(mark.import_id, Some(7));
        assert!(mark.previous.is_empty() && mark.moved.is_empty());
    }

    #[tokio::test]
    async fn dropping_staging_removes_the_folder() {
        let src = fixture(V32).await;
        let folder = scan_folder(src.path()).unwrap();
        let attachments = tempfile::tempdir().unwrap();
        let mut w = Warnings::default();
        let files = [planned("ClientFiles/1/1/photo.jpg", "orders/1/photo.jpg")];
        let (staging, _, _) = stage(
            &folder,
            &files,
            attachments.path(),
            "c",
            &mut w,
            &Control::default(),
        )
        .unwrap();
        drop(staging);
        assert_eq!(std::fs::read_dir(attachments.path()).unwrap().count(), 0);
    }
}

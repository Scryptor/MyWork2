//! Просмотр папки старой программы: только чтение.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mw_domain::search::file_name_key;

use crate::error::LegacyError;

/// Имена текстовых файлов настроек со своим написанием, как в коде MyWork 2.
const KNOWN_SETTINGS: &[&str] = &[
    "AdresSC.txt",
    "DeviceColour.txt",
    "Garanty.txt",
    "aboutUs.txt",
    "brands.txt",
    "komplektonst.txt",
    "masters.txt",
    "neispravnost.txt",
    "sostoyaniePriema.txt",
    "ustrojstvo.txt",
    "vipolnRaboti.txt",
];
const KNOWN_ACTS: &[&str] = &[
    "DannieOFirme.txt",
    "DogovorTextPriem.txt",
    "DogovorTextVidacha.txt",
    "FirmName.txt",
    "Phone.txt",
    "URDannie.txt",
];
const KNOWN_STOCK: &[&str] = &[
    "DeviceColour.txt",
    "TypeOvZIP.txt",
    "brands.txt",
    "ustrojstvo.txt",
];
const KNOWN_TEMPLATES: &[&str] = &[
    "Shablon_Act_Priema.htm",
    "Shablon_Act_vidachi.htm",
    "Shablon_act_priemaGarantii.htm",
    "Shablon_act_vidachiGarantii.htm",
    "Shablon_Priem.htm",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SkipReason {
    Link,
    Unreadable(String),
}

/// Ссылка, особый файл или недоступная папка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkippedEntry {
    /// `file` (настройки) или `ClientFiles`.
    pub source: &'static str,
    /// Путь относительно старой папки, через `/`.
    pub path: String,
    pub reason: SkipReason,
}

/// Что найдено в папке старой программы.
#[derive(Clone)]
pub(crate) struct LegacyFolder {
    pub root: PathBuf,
    pub db_file: PathBuf,
    pub config_ini: Option<Vec<u8>>,
    /// Канонический путь (`settings/brands.txt`, `Shablon_Priem.htm`, …) → байты файла.
    pub text_files: BTreeMap<String, Vec<u8>>,
    /// Пути внутри `ClientFiles` через `/`, по алфавиту.
    pub client_files: Vec<String>,
    /// Пути внутри `settings/Stock/Photos` через `/`, по алфавиту.
    pub stock_photos: Vec<String>,
    /// Ссылки, особые файлы и недоступные папки.
    pub skipped: Vec<SkippedEntry>,
}

impl std::fmt::Debug for LegacyFolder {
    /// Без содержимого файлов: в `Config.ini` лежит токен SMS.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacyFolder")
            .field("root", &self.root)
            .field("db_file", &self.db_file)
            .field("config_ini_len", &self.config_ini.as_ref().map(Vec::len))
            .field("text_files", &self.text_files.keys().collect::<Vec<_>>())
            .field("client_files", &self.client_files.len())
            .field("stock_photos", &self.stock_photos.len())
            .field("skipped", &self.skipped)
            .finish()
    }
}

impl LegacyFolder {
    /// Ищет файл по относительному пути без учёта регистра в каждом сегменте (разделители `/` и `\`).
    ///
    /// Путь приходит из содержимого старой базы, поэтому он не должен выводить за пределы папки: пустые сегменты
    /// (в том числе ведущий разделитель), `.`, `..` и сегменты с `:` (диск `C:`) дают `None`, а найденный файл
    /// обязан лежать внутри `root` (после раскрытия ссылок).
    pub(crate) fn find_file(&self, relative: &str) -> Option<PathBuf> {
        let mut current = self.root.clone();
        for segment in relative.split(['/', '\\']) {
            if segment.is_empty() || segment == "." || segment == ".." || segment.contains(':') {
                return None;
            }
            current = find_child(&current, segment)?;
        }
        let root = self.root.canonicalize().ok()?;
        let found = current.canonicalize().ok()?;
        (found.is_file() && found.starts_with(&root)).then_some(current)
    }
}

fn io_error(context: String) -> impl FnOnce(std::io::Error) -> LegacyError {
    move |source| LegacyError::Io { context, source }
}

/// Дочерний элемент папки с именем без учёта регистра (точное совпадение предпочтительнее).
fn find_child(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    let wanted = file_name_key(name);
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| file_name_key(&e.file_name().to_string_lossy()) == wanted)
        .map(|e| e.path())
        .collect();
    found.sort();
    found.into_iter().next()
}

fn find_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    find_child(dir, name).filter(|p| p.is_dir())
}

/// Установщик ищет каждый файл внутри старой папки. Внешнюю ссылку или точку
/// соединения лучше назвать сразу, до подсчёта и начала переноса.
fn own_dir(root: &Path, segments: &[&str]) -> Result<Option<PathBuf>, LegacyError> {
    let mut path = root.to_path_buf();
    for segment in segments {
        let Some(child) = find_child(&path, segment) else {
            return Ok(None);
        };
        if !child.is_dir() {
            if std::fs::symlink_metadata(&child).is_ok_and(|m| m.is_symlink()) {
                return Err(LegacyError::LinkedFolder(child));
            }
            return Ok(None);
        }
        path = child;
    }
    let base = root.canonicalize().map_err(io_error(format!(
        "Не удалось открыть папку {}",
        root.display()
    )))?;
    if !path
        .canonicalize()
        .is_ok_and(|actual| actual.starts_with(base))
    {
        return Err(LegacyError::LinkedFolder(path));
    }
    Ok(Some(path))
}

fn read_file(path: &Path) -> Result<Vec<u8>, LegacyError> {
    std::fs::read(path).map_err(io_error(format!(
        "Не удалось прочитать файл {}",
        path.display()
    )))
}

/// Обычные файлы папки (без вложенных папок), по имени; ссылки и особые файлы уходят в `skipped`.
fn list_files(
    dir: &Path,
    skipped: &mut Vec<PathBuf>,
) -> Result<Vec<(String, PathBuf)>, LegacyError> {
    let mut files = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(io_error(format!(
        "Не удалось прочитать папку {}",
        dir.display()
    )))?;
    for entry in entries {
        let entry = entry.map_err(io_error(format!(
            "Не удалось прочитать папку {}",
            dir.display()
        )))?;
        match entry.file_type() {
            Ok(t) if t.is_file() => files.push((
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )),
            Ok(t) if t.is_dir() => {}
            _ => skipped.push(entry.path()),
        }
    }
    files.sort();
    Ok(files)
}

fn canonical_name(known: &[&str], disk_name: &str) -> String {
    known
        .iter()
        .find(|k| k.to_lowercase() == disk_name.to_lowercase())
        .map_or_else(|| disk_name.to_owned(), |k| (*k).to_owned())
}

fn collect_texts(
    dir: &Path,
    prefix: &str,
    known: &[&str],
    suffix: &str,
    name_filter: impl Fn(&str) -> bool,
    out: &mut BTreeMap<String, Vec<u8>>,
    skipped: &mut Vec<PathBuf>,
) -> Result<(), LegacyError> {
    for (name, path) in list_files(dir, skipped)? {
        let lower = name.to_lowercase();
        if lower.ends_with(suffix) && name_filter(&lower) {
            out.insert(
                format!("{prefix}{}", canonical_name(known, &name)),
                read_file(&path)?,
            );
        }
    }
    Ok(())
}

fn collect_tree(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<String>,
    skipped: &mut Vec<(PathBuf, SkipReason)>,
) -> std::io::Result<()> {
    // Если перебор оборвался, в отчёте будет вся папка, без частичного списка файлов.
    let entries = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => {
                if let Err(e) =
                    collect_tree(&entry.path(), &format!("{prefix}{name}/"), out, skipped)
                {
                    skipped.push((entry.path(), SkipReason::Unreadable(e.to_string())));
                }
            }
            Ok(kind) if kind.is_file() => out.push(format!("{prefix}{name}")),
            _ => skipped.push((entry.path(), SkipReason::Link)),
        }
    }
    Ok(())
}

/// Просматривает папку старой программы; `source` — папка или файл `baza.sqlite` в ней. Ничего не меняет.
pub(crate) fn scan_folder(source: &Path) -> Result<LegacyFolder, LegacyError> {
    if !source.exists() {
        return Err(LegacyError::SourceNotFound(source.to_path_buf()));
    }
    let (root, db_file) = if source.is_file() {
        let parent = source
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        (parent.to_path_buf(), source.to_path_buf())
    } else {
        let db = find_child(source, "baza.sqlite")
            .filter(|p| p.is_file())
            .ok_or_else(|| LegacyError::NoDatabase(source.to_path_buf()))?;
        (source.to_path_buf(), db)
    };

    let mut skipped_settings = Vec::new();
    let clients = own_dir(&root, &["ClientFiles"])?;
    let photos = own_dir(&root, &["settings", "Stock", "Photos"])?;
    let config_ini = match find_child(&root, "Config.ini") {
        Some(path)
            if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) =>
        {
            skipped_settings.push(path);
            None
        }
        Some(path) if path.is_file() => Some(read_file(&path)?),
        _ => None,
    };

    let mut text_files = BTreeMap::new();
    collect_texts(
        &root,
        "",
        KNOWN_TEMPLATES,
        ".htm",
        |n| n.starts_with("shablon_"),
        &mut text_files,
        &mut skipped_settings,
    )?;
    if let Some(settings) = find_dir(&root, "settings") {
        collect_texts(
            &settings,
            "settings/",
            KNOWN_SETTINGS,
            ".txt",
            |_| true,
            &mut text_files,
            &mut skipped_settings,
        )?;
        if let Some(acts) = find_dir(&settings, "Akts") {
            collect_texts(
                &acts,
                "settings/Akts/",
                KNOWN_ACTS,
                ".txt",
                |_| true,
                &mut text_files,
                &mut skipped_settings,
            )?;
        }
        if let Some(stock) = find_dir(&settings, "Stock") {
            collect_texts(
                &stock,
                "settings/Stock/",
                KNOWN_STOCK,
                ".txt",
                |_| true,
                &mut text_files,
                &mut skipped_settings,
            )?;
        }
    }

    // При поиске текстов сюда попадают и ссылки на папки. Внутренние ссылки,
    // через которые действительно переносим файлы, не считаем пропусками.
    skipped_settings.retain(|entry| {
        let path = file_name_key(&entry.to_string_lossy());
        !clients
            .iter()
            .chain(photos.iter())
            .any(|dir| Path::new(&file_name_key(&dir.to_string_lossy())).starts_with(&path))
    });
    let mut client_files = Vec::new();
    let mut skipped_files = Vec::new();
    if let Some(dir) = clients {
        collect_tree(&dir, "", &mut client_files, &mut skipped_files).map_err(io_error(
            format!("Не удалось прочитать папку {}", dir.display()),
        ))?;
    }
    client_files.sort();
    let mut stock_photos = Vec::new();
    let mut skipped_photos = Vec::new();
    if let Some(dir) = photos
        && let Err(e) = collect_tree(&dir, "", &mut stock_photos, &mut skipped_photos)
    {
        skipped_photos.push((dir, SkipReason::Unreadable(e.to_string())));
    }
    stock_photos.sort();

    let relative = |path: &Path| {
        path.strip_prefix(&root)
            .unwrap_or(path)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    };
    let mut skipped: Vec<SkippedEntry> = skipped_settings
        .iter()
        .map(|p| SkippedEntry {
            source: "file",
            path: relative(p),
            reason: SkipReason::Link,
        })
        .collect();
    for (source, entries) in [("ClientFiles", skipped_files), ("file", skipped_photos)] {
        skipped.extend(entries.into_iter().map(|(path, reason)| SkippedEntry {
            source,
            path: relative(&path),
            reason,
        }));
    }
    skipped.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(LegacyFolder {
        root,
        db_file,
        config_ini,
        text_files,
        client_files,
        stock_photos,
        skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_files_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        std::fs::write(p.join("BAZA.SQLITE"), b"x").unwrap();
        std::fs::create_dir_all(p.join("Settings/AKTS")).unwrap();
        std::fs::write(p.join("Settings/AKTS/firmname.TXT"), b"x").unwrap();
        std::fs::create_dir_all(p.join("CLIENTFILES/1/1")).unwrap();
        std::fs::write(p.join("CLIENTFILES/1/1/a.jpg"), b"x").unwrap();
        // Same `Settings` folder as above: on a case-sensitive file system (Linux)
        // `settings` would be a second folder, which a folder copied from Windows never has.
        std::fs::create_dir_all(p.join("Settings/backup")).unwrap();
        std::fs::write(p.join("Settings/backup/old.sqlite"), b"x").unwrap();
        let f = scan_folder(p).unwrap();
        assert!(f.text_files.contains_key("settings/Akts/FirmName.txt"));
        assert_eq!(f.client_files, ["1/1/a.jpg"]);
        assert!(!f.text_files.keys().any(|k| k.contains("backup")));
        assert_eq!(scan_folder(&p.join("BAZA.SQLITE")).unwrap().root, f.root);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_client_files_folder_is_refused() {
        use std::os::unix::fs::symlink;
        let outer = tempfile::tempdir().unwrap();
        let outside = outer.path().join("outside");
        std::fs::create_dir_all(outside.join("Stock/Photos")).unwrap();
        let root = outer.path().join("old");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("baza.sqlite"), b"x").unwrap();
        for (link, target) in [
            ("ClientFiles", outside.clone()),
            ("ClientFiles", outside.join("missing")),
            ("settings", outside.clone()),
            ("settings/Stock", outside.join("Stock")),
            ("settings/Stock/Photos", outside.clone()),
        ] {
            let path = root.join(link);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            symlink(target, &path).unwrap();
            let error = scan_folder(&root).unwrap_err();
            assert!(
                matches!(&error, LegacyError::LinkedFolder(p) if p.starts_with(&path)),
                "{error}"
            );
            std::fs::remove_file(path).unwrap();
        }
        let inside = root.join("inside");
        std::fs::create_dir(&inside).unwrap();
        std::fs::write(inside.join("ok.jpg"), b"x").unwrap();
        symlink(inside, root.join("ClientFiles")).unwrap();
        let f = scan_folder(&root).unwrap();
        assert_eq!(f.client_files, ["ok.jpg"]);
        assert!(f.find_file("ClientFiles/ok.jpg").is_some());
        assert!(f.skipped.is_empty(), "{:?}", f.skipped);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_subfolder_is_skipped_and_reported() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(root.join("baza.sqlite"), b"x").unwrap();
        std::fs::create_dir_all(root.join("ClientFiles/1/1")).unwrap();
        std::fs::write(root.join("ClientFiles/1/1/ok.jpg"), b"x").unwrap();
        for path in ["ClientFiles/1/2", "settings/Stock/Photos", "ClientFiles"] {
            let locked = root.join(path);
            std::fs::create_dir_all(&locked).unwrap();
            let permissions = std::fs::metadata(&locked).unwrap().permissions();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
            let readable = std::fs::read_dir(&locked).is_ok();
            let result = scan_folder(root);
            std::fs::set_permissions(&locked, permissions).unwrap();
            if readable {
                return;
            }
            if path == "ClientFiles" {
                assert!(result.is_err());
                continue;
            }
            let folder = result.unwrap();
            assert_eq!(folder.client_files, ["1/1/ok.jpg"]);
            assert_eq!(folder.skipped.len(), 1);
            assert_eq!(folder.skipped[0].path, path);
            assert!(matches!(
                folder.skipped[0].reason,
                SkipReason::Unreadable(_)
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed_but_reported() {
        use std::os::unix::fs::symlink;
        let outer = tempfile::tempdir().unwrap();
        let outside = outer.path().join("outside");
        std::fs::create_dir_all(outside.join("sub")).unwrap();
        std::fs::write(outside.join("sub/secret.jpg"), b"x").unwrap();
        std::fs::write(outside.join("brands.txt"), b"x").unwrap();
        let root = outer.path().join("old");
        std::fs::create_dir_all(root.join("ClientFiles/1")).unwrap();
        std::fs::create_dir_all(root.join("settings")).unwrap();
        std::fs::write(root.join("baza.sqlite"), b"x").unwrap();
        std::fs::write(root.join("ClientFiles/1/ok.jpg"), b"x").unwrap();
        symlink(outside.join("sub"), root.join("ClientFiles/1/linked")).unwrap();
        symlink(outside.join("brands.txt"), root.join("settings/brands.txt")).unwrap();
        let f = scan_folder(&root).unwrap();
        assert_eq!(f.client_files, ["1/ok.jpg"]);
        assert!(f.text_files.is_empty());
        assert_eq!(
            f.skipped,
            [
                SkippedEntry {
                    source: "ClientFiles",
                    path: "ClientFiles/1/linked".to_owned(),
                    reason: SkipReason::Link,
                },
                SkippedEntry {
                    source: "file",
                    path: "settings/brands.txt".to_owned(),
                    reason: SkipReason::Link,
                },
            ]
        );
    }

    #[test]
    fn debug_hides_file_contents() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("baza.sqlite"), b"x").unwrap();
        std::fs::write(dir.path().join("Config.ini"), b"Token=SECRETVALUE").unwrap();
        let f = scan_folder(dir.path()).unwrap();
        let shown = format!("{f:?}");
        assert!(!shown.contains("SECRETVALUE") && shown.contains("config_ini_len"));
    }

    #[test]
    fn find_file_is_case_insensitive_and_stays_inside_the_folder() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("old");
        std::fs::create_dir_all(root.join("Settings/Stock/Photos")).unwrap();
        std::fs::write(root.join("baza.sqlite"), b"x").unwrap();
        std::fs::write(root.join("Settings/Stock/Photos/ABC.jpg"), b"x").unwrap();
        std::fs::write(outer.path().join("secret.txt"), b"x").unwrap();
        let f = scan_folder(&root).unwrap();
        let hit = f.find_file("settings\\stock/PHOTOS\\abc.JPG").unwrap();
        assert!(
            hit.to_string_lossy()
                .to_lowercase()
                .replace('\\', "/")
                .ends_with("settings/stock/photos/abc.jpg")
        );
        assert_eq!(f.find_file("settings/stock/photos/missing.jpg"), None);
        assert_eq!(f.find_file("settings/Stock/../../../secret.txt"), None);
        assert_eq!(f.find_file("..\\secret.txt"), None);
        assert_eq!(f.find_file("settings/./Stock/Photos/ABC.jpg"), None);
        assert_eq!(f.find_file("/etc/hosts"), None);
        assert_eq!(f.find_file("\\Windows\\x.jpg"), None);
        assert_eq!(f.find_file("C:\\Photos\\ABC.jpg"), None);
        assert_eq!(
            f.find_file(&outer.path().join("secret.txt").to_string_lossy()),
            None
        );
    }
}

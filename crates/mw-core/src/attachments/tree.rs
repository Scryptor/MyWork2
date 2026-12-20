//! Копирование дерева `attachments/` в копию (резервную копию): без черновиков, служебных файлов и
//! символических ссылок, с жёсткими ссылками на файлы прошлой копии.

use std::io::{Error, ErrorKind};
use std::path::Path;

use tokio_util::sync::CancellationToken;

/// Сколько файлов и байт в скопированном дереве (жёсткие ссылки считаются как файлы).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TreeStats {
    pub files: u64,
    pub bytes: u64,
}

/// При обходе рабочей папки черновики пропускаем. Сохранённые заказы
/// с файлами в этой папке при переносе обрабатываются отдельно.
const DRAFTS_DIR: &str = "drafts";

pub(crate) const WORKFILES: &str = "workfiles";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Root {
    Live,
    Stored,
    Package,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    Directory,
    File,
    Explorer,
}

pub(crate) fn explorer_file(name: &str) -> bool {
    name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("thumbs.db")
}

/// Выбор служебных папок относится только к корню attachments. Правило подсчёта
/// файлов Проводника и проверка ссылок сохраняются на всех уровнях.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scope {
    root: Root,
    workfiles: bool,
    exact: bool,
}

impl Scope {
    pub(crate) const ALL: Self = Self::package(true);

    pub(crate) const fn live(workfiles: bool) -> Self {
        Self {
            root: Root::Live,
            workfiles,
            exact: false,
        }
    }

    /// В готовой копии в drafts могут лежать снимки принятых заказов.
    pub(crate) const fn stored(workfiles: bool) -> Self {
        Self {
            root: Root::Stored,
            ..Self::live(workfiles)
        }
    }

    pub(crate) const fn package(workfiles: bool) -> Self {
        Self {
            root: Root::Package,
            ..Self::live(workfiles)
        }
    }

    /// Совместимость с прежними суммами и строгая проверка перед заменой папки.
    pub(crate) const fn exact(self) -> Self {
        Self {
            exact: true,
            ..self
        }
    }

    fn nested(self) -> Self {
        Self {
            exact: self.exact,
            ..Self::ALL
        }
    }

    fn entry(self, entry: &std::fs::DirEntry) -> std::io::Result<Option<(String, Entry)>> {
        let Ok(name) = entry.file_name().into_string() else {
            return if self.exact {
                Err(Error::other("не удалось прочитать имя вложения"))
            } else {
                Ok(None)
            };
        };
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(e) if !self.exact && (e.kind() == ErrorKind::NotFound || explorer_file(&name)) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        if (!self.workfiles && name.eq_ignore_ascii_case(WORKFILES))
            || (kind.is_dir()
                && ((self.root == Root::Live && name == DRAFTS_DIR)
                    || (self.root != Root::Package && name.starts_with(".import-"))))
            || (!kind.is_dir() && name == ".DS_Store")
        {
            return Ok(None);
        }
        let item = if kind.is_dir() {
            Entry::Directory
        } else if kind.is_file() {
            if !self.exact && explorer_file(&name) {
                Entry::Explorer
            } else {
                Entry::File
            }
        } else if self.exact {
            return Err(Error::other(
                "вместо вложения обнаружена ссылка или специальный файл",
            ));
        } else {
            return Ok(None);
        };
        Ok(Some((name, item)))
    }
}

/// Копирует `src` в `dst`. Пропускает служебные папки, файлы Finder и всё, что не
/// файл и не папка (символические ссылки не обходятся). Файл, который есть в `link_from` по тому же
/// относительному пути и с тем же содержимым, становится жёсткой ссылкой на него; не вышло —
/// обычная копия. Нет `src` — пустой итог. Отмена между файлами — `ErrorKind::Interrupted`.
/// Вызывается из `spawn_blocking`.
pub(crate) fn copy_tree(
    scope: Scope,
    src: &Path,
    dst: &Path,
    link_from: Option<&Path>,
    cancel: &CancellationToken,
) -> std::io::Result<TreeStats> {
    check_cancel(cancel)?;
    match std::fs::symlink_metadata(src) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Ok(TreeStats::default()),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(TreeStats::default()),
        Err(e) => return Err(e),
    }
    let mut stats = TreeStats::default();
    walk(src, dst, link_from, scope, cancel, &mut stats)?;
    Ok(stats)
}

/// Файлы уже отобраны при создании проверенной копии. В том числе в drafts
/// могут остаться оригиналы фотографий принятых заказов.
pub(crate) fn copy_package(src: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(src) {
        Ok(meta) if meta.is_dir() => walk(
            src,
            dst,
            None,
            Scope::ALL,
            &CancellationToken::new(),
            &mut TreeStats::default(),
        ),
        Ok(_) => Err(Error::other(
            "вместо папки вложений обнаружен файл или ссылка",
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

pub(super) fn check_cancel(cancel: &CancellationToken) -> std::io::Result<()> {
    if cancel.is_cancelled() {
        Err(Error::new(ErrorKind::Interrupted, "копирование прервано"))
    } else {
        Ok(())
    }
}

fn walk(
    src: &Path,
    dst: &Path,
    link: Option<&Path>,
    scope: Scope,
    cancel: &CancellationToken,
    stats: &mut TreeStats,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    let entries = match std::fs::read_dir(src) {
        Ok(entries) => entries,
        // Папку убрали между обходом и чтением: в копию она не попадает.
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        check_cancel(cancel)?;
        let entry = entry?;
        let Some((name, kind)) = scope.entry(&entry)? else {
            continue;
        };
        let from = entry.path();
        let to = dst.join(&name);
        if kind == Entry::Directory {
            let sub_link = link.map(|l| l.join(&name));
            walk(
                &from,
                &to,
                sub_link.as_deref(),
                scope.nested(),
                cancel,
                stats,
            )?;
        } else if kind == Entry::Explorer {
            // Импортированные файлы с такими именами могут быть нужны базе.
            // Служебные файлы Проводника бывают заняты, на них не делаем жёстких ссылок.
            if std::fs::copy(&from, &to).is_err() {
                let _ = std::fs::remove_file(to);
            }
        } else {
            let size = match entry.metadata() {
                Ok(m) => m.len(),
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            #[cfg(test)]
            tests::grow_before_copy(&from);
            let linked = link.is_some_and(|l| try_link(&l.join(&name), &from, &to, size));
            if !linked {
                match std::fs::copy(&from, &to) {
                    Ok(_) => {}
                    // Файл удалили после чтения папки: допустимо, в копию он не попадает.
                    Err(e) if e.kind() == ErrorKind::NotFound => continue,
                    Err(e) => return Err(e),
                }
            }
            stats.files += 1;
            stats.bytes += std::fs::metadata(&to)?.len();
        }
    }
    Ok(())
}

/// После замены данных прежний путь может указывать на другой файл той же длины.
fn try_link(previous: &Path, from: &Path, to: &Path, size: u64) -> bool {
    match std::fs::symlink_metadata(previous) {
        Ok(m) if m.is_file() && m.len() == size => {
            matches!((file_digest(previous), file_digest(from)), (Ok(a), Ok(b)) if a == b)
                && std::fs::hard_link(previous, to).is_ok()
        }
        _ => false,
    }
}

/// Считывает даже крупный файл по частям.
pub(crate) fn file_digest(path: &Path) -> std::io::Result<String> {
    file_digest_until(path, &CancellationToken::new())
}

pub(crate) fn file_digest_until(
    path: &Path,
    cancel: &CancellationToken,
) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    check_cancel(cancel)?;
    let mut file = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        check_cancel(cancel)?;
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    Ok(hex::encode(digest.finalize()))
}

/// Хешируем относительные пути и содержимое в устойчивом порядке.
pub(crate) fn tree_digest(
    root: &Path,
    workfiles: bool,
    cancel: &CancellationToken,
) -> std::io::Result<String> {
    digest(root, Scope::live(workfiles), cancel)
}

/// Строгая сверка перед заменой папки. Пропущенная ссылка не должна разрешать удаление.
pub(crate) fn package_digest(root: &Path) -> std::io::Result<String> {
    digest(root, Scope::ALL.exact(), &CancellationToken::new())
}

/// При замене отдельной папки (например, orders) вложенные drafts и .import-*
/// принадлежат пользователю, к служебным каталогам корня они не относятся.
pub(crate) fn digest(
    root: &Path,
    scope: Scope,
    cancel: &CancellationToken,
) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};

    fn walk(
        dir: &Path,
        scope: Scope,
        digest: &mut Sha256,
        cancel: &CancellationToken,
    ) -> std::io::Result<()> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            check_cancel(cancel)?;
            entries.push(entry?);
        }
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            check_cancel(cancel)?;
            let Some((text, kind)) = scope.entry(&entry)? else {
                continue;
            };
            if kind == Entry::Directory {
                digest.update(b"dir\0");
                digest.update(text.as_bytes());
                digest.update([0]);
                walk(&entry.path(), scope.nested(), digest, cancel)?;
                digest.update(b"end\0");
            } else if kind == Entry::File {
                digest.update(b"file\0");
                digest.update(text.as_bytes());
                digest.update([0]);
                digest.update(file_digest_until(&entry.path(), cancel)?.as_bytes());
            }
        }
        Ok(())
    }

    check_cancel(cancel)?;
    let mut digest = Sha256::new();
    match std::fs::symlink_metadata(root) {
        Ok(meta) if meta.is_dir() => walk(root, scope, &mut digest, cancel)?,
        Ok(_) => {
            return Err(Error::other(
                "вместо папки вложений обнаружен файл или ссылка",
            ));
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(hex::encode(digest.finalize()))
}

/// Файлов и байт в дереве (ссылки не обходятся).
pub(crate) fn count(dir: &Path, scope: Scope) -> (u64, u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let (mut files, mut bytes) = (0, 0);
    for entry in entries.flatten() {
        let Ok(Some((_, kind))) = scope.entry(&entry) else {
            continue;
        };
        if kind == Entry::Directory {
            let (f, b) = count(&entry.path(), scope.nested());
            files += f;
            bytes += b;
        } else if kind == Entry::File {
            files += 1;
            bytes += entry.metadata().map_or(0, |m| m.len());
        }
    }
    (files, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static GROW: std::cell::RefCell<Option<std::path::PathBuf>> = const {std::cell::RefCell::new(None)};
    }

    pub(super) fn grow_before_copy(path: &Path) {
        GROW.with_borrow_mut(|file| {
            if file.as_deref() == Some(path) {
                file.take();
                std::fs::write(path, b"longer").unwrap();
            }
        });
    }

    #[test]
    fn a_cancelled_digest_stops() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("photo.jpg");
        std::fs::write(&file, b"photo").unwrap();
        let cancel = CancellationToken::new();
        let original = file_digest(&file).unwrap();
        assert_eq!(file_digest_until(&file, &cancel).unwrap(), original);
        cancel.cancel();
        for digest in [
            tree_digest(tmp.path(), false, &cancel),
            file_digest_until(&file, &cancel),
        ] {
            assert_eq!(digest.unwrap_err().kind(), ErrorKind::Interrupted);
        }
    }

    #[test]
    fn stats_match_the_copied_bytes_when_a_file_grows() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        put(&src, "orders/1/a.jpg", b"old");
        GROW.set(Some(src.join("orders/1/a.jpg")));
        let stats = copy_tree(
            Scope::live(false),
            &src,
            &dst,
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(dst.join("orders/1/a.jpg")).unwrap(),
            b"longer"
        );
        assert_eq!((stats.files, stats.bytes), count(&dst, Scope::ALL));
    }

    #[cfg(unix)]
    #[test]
    fn live_digest_skips_links_like_copy_tree() {
        #[cfg(not(target_os = "macos"))]
        use std::os::unix::ffi::OsStrExt;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        put(&src, "orders/1/a.jpg", b"photo");
        std::os::unix::fs::symlink(src.join("orders/1/a.jpg"), src.join("orders/1/link")).unwrap();
        #[cfg(not(target_os = "macos"))]
        std::fs::write(src.join(std::ffi::OsStr::from_bytes(&[255])), b"skipped").unwrap();
        let stats = copy_tree(
            Scope::live(false),
            &src,
            &dst,
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(
            tree_digest(&src, false, &CancellationToken::new()).unwrap(),
            tree_digest(&dst, false, &CancellationToken::new()).unwrap()
        );
        assert_eq!(count(&src, Scope::live(false)), (stats.files, stats.bytes));
        assert!(!crate::attachments::matches_backup(&src, &dst));
    }

    #[test]
    fn explorer_files_are_copied_but_not_counted() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        put(&src, "orders/1/a.jpg", b"photo");
        let before = tree_digest(&src, false, &CancellationToken::new()).unwrap();
        put(&src, "orders/1/THUMBS.DB", b"thumb");
        put(&src, "desktop.ini", b"desktop");
        let stats = copy_tree(
            Scope::live(false),
            &src,
            &dst,
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(dst.join("orders/1/THUMBS.DB")).unwrap(),
            b"thumb"
        );
        assert_eq!(std::fs::read(dst.join("desktop.ini")).unwrap(), b"desktop");
        assert_eq!((stats.files, stats.bytes), (1, 5));
        assert_eq!(count(&src, Scope::live(false)), (1, 5));
        assert_eq!(
            tree_digest(&dst, false, &CancellationToken::new()).unwrap(),
            before
        );
        std::fs::write(dst.join("desktop.ini"), b"other").unwrap();
        assert!(!crate::attachments::matches_backup(&src, &dst));
    }

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn files_of(root: &Path) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    walk(&path, root, out);
                } else {
                    out.push(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn copy_tree_skips_drafts_service_entries_and_links() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        put(&src, "orders/1/a.jpg", b"photo");
        put(&src, "orders/1/a.jpg.thumb.jpg", b"thumb!");
        put(&src, "drafts/k/x.jpg", b"draft");
        put(&src, ".import-1/y.jpg", b"import");
        put(&src, "orders/.DS_Store", b"junk");
        #[cfg(unix)]
        std::os::unix::fs::symlink(src.join("orders/1/a.jpg"), src.join("orders/1/l")).unwrap();

        let stats = copy_tree(
            Scope::live(false),
            &src,
            &dst,
            None,
            &CancellationToken::new(),
        )
        .unwrap();

        assert_eq!(
            files_of(&dst),
            ["orders/1/a.jpg", "orders/1/a.jpg.thumb.jpg"]
        );
        assert_eq!(std::fs::read(dst.join("orders/1/a.jpg")).unwrap(), b"photo");
        assert_eq!(
            std::fs::read(dst.join("orders/1/a.jpg.thumb.jpg")).unwrap(),
            b"thumb!"
        );
        assert_eq!(
            stats,
            TreeStats {
                files: 2,
                bytes: 5 + 6
            }
        );
    }

    #[test]
    fn hidden_user_files_are_counted_copied_and_hashed_like_other_attachments() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        put(&src, "orders/1/.photo.jpg", b"first");
        put(&src, "orders/1/.import-a/.name", b"second");
        put(&src, ".import-a/ignore.jpg", b"staged");
        put(&src, "orders/1/.DS_Store", b"junk");
        let stats = copy_tree(
            Scope::live(false),
            &src,
            &dst,
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(
            files_of(&dst),
            ["orders/1/.import-a/.name", "orders/1/.photo.jpg"]
        );
        assert_eq!(
            stats,
            TreeStats {
                files: 2,
                bytes: 11
            }
        );
        let digest = tree_digest(&src, false, &CancellationToken::new()).unwrap();
        assert_eq!(
            tree_digest(&dst, false, &CancellationToken::new()).unwrap(),
            digest
        );
        put(&dst, "orders/.DS_Store", b"other");
        assert_eq!(
            tree_digest(&dst, false, &CancellationToken::new()).unwrap(),
            digest
        );
        put(&dst, "orders/1/.photo.jpg", b"wrong");
        assert_ne!(
            tree_digest(&dst, false, &CancellationToken::new()).unwrap(),
            digest
        );
    }

    #[test]
    fn verified_package_keeps_an_order_file_left_in_drafts() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("package");
        let dst = tmp.path().join("restore");
        let rel = "drafts/k/accepted.jpg";
        put(&src, rel, b"photo");
        assert_eq!(count(&src, Scope::live(false)), (0, 0));
        assert_eq!(count(&src, Scope::ALL), (1, 5));
        copy_package(&src, &dst).unwrap();
        assert_eq!(std::fs::read(dst.join(rel)).unwrap(), b"photo");
        let hash = package_digest(&src).unwrap();
        assert_eq!(package_digest(&dst).unwrap(), hash);
        put(&dst, rel, b"other");
        assert_ne!(package_digest(&dst).unwrap(), hash);
        let missing = tmp.path().join("missing");
        copy_package(&missing, &tmp.path().join("empty")).unwrap();
    }

    #[test]
    fn only_the_top_drafts_folder_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        put(&src, "orders/1/drafts/a.jpg", b"kept");
        put(&src, "drafts/k/x.jpg", b"skipped");
        let stats = copy_tree(
            Scope::live(false),
            &src,
            &dst,
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(files_of(&dst), ["orders/1/drafts/a.jpg"]);
        assert_eq!(stats.files, 1);
    }

    #[test]
    fn a_missing_source_gives_an_empty_result() {
        let tmp = tempfile::tempdir().unwrap();
        let stats = copy_tree(
            Scope::live(false),
            &tmp.path().join("none"),
            &tmp.path().join("dst"),
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(stats, TreeStats::default());
    }

    #[cfg(unix)]
    #[test]
    fn copy_tree_links_unchanged_files() {
        use std::os::unix::fs::MetadataExt;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let prev = tmp.path().join("prev");
        let dst = tmp.path().join("dst");
        put(&src, "orders/1/a.jpg", b"photo");
        put(&src, "orders/1/b.jpg", b"new-bytes");
        put(&prev, "orders/1/a.jpg", b"photo");
        put(&prev, "orders/1/b.jpg", b"old");
        put(&src, "orders/1/c.jpg", b"new");
        put(&prev, "orders/1/c.jpg", b"old");

        let stats = copy_tree(
            Scope::live(false),
            &src,
            &dst,
            Some(&prev),
            &CancellationToken::new(),
        )
        .unwrap();

        let a = std::fs::metadata(dst.join("orders/1/a.jpg")).unwrap();
        assert_eq!(a.nlink(), 2, "тот же путь и размер — жёсткая ссылка");
        assert_eq!(std::fs::read(dst.join("orders/1/a.jpg")).unwrap(), b"photo");
        let b = std::fs::metadata(dst.join("orders/1/b.jpg")).unwrap();
        assert_eq!(b.nlink(), 1, "другой размер — обычная копия");
        assert_eq!(
            std::fs::read(dst.join("orders/1/b.jpg")).unwrap(),
            b"new-bytes"
        );
        assert_eq!(std::fs::read(dst.join("orders/1/c.jpg")).unwrap(), b"new");
        assert_eq!(stats.files, 3);
        assert_eq!(stats.bytes, 5 + 9 + 3);
    }

    #[test]
    fn copy_tree_stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        put(&src, "orders/1/a.jpg", b"photo");
        let token = CancellationToken::new();
        token.cancel();
        let err = copy_tree(
            Scope::live(false),
            &src,
            &tmp.path().join("dst"),
            None,
            &token,
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Interrupted);
    }
}

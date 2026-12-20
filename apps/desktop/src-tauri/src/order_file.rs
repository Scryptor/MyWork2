//! Просмотр PDF и BRD в программе по умолчанию. Окно передаёт только номер заказа
//! и одноразовый билет. Сервер повторно проверяет сеанс и права сотрудника.

use crate::{Desktop, locked};
use reqwest::{Client, StatusCode, Url, header, redirect};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;

pub(crate) const FILE_SILENCE: Duration = Duration::from_secs(90);
const LIMIT: u64 = 100 * 1024 * 1024;
const MAX_COPIES: usize = 8;
const INTERRUPTED: &str =
    "Связь прервалась, файл не загружен. Повторите попытку или скачайте файл стрелкой справа.";
const FAILED: &str = "Не удалось получить файл. Обновите список файлов и попробуйте ещё раз.";
const INVALID: &str = "В программе по умолчанию можно открыть только файлы PDF и BRD.";
const TOO_BIG: &str = "Для просмотра доступны файлы до 100 МБ. Скачайте файл стрелкой справа.";
const SAVE_FAILED: &str =
    "Не удалось сохранить временную копию файла. Проверьте свободное место на диске.";
const NO_VIEWER: &str = "Не удалось открыть файл. Выберите в настройках системы программу по умолчанию для этого типа файлов.";

struct PendingCopy {
    ticket: String,
    copy: TempDir,
    path: PathBuf,
}

#[derive(Default)]
pub(super) struct FilePreviews {
    pending: Option<PendingCopy>,
    opened: VecDeque<TempDir>,
}

impl FilePreviews {
    fn prepare(&mut self, ticket: String, copy: TempDir, path: PathBuf) {
        self.pending = Some(PendingCopy { ticket, copy, path });
    }

    fn finish(&mut self, ticket: &str, open: bool) -> Result<Option<(TempDir, PathBuf)>, String> {
        let pending = self
            .pending
            .take_if(|item| item.ticket == ticket)
            .ok_or("Просмотр файла уже завершён. Откройте его ещё раз.")?;
        Ok(open.then_some((pending.copy, pending.path)))
    }

    // Просмотрщик может прочитать файл после возврата системного вызова.
    // Удаляем старые копии при вытеснении, остальные при закрытии MyWork.
    fn keep(&mut self, copy: TempDir) {
        self.opened.push_back(copy);
        if self.opened.len() > MAX_COPIES {
            self.opened.pop_front();
        }
    }
}

/// Скачиваем без запуска. После загрузки окно проверит, не сменился ли сеанс.
#[tauri::command]
pub(super) async fn prepare_order_file(
    desktop: tauri::State<'_, Desktop>,
    id: i64,
    ticket: String,
) -> Result<(), String> {
    static DOWNLOADING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _downloading = DOWNLOADING
        .try_lock()
        .map_err(|_| "Дождитесь открытия предыдущего файла.")?;
    let url = locked(&desktop.running).as_ref().ok_or(FAILED)?.url.clone();
    let (copy, path) = download(&url, id, &ticket, LIMIT, FILE_SILENCE).await?;
    locked(&desktop.file_previews)
        .as_mut()
        .ok_or(FAILED)?
        .prepare(ticket, copy, path);
    Ok(())
}

/// Одно подтверждение или отмена относятся только к копии с тем же билетом.
#[tauri::command]
pub(super) async fn finish_order_file(
    desktop: tauri::State<'_, Desktop>,
    ticket: String,
    open: bool,
) -> Result<(), String> {
    let pending = locked(&desktop.file_previews)
        .as_mut()
        .ok_or(FAILED)?
        .finish(&ticket, open)?;
    let Some((copy, path)) = pending else {
        return Ok(());
    };
    let copy = tokio::task::spawn_blocking(move || open::that_detached(path).map(|_| copy))
        .await
        .map_err(|_| NO_VIEWER)?
        .map_err(|_| NO_VIEWER)?;

    if let Some(previews) = locked(&desktop.file_previews).as_mut() {
        previews.keep(copy);
    }
    Ok(())
}

// Маршрут скачивания отдаёт единственное имя в формате RFC 5987.
// Точка и буквы расширения остаются без кодирования. Имя не становится путём.
fn preview_name(headers: &header::HeaderMap) -> Option<&'static str> {
    let single = |key| {
        let mut values = headers.get_all(key).iter();
        let value = values.next()?.to_str().ok()?;
        values.next().is_none().then_some(value)
    };
    if single(header::CONTENT_TYPE)? != "application/octet-stream" {
        return None;
    }
    let name =
        single(header::CONTENT_DISPOSITION)?.strip_prefix("attachment; filename*=UTF-8''")?;
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty()
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b))
    {
        return None;
    }
    if ext.eq_ignore_ascii_case("brd") {
        Some("board.brd")
    } else if ext.eq_ignore_ascii_case("pdf") {
        Some("order-document.pdf")
    } else {
        None
    }
}

async fn download(
    base: &str,
    id: i64,
    ticket: &str,
    limit: u64,
    silence: Duration,
) -> Result<(TempDir, PathBuf), String> {
    let mut url = Url::parse(base).map_err(|_| FAILED)?;
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || ticket.is_empty()
        || ticket.len() > 128
    {
        return Err(FAILED.into());
    }
    url.set_path(&format!("/api/v1/orders/{id}/download"));
    url.query_pairs_mut().clear().append_pair("ticket", ticket);

    // Адрес встроенного сервера в том числе в режиме рабочего места. Сам он
    // при необходимости передаёт запрос на хост по защищённому соединению.
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let mut response = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(silence)
        .build()
        .map_err(|_| FAILED)?
        .get(url)
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                INTERRUPTED
            } else {
                FAILED
            }
        })?;
    if response.status() != StatusCode::OK {
        return Err(FAILED.into());
    }
    let name = preview_name(response.headers()).ok_or(INVALID)?;
    if response.content_length().is_some_and(|size| size > limit) {
        return Err(TOO_BIG.into());
    }

    let mut builder = tempfile::Builder::new();
    builder.prefix("MyWork-").rand_bytes(12);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let copy = builder.tempdir().map_err(|_| SAVE_FAILED)?;
    let path = copy.path().join(name);
    let mut file = tokio::fs::File::create_new(&path)
        .await
        .map_err(|_| SAVE_FAILED)?;
    let mut size = 0;
    while let Some(chunk) = response.chunk().await.map_err(|_| INTERRUPTED)? {
        size += chunk.len() as u64;
        if size > limit {
            return Err(TOO_BIG.into());
        }
        file.write_all(&chunk).await.map_err(|_| SAVE_FAILED)?;
    }
    if size == 0 {
        return Err("Не удалось открыть пустой файл.".into());
    }
    file.flush().await.map_err(|_| SAVE_FAILED)?;
    Ok((copy, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        http::{Response, Uri, header},
    };

    fn stage(previews: &mut FilePreviews, ticket: &str) -> PathBuf {
        let copy = tempfile::tempdir().unwrap();
        let path = copy.path().join("board.brd");
        std::fs::write(&path, b"board").unwrap();
        previews.prepare(ticket.to_owned(), copy, path.clone());
        path
    }

    #[test]
    fn pending_copy_requires_its_own_ticket_and_a_single_confirmation() {
        let mut previews = FilePreviews::default();
        let path = stage(&mut previews, "current");
        assert!(previews.finish("other", true).is_err());
        assert!(previews.finish("other", false).is_err());
        let (copy, confirmed) = previews.finish("current", true).unwrap().unwrap();
        assert_eq!(confirmed, path);
        assert!(path.exists());
        assert!(previews.finish("current", true).is_err());
        previews.keep(copy);
        assert!(path.exists());
        drop(previews);
        assert!(!path.exists());
    }

    #[test]
    fn pending_copy_is_deleted_without_launch_on_session_change_or_replacement() {
        let mut previews = FilePreviews::default();
        let first = stage(&mut previews, "old");
        let second = stage(&mut previews, "current");
        assert!(!first.exists());
        assert!(previews.finish("old", true).is_err());
        assert!(previews.finish("current", false).unwrap().is_none());
        assert!(!second.exists());
        assert!(previews.finish("current", true).is_err());
        let last = stage(&mut previews, "closing");
        drop(previews);
        assert!(!last.exists());
    }

    // Тот же адрес и заголовки, что у встроенного сервера и рабочего места.
    async fn server() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let router = Router::new().fallback(|uri: Uri| async move {
            let mut response =
                Response::builder().header(header::CONTENT_TYPE, "application/octet-stream");
            let mut name = "attachment; filename*=UTF-8''%D0%90%20%26%20B.BRD";
            let mut body = Body::from("board");
            match uri.to_string().as_str() {
                "/api/v1/orders/42/download?ticket=valid" => {}
                "/api/v1/orders/42/download?ticket=pdf" => {
                    name = "attachment; filename*=UTF-8''%D0%90%20%26%20B.PdF";
                    body = Body::from("%PDF-1.7");
                }
                "/api/v1/orders/42/download?ticket=image" => {
                    name = "attachment; filename*=UTF-8''a.png"
                }
                "/api/v1/orders/42/download?ticket=shortcut" => {
                    name = "attachment; filename*=UTF-8''a.pdf.lnk"
                }
                "/api/v1/orders/42/download?ticket=redirect" => {
                    response = response
                        .status(302)
                        .header(header::LOCATION, "/api/v1/orders/42/download?ticket=valid");
                }
                "/api/v1/orders/42/download?ticket=expired" => response = response.status(401),
                "/api/v1/orders/42/download?ticket=exe" => {
                    name = "attachment; filename*=UTF-8''a.brd.exe"
                }
                "/api/v1/orders/42/download?ticket=inline" => {
                    name = "inline; filename*=UTF-8''a.brd"
                }
                "/api/v1/orders/42/download?ticket=ambiguous" => {
                    name = "attachment; filename*=UTF-8''a.exe; filename*=UTF-8''b.brd"
                }
                "/api/v1/orders/42/download?ticket=duplicate" => {
                    response = response.header(header::CONTENT_TYPE, "text/html");
                }
                "/api/v1/orders/42/download?ticket=empty" => body = Body::empty(),
                "/api/v1/orders/42/download?ticket=steady" => {
                    use futures_util::{StreamExt, stream};
                    body = Body::from_stream(stream::iter(0..6).then(|_| async {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        Ok::<_, std::io::Error>("x")
                    }));
                }
                "/api/v1/orders/42/download?ticket=paused" => {
                    use futures_util::{StreamExt, stream};
                    body = Body::from_stream(
                        stream::iter([Ok::<_, std::io::Error>("x")]).chain(stream::pending()),
                    );
                }
                "/api/v1/orders/42/download?ticket=headers" => std::future::pending().await,
                "/api/v1/orders/42/download?ticket=stream" => {
                    body = Body::from_stream(futures_util::stream::iter([
                        Ok::<_, std::io::Error>("abc"),
                        Ok("def"),
                    ]));
                }
                _ => response = response.status(404),
            }
            response
                .header(header::CONTENT_DISPOSITION, name)
                .body(body)
                .unwrap()
        });
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }

    #[tokio::test]
    async fn a_slow_but_live_download_finishes_and_a_silent_one_fails() {
        let url = server().await;
        let silence = Duration::from_millis(300);
        let (_copy, path) = download(&url, 42, "steady", 6, silence).await.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"xxxxxx");
        for ticket in ["paused", "headers"] {
            let error = tokio::time::timeout(
                Duration::from_secs(3),
                download(&url, 42, ticket, 6, silence),
            )
            .await
            .unwrap()
            .unwrap_err();
            assert!(
                error.contains("Связь прервалась, файл не загружен"),
                "{error}"
            );
        }
    }

    #[tokio::test]
    async fn only_a_private_copy_with_a_local_name_reaches_the_viewer() {
        let url = server().await;
        let (copy, path) = download(&url, 42, "valid", 5, FILE_SILENCE).await.unwrap();
        assert_eq!(path, copy.path().join("board.brd"));
        assert_eq!(std::fs::read(&path).unwrap(), b"board");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = copy.path().metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
        drop(copy);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn pdf_uses_the_system_pdf_association_and_never_the_remote_name() {
        let url = server().await;
        let (copy, path) = download(&url, 42, "pdf", 8, FILE_SILENCE).await.unwrap();
        assert_eq!(path, copy.path().join("order-document.pdf"));
        assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.7");
        drop(copy);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn rejects_redirects_unexpected_responses_and_other_file_types() {
        let url = server().await;
        for ticket in [
            "redirect",
            "expired",
            "exe",
            "image",
            "shortcut",
            "inline",
            "ambiguous",
            "duplicate",
            "empty",
        ] {
            assert!(
                download(&url, 42, ticket, 10, FILE_SILENCE).await.is_err(),
                "{ticket}"
            );
        }
        assert!(download(&url, 43, "valid", 10, FILE_SILENCE).await.is_err());
    }

    #[tokio::test]
    async fn enforces_the_limit_even_if_the_relay_omits_content_length() {
        let url = server().await;
        assert!(download(&url, 42, "valid", 4, FILE_SILENCE).await.is_err());
        assert!(download(&url, 42, "stream", 5, FILE_SILENCE).await.is_err());
        let (_copy, path) = download(&url, 42, "stream", 6, FILE_SILENCE).await.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"abcdef");
    }
}

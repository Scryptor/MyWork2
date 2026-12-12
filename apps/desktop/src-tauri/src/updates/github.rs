//! Публичные выпуски. Ни токен, ни адрес мастерской в этот клиент не передаются.
use reqwest::{Client, Url, redirect};
use semver::Version;
use serde_json::Value;
use std::time::Duration;

use super::Release;

const RELEASES: &str = "https://github.com/Scryptor/MyWork2/releases";
const LIST: &str = "https://api.github.com/repos/Scryptor/MyWork2/releases?per_page=30";
const BAD: &str = "Не удалось проверить сведения о выпуске. Попробуйте позже.";
const OFFLINE: &str = "Не удалось связаться с GitHub. Проверьте подключение и повторите попытку.";
const TOO_BIG: &str = "Размер файла обновления не соответствует описанию выпуска.";
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const MAX_NOTES: usize = 256 * 1024;

pub(super) fn page(version: &str) -> String {
    format!("{RELEASES}/tag/v{version}")
}

fn assets(version: &str) -> String {
    format!("{RELEASES}/download/v{version}/")
}

pub(super) fn valid_asset(url: &str, version: &str) -> bool {
    url.strip_prefix(&assets(version)).is_some_and(|name| {
        !matches!(name, "" | "." | "..")
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    })
}

pub(super) fn accept_redirect(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

pub(super) fn client() -> Result<Client, String> {
    // reqwest без автоматического выбора TLS-провайдера. Сетевой режим MyWork отдельно
    // настраивает доверие к мастерской, здесь нужны только системные корни.
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    Client::builder()
        .https_only(true)
        .user_agent("MyWork-Updater")
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() <= 5 && accept_redirect(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(40))
        .build()
        .map_err(|_| OFFLINE.into())
}

async fn get(
    client: &Client,
    url: &str,
    limit: u64,
    timeout: Duration,
    mut progress: impl FnMut(u64),
) -> Result<Vec<u8>, String> {
    let mut response = client
        .get(url)
        .timeout(timeout)
        .send()
        .await
        .map_err(|_| OFFLINE)?;
    if matches!(response.status().as_u16(), 403 | 429) {
        return Err("GitHub ограничил число запросов. Повторите проверку позже.".into());
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err(BAD.into());
    }
    if response.content_length().is_some_and(|len| len > limit) {
        return Err(TOO_BIG.into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| OFFLINE)? {
        if data.len() as u64 + chunk.len() as u64 > limit {
            return Err(TOO_BIG.into());
        }
        data.try_reserve(chunk.len())
            .map_err(|_| "Недостаточно памяти для загрузки обновления.")?;
        data.extend_from_slice(&chunk);
        progress(data.len() as u64);
    }
    Ok(data)
}

async fn json(client: &Client, url: &str, limit: u64) -> Result<Value, String> {
    let bytes = get(client, url, limit, Duration::from_secs(30), |_| {}).await?;
    serde_json::from_slice(&bytes).map_err(|_| BAD.into())
}

/// У выпуска одновременно должны совпадать признак GitHub, тег и канал.
/// Версия старой установки 0.0.8+6 читается как SemVer. Метаданные сборки
/// не используются для упорядочивания или публикации новых выпусков.
pub(super) fn select(
    list: &Value,
    current: &str,
    preview: bool,
) -> Result<Option<Release>, String> {
    let current = Version::parse(current).map_err(|_| BAD)?;
    let choice = list
        .as_array()
        .ok_or(BAD)?
        .iter()
        .filter_map(|r| {
            let version = Version::parse(r["tag_name"].as_str()?.strip_prefix('v')?).ok()?;
            let pre = r["prerelease"].as_bool()?;
            if r["draft"] != false
                || pre == version.pre.is_empty()
                || (pre && !preview)
                || !version.build.is_empty()
                || !version.cmp_precedence(&current).is_gt()
                || !r["assets"]
                    .as_array()?
                    .iter()
                    .any(|a| a["name"] == "latest.json")
            {
                return None;
            }
            Some((version, r))
        })
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((version, r)) = choice else {
        return Ok(None);
    };
    let version = version.to_string();
    let notes = r["body"].as_str().unwrap_or_default();
    if notes.len() > MAX_NOTES {
        return Err(BAD.into());
    }
    Ok(Some(Release {
        url: page(&version),
        version,
        notes: notes.into(),
        size: None,
    }))
}

pub(super) struct Package {
    pub release: Release,
    pub manifest: Value,
    url: String,
    size: u64,
}

pub(super) fn package(pick: &Release, manifest: Value, target: &str) -> Result<Package, String> {
    if manifest["version"] != pick.version {
        return Err(BAD.into());
    }
    let asset = &manifest["platforms"][target];
    let url = asset["url"]
        .as_str()
        .filter(|url| valid_asset(url, &pick.version))
        .ok_or(BAD)?
        .to_owned();
    let size = asset["size"]
        .as_u64()
        .filter(|v| (1..=MAX_PACKAGE).contains(v))
        .ok_or(TOO_BIG)?;
    if !asset["signature"]
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.len() <= 4096)
    {
        return Err(BAD.into());
    }
    let mut release = pick.clone();
    if release.notes.trim().is_empty() {
        let notes = manifest["notes"].as_str().unwrap_or_default();
        if notes.len() > MAX_NOTES {
            return Err(BAD.into());
        }
        release.notes = notes.to_owned();
    }
    release.size = Some(size);
    Ok(Package {
        release,
        manifest,
        url,
        size,
    })
}

/// Если вся страница занята предрелизами, стабильный выпуск ищем дальше.
pub(super) fn need_stable(list: &Value, preview: bool) -> bool {
    !preview
        && list
            .as_array()
            .is_some_and(|items| items.len() == 30 && items.iter().all(|r| r["prerelease"] == true))
}

pub(super) async fn check(
    current: &str,
    preview: bool,
    target: &str,
) -> Result<Option<Package>, String> {
    let client = client()?;
    let mut list = json(&client, LIST, 8 * 1024 * 1024).await?;
    let mut page = 1;
    while need_stable(&list, preview) {
        if page >= 5 {
            return Err(BAD.into());
        }
        page += 1;
        list = json(&client, &format!("{LIST}&page={page}"), 8 * 1024 * 1024).await?;
    }
    let Some(pick) = select(&list, current, preview)? else {
        return Ok(None);
    };
    let url = format!("{}latest.json", assets(&pick.version));
    let manifest = json(&client, &url, 1024 * 1024).await?;
    package(&pick, manifest, target).map(Some)
}

impl Package {
    pub async fn download(&self, progress: impl FnMut(u64)) -> Result<Vec<u8>, String> {
        let bytes = get(
            &client()?,
            &self.url,
            self.size,
            Duration::from_secs(900),
            progress,
        )
        .await?;
        if bytes.len() as u64 != self.size {
            return Err(TOO_BIG.into());
        }
        Ok(bytes)
    }
}

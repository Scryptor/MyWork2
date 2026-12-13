//! У дополнительного порта ровно один сетевой адрес и один источник (страница, API и WebSocket).
use super::{discovery, phone_tls};
use axum::Router;
use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::IntoResponse;
use if_addrs::Ifv4Addr;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use tokio::net::TcpListener;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LanHttp {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub photos_only: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CustomCertificate {
    pub hostname: String,
    pub chain: PathBuf,
    pub key: PathBuf,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PhoneHttps {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub custom: Option<CustomCertificate>,
}

#[derive(Clone, Serialize)]
pub(crate) struct PhoneStatus {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub hostname: String,
    pub fingerprint: Option<String>,
}

impl PhoneHttps {
    pub(super) fn hostname(&self) -> Result<String, String> {
        let name = self
            .custom
            .as_ref()
            .map_or("", |custom| custom.hostname.trim());
        if name.is_empty() || name == self.ip.to_string() {
            return Ok(self.ip.to_string());
        }
        let name = name.to_ascii_lowercase();
        if name == "localhost"
            || name.ends_with(".localhost")
            || name.split('.').any(|part| {
                part.is_empty()
                    || part.len() > 63
                    || part.starts_with('-')
                    || part.ends_with('-')
                    || !part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            || name.len() > 253
            || !matches!(url::Host::parse(&name), Ok(url::Host::Domain(_)))
        {
            return Err("Введите DNS-имя из сертификата без протокола и порта или оставьте поле пустым для IP".into());
        }
        Ok(name)
    }

    pub(super) fn identity(
        &self,
        data: &Path,
        core: &mw_core::Core,
    ) -> Result<phone_tls::Identity, String> {
        if let Some(custom) = &self.custom {
            let acceptor =
                super::custom_tls::acceptor(&custom.chain, &custom.key, &self.hostname()?)?;
            Ok(phone_tls::Identity {
                acceptor,
                certificate: Vec::new(),
            })
        } else {
            phone_tls::identity(data, self.ip, core.now_utc())
        }
    }
}

pub(super) fn fingerprint(der: &[u8]) -> String {
    hex::encode_upper(Sha256::digest(der))
}

pub(super) fn export(parent: &Path, der: &[u8]) -> Result<String, String> {
    let name = format!("MyWork-{}.cer", &fingerprint(der)[..12]);
    let failure = "Не удалось сохранить сертификат в выбранной папке";
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| failure)?;
    temp.write_all(der)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|_| failure)?;
    temp.persist_noclobber(parent.join(&name)).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            "В этой папке уже есть такой файл. Выберите другую папку"
        } else {
            failure
        }
    })?;
    Ok(name)
}

#[derive(Clone, Copy)]
pub(super) struct Address {
    pub ip: Ipv4Addr,
    pub port: u16,
}

impl Address {
    pub fn netmask(self, host_port: u16, interfaces: &[Ifv4Addr]) -> Result<Ipv4Addr, String> {
        if self.port == 0 || self.port == host_port {
            return Err("Выберите отдельный порт для телефона от 1 до 65535".into());
        }
        interfaces
            .iter()
            .find(|nic| nic.ip == self.ip && self.ip.is_private() && !nic.netmask.is_unspecified())
            .map(|nic| nic.netmask)
            .ok_or_else(|| {
                "Выберите доступный частный IPv4-адрес этого компьютера в сети мастерской".into()
            })
    }

    pub async fn bind(self, host_port: u16) -> Result<(TcpListener, Ipv4Addr), String> {
        let mask = self.netmask(host_port, &discovery::addresses())?;
        let listener = TcpListener::bind((self.ip, self.port)).await.map_err(|_| {
            let hint = if self.port < 1024 {
                "Попробуйте 8080 или другой свободный порт"
            } else {
                "Выберите другой порт"
            };
            format!("Порт {} занят или недоступен. {hint}", self.port)
        })?;
        Ok((listener, mask))
    }

    pub fn allows_peer(self, mask: Ipv4Addr, peer: Ipv4Addr) -> bool {
        (peer == self.ip || peer.is_private()) && (peer & mask) == (self.ip & mask)
    }
}

pub(super) fn authority(host: &str, port: u16, secure: bool) -> String {
    if port == if secure { 443 } else { 80 } {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    }
}

fn photo_route(method: &Method, path: &str) -> bool {
    match *method {
        Method::GET | Method::HEAD => {
            path.starts_with("/_app/")
                || matches!(
                    path,
                    "/capture"
                        | "/capture/"
                        | "/manifest.webmanifest"
                        | "/mywork-192.png"
                        | "/mywork-512.png"
                )
        }
        Method::POST => matches!(path, "/api/v1/mobile/camera" | "/api/v1/mobile/photos"),
        _ => false,
    }
}

// Не доверяем именам других сайтов, заголовкам прокси и чужим источникам, в том числе при
// переключении на WebSocket. Для загрузок и JSON сохраняется общая проверка Content-Type.
fn accepts(req: &Request, host: &str, origin: &str) -> bool {
    let headers = req.headers();
    let mut hosts = headers.get_all(header::HOST).iter();
    let mut origins = headers.get_all(header::ORIGIN).iter();
    if hosts.next().is_none_or(|v| v != host)
        || hosts.next().is_some()
        || req.uri().authority().is_some()
        || headers.keys().any(|name| {
            matches!(name.as_str(), "forwarded" | "x-real-ip" | "via")
                || name.as_str().starts_with("x-forwarded-")
        })
    {
        return false;
    }
    match origins.next() {
        Some(value) => value == origin && origins.next().is_none(),
        None => !headers.contains_key(header::UPGRADE),
    }
}

pub(super) fn restrict(router: Router, host: String, secure: bool, photos_only: bool) -> Router {
    let scheme = if secure { "https" } else { "http" };
    let origin = format!("{scheme}://{host}");
    router.layer(from_fn(move |req: Request, next: Next| {
        let allowed = accepts(&req, &host, &origin)
            && (!photos_only || photo_route(req.method(), req.uri().path()));
        async move {
            if allowed {
                next.run(req).await
            } else {
                StatusCode::FORBIDDEN.into_response()
            }
        }
    }))
}

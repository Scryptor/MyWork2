//! Проверяем привязку локального сокета без listen и без изменения настроек.
//! Окончательная проверка всегда остаётся при запуске хоста.
use super::{Network, discovery, lan};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use std::sync::Arc;
use tokio::net::TcpSocket;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortRequest {
    pub host: u16,
    pub phone: Option<PhonePort>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PhonePort {
    ip: Ipv4Addr,
    port: u16,
    secure: bool,
}

#[derive(Serialize)]
pub(crate) struct AvailablePorts {
    pub host: u16,
    phone: Option<u16>,
}

pub(super) fn find_free(
    ip: Ipv4Addr,
    requested: u16,
    alternatives: &[u16],
    exclude: Option<u16>,
) -> Option<u16> {
    available(
        ip,
        std::iter::once(requested).chain(alternatives.iter().copied()),
        exclude.as_slice(),
    )
}

pub(super) fn available(
    ip: Ipv4Addr,
    choices: impl IntoIterator<Item = u16>,
    reserved: &[u16],
) -> Option<u16> {
    choices.into_iter().find(|&port| {
        port != 0
            && !reserved.contains(&port)
            && TcpSocket::new_v4()
                .and_then(|socket| {
                    // Те же параметры, что у TcpListener::bind при перезапуске.
                    #[cfg(unix)]
                    socket.set_reuseaddr(true)?;
                    socket.bind((ip, port).into())
                })
                .inspect_err(|error| {
                    crate::support::network(true, format!("TCP bind {ip}:{port} · {error}"))
                })
                .is_ok()
    })
}

impl Network {
    pub(super) async fn port_check(
        &self,
        token: &str,
        request: PortRequest,
    ) -> Result<AvailablePorts, String> {
        let state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        if request.host == 0
            || request
                .phone
                .as_ref()
                .is_some_and(|p| p.port == 0 || p.port == request.host)
        {
            return Err("Для компьютеров и телефона нужны разные порты от 1 до 65535".into());
        }
        let host = match &state.host {
            Some(active) if active.port == request.host => active.port,
            Some(_) => return Err("Порт хоста изменился. Откройте настройки заново".into()),
            None => find_free(
                Ipv4Addr::UNSPECIFIED,
                request.host,
                &[8443, 8444, 8445, 18443],
                request.phone.as_ref().map(|p| p.port),
            )
            .ok_or("Не удалось подобрать порт для компьютеров. Укажите другой порт в параметрах подключения")?,
        };
        let phone = if let Some(phone) = request.phone {
            lan::Address {
                ip: phone.ip,
                port: phone.port,
            }
            .netmask(host, &discovery::addresses())?;
            let alternatives = if phone.secure {
                [9443, 9444, 9445, 19443]
            } else {
                [8080, 8081, 8888, 18080]
            };
            let page = state
                .host
                .as_ref()
                .and_then(|h| h.distribution.port())
                .unwrap_or_default();
            Some(available(phone.ip, std::iter::once(phone.port).chain(alternatives), &[host,page])
                .ok_or("Не удалось подобрать порт для телефона. Укажите другой порт в параметрах подключения")?)
        } else {
            None
        };
        Ok(AvailablePorts { host, phone })
    }
}

#[tauri::command]
pub(crate) async fn check_network_ports(
    net: tauri::State<'_, Arc<Network>>,
    token: String,
    request: PortRequest,
    support_id: Option<String>,
) -> Result<AvailablePorts, String> {
    crate::support::connection(support_id.as_deref(), net.port_check(&token, request)).await
}

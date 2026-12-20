//! Ответ UDP — только подсказка для выбора адреса. Сертификат проверяем отдельно.
use if_addrs::{IfAddr, Ifv4Addr};
use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;

const PORT: u16 = 37409;
pub(super) const QUERY: &[u8] = b"MyWork/1 discover";
const PREFIX: &str = "MyWork/1 ";

pub(super) fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

pub(super) fn addresses() -> Vec<Ifv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|nic| match nic.addr {
            IfAddr::V4(addr) if local(addr.ip) => Some(addr),
            _ => None,
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct Workshop {
    pub name: String,
    pub address: String,
}

pub(super) fn announcement(name: &str, port: u16) -> Vec<u8> {
    let short: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    format!("{PREFIX}{port} {short}").into_bytes()
}

pub(super) fn parse(data: &[u8], source: Ipv4Addr) -> Option<Workshop> {
    let (port, name) = std::str::from_utf8(data)
        .ok()?
        .strip_prefix(PREFIX)?
        .split_once(' ')?;
    let port: u16 = port.parse().ok()?;
    if !local(source) || port == 0 || name.chars().any(char::is_control) {
        return None;
    }
    Some(Workshop {
        address: format!("{source}:{port}"),
        name: name.chars().take(64).collect(),
    })
}

// На Windows ошибка может относиться к одной датаграмме или прошлой отправке.
pub(super) async fn receive(socket: &UdpSocket, buffer: &mut [u8]) -> (usize, SocketAddr) {
    let mut warned = false;
    loop {
        match socket.recv_from(buffer).await {
            Ok(packet) => return packet,
            Err(error) if !warned => {
                tracing::warn!(%error, "Ошибка приёма UDP при поиске мастерской");
                warned = true;
            }
            Err(_) => {}
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub(super) async fn respond(socket: UdpSocket, core: mw_core::Core, port: u16) {
    let mut buffer = [0; 128];
    loop {
        let (n, source) = receive(&socket, &mut buffer).await;
        if &buffer[..n] == QUERY && matches!(source.ip(), IpAddr::V4(ip) if local(ip)) {
            let response = announcement(&core.settings().firm_name, port);
            let _ = socket.send_to(&response, source).await;
        }
    }
}

pub(super) async fn listener() -> std::io::Result<UdpSocket> {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT)).await
}

pub(super) async fn discover() -> std::io::Result<Vec<Workshop>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_broadcast(true)?;
    let mut targets = std::collections::BTreeSet::from([Ipv4Addr::BROADCAST]);
    targets.extend(addresses().into_iter().filter_map(|nic| nic.broadcast));
    for ip in targets {
        let _ = socket.send_to(QUERY, (ip, PORT)).await;
    }
    let mut found = std::collections::BTreeMap::new();
    let mut buffer = [0; 512];
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
    while found.len() < 64 && tokio::time::Instant::now() < deadline {
        let Ok((n, source)) =
            tokio::time::timeout_at(deadline, receive(&socket, &mut buffer)).await
        else {
            break;
        };
        if let IpAddr::V4(ip) = source.ip()
            && source.port() == PORT
            && let Some(entry) = parse(&buffer[..n], ip)
        {
            found.insert(entry.address.clone(), entry);
        }
    }
    Ok(found.into_values().collect())
}

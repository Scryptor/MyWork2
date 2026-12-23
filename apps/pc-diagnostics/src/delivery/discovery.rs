//! Объявление хоста служит подсказкой мастеру. Оно не подтверждает личность
//! получателя и не даёт разрешения посылать ему данные осмотра.
use crate::checks::connectivity::DISCOVERY_PORT;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

const WINDOW: Duration = Duration::from_millis(1500);
const LIMIT: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workshop {
    pub name: String,
    pub address: SocketAddr,
}

impl Workshop {
    /// Очередь прежней версии допускает и ручной адрес внешнего сервера.
    /// Сетевую передачу v1 разрешаем только в частной сети.
    pub fn is_local_address(address: SocketAddr) -> bool {
        matches!(address, SocketAddr::V4(peer) if peer.port() != 0 && local(*peer.ip()))
    }

    /// Ручной адрес (в том числе отдельного сервера) только сохраняется.
    pub fn manual(input: &str) -> Option<Self> {
        let address = input.trim().parse().ok()?;
        let row = Self {
            address,
            name: String::new(),
        };
        row.valid().then_some(row)
    }

    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() {
            "Без названия"
        } else {
            &self.name
        }
    }

    pub(super) fn valid(&self) -> bool {
        let SocketAddr::V4(address) = self.address else {
            return false;
        };
        let ip = address.ip();
        address.port() != 0
            && (1..224).contains(&ip.octets()[0])
            && !ip.is_loopback()
            && self.name.chars().count() <= 64
            && !self.name.chars().any(|c| {
                c.is_control()
                    || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' |
                '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
            })
    }
}

fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

pub fn parse_reply(bytes: &[u8], source: SocketAddr) -> Option<Workshop> {
    let SocketAddr::V4(peer) = source else {
        return None;
    };
    if peer.port() != DISCOVERY_PORT || !local(*peer.ip()) || bytes.len() > 9 + 5 + 1 + 64 * 4 {
        return None;
    }
    let (port, name) = std::str::from_utf8(bytes)
        .ok()?
        .strip_prefix("MyWork/1 ")?
        .split_once(' ')?;
    if port.len() > 5 || !port.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let row = Workshop {
        address: SocketAddr::from((*peer.ip(), port.parse().ok()?)),
        name: name.into(),
    };
    row.valid().then_some(row)
}

/// Один поиск с фиксированным окном. Повторы и повреждённые пакеты
/// не продлевают ожидание и не переименовывают уже найденный узел.
pub struct Search {
    networks: BTreeSet<(u32, u32)>,
    found: BTreeMap<SocketAddr, Workshop>,
}

impl Search {
    pub fn new(interfaces: impl IntoIterator<Item = (Ipv4Addr, u8)>) -> Self {
        let networks = interfaces
            .into_iter()
            .filter_map(|(ip, prefix)| {
                if !local(ip) || !(1..=30).contains(&prefix) {
                    return None;
                }
                let mask = u32::MAX << (32 - prefix);
                let start = u32::from(ip) & mask;
                let end = start | !mask;
                (local(start.into()) && local(end.into())).then_some((start, end))
            })
            .collect();
        Self {
            networks,
            found: BTreeMap::new(),
        }
    }

    pub fn targets(&self) -> Vec<Ipv4Addr> {
        self.networks
            .iter()
            .map(|(_, end)| Ipv4Addr::from(*end))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn accept(&mut self, elapsed: Duration, bytes: &[u8], source: SocketAddr) {
        if elapsed >= WINDOW || self.found.len() >= LIMIT {
            return;
        }
        let SocketAddr::V4(peer) = source else {
            return;
        };
        let ip = u32::from(*peer.ip());
        if self
            .networks
            .iter()
            .any(|&(first, last)| ip > first && ip < last)
            && let Some(entry) = parse_reply(bytes, source)
        {
            self.found.entry(entry.address).or_insert(entry);
        }
    }

    pub fn into_results(self) -> Vec<Workshop> {
        self.found.into_values().collect()
    }
}

/// Вызывается в отдельном потоке по команде мастера. Никаких запросов
/// к найденным портам, DNS или проверки подключения к интернету.
#[cfg(windows)]
pub fn discover() -> std::io::Result<Vec<Workshop>> {
    use crate::checks::connectivity::QUERY;
    use std::{io::ErrorKind, net::UdpSocket, time::Instant};

    let mut search = Search::new(crate::win::network::discovery_interfaces()?);
    if search.networks.is_empty() {
        return Ok(vec![]);
    }
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    let start = Instant::now();
    let mut sent = false;
    for target in search.targets() {
        if start.elapsed() >= WINDOW {
            break;
        }
        sent |= socket.send_to(QUERY, (target, DISCOVERY_PORT)).is_ok();
    }
    if !sent {
        return Err(std::io::Error::other("Не удалось начать поиск мастерской"));
    }

    let mut buffer = [0; 512];
    while search.found.len() < LIMIT && start.elapsed() < WINDOW {
        match socket.recv_from(&mut buffer) {
            Ok((n, source)) => search.accept(start.elapsed(), &buffer[..n], source),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::ConnectionReset
                ) || e.raw_os_error() == Some(10040) =>
            {
                // Одно сообщение ICMP или слишком длинная датаграмма WSAEMSGSIZE.
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(search.into_results())
}

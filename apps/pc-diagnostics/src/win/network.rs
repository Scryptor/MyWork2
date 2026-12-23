//! Базовый опрос не инициирует поиск сетей и обмен. Отдельная проверка
//! работает с явно выбранным интерфейсом. Адреса не выходят в модель отчёта.
mod wlan;
use super::{
    inventory::wide,
    pnp::{self, NetDevice},
    system,
};
use crate::{
    CheckId::{self, *},
    FoundDevice, Group, GroupState, MAX_DEVICES, MissingReason, Scalar, Uuid,
    checks::{Failure, Request, Source, Task, Update, connectivity::*, media::Publisher},
    inventory::ProbeResult,
};
use std::{
    ffi::CStr,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    os::windows::io::AsRawSocket,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        NetworkManagement::{IpHelper::*, Ndis::*},
        Networking::WinSock::*,
    },
    core::GUID,
};

fn uuid(value: GUID) -> Uuid {
    Uuid::from_fields(value.data1, value.data2, value.data3, &value.data4)
}

fn api(code: u32) -> Result<(), Failure> {
    match code {
        ERROR_SUCCESS => Ok(()),
        ERROR_ACCESS_DENIED => Err(Failure::Denied),
        ERROR_SERVICE_NOT_ACTIVE | ERROR_SERVICE_DISABLED | 1722 => Err(Failure::Service), // RPC_S_SERVER_UNAVAILABLE
        ERROR_NOT_SUPPORTED => Err(Failure::Unsupported),
        ERROR_NOT_FOUND => Err(Failure::Invalidated),
        _ => Err(Failure::Error),
    }
}

struct Adapter {
    guid: Uuid,
    index: u32,
    kind: CheckId,
    caption: String,
    link: Link,
    ips: Vec<(Ipv4Addr, u8)>,
}

fn source(id: CheckId, guid: Uuid, caption: String, devices: &[NetDevice]) -> Source {
    let node = devices.iter().find(|d| d.guid == Some(guid));
    let instance = node.map_or_else(|| format!("NET\\{guid}"), |d| d.instance.clone());
    let mut result = Source::new(id, &instance, guid.to_string(), caption);
    result.found.device.problem_code = node.and_then(|d| d.code);
    result
}

impl Adapter {
    fn inventory(&self, devices: &[NetDevice]) -> FoundDevice {
        let mut row = source(self.kind, self.guid, String::new(), devices).found;
        row.set(
            "connected",
            "ip_helper",
            self.link
                .connected
                .map(Scalar::Flag)
                .ok_or(MissingReason::Absent),
        );
        row.set(
            "speed",
            "ip_helper",
            self.link
                .speed_mbps
                .map(Scalar::Number)
                .ok_or(MissingReason::Absent),
        );
        row
    }
}

// IP Helper владеет всеми указателями до уничтожения общего буфера.
// Читаем адреса только при явной проверке одного адресата.
unsafe fn parse_adapter(
    item: &IP_ADAPTER_ADDRESSES_LH,
    kind: CheckId,
    addresses: bool,
) -> Result<Adapter, Failure> {
    let index = unsafe { item.Anonymous1.Anonymous.IfIndex };
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    let exact = index != 0 && unsafe { GetIfEntry2(&mut row) } == ERROR_SUCCESS;
    let guid = if exact && !uuid(row.InterfaceGuid).is_nil() {
        uuid(row.InterfaceGuid)
    } else if !item.AdapterName.is_null() {
        unsafe { CStr::from_ptr(item.AdapterName.cast()) }
            .to_str()
            .ok()
            .and_then(|s| Uuid::parse_str(s).ok())
            .filter(|u| !u.is_nil())
            .ok_or(Failure::Error)?
    } else {
        return Err(Failure::Error);
    };
    let caption = wide(&row.Alias)
        .or_else(|| wide(&row.Description))
        .unwrap_or_default();
    let connected = if exact && row.MediaConnectState == MediaConnectStateDisconnected {
        Some(false)
    } else if exact && row.MediaConnectState == MediaConnectStateConnected
        || item.OperStatus == IfOperStatusUp
    {
        Some(true)
    } else {
        None
    };
    let speed = item.TransmitLinkSpeed;
    let link = Link {
        connected,
        speed_mbps: (speed != 0 && speed != u64::MAX).then_some(speed as f64 / 1e6),
        errors: exact.then_some((row.InErrors, row.OutErrors)),
    };
    let mut ips = vec![];
    if addresses {
        let mut ptr = item.FirstUnicastAddress;
        for _ in 0..MAX_DEVICES {
            let Some(entry) = (unsafe { ptr.as_ref() }) else {
                break;
            };
            let address = entry.Address;
            if address.iSockaddrLength >= size_of::<SOCKADDR_IN>() as i32
                && let Some(v4) = unsafe { address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() }
                && v4.sin_family == AF_INET
            {
                let ip = Ipv4Addr::from(unsafe { v4.sin_addr.S_un.S_addr }.to_ne_bytes());
                ips.push((ip, entry.OnLinkPrefixLength));
            }
            ptr = entry.Next;
        }
    }
    Ok(Adapter {
        guid,
        index,
        kind,
        caption,
        link,
        ips,
    })
}

fn adapters(only: Option<CheckId>, addresses: bool) -> Result<Vec<Adapter>, Failure> {
    let mut size = 15 * 1024u32;
    let mut flags = GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_DNS_SERVER
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_INCLUDE_ALL_INTERFACES;
    if !addresses {
        flags |= GAA_FLAG_SKIP_UNICAST;
    }
    for _ in 0..3 {
        if size == 0 || size > 16 * 1024 * 1024 {
            return Err(Failure::Error);
        }
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let mut ptr = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let code =
            unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, null(), ptr, &mut size) };
        if code == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if code == ERROR_NO_DATA {
            return Ok(vec![]);
        }
        api(code)?;
        let mut rows = vec![];
        for _ in 0..MAX_DEVICES {
            let Some(item) = (unsafe { ptr.as_ref() }) else {
                return Ok(rows);
            };
            ptr = item.Next;
            let kind = match item.IfType {
                IF_TYPE_ETHERNET_CSMACD => EthernetLink,
                IF_TYPE_IEEE80211 => WifiConnection,
                _ => continue,
            };
            if only.is_none_or(|id| id == kind) {
                rows.push(unsafe { parse_adapter(item, kind, addresses) }?);
            }
        }
        return Err(Failure::Error);
    }
    Err(Failure::Error)
}

/// Явный поиск мастерской. Адреса нужны только на время обмена UDP.
pub(crate) fn discovery_interfaces() -> std::io::Result<Vec<(Ipv4Addr, u8)>> {
    adapters(None, true)
        .map(|rows| {
            rows.into_iter()
                .filter(|a| a.link.connected != Some(false))
                .flat_map(|a| a.ips)
                .collect()
        })
        .map_err(|_| std::io::Error::other("Не удалось получить адреса сетевых адаптеров"))
}

fn enumerate(id: CheckId) -> Result<Vec<Source>, Failure> {
    if id == BluetoothConnection {
        return pnp::bluetooth_radios()
            .map(|radios| {
                radios
                    .into_iter()
                    .map(|(key, name)| Source::new(id, &key, key.clone(), name))
                    .collect()
            })
            .map_err(|why| {
                if why == MissingReason::Denied {
                    Failure::Denied
                } else {
                    Failure::Error
                }
            });
    }
    let rows = if id == WifiConnection {
        wlan::interfaces()?
            .into_iter()
            .map(|(g, caption, _)| (g, caption))
            .collect()
    } else {
        adapters(Some(EthernetLink), false)?
            .into_iter()
            .map(|a| (a.guid, a.caption))
            .collect()
    };
    adapter_sources(id, rows, pnp::net_devices())
}

fn adapter_sources(
    id: CheckId,
    rows: Vec<(Uuid, String)>,
    mapping: Result<Vec<NetDevice>, MissingReason>,
) -> Result<Vec<Source>, Failure> {
    // Успешный пустой список допустим, например в гостевой ОС. При отказе
    // SetupAPI неизвестно, как связать GUID с уже проверенными устройствами.
    let devices = mapping.map_err(|error| match error {
        MissingReason::Denied => Failure::Denied,
        MissingReason::Timeout => Failure::Timeout,
        MissingReason::Unsupported => Failure::Unsupported,
        MissingReason::Absent | MissingReason::Error => Failure::Error,
    })?;
    let mut list: Vec<_> = rows
        .into_iter()
        .map(|(guid, caption)| source(id, guid, caption, &devices))
        .collect();
    let requested = if id == WifiConnection {
        IF_TYPE_IEEE80211
    } else {
        IF_TYPE_ETHERNET_CSMACD
    };
    for d in devices
        .iter()
        .filter(|d| d.kind == Some(requested) && matches!(d.code, Some(22 | 28)))
    {
        if !list
            .iter()
            .any(|s| s.found.key == crate::DeviceKey::new(&d.instance))
        {
            let mut s = Source::new(id, &d.instance, String::new(), d.caption.clone());
            s.found.device.problem_code = d.code;
            list.push(s);
        }
    }
    Ok(list)
}

pub(super) fn inventory(deadline: Instant) -> ProbeResult {
    let Ok(mut rows) = adapters(None, false) else {
        return system::network(deadline);
    };
    let mut state = GroupState::Complete;
    match wlan::interfaces() {
        Ok(interfaces) => {
            for (guid, caption, connected) in interfaces {
                if let Some(match_row) = rows
                    .iter_mut()
                    .find(|r| r.kind == WifiConnection && r.guid == guid)
                {
                    if connected.is_some() {
                        match_row.link.connected = connected;
                    }
                } else {
                    rows.push(Adapter {
                        guid,
                        index: 0,
                        kind: WifiConnection,
                        caption,
                        link: Link {
                            connected,
                            speed_mbps: None,
                            errors: None,
                        },
                        ips: vec![],
                    });
                }
            }
        }
        Err(_) => state = GroupState::Partial,
    }
    inventory_rows(rows, state, pnp::net_devices())
}

fn inventory_rows(
    rows: Vec<Adapter>,
    mut state: GroupState,
    mapping: Result<Vec<NetDevice>, MissingReason>,
) -> ProbeResult {
    let devices = match mapping {
        Ok(devices) => devices,
        // Полная сверка по временному ключу NET\GUID ошибочно удалит
        // устройства с известным ранее ключом PnP. Сохраняем прежний снимок.
        Err(reason) => return super::inventory::failure(Group::Network, reason),
    };
    if rows.iter().any(|r| {
        r.link.connected.is_none() || r.link.connected == Some(true) && r.link.speed_mbps.is_none()
    }) {
        state = GroupState::Partial;
    }
    ProbeResult::devices(
        Group::Network,
        state,
        rows.into_iter().map(|a| a.inventory(&devices)).collect(),
    )
}

fn selected(id: Uuid, kind: CheckId, addresses: bool) -> Result<Adapter, Failure> {
    adapters(Some(kind), addresses)?
        .into_iter()
        .find(|a| a.guid == id)
        .ok_or(Failure::Invalidated)
}

fn bind_interface(socket: &UdpSocket, index: u32, peer: Ipv4Addr) -> bool {
    if index == 0 {
        return false;
    }
    let network_order = index.to_be_bytes();
    if unsafe {
        setsockopt(
            socket.as_raw_socket() as SOCKET,
            IPPROTO_IP,
            IP_UNICAST_IF,
            network_order.as_ptr(),
            4,
        )
    } == 0
    {
        return true;
    }
    // Для систем без IP_UNICAST_IF сохраняем обязательную привязку к
    // конкретному IPv4. Откажемся, если текущий маршрут выбрал другой адаптер.
    let mut target = SOCKADDR_IN {
        sin_family: AF_INET,
        ..Default::default()
    };
    target.sin_addr.S_un.S_addr = u32::from_ne_bytes(peer.octets());
    let mut best = 0;
    unsafe {
        GetBestInterfaceEx((&raw const target).cast(), &mut best) == ERROR_SUCCESS && best == index
    }
}

fn exchange(adapter: Adapter, peer: Ipv4Addr, sink: &Publisher) -> Result<(), Failure> {
    if adapter.link.connected != Some(true) || adapter.ips.iter().any(|(local, _)| *local == peer) {
        return Err(Failure::WrongPeer);
    }
    let (source, _) = adapter
        .ips
        .iter()
        .find(|(local, prefix)| allowed_peer(*local, *prefix, peer))
        .ok_or(Failure::WrongPeer)?;
    let socket = UdpSocket::bind((*source, 0)).map_err(|_| Failure::Error)?;
    if !bind_interface(&socket, adapter.index, peer) {
        return Err(Failure::WrongPeer);
    }
    socket.set_ttl(1).map_err(|_| Failure::Error)?;
    socket
        .set_read_timeout(Some(Duration::from_millis(80)))
        .map_err(|_| Failure::Error)?;
    let remote = SocketAddr::from((peer, DISCOVERY_PORT));
    if sink.closed() {
        return Err(Failure::Invalidated);
    }
    if socket.send_to(QUERY, remote).map_err(|_| Failure::Error)? != QUERY.len() {
        return Err(Failure::Error);
    }
    let until = Instant::now() + Duration::from_millis(1500);
    let mut buffer = [0; 512];
    while !sink.closed() && Instant::now() < until {
        match socket.recv_from(&mut buffer) {
            Ok((n, from))
                if from == remote && Instant::now() < until && peer_reply(&buffer[..n]) =>
            {
                return Ok(());
            }
            Ok(_) => (),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::ConnectionReset
                ) => {}
            Err(_) => return Err(Failure::Error),
        }
    }
    Err(Failure::Timeout)
}

pub(super) fn run(request: &Request, sink: &Publisher) -> Result<Update, Failure> {
    if let Task::Enumerate(id) = request.task {
        return enumerate(id).map(Update::Sources);
    }
    let s = request.source.as_ref().ok_or(Failure::Absent)?;
    match s.found.device.problem_code {
        Some(22) => return Err(Failure::Disabled),
        Some(28) => return Err(Failure::NoDriver),
        _ => (),
    }
    let guid = Uuid::parse_str(&s.route).map_err(|_| Failure::Error)?;
    match request.task {
        Task::Wifi => wlan::inspect(guid, sink),
        Task::Ethernet => Ok(Update::Ethernet(selected(guid, EthernetLink, false)?.link)),
        Task::Exchange(ip) => {
            let kind = if s.found.device.kind == "wifi" {
                WifiConnection
            } else {
                EthernetLink
            };
            let adapter = selected(guid, kind, true)?;
            Ok(Update::Exchange(exchange(adapter, ip, sink)))
        }
        _ => Err(Failure::Unsupported),
    }
}
#[cfg(test)]
mod tests {
    use super::wlan::*;
    use super::*;
    use windows_sys::Win32::NetworkManagement::WiFi::*;
    fn synthetic_adapter() -> Adapter {
        Adapter {
            guid: Uuid::from_u128(77),
            index: 4,
            kind: EthernetLink,
            caption: "Виртуальный".into(),
            link: Link {
                connected: Some(true),
                speed_mbps: Some(1000.),
                errors: None,
            },
            ips: vec![],
        }
    }
    fn mapping() -> Vec<NetDevice> {
        vec![NetDevice {
            guid: Some(Uuid::from_u128(77)),
            instance: "LOCAL-77".into(),
            kind: Some(IF_TYPE_ETHERNET_CSMACD),
            code: None,
            caption: String::new(),
        }]
    }
    #[test]
    fn transient_setup_failure_never_replaces_a_known_guid_or_marks_it_removed() {
        use crate::{CollectionMode, DeviceKey, Event, Session, Timestamp};
        let now = Timestamp {
            utc: std::time::UNIX_EPOCH.into(),
            monotonic_ms: 0,
        };
        let mut session = Session::start(Uuid::from_u128(12), now, CollectionMode::Full);
        let group = Group::Network;
        // Пока первичная сводка не готова, Refresh откладывается.
        for other in Group::ALL {
            if other != group {
                session
                    .merge_probe(
                        session.poll(other).unwrap(),
                        ProbeResult::empty(other, GroupState::Complete),
                        |_| panic!(),
                    )
                    .unwrap();
            }
        }
        let probe = inventory_rows(
            vec![synthetic_adapter()],
            GroupState::Complete,
            Ok(mapping()),
        );
        session
            .merge_probe(session.poll(group).unwrap(), probe, |_| panic!())
            .unwrap();
        let key = DeviceKey::new("LOCAL-77");
        let id = session.device_id(&key).unwrap().clone();
        assert!(session.view().collection.auto_at_ms.is_some());
        for why in [
            MissingReason::Denied,
            MissingReason::Error,
            MissingReason::Timeout,
            MissingReason::Absent,
        ] {
            session.apply(Event::Refresh(group)).unwrap();
            let probe = inventory_rows(vec![synthetic_adapter()], GroupState::Complete, Err(why));
            assert_ne!(probe.state, GroupState::Complete);
            assert!(probe.devices.is_empty());
            session
                .merge_probe(session.poll(group).unwrap(), probe, |_| panic!())
                .unwrap();
            assert_eq!(session.view().devices.len(), 1);
            assert_eq!(session.device_id(&key), Some(&id));
            assert_eq!(session.view().devices[0].present, Some(true));
            assert_eq!(session.view().inventory.len(), 2);
            let rows = adapter_sources(
                EthernetLink,
                vec![(Uuid::from_u128(77), String::new())],
                Err(why),
            );
            assert!(matches!(
                rows,
                Err(Failure::Denied | Failure::Error | Failure::Timeout | Failure::Unsupported)
            ));
        }
        session.apply(Event::Refresh(group)).unwrap();
        let probe = inventory_rows(
            vec![synthetic_adapter()],
            GroupState::Complete,
            Ok(mapping()),
        );
        session
            .merge_probe(session.poll(group).unwrap(), probe, |_| panic!())
            .unwrap();
        assert_eq!(session.device_id(&key), Some(&id));
        assert_eq!(session.view().devices.len(), 1);
    }

    #[test]
    fn successful_empty_pnp_enumeration_still_allows_guest_ethernet() {
        let guid = Uuid::from_u128(77);
        let rows =
            adapter_sources(EthernetLink, vec![(guid, "Адаптер".into())], Ok(vec![])).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].route, guid.to_string());
        let probe = inventory_rows(vec![synthetic_adapter()], GroupState::Complete, Ok(vec![]));
        assert_eq!(probe.devices.len(), 1);
        assert!(probe.devices[0].key == rows[0].found.key);
    }

    #[test]
    fn radio_uses_verified_count_even_when_less_than_the_maximum_is_returned() {
        let mut state = WLAN_RADIO_STATE {
            dwNumberOfPhys: 1,
            ..Default::default()
        };
        state.PhyRadioState[0].dot11SoftwareRadioState = dot11_radio_state_on;
        state.PhyRadioState[0].dot11HardwareRadioState = dot11_radio_state_on;
        let n = size_of::<u32>() + size_of_val(&state.PhyRadioState[0]);
        let ptr = (&raw const state).cast();
        assert_eq!(unsafe { radio_data(ptr, n) }, RadioState::On);
        for size in [0, 1, 2, 3, 4, n - 1] {
            assert!(matches!(
                unsafe { radio_data(ptr, size) },
                RadioState::Unavailable(_)
            ));
        }
        state.dwNumberOfPhys = 2;
        assert!(matches!(
            unsafe { radio_data((&raw const state).cast(), n) },
            RadioState::Unavailable(_)
        ));
    }

    #[test]
    fn hardware_or_software_off_blocks_search_and_unknown_is_not_on() {
        let mut state = WLAN_RADIO_STATE {
            dwNumberOfPhys: 1,
            ..Default::default()
        };
        state.PhyRadioState[0].dot11SoftwareRadioState = dot11_radio_state_on;
        assert!(matches!(radio(&state), RadioState::Unavailable(_)));
        state.PhyRadioState[0].dot11HardwareRadioState = dot11_radio_state_off;
        assert_eq!(radio(&state), RadioState::Off);
        state.PhyRadioState[0].dot11HardwareRadioState = dot11_radio_state_on;
        assert_eq!(radio(&state), RadioState::On);
        state.PhyRadioState[0].dot11SoftwareRadioState = dot11_radio_state_off;
        assert_eq!(radio(&state), RadioState::Off);
        state.dwNumberOfPhys = 65;
        assert!(matches!(radio(&state), RadioState::Unavailable(_)));
    }

    #[test]
    fn count_only_current_available_networks() {
        let mut row = WLAN_AVAILABLE_NETWORK {
            bNetworkConnectable: 1,
            uNumberOfBssids: 2,
            ..Default::default()
        };
        let mut entries = vec![row];
        row.bNetworkConnectable = 0;
        entries.push(row);
        row.bNetworkConnectable = 1;
        row.uNumberOfBssids = 0;
        entries.push(row);
        assert_eq!(available(&entries), 1);
    }

    #[test]
    fn a_late_callback_cannot_complete_a_different_attempt() {
        let (old, _) = Subscription::new();
        let stale = old.token;
        drop(old);
        let (new, rx) = Subscription::new();
        let mut data = L2_NOTIFICATION_DATA {
            NotificationSource: WLAN_NOTIFICATION_SOURCE_ACM,
            NotificationCode: wlan_notification_acm_scan_complete as u32,
            InterfaceGuid: GUID::from_u128(42),
            ..Default::default()
        };
        unsafe { notify(&mut data, stale as *mut _) };
        assert!(rx.try_recv().is_err());
        unsafe { notify(&mut data, new.token as *mut _) };
        assert_eq!(rx.try_recv().unwrap(), (Uuid::from_u128(42), true));
    }

    #[test]
    fn network_inventory_contains_only_permitted_metrics() {
        let adapter = Adapter {
            guid: Uuid::from_u128(99),
            index: 5,
            kind: EthernetLink,
            caption: "MARKER".into(),
            link: Link {
                connected: Some(true),
                speed_mbps: Some(1000.),
                errors: Some((3, 4)),
            },
            ips: vec![(Ipv4Addr::new(10, 33, 1, 1), 24)],
        };
        let row = adapter.inventory(&[]);
        assert_eq!(row.device.kind, "ethernet");
        assert_eq!(row.fields.len(), 2);
        assert_eq!(row.fields[0].value, Some(Scalar::Flag(true)));
        assert_eq!(row.fields[1].value, Some(Scalar::Number(1000.)));
        assert_eq!(row.fields[1].unit.as_deref(), Some("Mbps"));
        let text = serde_json::to_string(&(row.device, row.fields)).unwrap();
        assert!(!text.contains("MARKER") && !text.contains("10.33.1.1"));
    }
}

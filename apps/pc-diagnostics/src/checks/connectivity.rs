//! Беспроводное состояние и проверка одного заранее известного адресата.
use crate::{Check, CheckDetails, CheckId, CheckReason, CheckStatus, Method, Scan};
use std::{net::Ipv4Addr, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    pub quality: u32,
    pub rx_kbps: u32,
    pub tx_kbps: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioState {
    Connected(Result<Signal, CheckReason>),
    Off,
    On,
    Changing,
    Unavailable(CheckReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WifiAction {
    Scan,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanResult {
    Complete(u32),
    Denied,
    Timeout,
    Failed,
    Unavailable,
}

pub fn wifi_action(state: RadioState) -> WifiAction {
    match state {
        RadioState::On => WifiAction::Scan,
        _ => WifiAction::Skip,
    }
}

pub fn wifi_result(state: RadioState, scan: ScanResult) -> Check {
    use CheckStatus::*;
    let mut details = CheckDetails {
        scan: Some(Scan::NotNeeded),
        ..Default::default()
    };
    let status = match state {
        RadioState::Connected(signal) => {
            details.connected = Some(true);
            details.radio_on = Some(true);
            match signal {
                Ok(s) => {
                    details.signal_percent = (s.quality <= 100).then_some(f64::from(s.quality));
                    details.rx_kbps = (s.rx_kbps > 0).then_some(u64::from(s.rx_kbps));
                    details.tx_kbps = (s.tx_kbps > 0).then_some(u64::from(s.tx_kbps));
                }
                Err(reason) => details.reason = Some(reason),
            }
            Observed
        }
        RadioState::Off => {
            details.connected = Some(false);
            details.radio_on = Some(false);
            Disabled
        }
        RadioState::Changing => {
            details.scan = Some(Scan::Unavailable);
            Unavailable
        }
        RadioState::Unavailable(reason) => {
            details.scan = Some(Scan::Unavailable);
            details.reason = Some(reason);
            if reason == CheckReason::Denied {
                Denied
            } else {
                Unavailable
            }
        }
        RadioState::On => {
            details.connected = Some(false);
            details.radio_on = Some(true);
            let (result, status, reason) = match scan {
                ScanResult::Complete(count) => {
                    details.networks_seen = Some(count);
                    (Scan::Complete, Observed, None)
                }
                ScanResult::Timeout => (Scan::Timeout, Unavailable, Some(CheckReason::Timeout)),
                ScanResult::Denied => (Scan::Denied, Denied, Some(CheckReason::Denied)),
                ScanResult::Failed => (Scan::Error, Error, Some(CheckReason::Error)),
                ScanResult::Unavailable => (
                    Scan::Unavailable,
                    Unavailable,
                    Some(CheckReason::Unsupported),
                ),
            };
            details.scan = Some(result);
            details.reason = reason;
            status
        }
    };
    Check {
        id: CheckId::WifiConnection,
        device: None,
        method: Method::Automatic,
        attempt: 1,
        status,
        at_ms: 0,
        details,
        note: String::new(),
    }
}

/// Каждой подписке соответствует свой канал. До уведомления для выбранного
/// интерфейса чтение доступных сетей запрещено, даже если в кэше есть записи.
pub struct ScanWait<T> {
    interface: T,
    deadline: Instant,
}

impl<T: Eq> ScanWait<T> {
    pub fn new(interface: T, deadline: Instant) -> Self {
        Self {
            interface,
            deadline,
        }
    }
    pub fn notice(
        &mut self,
        interface: T,
        success: bool,
        now: Instant,
    ) -> Option<Result<(), ScanResult>> {
        if now >= self.deadline {
            return Some(Err(ScanResult::Timeout));
        }
        (self.interface == interface).then_some(if success {
            Ok(())
        } else {
            Err(ScanResult::Failed)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub connected: Option<bool>,
    pub speed_mbps: Option<f64>,
    pub errors: Option<(u64, u64)>,
}

pub fn allowed_peer(local: Ipv4Addr, prefix: u8, target: Ipv4Addr) -> bool {
    let private = |ip: Ipv4Addr| ip.is_private() || ip.is_link_local();
    if !(1..=31).contains(&prefix) || !private(local) || !private(target) || target == local {
        return false;
    }
    let mask = u32::MAX << (32 - prefix);
    let ip = u32::from(target);
    (ip & mask) == (u32::from(local) & mask)
        && (prefix == 31 || (ip & !mask != 0 && ip & !mask != !mask))
}

pub const DISCOVERY_PORT: u16 = 37409;
pub const QUERY: &[u8] = b"MyWork/1 discover";

pub fn peer_reply(bytes: &[u8]) -> bool {
    let Some((port, name)) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.strip_prefix("MyWork/1 "))
        .and_then(|s| s.split_once(' '))
    else {
        return false;
    };
    port.len() <= 5
        && port.bytes().all(|c| c.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|n| n > 0)
        && !name.trim().is_empty()
        && name.chars().count() <= 64
        && !name.chars().any(char::is_control)
}

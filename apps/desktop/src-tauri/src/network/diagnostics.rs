//! Приём осмотров работает только на основном HTTPS главного компьютера.
//! В сетевой протокол не входят операции сотрудника и данные карточек.
pub(crate) mod commands;
mod limits;
pub(super) mod package;
pub(super) mod page;
mod receive;
mod settings;

#[cfg(test)]
pub(super) use settings::Adapter;
pub(super) use settings::{DiagnosticConfig, Distribution};

use super::discovery;
use axum::{Router, routing::post};
use if_addrs::Ifv4Addr;
use limits::Limits;
use mw_core::Core;
use pcd::delivery::wire::{self, Rejection};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
pub(super) struct LocalAddress(pub SocketAddr);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Subnet {
    pub ip: Ipv4Addr,
    pub mask: Ipv4Addr,
    #[cfg(test)]
    isolated: bool,
}

impl Subnet {
    pub fn find(ip: Ipv4Addr, interfaces: &[Ifv4Addr]) -> Option<Self> {
        if !ip.is_private() {
            return None;
        }
        let mut matching = interfaces.iter().filter(|nic| nic.ip == ip);
        let mask = matching.next()?.netmask;
        let bits = u32::from(mask);
        if bits == 0
            || bits.leading_ones() != bits.count_ones()
            || matching.any(|nic| nic.netmask != mask)
        {
            return None;
        }
        Some(Self {
            ip,
            mask,
            #[cfg(test)]
            isolated: false,
        })
    }

    pub fn present(&self, interfaces: &[Ifv4Addr]) -> bool {
        Self::find(self.ip, interfaces).as_ref() == Some(self)
    }

    pub fn current(&self) -> bool {
        #[cfg(test)]
        if self.isolated {
            return true;
        }
        self.present(&discovery::addresses())
    }

    pub fn allows(&self, local: Ipv4Addr, peer: Ipv4Addr) -> bool {
        self.ip == local && peer.is_private() && (peer & self.mask) == (self.ip & self.mask)
    }

    #[cfg(test)]
    pub fn isolated(ip: Ipv4Addr, mask: Ipv4Addr) -> Self {
        Self {
            ip,
            mask,
            isolated: true,
        }
    }

    pub fn sender(&self, local: SocketAddr, peer: SocketAddr) -> Option<Ipv4Addr> {
        let (SocketAddr::V4(local), SocketAddr::V4(peer)) = (local, peer) else {
            return None;
        };
        #[cfg(test)]
        if self.isolated && local.ip().is_loopback() && peer.ip().is_loopback() {
            return Some(*peer.ip());
        }
        self.allows(*local.ip(), *peer.ip()).then_some(*peer.ip())
    }
}

struct Service {
    subnet: Subnet,
    cancel: CancellationToken,
    limits: Limits,
}

#[derive(Clone)]
pub(super) struct Receiver {
    core: Core,
    shutdown: CancellationToken,
    state: Arc<Mutex<Option<Service>>>,
    uploads: Arc<Semaphore>,
    small: Arc<Semaphore>,
}

impl Receiver {
    pub fn new(core: &Core, shutdown: CancellationToken) -> Self {
        Self {
            core: core.clone(),
            shutdown,
            state: Arc::default(),
            uploads: Arc::new(Semaphore::new(2)),
            small: Arc::new(Semaphore::new(8)),
        }
    }

    pub fn route(&self, mut router: Router) -> Router {
        for path in [wire::OFFER, wire::UPLOAD, wire::STATUS] {
            let receiver = self.clone();
            router = router.route(
                path,
                post(move |request| receiver.clone().answer(path, request)),
            );
        }
        router
    }

    pub fn configure(&self, subnet: Option<Subnet>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = state.take() {
            old.cancel.cancel();
        }
        *state = subnet.map(|subnet| Service {
            subnet,
            cancel: self.shutdown.child_token(),
            limits: Limits::default(),
        });
    }

    fn active<T>(
        &self,
        apply: impl FnOnce(&mut Service) -> Result<T, Rejection>,
    ) -> Result<T, Rejection> {
        let mut locked = self.state.lock().map_err(|_| Rejection::Denied)?;
        let service = locked
            .as_mut()
            .filter(|s| !s.cancel.is_cancelled())
            .ok_or(Rejection::Denied)?;
        apply(service)
    }

    #[cfg(test)]
    pub fn available(&self) -> usize {
        self.uploads.available_permits()
    }
}

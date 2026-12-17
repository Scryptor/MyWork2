//! Установка и обслуживание отдельной мастерской на VPS.
mod agent;
mod diagnostics;
mod keys;
mod release;
mod secrets;
mod ssh;

#[cfg(test)]
mod tests {
    mod identity;
    mod install;
    mod keys;
    mod ssh;
}

pub(crate) mod identity;
pub(crate) fn valid_id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
mod transport;
pub(crate) use transport::Transport;
mod profile;
mod reconnect;
mod remote;
use profile::*;
fn new_id() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "invalid")?;
    Ok(hex::encode(bytes))
}
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize)]
pub(crate) struct Status {
    operation_id: String,
    ip: String,
    stage: String,
    remembered: bool,
    published: bool,
    address: Option<String>,
    code: Option<String>,
    invitation: Option<String>,
    version: Option<String>,
    free_bytes: Option<u64>,
    sent_bytes: Option<u64>,
    total_bytes: Option<u64>,
    problem: Option<String>,
    backup_at: Option<String>,
    update_version: Option<String>,
}
mod commands;
mod install;
use crate::locked;
use crate::network::{Network, VpsHold};
pub(crate) use commands::*;
use remote::Remote;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Mutex as AsyncMutex;
use zeroize::Zeroizing;

/// Сохраняем в памяти только отпечаток сессии, которой принадлежит мастер.
fn session_key(token: Option<&str>) -> [u8; 32] {
    Sha256::digest(token.unwrap_or_default().as_bytes()).into()
}

struct Draft {
    profile: Profile,
    session: [u8; 32],
    key: Option<PathBuf>,
    connection: Option<Remote>,
    existing: bool,
}

#[derive(Default)]
pub(crate) struct Controller {
    draft: AsyncMutex<Option<Draft>>,
    active: Mutex<Option<Remote>>,
    task: Arc<AsyncMutex<()>>,
    cancelled: AtomicBool,
    progress: Mutex<Option<([u8; 32], Status)>>,
    hold: Mutex<Option<VpsHold>>,
}

impl Controller {
    fn check_cancel(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    }
    fn set(&self, token: Option<&str>, p: &Profile, stage: &str) -> Status {
        let view = p.status(stage);
        *locked(&self.progress) = Some((session_key(token), view.clone()));
        view
    }
    fn bytes(&self, received: u64, total: u64) {
        if let Some((_, status)) = locked(&self.progress).as_mut() {
            status.sent_bytes = Some(received);
            status.total_bytes = Some(total);
        }
    }

    async fn job(&self, net: &Network, token: Option<&str>, id: &str) -> Result<Profile, String> {
        let p = Profile::read(net.vps_dir())?
            .filter(|p| p.id == id)
            .ok_or("denied")?;
        let held = locked(&self.hold).is_some();
        if held {
            if !locked(&self.progress)
                .as_ref()
                .is_some_and(|(key, s)| key == &session_key(token) && s.operation_id == id)
            {
                return Err("denied".into());
            }
            net.vps_local(token, p.transfer).await?;
        } else {
            net.vps_access(token, p.transfer, id).await?;
        }
        Ok(p)
    }

    async fn remote(&self, p: &Profile) -> Result<Remote, String> {
        if let Some(r) = locked(&self.active)
            .as_ref()
            .filter(|r| r.session.proof == p.proof)
            .cloned()
        {
            return Ok(r);
        }
        if !p.remembered {
            return Err("needs_connection".into());
        }
        let credential = secrets::load(&p.id, &p.proof)
            .await
            .map_err(|_| "store_locked")?;
        let session = ssh::connect(&p.proof, &credential)
            .await
            .map_err(|e| ssh::error_code(&e))?;
        let sudo = match &credential {
            keys::Credential::Password(password) => Some(password.clone()),
            _ => None,
        };
        let remote = Remote::new(Arc::new(session), sudo).await?;
        *locked(&self.active) = Some(remote.clone());
        Ok(remote)
    }
}

impl Draft {
    async fn check(&self, net: &Network, token: Option<&str>, id: &str) -> Result<(), String> {
        if id != self.profile.id || session_key(token) != self.session {
            return Err("denied".into());
        }
        if self.profile.phase == Phase::Activating && net.vps_core().is_ok() {
            return net
                .vps_local(token, self.profile.transfer)
                .await
                .map(|_| ());
        }
        net.vps_access(token, self.profile.transfer, id).await
    }
}
mod maintenance;
pub(crate) use maintenance::*;
pub(crate) mod return_local;
pub(crate) use return_local::*;

/// У сотрудника есть приглашение, но нет проверенных реквизитов установки.
/// Само наличие локального профиля не заменяет проверку прав в мастерской.
pub(crate) fn owner(data: &std::path::Path, peer: &crate::network::Peer) -> bool {
    let Some(transport) = peer.vps.as_ref() else {
        return false;
    };
    if !transport.valid(&peer.address, &peer.pin) {
        return false;
    }
    let Ok(Some(profile)) = Profile::read(data) else {
        return false;
    };
    if profile.id != transport.id() || profile.address() != peer.address || profile.can_cancel() {
        return false;
    }
    match transport {
        Transport::Private { tunnel, .. } => {
            tunnel.proof == profile.proof && tunnel.port == profile.api_port
        }
        Transport::Public { root, .. } => {
            profile.root.as_ref() == Some(root) && profile.phase == Phase::Active
        }
    }
}

pub(crate) fn archived_installation(data: &std::path::Path) -> Result<Option<String>, String> {
    Ok(Profile::read(data)?
        .filter(|p| p.transfer && p.phase == Phase::Active)
        .map(|p| p.id))
}

/// Выйдя из новой мастерской на VPS на пустой компьютер, нельзя получить
/// управление ею через анонимный сеанс мастера первого запуска.
pub(crate) fn local_setup_allowed(data: &std::path::Path, id: &str) -> Result<bool, String> {
    Ok(Profile::read(data)?.is_none_or(|p| p.phase != Phase::Active || p.id != id))
}

pub(crate) fn unfinished_setup(data: &std::path::Path) -> Option<String> {
    Profile::read(data)
        .ok()
        .flatten()
        .filter(|p| p.phase != Phase::Active || p.problem.is_some())
        .map(|p| p.id)
}

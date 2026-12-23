//! Установка и обслуживание отдельной мастерской на VPS.
mod agent;
mod diagnostics;
mod inspection;
mod keys;
mod release;
mod secrets;
mod ssh;

#[cfg(test)]
mod tests {
    mod identity;
    mod install;
    mod keys;
    mod maintenance_entry;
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

/// Туннель возвращает исходную причину для журнала. Даже когда сам
/// журнал закрыт до авторизации, смена закреплённого ключа видна в окне.
pub(crate) fn connection_error(message: &str) -> &'static str {
    if ssh::error_code(message) == "host_changed" {
        "host_changed"
    } else {
        "needs_connection"
    }
}

mod profile;
mod reconnect;
mod remote;
use profile::*;
fn new_id() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "invalid")?;
    Ok(hex::encode(bytes))
}
pub(crate) use inspection::Issue;
use inspection::{Action, Https, Inspection, Review, Selection};
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize)]
pub(crate) struct Status {
    operation_id: String,
    ip: String,
    stage: String,
    can_cancel: bool,
    can_reinspect: bool,
    verify_staging: bool,
    remembered: bool,
    published: bool,
    address: Option<String>,
    code: Option<String>,
    invitation: Option<String>,
    certificate_expires: Option<i64>,
    version: Option<String>,
    free_bytes: Option<u64>,
    sent_bytes: Option<u64>,
    total_bytes: Option<u64>,
    problem: Option<String>,
    inspection: Option<Box<Inspection>>,
    https: Option<Box<Https>>,
    issue: Option<Box<Issue>>,
    support_id: Option<String>,
    previous_support_id: Option<String>,
    route: Option<Route>,
    ssh_checked: bool,
    ssh_restart_required: bool,
    workstation: Workstation,
    review_id: Option<String>,
    actions: Vec<&'static str>,
    backup_at: Option<String>,
    update_version: Option<String>,
}
mod commands;
mod install;
use crate::locked;
use crate::network::{Network, VpsHold};
pub(crate) use commands::*;
pub(crate) use remote::Remote;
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
    replaced: Option<(String, ssh::HostProof)>,
    pending_login: Option<secrets::Pending>,
    session: [u8; 32],
    key: Option<PathBuf>,
    connection: Option<Remote>,
    review_id: Option<String>,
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
    review: Mutex<Option<Review>>,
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
        let mut view = p.status(stage);
        if locked(&self.hold).is_some() {
            view.actions.clear();
        }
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
        let p = self.status_job(net, token, id).await?;
        if p.phase == Phase::Active && net.vps_core().is_ok() {
            return Err("denied".into());
        }
        Ok(p)
    }

    /// При удержании исходной базы её сеанс позволяет только прочесть
    /// ход уже принятой установки и перейти ко входу на новом сервере.
    async fn status_job(
        &self,
        net: &Network,
        token: Option<&str>,
        id: &str,
    ) -> Result<Profile, String> {
        // При запуске vps_maintain Tauri передаёт вложенные задачи maintenance по значению.
        // Храним проверку в куче, чтобы не переполнять стек потока окна в Windows.
        let check = Box::pin(self.authorized_profile(net, token, id));
        if net.vps_core().is_ok() {
            return check.await;
        }
        crate::support::maintenance(async {
            let checked = check.await;
            let database = checked
                .as_ref()
                .ok()
                .and_then(|_| crate::support::maintenance_profile());
            self.retire_stale_review(token, id, database.as_deref());
            checked
        })
        .await
    }

    async fn authorized_profile(
        &self,
        net: &Network,
        token: Option<&str>,
        id: &str,
    ) -> Result<Profile, String> {
        let mut p = Profile::read(net.vps_dir())?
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
            let peer = net.vps_peer().await;
            if p.phase == Phase::Active
                && peer.as_ref().is_none_or(|peer| !owner(net.vps_dir(), peer))
            {
                return Err("denied".into());
            }
            if let Some(peer) = peer.as_ref()
                && p.phase == Phase::Active
            {
                p.route = Some(if matches!(peer.vps, Some(Transport::Private { .. })) {
                    Route::Ssh
                } else {
                    Route::Https
                });
            }
            if !p.transfer
                && p.can_cancel()
                && let Ok(core) = net.vps_core()
                && (!core.is_open_mode().await.map_err(|_| "denied")?
                    || !core.setup_required().await.map_err(|_| "denied")?)
            {
                // После создания местной мастерской прежний анонимный мастер
                // разрешено только отменить и только её администратору.
                net.vps_access(token, true, id).await?;
                p.problem = Some("setup_superseded".into());
                p.issue = None;
                p.failure_target = None;
                return Ok(p);
            }
            if let Err(error) = net.vps_access(token, p.transfer, id).await {
                // На публичном маршруте не открываем доступ при отказе в правах.
                // При потере связи проверяем ту же сессию через закреплённый SSH.
                if !matches!(error.as_str(), "needs_connection" | "wrong_server")
                    || p.route != Some(Route::Https)
                {
                    return Err(error);
                }
                let remote = self.remote(&p).await?;
                p.private_peer(&remote)
                    .vps_rights(token.ok_or("denied")?, id)
                    .await?;
            }
            // После обрыва между vps.json и network.json локальная база снова
            // доступна для записи. Старый снимок уже нельзя активировать.
            if p.transfer
                && p.phase == Phase::Activating
                && net.vps_core().is_ok()
                && peer.is_none()
            {
                p.phase = Phase::Staging;
            }
            if p.phase == Phase::Active {
                p.ssh_restart_required = net.ssh_restart_required(id).await;
            }
        }
        Ok(p)
    }

    async fn saved_session(p: &Profile) -> Result<(Arc<ssh::SshSession>, secrets::Access), String> {
        if !p.remembered {
            return Err("needs_connection".into());
        }
        let access = secrets::load_access(&p.id, &p.proof)
            .await
            .map_err(secrets::login_error)?;
        let session = ssh::connect(&p.proof, &access.ssh)
            .await
            .map_err(|e| ssh::error_code(&e))?;
        Ok((Arc::new(session), access))
    }

    // После успешного возврата читаем только недополученные команды
    // подтверждённой установки. Архивированный сервер запускать не нужно.
    async fn sync_returned(data: &std::path::Path, database: &str) -> Result<(), String> {
        use crate::support::{during_return, transcript};
        if !valid_id(database) {
            return Ok(());
        }
        let mut current = data;
        while let Some((previous, id, transfer)) = journal_parent(current)? {
            let old = Profile::read(previous)?
                .filter(|p| p.id == id && p.phase == Phase::Active)
                .ok_or("Не удалось подтвердить прежнюю установку VPS")?;
            let host = Remote::host_key(&old.proof);
            let profile = format!("vps-{id}-{database}");
            let legacy = format!("vps-legacy-{id}");
            let own = transcript::needs_resume(previous, &host, &profile, &id)?;
            let prior = transcript::needs_resume(previous, &host, &legacy, &id)?;
            if own || prior {
                let remote = Self::saved_remote(&old).await.map_err(|code| {
                    format!("Для чтения недостающей части журнала прежнего VPS нужен SSH · {code}")
                })?;
                during_return(previous, &profile, async {
                    if own {
                        transcript::resume(&remote, &profile, &id, false).await?;
                    }
                    if prior {
                        transcript::resume(&remote, &legacy, &id, false).await?;
                    }
                    Ok::<_, String>(())
                })
                .await?;
            }
            if !transfer {
                break;
            }
            current = previous;
        }
        Ok(())
    }

    pub(crate) async fn sync_journals(&self, net: &Network, profile: &str) -> Result<(), String> {
        Self::sync_returned(net.vps_dir(), profile).await?;
        let Some(p) = Profile::read(net.vps_dir())? else {
            return Ok(());
        };
        let active = locked(&self.active)
            .as_ref()
            .filter(|r| r.session.proof == p.proof && !r.session.closed())
            .cloned();
        if p.phase != Phase::Active {
            // До переключения доступен только уже открытый в мастере канал.
            // Никогда не перебираем чужие установки и сохранённые пароли.
            return match active {
                Some(remote) => crate::support::transcript::resume(&remote, "", &p.id, false).await,
                None => Ok(()),
            };
        }
        let Some(peer) = net.vps_peer().await else {
            return Ok(());
        };
        if !owner(net.vps_dir(), &peer)
            || !(profile.starts_with(&format!("vps-{}-", p.id))
                || profile == format!("vps-legacy-{}", p.id))
        {
            return Ok(());
        }
        // Не заменяем и не сбрасываем активный сеанс при чтении журнала.
        let remote = match active {
            Some(remote) => remote,
            None => Self::saved_remote(&p)
                .await
                .map_err(|code| format!("Для загрузки журналов VPS требуется SSH · {code}"))?,
        };
        crate::support::transcript::resume(&remote, profile, &p.id, true).await
    }

    async fn remote(&self, p: &Profile) -> Result<Remote, String> {
        {
            let mut active = locked(&self.active);
            if let Some(r) = active
                .as_ref()
                .filter(|r| r.session.proof == p.proof && !r.session.closed())
            {
                return Ok(r.clone());
            }
            *active = None;
        }
        let remote = Self::saved_remote(p).await?;
        *locked(&self.active) = Some(remote.clone());
        Ok(remote)
    }

    async fn saved_remote(p: &Profile) -> Result<Remote, String> {
        let (session, access) = Self::saved_session(p).await?;
        Remote::new(session, access.sudo_password()).await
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
mod publication;
pub(crate) use maintenance::*;
pub(crate) use publication::*;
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
    if profile.id != transport.id() || profile.can_cancel() {
        return false;
    }
    match transport {
        Transport::Private { tunnel, .. } => {
            tunnel.proof == profile.proof && tunnel.port == profile.api_port
        }
        Transport::Public { root, .. } => {
            profile.root.as_ref() == Some(root)
                && profile.phase == Phase::Active
                && profile.address() == peer.address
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

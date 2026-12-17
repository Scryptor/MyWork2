//! Восстановление только у владельца уже привязанного VPS.
//! До проверки прав в действующей базе можно открыть туннель. Для запуска
//! остановленной службы требуется повторно подтвердить владение через SSH.
use super::{
    Network, Phase, Profile, Remote, Transport, remote, resume_with, ssh, transport::Tunnel,
};
use crate::network::{Peer, fingerprint, identity_error};
use std::sync::Arc;
use zeroize::Zeroizing;

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Connected,
    Start,
}

fn action(available: bool, start: bool, fresh: bool) -> Result<Action, String> {
    if available {
        Ok(Action::Connected)
    } else if start && fresh {
        Ok(Action::Start)
    } else {
        Err("start_required".into())
    }
}

fn startable(id: &str, port: u16, current: &remote::Reply) -> Result<(), String> {
    if current.busy {
        return Err("busy".into());
    }
    if current.install_id != id || current.api_port != Some(port) {
        return Err("wrong_server".into());
    }
    match current.state.as_str() {
        "active" if matches!(current.step.as_str(), "private_ready" | "ready") => Ok(()),
        "active" => Err("check_failed".into()),
        "archived" => Err("archived".into()),
        "exporting" => Err("busy".into()),
        _ => Err("wrong_server".into()),
    }
}

pub(super) async fn available(peer: &Peer) -> Result<bool, String> {
    match tokio::time::timeout(std::time::Duration::from_secs(12), peer.verify_vps()).await {
        Ok(Ok(())) => Ok(true),
        Ok(Err(message)) if identity_error(&message) => Err("wrong_server".into()),
        Ok(Err(message)) if ssh::error_code(&message) == "host_changed" => {
            Err("host_changed".into())
        }
        Ok(Err(message)) => {
            super::diagnostics::failure("Проверка доступности", &message);
            Ok(false)
        }
        Err(_) => {
            super::diagnostics::record(true, "Проверка доступности · общий тайм-аут 12 с");
            Ok(false)
        }
    }
}

pub(super) struct Request {
    pub fresh: bool,
    pub start: bool,
    pub sudo: Zeroizing<Option<String>>,
}

impl Request {
    /// Возвращает true только после записи нового маршрута на диск.
    pub(super) async fn restore(
        self,
        net: &Network,
        peer: &Peer,
        profile: &Profile,
        session: Arc<ssh::SshSession>,
    ) -> Result<bool, String> {
        if session.proof != profile.proof || !super::owner(net.vps_dir(), peer) {
            return Err("wrong_server".into());
        }
        let tunnel = Tunnel::with_session(profile.proof.clone(), profile.api_port, session.clone());
        let candidate = Peer {
            address: profile.address(),
            pin: fingerprint(profile.proof.fingerprint.as_bytes()),
            vps: Some(Transport::Private {
                install_id: profile.id.clone(),
                tunnel: tunnel.clone(),
            }),
        };
        if profile.phase == Phase::Activating {
            // Отдельное продолжение ранее подтверждённого переноса.
            if !self.fresh || !profile.transfer {
                return Err("needs_connection".into());
            }
            let remote = Remote::new(session.clone(), self.sudo.as_ref().cloned()).await?;
            resume_with(net, Some(remote)).await?;
        } else if action(available(&candidate).await?, self.start, self.fresh)? == Action::Start {
            let remote = Remote::new(session.clone(), self.sudo.as_ref().cloned()).await?;
            let current = remote.inspect(true).await?;
            startable(&profile.id, profile.api_port, &current)?;
            // С просроченным HTTPS восстанавливаем только вход. Выдача
            // сертификата и управление прокси доступны после авторизации.
            let step = if profile.expired() {
                "start_private"
            } else {
                "start"
            };
            let reply = remote.manage(&profile.id, step).await?;
            startable(&profile.id, profile.api_port, &reply)?;
            tunnel.attach(session.clone()).await;
            if !available(&candidate).await? {
                return Err("needs_connection".into());
            }
        }
        let changed = match &peer.vps {
            Some(Transport::Private { tunnel, .. }) => {
                tunnel.attach(session).await;
                false
            }
            Some(Transport::Public { .. }) => {
                if !profile.expired() && available(peer).await? {
                    return Ok(false);
                }
                net.route_vps(candidate, profile.transfer).await?;
                true
            }
            None => return Err("denied".into()),
        };
        if changed || profile.phase == Phase::Active && profile.expired() {
            let mut profile = profile.clone();
            profile.route = Some(super::Route::Ssh);
            profile.invalidate_review();
            profile.save(net.vps_dir())?;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn stored_credentials_can_only_restore_the_connection() {
        assert_eq!(action(true, true, true), Ok(Action::Connected));
        assert_eq!(action(false, false, true), Err("start_required".into()));
        assert_eq!(action(false, true, false), Err("start_required".into()));
        assert_eq!(action(false, true, true), Ok(Action::Start));
    }
    #[test]
    fn service_start_reports_why_it_cannot_start_without_another_prompt() {
        let id = "ab".repeat(16);
        let mut reply:remote::Reply=serde_json::from_value(json!({"ok":true,"install_id":id,"step":"ready","state":"archived","api_port":8080,"public":true,"busy":false,"free_bytes":0})).unwrap();
        assert_eq!(startable(&id, 8080, &reply), Err("archived".into()));
        assert_eq!(
            startable(&"fe".repeat(16), 8080, &reply),
            Err("wrong_server".into())
        );
        reply.state = "exporting".into();
        assert_eq!(startable(&id, 8080, &reply), Err("busy".into()));
        reply.state = "active".into();
        reply.step = "verify".into();
        assert_eq!(startable(&id, 8080, &reply), Err("check_failed".into()));
    }

    #[test]
    fn service_start_requires_verified_active_installation() {
        let id = "ab".repeat(16);
        let mut reply:remote::Reply=serde_json::from_value(json!({"ok":true,"install_id":id,"step":"ready","state":"active","api_port":8080,"public":true,"busy":false,"free_bytes":0})).unwrap();
        assert!(startable(&id, 8080, &reply).is_ok());
        assert!(startable(&id, 18081, &reply).is_err());
        assert!(startable(&"aa".repeat(16), 8080, &reply).is_err());
        reply.busy = true;
        assert!(startable(&id, 8080, &reply).is_err());
        reply.busy = false;
        for state in ["staging", "exporting", "archived", "unknown"] {
            reply.state = state.into();
            assert!(startable(&id, 8080, &reply).is_err());
        }
    }
}

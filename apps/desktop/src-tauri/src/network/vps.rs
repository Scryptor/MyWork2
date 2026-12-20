use super::*;
use crate::vps::{connection_error, identity::invitation, valid_id};
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};

/// До подтверждения кода не отсылаем даже запрос без авторизации.
pub(super) async fn inspect(text: &str) -> Result<Peer, String> {
    let invite = if text.starts_with("MW1.") {
        Some(invitation(text)?)
    } else {
        None
    };
    let address = match &invite {
        Some(value) => value.address(),
        None => endpoint(text)?,
    };
    let (leaf, root) = tls::probe_chain(&address).await?;
    if let Some(root) = root {
        let pin = fingerprint(&root);
        let id = match invite {
            Some(value) if value.root_sha256.eq_ignore_ascii_case(&pin) => value.install_id,
            Some(_) => return Err(CHANGED.into()),
            None => String::new(),
        };
        return Ok(Peer {
            address,
            pin,
            vps: Some(Transport::Public {
                install_id: id,
                root,
            }),
        });
    }
    if invite.is_some() {
        return Err(CHANGED.into());
    }
    Ok(Peer {
        address,
        pin: leaf,
        vps: None,
    })
}

impl Peer {
    fn support_prefix(&self) -> String {
        match &self.vps {
            Some(vps) => format!("vps-{}-", vps.id()),
            None => format!("lan-{}-", hex::encode(self.profile())),
        }
    }

    pub(super) fn support_profile(&self, headers: &axum::http::HeaderMap) -> Option<String> {
        let mut values = headers.get_all("x-mw-support-scope").iter();
        let scope = values.next()?.to_str().ok()?;
        (valid_id(scope) && values.next().is_none())
            .then(|| format!("{}{scope}", self.support_prefix()))
    }

    pub(super) async fn finish_inspection(&mut self) -> Result<(), String> {
        if matches!(&self.vps,Some(Transport::Public{install_id,..}) if install_id.is_empty()) {
            let req = Request::get("/api/v1/server-info")
                .body(Body::empty())
                .map_err(|_| INVALID)?;
            let response = relay::send(self, req).await?;
            if !response.status().is_success() {
                return Err(INVALID.into());
            }
            let raw = tokio::time::timeout(
                std::time::Duration::from_secs(8),
                to_bytes(response.into_body(), 16384),
            )
            .await
            .map_err(|_| INVALID)?
            .map_err(|_| INVALID)?;
            let info: mw_api::ServerInfo = serde_json::from_slice(&raw).map_err(|_| INVALID)?;
            if let Some(Transport::Public { install_id, .. }) = &mut self.vps {
                *install_id = info.vps_id.filter(|s| valid_id(s)).ok_or(INVALID)?;
            }
        }
        self.verify_vps().await
    }
    pub(crate) async fn verify_vps(&self) -> Result<(), String> {
        relay::verify(self).await
    }
}

/// Держим блокировки и после записи профиля до остановки встроенного сервера.
pub(crate) struct VpsHold {
    _mode: OwnedMutexGuard<()>,
    _db: OwnedRwLockWriteGuard<()>,
}
impl Network {
    pub(crate) async fn support_profile(&self) -> Option<String> {
        if let Some(core) = &self.core {
            let _guard = core.try_hold_api_access().ok()?;
            return Some(core.support_scope());
        }
        let peer = self.vps_peer().await?;
        crate::support::known_remote(&peer.support_prefix())
    }

    pub(crate) async fn support_authorized_profile(&self, token: Option<&str>) -> Option<String> {
        if let Some(core) = &self.core {
            let _hold = core.try_hold_api_access().ok()?;
            let actor = super::local_actor(core, token.unwrap_or_default())
                .await
                .ok()?;
            core.check_support_access(&actor).ok()?;
            return Some(core.support_scope());
        }
        let token = token.filter(|s| !s.is_empty())?;
        let peer = self.vps_peer().await?;
        let profile = peer.access_profile(token).await.ok()??;
        if self.vps_peer().await?.profile() != peer.profile()
            || profile.starts_with("vps-legacy-") && !crate::vps::owner(self.vps_dir(), &peer)
        {
            return None;
        }
        Some(profile)
    }

    pub(crate) fn vps_dir(&self) -> &Path {
        &self.data
    }

    pub(crate) fn vps_core(&self) -> Result<&Core, String> {
        self.core.as_ref().ok_or_else(|| "denied".into())
    }

    pub(crate) async fn vps_peer(&self) -> Option<Peer> {
        self.state.lock().await.settings.peer.clone()
    }

    pub(crate) async fn ssh_restart_required(&self, id: &str) -> bool {
        let state = self.state.lock().await;
        let (Some((active, profile)), Some(peer)) = (&state.vps_relay, &state.settings.peer) else {
            return false;
        };
        active == id
            && matches!(&peer.vps, Some(Transport::Private { install_id, .. }) if install_id == id)
            && *profile != peer.profile()
    }

    pub(crate) async fn vps_local(
        &self,
        token: Option<&str>,
        transfer: bool,
    ) -> Result<Option<mw_core::Actor>, String> {
        let core = self.vps_core()?;
        if !transfer {
            if token.is_none()
                && core.is_open_mode().await.unwrap_or(false)
                && core.setup_required().await.unwrap_or(false)
            {
                return Ok(None);
            }
            return Err("denied".into());
        }
        let actor = core
            .authenticate(token.ok_or("missing_admin")?)
            .await
            .map_err(|_| "denied")?;
        core.check_vps_management(&actor).map_err(|_| "denied")?;
        Ok(Some(actor))
    }

    pub(crate) async fn vps_access(
        &self,
        token: Option<&str>,
        transfer: bool,
        install_id: &str,
    ) -> Result<(), String> {
        if let Some(core) = &self.core {
            if !crate::vps::local_setup_allowed(self.vps_dir(), install_id)? {
                return Err("denied".into());
            }
            let _guard = core.try_hold_api_access().map_err(|_| "busy")?;
            self.vps_local(token, transfer).await?;
            return Ok(());
        }
        let token = token.filter(|s| !s.is_empty()).ok_or("denied")?;
        let peer = self.vps_peer().await.ok_or("denied")?;
        peer.vps_rights(token, install_id).await
    }
}

impl Peer {
    pub(crate) async fn vps_rights(&self, token: &str, install_id: &str) -> Result<(), String> {
        if token.is_empty() || self.vps.as_ref().is_none_or(|v| v.id() != install_id) {
            return Err("denied".into());
        }
        let profile = self.access_profile(token).await?;
        crate::support::authorize_maintenance(profile)
    }

    async fn access_profile(&self, token: &str) -> Result<Option<String>, String> {
        let (version, scope) = relay::verified_server(self).await.map_err(|error| {
            if identity_error(&error) {
                "wrong_server"
            } else {
                connection_error(&error)
            }
        })?;
        let req = Request::get("/api/v1/vps/access")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .map_err(|_| "denied")?;
        let response = relay::send(self, req)
            .await
            .map_err(|error| connection_error(&error))?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err("denied".into());
        }
        let headers = response.headers();
        if scope.as_ref() != headers.get("x-mw-support-scope") {
            return Err("denied".into());
        }
        // Эти выпуски уже проверяли право управления VPS, но не передавали номер
        // базы. Владельцу доступны только технические события своей установки.
        if matches!(
            version.as_str(),
            "0.1.6" | "0.1.7" | "0.1.8" | "0.1.9" | "0.1.10" | "0.2.1" | "0.2.2"
        ) {
            let vps = self
                .vps
                .as_ref()
                .filter(|v| valid_id(v.id()))
                .ok_or("denied")?;
            if scope.is_some() {
                return Err("denied".into());
            }
            return Ok(Some(format!("vps-legacy-{}", vps.id())));
        }
        Ok(self.support_profile(headers))
    }
}

impl Network {
    pub(crate) async fn reserve_vps(
        &self,
        token: Option<&str>,
        transfer: bool,
    ) -> Result<VpsHold, String> {
        let mode = self.change_mode().map_err(|_| "busy")?;
        if self.vps_peer().await.is_some() {
            return Err("busy".into());
        }
        let db = self.vps_core()?.reserve_replacement().map_err(|_| "busy")?;
        self.vps_local(token, transfer).await?;
        Ok(VpsHold {
            _mode: mode,
            _db: db,
        })
    }

    /// Сначала сохраняем запрет повторного открытия SQLite на диск. При обрыве
    /// ответа после активации даже перезапуск не создаст вторую рабочую базу.
    pub(crate) async fn route_vps(&self, peer: Peer, archive: bool) -> Result<(), String> {
        let mut state = self.state.lock().await;
        let mut settings = state.settings.clone();
        let vps = peer.vps.as_ref().ok_or("invalid")?;
        if !vps.valid(&peer.address, &peer.pin)
            || settings.archived.as_ref().is_some_and(|id| id != vps.id())
        {
            return Err("wrong_server".into());
        }
        if archive {
            settings.archived = Some(vps.id().into());
        }
        settings.pins.insert(peer.address.clone(), peer.pin.clone());
        settings.host = None;
        settings.phone = None;
        settings.peer = Some(peer);
        if let Err(error) = settings.save(&self.data) {
            crate::support::network(
                true,
                format!("Не удалось сохранить настройки сети · {error}"),
            );
            // Ошибка синхронизации каталога возможна и после замены файла.
            // До отправки activate возвращаем прежний маршрут и доступ к базе.
            if let Err(restore) = state.settings.save(&self.data) {
                crate::support::network(
                    true,
                    format!("Не удалось восстановить прежние настройки сети · {restore}"),
                );
            }
            return Err(if error.kind() == std::io::ErrorKind::StorageFull {
                "no_space"
            } else {
                "save_failed"
            }
            .into());
        }
        state.settings = settings;
        Ok(())
    }
}

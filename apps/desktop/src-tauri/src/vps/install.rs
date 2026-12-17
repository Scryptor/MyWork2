//! Один процесс на окно. Потеря ответа всегда ведёт к чтению состояния на VPS.
use super::*;
use crate::network::Peer;
use mw_core::Clock;
use serde_json::json;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Owner {
    login: String,
    password: String,
    timezone: String,
}
impl Drop for Owner {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.password.zeroize();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Continuation {
    Stop,
    Connect,
    Activate,
    Refresh,
    Prepare,
    ResumeNew,
}
impl Profile {
    // Посланная команда могла завершиться и после потери связи. Доверяем
    // только согласованным журналам конкретной попытки на обеих сторонах.
    pub(super) fn continuation(&self, current: &remote::Reply, routed: bool) -> Continuation {
        use Continuation::*;
        if current.state == "empty" && current.install_id.is_empty() && self.can_cancel() && !routed
        {
            return Prepare;
        }
        if current.install_id == self.id
            && current.state == "staging"
            && current.step == "cancelled"
            && !routed
            && self.can_cancel()
        {
            return Prepare;
        }
        if current.install_id != self.id
            || (self.transfer && current.operation_id.as_deref() != Some(&self.attempt))
        {
            return Stop;
        }
        match current.state.as_str() {
            "active" if !self.transfer || (routed && !self.can_cancel()) => Connect,
            "staging" if self.phase != Phase::Active => match (self.transfer, routed) {
                (true, true) if self.phase == Phase::Activating && current.step != "cancelled" => {
                    Activate
                }
                (true, false) if current.step == "cancelled" => Prepare,
                (true, false) => Refresh,
                (false, false) => ResumeNew,
                _ => Stop,
            },
            _ => Stop,
        }
    }

    pub(super) fn private_peer(&self, r: &Remote) -> Peer {
        let tunnel =
            transport::Tunnel::with_session(self.proof.clone(), self.api_port, r.session.clone());
        Peer {
            address: self.address(),
            pin: crate::network::fingerprint(self.proof.fingerprint.as_bytes()),
            vps: Some(Transport::Private {
                install_id: self.id.clone(),
                tunnel,
            }),
        }
    }

    /// Проверка изнутри VPS не гарантирует, что провайдер разрешил подключение извне.
    pub(super) async fn publish_to(&mut self, net: &Network, r: &Remote) -> Result<(), String> {
        let request = crate::support::operation().unwrap_or_else(|| self.id.clone());
        diagnostics::attempt(&request, "Публикация HTTPS", self.publish_inner(net, r)).await
    }

    async fn publish_inner(&mut self, net: &Network, r: &Remote) -> Result<(), String> {
        let attempt = new_id()?;
        let ip = self.proof.target.ip;
        let dir = remote::directory(&attempt)?;
        let now = net
            .vps_core()
            .map(|core| core.now_utc())
            .unwrap_or_else(|_| mw_core::SystemClock.now_utc())
            .timestamp();
        if self.root.is_none() {
            if self.published {
                return Err("wrong_server".into());
            }
            let ca = identity::Authority::generate(now)?;
            let secret = Zeroizing::new(serde_json::to_string(&ca).map_err(|_| "store_locked")?);
            secrets::store_value(&self.id, &secret)
                .await
                .map_err(|_| "store_locked")?;
            self.root = Some(ca.der()?);
            self.save(net.vps_dir())?;
        }
        let secret = Zeroizing::new(
            secrets::read_value(&self.id)
                .await
                .map_err(|_| "store_locked")?,
        );
        let ca: identity::Authority = serde_json::from_str(&secret).map_err(|_| "store_locked")?;
        let root = ca.der()?;
        if self.root.as_ref() != Some(&root) {
            return Err("wrong_server".into());
        }
        r.stage(&attempt, &json!({"install_id":self.id,"ip":ip}))
            .await?;
        let csr = r.csr(&attempt).await?;
        let cert = ca
            .issue(ip, now, &csr)
            .inspect_err(|e| diagnostics::failure("Выпуск сертификата", e))?;
        diagnostics::record(
            false,
            format!(
                "Сертификат {ip} · отпечаток {} · действует до {} (Unix)",
                crate::network::fingerprint(&cert.der),
                cert.expires
            ),
        );
        for (name, data) in [("ca.crt", root), ("server.crt", cert.der)] {
            r.session
                .upload(&format!("{dir}/{name}"), identity::pem(&data).as_bytes())
                .await
                .map_err(|_| "retry")?;
        }
        let reply = r.run(&attempt, "publish").await?;
        self.update(&reply)?;
        if !reply.public {
            return Err("publish_failed".into());
        }
        let peer = self.public_peer()?;
        diagnostics::record(
            false,
            format!(
                "HTTPS с рабочего места · {} · /api/v1/server-info",
                peer.address
            ),
        );
        peer.verify_vps()
            .await
            .inspect_err(|e| diagnostics::failure("HTTPS с рабочего места", e))
            .map_err(|_| "publish_failed")?;
        diagnostics::record(false, "HTTPS с рабочего места · мастерская подтверждена");
        net.route_vps(peer, self.transfer).await?;
        self.published = true;
        self.publish = true;
        self.expires = Some(cert.expires);
        self.problem = None;
        self.save(net.vps_dir())?;
        Ok(())
    }
}

struct Installation<'a> {
    state: &'a Controller,
    net: &'a Network,
    token: Option<&'a str>,
    owner: Option<&'a Owner>,
}
impl Installation<'_> {
    fn stage(&self, p: &Profile, label: &str) -> Result<(), String> {
        diagnostics::record(false, format!("Этап {label} · попытка {}", p.attempt));
        self.state.set(self.token, p, label);
        p.save(self.net.vps_dir())?;
        self.state.check_cancel()
    }

    async fn attempt(&self, p: &mut Profile, r: &Remote) -> Result<(), String> {
        let net = self.net;
        let state = self.state;
        let mut current = r.inspect(true).await?;
        if current.busy {
            return Err("busy".into());
        }
        p.update(&current)?;
        let routed = net
            .vps_peer()
            .await
            .is_some_and(|peer| peer.vps.as_ref().is_some_and(|v| v.id() == p.id));
        let next = p.continuation(&current, routed);
        match next {
            Continuation::Stop => return Err("wrong_server".into()),
            Continuation::Connect => {
                if current.step == "verify" || !current.ok {
                    current = r.manage(&p.id, "restart").await?;
                }
            }
            Continuation::Activate => current = r.run(&p.attempt, "activate").await?,
            Continuation::ResumeNew => current = r.run(&p.attempt, "install").await?,
            Continuation::Prepare | Continuation::Refresh => {
                if next == Continuation::Refresh {
                    r.run(&p.attempt, "reset").await?;
                }
                p.attempt = new_id()?;
                p.phase = Phase::Preparing;
                self.stage(p, "preparing")?;
                let (bundle, image) = release::download(|n, total| state.bytes(n, total)).await?;
                state.check_cancel()?;
                let tz = if p.transfer {
                    net.vps_core()?.settings().timezone
                } else {
                    self.owner.ok_or("missing_admin")?.timezone.clone()
                };
                let request = json!({"install_id":p.id,"operation_id":p.attempt,
                "mode":if p.transfer{"transfer"}else{"new"},"version":mw_domain::product_version(),
                "postgres":bundle.postgres,"sha256":bundle.sha256,"timezone":tz,
                "login":self.owner.map(|o|o.login.as_str())});
                r.stage(&p.attempt, &request).await?;
                let dir = remote::directory(&p.attempt)?;
                state.bytes(0, bundle.size);
                r.session
                    .upload_file(&format!("{dir}/image.tar.gz"), image.path())
                    .await
                    .map_err(|_| "retry")?;
                state.bytes(bundle.size, bundle.size);
                state.check_cancel()?;
                net.vps_access(self.token, p.transfer, &p.id).await?;
                if !p.transfer {
                    let owner = self.owner.ok_or("missing_admin")?;
                    r.session
                        .upload(&format!("{dir}/admin.password"), owner.password.as_bytes())
                        .await
                        .map_err(|_| "retry")?;
                    current = r.run(&p.attempt, "install").await?;
                } else {
                    let prepared = r.run(&p.attempt, "prepare").await?;
                    p.update(&prepared)?;
                    if prepared.state != "staging"
                        || prepared.operation_id.as_deref() != Some(&p.attempt)
                    {
                        return Err("wrong_server".into());
                    }
                    p.phase = Phase::Staging;
                    self.stage(p, "transferring")?;
                    self.transfer(p, r).await?;
                    current = r.run(&p.attempt, "activate").await?;
                }
            }
        }
        if current.state != "active"
            || (p.transfer && current.operation_id.as_deref() != Some(&p.attempt))
        {
            return Err("check_failed".into());
        }
        p.update(&current)?;
        state.set(self.token, p, "checking");
        let private = p.private_peer(r);
        private
            .verify_vps()
            .await
            .inspect_err(|e| diagnostics::failure("Проверка мастерской по SSH", e))
            .map_err(|_| "ssh_forwarding")?;
        if !p.transfer && locked(&state.hold).is_none() {
            *locked(&state.hold) = Some(net.reserve_vps(self.token, false).await?);
        }
        net.route_vps(private, p.transfer).await?;
        p.phase = Phase::Active;
        p.problem = None;
        p.save(net.vps_dir())?;
        diagnostics::activated(p.transfer);
        if p.publish
            && let Err(error) = p.publish_to(net, r).await
        {
            // Доступ владельца по SSH остаётся. Повторно переносить данные не требуется.
            diagnostics::failure(
                "Публикация не выполнена · ранее проверен доступ по SSH",
                &error,
            );
            p.problem = Some(error);
            p.save(net.vps_dir())?;
        }
        Ok(())
    }

    async fn transfer(&self, p: &mut Profile, r: &Remote) -> Result<(), String> {
        let core = self.net.vps_core()?;
        let warm = {
            let _guard = core.try_hold_api_access().map_err(|_| "busy")?;
            let actor = self
                .net
                .vps_local(self.token, true)
                .await?
                .ok_or("denied")?;
            let temp = tempfile::tempdir_in(self.net.vps_dir())
                .inspect_err(|e| diagnostics::failure("Временная папка", e))
                .map_err(|_| "no_space")?;
            let copy = temp.path().join("source");
            let estimate = core
                .export_workshop(&actor, &copy)
                .await
                .inspect_err(|e| diagnostics::failure("Подготовка переноса", e))
                .map_err(|_| "transfer_failed")?;
            r.warm(&p.attempt, &copy, |bytes| {
                self.state.bytes(bytes, estimate.bytes);
                self.state.check_cancel()
            })
            .await?
        };
        self.state.check_cancel()?;
        let hold = self.net.reserve_vps(self.token, true).await?;
        let actor = self
            .net
            .vps_local(self.token, true)
            .await?
            .ok_or("denied")?;
        let source = tempfile::tempdir_in(self.net.vps_dir())
            .inspect_err(|e| diagnostics::failure("Временная папка", e))
            .map_err(|_| "no_space")?;
        let folder = source.path().join("transfer");
        let report = core
            .export_workshop(&actor, &folder)
            .await
            .inspect_err(|e| diagnostics::failure("Подготовка переноса", e))
            .map_err(|_| "transfer_failed")?;
        let size = folder
            .join("mywork.db")
            .metadata()
            .inspect_err(|e| diagnostics::failure("Подготовка переноса", e))
            .map_err(|_| "transfer_failed")?
            .len()
            + report.bytes;
        if p.free_bytes
            .is_none_or(|free| free < size.saturating_mul(4))
        {
            return Err("no_space".into());
        }
        self.state.check_cancel()?;
        r.send_tree(&p.attempt, &folder, warm, |sent| {
            self.state.bytes(sent, size.max(sent));
            self.state.check_cancel()
        })
        .await?;
        self.stage(p, "checking")?;
        let checked = r.run(&p.attempt, "install").await?;
        checked
            .check_transfer(&p.id, &p.attempt, &report)
            .inspect_err(|e| diagnostics::failure("Сверка отчёта переноса", e))?;
        diagnostics::record(
            false,
            format!(
                "Перенос · отчёт проверен · {} файлов · {} байт",
                report.files, report.bytes
            ),
        );
        self.state.check_cancel()?;
        self.net.vps_local(self.token, true).await?;
        // После этой границы никакого автоматического возврата к старым данным.
        // До отправки activate на диск уже записан адрес закрытого канала.
        p.phase = Phase::Activating;
        p.save(self.net.vps_dir())?;
        if let Err(error) = self.net.route_vps(p.private_peer(r), true).await {
            p.phase = Phase::Staging;
            return Err(error);
        }
        *locked(&self.state.hold) = Some(hold);
        Ok(())
    }

    async fn run(&self, p: &mut Profile) {
        let mut last = String::from("retry");
        for (index, delay) in [0, 5, 15, 60].into_iter().enumerate() {
            if delay > 0 {
                tokio::time::sleep(Duration::from_secs(delay)).await;
                if self.state.check_cancel().is_err() {
                    last = "cancelled".into();
                    break;
                }
            }
            let answer = diagnostics::attempt(
                &p.id.clone(),
                &format!("Установка №{}", index + 1),
                async {
                    let remote = self.state.remote(p).await?;
                    self.attempt(p, &remote).await
                },
            )
            .await;
            match answer {
                Ok(()) => {
                    self.state.set(self.token, p, "ready");
                    return;
                }
                Err(e) => {
                    last = e;
                    if !matches!(
                        last.as_str(),
                        "retry" | "busy" | "ssh_unreachable" | "ssh_forwarding"
                    ) {
                        break;
                    }
                    if last != "busy" {
                        *locked(&self.state.active) = None;
                    }
                    if !p.remembered && last != "busy" {
                        break;
                    }
                }
            }
        }
        p.problem = Some(last);
        if p.save(self.net.vps_dir()).is_err() {
            p.problem = Some("no_space".into());
        }
        self.state.set(self.token, p, "paused");
    }
}

impl Controller {
    pub(super) fn begin(
        self: &Arc<Self>,
        net: Arc<Network>,
        mut profile: Profile,
        token: Option<String>,
        owner: Option<Owner>,
        guard: tokio::sync::OwnedMutexGuard<()>,
    ) -> Result<Status, String> {
        self.cancelled.store(false, Ordering::Release);
        profile.begin();
        profile.save(net.vps_dir())?;
        let status = self.set(token.as_deref(), &profile, "preparing");
        let state = self.clone();
        tauri::async_runtime::spawn(async move {
            let _guard = guard;
            let install = Installation {
                state: &state,
                net: &net,
                token: token.as_deref(),
                owner: owner.as_ref(),
            };
            crate::support::setup_attempt(&profile.id.clone(), install.run(&mut profile)).await;
        });
        Ok(status)
    }
}

impl Owner {
    pub fn validate(&self) -> Result<(), String> {
        if self.login.trim().is_empty()
            || self.login.chars().any(char::is_control)
            || self.password.is_empty()
            || self.password.len() > 4094
            || self.password.contains(['\n', '\r', '\0'])
            || self.timezone.is_empty()
            || self.timezone.len() > 128
        {
            return Err("invalid".into());
        }
        Ok(())
    }
}

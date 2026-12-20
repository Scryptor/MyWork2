//! Изменение доступа коллег не переключает маршрут владельца и не запускает перенос.
use super::inspection::Endpoint;
use super::*;
use mw_core::Clock;
use serde_json::json;
use tauri::State;

impl Profile {
    pub(super) fn invalidate_review(&mut self) {
        if let Some(h) = &mut self.https {
            h.revision = None;
        }
        self.published = false;
        self.workstation = Workstation::Unchecked;
    }

    pub(super) fn accept_diagnosis(&mut self, reply: remote::Reply) -> Result<(), String> {
        self.accept_report(reply, None, true)
    }

    pub(super) fn accept_preflight(&mut self, reply: remote::Reply) -> Result<(), String> {
        self.accept_report(reply, None, false)
    }

    pub(super) fn accept_https_reply(
        &mut self,
        reply: remote::Reply,
        direct_renewal: Option<&str>,
    ) -> Result<(), String> {
        self.accept_report(reply, direct_renewal, false)
    }

    fn accept_report(
        &mut self,
        reply: remote::Reply,
        direct_renewal: Option<&str>,
        show_history: bool,
    ) -> Result<(), String> {
        self.invalidate_review();
        if reply.busy {
            return Err("busy".into());
        }
        if !reply.ok {
            let code = remote::error_code(reply.error.as_deref().unwrap_or_default());
            if let Some(issue) = reply.issue {
                self.failure(code, issue);
            }
            if let Some(h) = reply.https
                && reply.install_id == self.id
            {
                self.https = Some(Box::new(h));
                self.invalidate_review();
            }
            return Err(code.into());
        }
        let report = reply.inspection.as_ref().ok_or("outdated")?;
        let h = reply.https.as_ref().ok_or("outdated")?;
        if reply.state != "active"
            || reply.install_id != self.id
            || reply.version.is_none()
            || h.revision().is_none()
            || h.proxy != report.proxy
            || report.http_port != Some(self.api_port)
            || !matches!(
                (
                    reply.public,
                    h.proxy.as_str(),
                    h.status.as_str(),
                    h.local.as_str()
                ),
                (false, "none", "off", "unchecked")
                    | (true, "legacy", "confirmed", "ok" | "failed")
                    | (true, "container", "confirmed" | "pending", "ok" | "failed")
            )
        {
            return Err("check_failed".into());
        }
        self.update(&reply)?;
        // Ответ publish или confirm мог потеряться уже после записи на VPS.
        // Только прямой ответ старого установщика на продление можно связать
        // с командой без номера. При повторном осмотре номер обязателен.
        let publication_id = match (h.proxy.as_str(), h.publication_id.as_deref()) {
            ("legacy", None) => direct_renewal,
            (_, id) => id,
        };
        if h.status == "off" {
            self.expires = None;
            self.expected_certificate = None;
        } else if let Some(expected) = &self.expected_certificate
            && publication_id == Some(expected.publication_id.as_str())
            && (h.proxy != "legacy" || h.local == "ok" && h.rollback == "none")
            && h.endpoint().as_ref() == Some(&expected.endpoint)
            && h.ca_sha256.as_ref() == Some(&expected.ca_sha256)
            && matches!(h.status.as_str(), "pending" | "confirmed")
        {
            self.expires = Some(expected.expires);
            self.expected_certificate = None;
        }
        if let Some(issue) = h.issue.clone().or_else(|| h.rollback_issue.clone()) {
            if !show_history && h.local != "failed" {
                // Сохранённый отказ предыдущей публикации остаётся в h.issue.
                // При изменении не назначаем ему номер текущего запроса.
                issue.history("Проверка");
            } else {
                self.report_failure("publish_failed", issue, h.local != "failed");
            }
        }
        Ok(())
    }

    fn confirmed_off(&self) -> bool {
        self.https.as_ref().is_some_and(|h| {
            h.status == "off"
                && h.revision().is_some()
                && h.issue.is_none()
                && h.rollback_issue.is_none()
                && matches!(h.rollback.as_str(), "none" | "ok")
        })
    }

    pub(super) fn auto_confirm(&self, action: Action) -> bool {
        matches!(action, Action::Publish | Action::Allow)
            && self.https.as_ref().is_some_and(|h| h.deadline.is_none())
            && self.actions().contains(&"confirm")
    }

    async fn authority(
        &mut self,
        net: &Network,
        action: Action,
    ) -> Result<identity::Authority, String> {
        if self.root.is_none() {
            if action != Action::Publish || self.published {
                return Err("wrong_server".into());
            }
            let ca = identity::Authority::generate(mw_core::SystemClock.now_utc().timestamp())?;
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
        if self.root.as_ref() != Some(&ca.der()?) {
            return Err("wrong_server".into());
        }
        Ok(ca)
    }

    async fn sign(
        &mut self,
        r: &Remote,
        attempt: &str,
        ca: identity::Authority,
    ) -> Result<i64, String> {
        let dir = remote::directory(attempt)?;
        let ip = self.proof.target.ip;
        let csr = r.csr(attempt).await.inspect_err(|e| {
            self.failure(e, Issue::client("certificate", "csr", &self.address()))
        })?;
        let cert = ca
            .issue(ip, mw_core::SystemClock.now_utc().timestamp(), &csr)
            .inspect_err(|e| {
                self.failure(
                    e,
                    Issue::client("certificate", "signature", &self.address()),
                )
            })?;
        diagnostics::record(
            false,
            format!(
                "Сертификат {ip} · отпечаток {} · действует до {} (Unix)",
                crate::network::fingerprint(&cert.der),
                cert.expires
            ),
        );
        for (name, data) in [("ca.crt", ca.der()?), ("server.crt", cert.der)] {
            r.session
                .upload(&format!("{dir}/{name}"), identity::pem(&data).as_bytes())
                .await
                .map_err(|_| "retry")?;
        }
        Ok(cert.expires)
    }
}

pub(super) struct Publication<'a> {
    pub state: &'a Controller,
    pub net: &'a Network,
    pub token: Option<&'a str>,
    pub remote: &'a Remote,
}

impl Publication<'_> {
    /// До перехода на сервер допустимо только завершить согласованную при
    /// установке публикацию. Новый выбор требует входа в действующую базу.
    async fn authorize(&self, p: &mut Profile, action: Action) -> Result<(), String> {
        let peer = self.net.vps_peer().await.ok_or("denied")?;
        let data = self.net.vps_dir();
        let saved = Profile::read(data)?.ok_or("denied")?;
        if p.phase != Phase::Active
            || saved.id != p.id
            || saved.proof != p.proof
            || self.remote.session.proof != p.proof
            || !owner(data, &peer)
            || saved.api_port != p.api_port
        {
            return Err("denied".into());
        }
        p.route = Some(if matches!(peer.vps, Some(Transport::Private { .. })) {
            Route::Ssh
        } else {
            Route::Https
        });
        let private = p.private_peer(self.remote);
        if self.net.vps_core().is_ok() {
            if !matches!(action, Action::Publish | Action::Confirm)
                || !p.publish
                || p.approval.is_none()
                || saved.endpoint != p.endpoint
                || p.endpoint.is_none()
                || action == Action::Confirm
                    && p.https.as_ref().and_then(|h| h.endpoint()) != p.endpoint
            {
                return Err("denied".into());
            }
            self.state.status_job(self.net, self.token, &p.id).await?;
            private.verify_vps().await.map_err(|_| "ssh_forwarding")?;
        } else if let Some(token) = self.token {
            private.vps_rights(token, &p.id).await?;
        } else {
            return Err("denied".into());
        }
        p.ssh_checked = true;
        Ok(())
    }

    async fn check_workstation(&self, p: &mut Profile) {
        p.test_workstation().await;
        if (p.workstation == Workstation::Ok
            && p.https
                .as_ref()
                .is_some_and(|h| h.issue.is_none() && h.rollback_issue.is_none()))
            || p.problem.as_deref() == Some("retry") && p.confirmed_off()
        {
            p.problem = None;
            p.issue = None;
        }
    }

    async fn diagnose(&self, p: &mut Profile, kind: Action) -> Result<(), String> {
        let id = new_id()?;
        self.remote
            .stage(&id, &json!({"install_id":p.id,"operation_id":id}))
            .await?;
        let reply = self.remote.temporary(&id, "diagnose").await?;
        if kind == Action::Diagnose {
            p.accept_diagnosis(reply)?;
        } else {
            p.accept_preflight(reply)?;
        }
        self.check_workstation(p).await;
        Ok(())
    }

    /// После обрыва неизвестно, успел ли установщик выполнить команду.
    /// Канал команды мог закрыться при рабочем SSH. Возвращаемся в тот же сеанс
    /// или подключаемся по закреплённому ключу и один раз читаем состояние.
    async fn recover(&self, p: &mut Profile, kind: Action) -> Result<(), String> {
        p.ssh_checked = false;
        let remote = self.state.remote(p).await?;
        let fresh = Publication {
            state: self.state,
            net: self.net,
            token: self.token,
            remote: &remote,
        };
        fresh.authorize(p, kind).await?;
        if let Some(Transport::Private { tunnel, .. }) =
            self.net.vps_peer().await.and_then(|peer| peer.vps)
        {
            tunnel.attach(remote.session.clone()).await;
        }
        crate::support::transcript::reconnected(&remote, &p.id).await;
        fresh.diagnose(p, kind).await
    }

    async fn apply(
        &self,
        p: &mut Profile,
        kind: Action,
        endpoint: &Endpoint,
    ) -> Result<(), String> {
        p.check_target(kind, endpoint)?;
        // Миграция требует действующего ключа центра для дальнейшего продления,
        // хотя на сервере оставляем прежнюю цепочку.
        let ca = if matches!(kind, Action::Publish | Action::Migrate | Action::Renew) {
            Some(p.authority(self.net, kind).await?)
        } else {
            None
        };
        let attempt = new_id()?;
        let request = p.change_request(kind, endpoint, &attempt)?;
        self.remote.stage(&attempt, &request).await?;
        let expires = if let Some(ca) = ca
            && kind != Action::Migrate
        {
            Some(p.sign(self.remote, &attempt, ca).await?)
        } else {
            None
        };
        self.authorize(p, kind).await?;
        let command = kind.command()?;
        diagnostics::record(
            false,
            format!(
                "{command} · {}:{} · интерфейс {} · источник {} · операция {attempt}",
                endpoint.ip, endpoint.https_port, endpoint.bind, endpoint.source
            ),
        );
        // Потеря ответа после отправки не должна оставить старое приглашение.
        p.invalidate_review();
        p.problem = Some("retry".into());
        p.issue = None;
        if let Some(id) = crate::support::operation() {
            p.link_attempt(&id);
        }
        if let Some(expires) = expires {
            p.expected_certificate = Some(Box::new(ExpectedCertificate {
                publication_id: attempt.clone(),
                endpoint: endpoint.clone(),
                ca_sha256: p.root_hash().ok_or("wrong_server")?,
                expires,
            }));
        }
        p.save(self.net.vps_dir())?;
        let reply = self.remote.temporary(&attempt, command).await?;
        let renewal = (kind == Action::Renew).then_some(attempt.as_str());
        p.accept_https_reply(reply, renewal)?;
        self.check_workstation(p).await;
        let h = p.https.as_ref().ok_or("check_failed")?;
        if kind == Action::Cancel {
            if h.status != "off" && !(h.proxy == "legacy" && h.status == "confirmed") {
                return Err("check_failed".into());
            }
        } else if h.endpoint().as_ref() != Some(endpoint)
            || matches!(kind, Action::Publish | Action::Migrate)
                && (h.status != "pending" || h.publication_id.as_deref() != Some(&attempt))
            || matches!(kind, Action::Renew | Action::Confirm) && h.status != "confirmed"
            || kind == Action::Allow && (h.status != "pending" || h.rule != "owned")
        {
            return Err("wrong_server".into());
        }
        if expires.is_some() && p.expected_certificate.is_some() {
            return Err("wrong_server".into());
        }
        if h.issue.is_none() && h.rollback_issue.is_none() && p.workstation != Workstation::Failed {
            p.problem = None;
            p.issue = None;
        }
        Ok(())
    }

    async fn execute(
        &self,
        p: &mut Profile,
        selection: Selection,
        review: Option<Review>,
    ) -> Result<(), String> {
        let Selection {
            kind,
            review_id,
            endpoint,
        } = selection;
        if self.net.vps_core().is_ok()
            && (kind != Action::Publish || review_id.is_some() || endpoint != p.endpoint)
        {
            return Err("denied".into());
        }
        self.authorize(p, kind).await?;
        if kind == Action::OpenSsh {
            Review::consume(
                review,
                self.token,
                p,
                review_id.as_deref().ok_or("invalid")?,
                kind.name(),
            )?;
            self.net
                .route_vps(p.private_peer(self.remote), p.transfer)
                .await?;
            p.route = Some(Route::Ssh);
            p.ssh_restart_required = self.net.ssh_restart_required(&p.id).await;
            return Ok(());
        }
        self.diagnose(p, kind).await?;
        if let Some(id) = review_id {
            Review::consume(review, self.token, p, &id, kind.name())?;
        }
        if kind == Action::Diagnose {
            diagnostics::record(
                false,
                "Выбрана проверка · изменение публикации и правил UFW не запрашивалось",
            );
            return Ok(());
        }
        let endpoint = endpoint
            .or_else(|| p.https.as_ref()?.endpoint())
            .ok_or("invalid")?;
        self.apply(p, kind, &endpoint).await?;
        if p.auto_confirm(kind) {
            self.apply(p, Action::Confirm, &endpoint).await?;
        }
        Ok(())
    }

    pub(super) async fn run(
        &self,
        p: &mut Profile,
        selection: Selection,
        review: Option<Review>,
    ) -> Result<(), String> {
        let kind = selection.kind;
        let port = selection.endpoint.as_ref().map(|e| e.https_port);
        let previous = p.support_id.clone();
        let request = crate::support::operation().unwrap_or_else(|| p.id.clone());
        diagnostics::record(
            false,
            format!(
                "HTTPS · {} · установка {} · предыдущая попытка {}",
                kind.name(),
                p.id,
                previous.as_deref().unwrap_or("—")
            ),
        );
        p.ssh_checked = false;
        let result = Box::pin(self.execute(p, selection, review)).await;
        if let Err(error) = &result {
            if error == "denied" || error == "invalid" {
                p.invalidate_review();
                p.save(self.net.vps_dir())?;
                return result;
            }
            let mut cause = p
                .issue
                .as_deref()
                .filter(|_| p.support_id.as_deref() == Some(&request))
                .cloned()
                .unwrap_or_else(|| Issue::client(kind.name(), error, &p.address()));
            if matches!(error.as_str(), "occupied" | "outdated")
                && p.https.as_ref().and_then(|h| h.revision()).is_some()
                && p.inspection.is_some()
            {
                if error == "occupied" {
                    cause = Issue::client("port", "occupied", "https");
                    cause.expected = port.map(|n| n.to_string());
                    cause.actual = p
                        .inspection
                        .as_ref()
                        .and_then(|i| i.https_port)
                        .map(|n| n.to_string());
                    p.failure("publish_failed", cause);
                } else {
                    p.failure(
                        "check_failed",
                        Issue::client("approval", "changed", "https"),
                    );
                }
                p.save(self.net.vps_dir())?;
                return Ok(());
            }
            p.invalidate_review();
            if p.ssh_checked && error == "retry" {
                match Box::pin(self.recover(p, kind)).await {
                    Ok(())
                        if kind == Action::Diagnose
                            || kind == Action::Cancel && p.confirmed_off() =>
                    {
                        if kind == Action::Cancel {
                            cause.record("Ответ на отмену потерян, отключение HTTPS подтверждено");
                        }
                        if p.issue.is_none() {
                            p.link_attempt(&request);
                        }
                        p.save(self.net.vps_dir())?;
                        return Ok(());
                    }
                    Ok(()) => {}
                    Err(recovery) => {
                        diagnostics::failure("Проверка результата после разрыва SSH", &recovery);
                        p.invalidate_review();
                        p.failure(error, cause);
                        p.save(self.net.vps_dir())?;
                        return Err(recovery);
                    }
                }
            }
            p.failure(error, cause);
        }
        if kind != Action::OpenSsh && (p.issue.is_none() || p.support_id.is_none()) {
            p.link_attempt(&request);
        }
        p.save(self.net.vps_dir())?;
        result
    }
}

impl Controller {
    /// Предложение перестаёт действовать до повторного осмотра.
    /// Опрос из второго окна не должен вернуть приглашение от прежней проверки.
    pub(super) fn begin_check(
        &self,
        token: Option<&str>,
        p: &mut Profile,
        net: &Network,
        action: Action,
    ) -> Result<Option<Review>, String> {
        let review = locked(&self.review).take();
        if action != Action::OpenSsh {
            p.invalidate_review();
        }
        self.set(token, p, "ready");
        p.save(net.vps_dir())?;
        Ok(review)
    }

    pub(super) async fn access_https(
        &self,
        net: &Network,
        token: Option<&str>,
        id: &str,
        selection: Selection,
    ) -> Result<Status, String> {
        let work = self.https_inner(net, token, id, selection);
        if net.vps_core().is_ok() {
            work.await
        } else {
            crate::support::maintenance_as(id, token, work).await
        }
    }

    async fn https_inner(
        &self,
        net: &Network,
        token: Option<&str>,
        id: &str,
        selection: Selection,
    ) -> Result<Status, String> {
        let _task = self.task.try_lock().map_err(|_| "busy")?;
        let _mode = if locked(&self.hold).is_none() {
            Some(net.change_mode().map_err(|_| "busy")?)
        } else {
            None
        };
        let mut p = self.job(net, token, id).await?;
        if p.phase != Phase::Active {
            return Err("busy".into());
        }
        diagnostics::remember_profile(&p);
        let review = self.begin_check(token, &mut p, net, selection.kind)?;
        let remote = self.remote(&p).await?;
        let access = Publication {
            state: self,
            net,
            token,
            remote: &remote,
        };
        let result = access.run(&mut p, selection, review).await;
        if let Err(code) = &result {
            if matches!(code.as_str(), "denied" | "invalid" | "wrong_server") || !p.ssh_checked {
                self.set(token, &p, "ready");
                return Err(code.clone());
            }
            diagnostics::failure("Проверка HTTPS", code);
        }
        if let Err(code) = self.job(net, token, id).await {
            p.invalidate_review();
            self.set(token, &p, "ready");
            p.save(net.vps_dir())?;
            return Err(code);
        }
        self.offer(token, &p)
    }
}

#[tauri::command]
pub(crate) async fn vps_https(
    net: State<'_, Arc<Network>>,
    state: State<'_, Arc<Controller>>,
    token: Option<String>,
    operation_id: String,
    support_id: Option<String>,
    action: Selection,
) -> Result<Status, String> {
    if net.vps_core().is_ok() {
        return Err("denied".into());
    }
    let request = support_id.filter(|s| valid_id(s)).unwrap_or(new_id()?);
    let work = diagnostics::https_attempt(
        &request,
        "Доступ коллег",
        action.kind,
        state.access_https(&net, token.as_deref(), &operation_id, action),
    );
    crate::support::maintenance_as(&operation_id, token.as_deref(), work).await
}

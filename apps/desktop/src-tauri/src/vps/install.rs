//! Один процесс на окно. Потеря ответа всегда ведёт к чтению состояния на VPS.
use super::*;
use crate::network::Peer;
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
        if current.state == "empty"
            && current.install_id.is_empty()
            && !current.public
            && current.operation_id.is_none()
            && self.reset_attempt.is_none()
            && self.phase == Phase::Preparing
            && !routed
        {
            return Prepare;
        }
        if current.state == "active"
            && current.install_id == self.id
            && (!self.transfer
                || routed
                    && !self.can_cancel()
                    && current.operation_id.as_deref() == Some(&self.attempt))
        {
            return Connect;
        }
        if !self.matches_staging(current) {
            return Stop;
        }
        match (self.transfer, routed) {
            (true, true) if self.phase == Phase::Activating => Activate,
            (true, false) if self.can_cancel() && current.step == "cancelled" => Prepare,
            (true, false) if self.can_cancel() => Refresh,
            (false, false) if self.can_cancel() => ResumeNew,
            _ => Stop,
        }
    }

    pub(super) fn private_peer(&self, r: &Remote) -> Peer {
        self.private_route(r.session.clone())
    }

    pub(super) fn private_route(&self, session: Arc<ssh::SshSession>) -> Peer {
        let tunnel = transport::Tunnel::with_session(self.proof.clone(), self.api_port, session);
        self.tunnel_peer(tunnel)
    }

    pub(super) fn saved_route(&self) -> Peer {
        self.tunnel_peer(transport::Tunnel::new(self.proof.clone(), self.api_port))
    }

    fn tunnel_peer(&self, tunnel: transport::Tunnel) -> Peer {
        Peer {
            address: self.address(),
            pin: crate::network::fingerprint(self.proof.fingerprint.as_bytes()),
            vps: Some(Transport::Private {
                install_id: self.id.clone(),
                tunnel,
            }),
        }
    }

    pub(super) fn staging_problem(
        &self,
        reply: &remote::Reply,
    ) -> Option<(&'static str, Option<Issue>)> {
        if reply.busy {
            return Some(("busy", None));
        }
        if !self.matches_staging(reply) {
            return Some(("wrong_server", None));
        }
        // После удачного inspect сервер всё ещё передаёт ошибку из status.json.
        // У нового отказа собственный этап и ресурс, его пропускать нельзя.
        let prior = !reply.ok
            && reply.issue.as_ref().is_some_and(|i| {
                i.source == "server"
                    && i.stage == reply.step
                    && i.resource == "staging"
                    && Some(i.code.as_str()) == reply.error.as_deref()
            });
        if !prior && (!reply.ok || reply.issue.is_some() || reply.error.is_some()) {
            return Some((
                remote::error_code(reply.error.as_deref().unwrap_or_default()),
                reply.issue.clone(),
            ));
        }
        let Some(report) = reply.inspection.as_ref().filter(|i| i.version == 1) else {
            return Some(("outdated", None));
        };
        if let Some(approval) = self.approval.as_ref()
            && let Some(issue) = report.staging_port_issue(approval)
            // После сверки переноса запускаем закрытый сервер. Перед публикацией
            // заново сверим выбранный адрес, без согласия не подставляем другой.
            && !(self.phase == Phase::Activating && issue.resource == "https")
        {
            issue.record("Повторный осмотр");
            return Some(("publish_failed", Some(issue)));
        }
        if !report.can_finish_setup(self.approval.as_ref()) {
            return Some(("check_failed", None));
        }
        None
    }

    /// Между проверкой в мастере и командой продолжения порт мог занять другой процесс.
    /// Сервер повторяет эту проверку под блокировкой непосредственно перед записью.
    pub(super) async fn recheck_staging(
        &mut self,
        r: &Remote,
        current: &remote::Reply,
    ) -> Result<(), String> {
        if let Some(issue) = &self.issue {
            issue.record("Предыдущий отказ");
        }
        let reply = r.inspect(false).await?;
        if !reply.busy && (reply.operation_id != current.operation_id || reply.step != current.step)
        {
            return Err("wrong_server".into());
        }
        if let Some((problem, issue)) = self.staging_problem(&reply) {
            if let Some(issue) = issue {
                self.failure(problem, issue);
                self.failure_target = Some(FailureTarget::Staging);
                self.inspection = reply.inspection.map(Box::new);
            }
            return Err(problem.into());
        }
        Ok(())
    }

    pub(super) async fn renumber(
        &mut self,
        remote: &Remote,
        previous: Option<String>,
    ) -> Result<(), String> {
        let next = new_id()?;
        remote.discard(&self.attempt, true).await;
        if let Some(old) = self.reset_attempt.as_deref() {
            remote.discard(old, true).await;
        }
        self.reset_attempt = previous;
        self.attempt = next;
        self.phase = Phase::Preparing;
        Ok(())
    }

    pub(super) async fn install_step(
        &mut self,
        remote: &Remote,
        step: &'static str,
    ) -> Result<remote::Reply, String> {
        let reply = remote.call(&self.attempt, step).await?;
        self.record_install_failure(&reply);
        reply.success()
    }

    pub(super) fn record_install_failure(&mut self, reply: &remote::Reply) {
        let Some(issue) = reply.issue.as_ref().filter(|_| !reply.ok && !reply.busy) else {
            return;
        };
        self.failure(
            remote::error_code(reply.error.as_deref().unwrap_or_default()),
            issue.clone(),
        );
        self.inspection = reply.inspection.clone().map(Box::new);
        self.failure_target = None;
        if issue.source == "server"
            && matches!(
                issue.stage.as_str(),
                "port" | "ownership" | "approval" | "docker" | "disk"
            )
        {
            self.failure_target = if self.phase == Phase::Preparing
                && self.reset_attempt.is_none()
                && reply.state == "empty"
                && !reply.public
                && reply.install_id.is_empty()
            {
                Some(super::FailureTarget::Empty)
            } else if self.matches_staging(reply) {
                Some(super::FailureTarget::Staging)
            } else {
                None
            };
        }
    }
}

struct Installation<'a> {
    state: &'a Controller,
    net: &'a Network,
    token: Option<&'a str>,
    owner: Option<&'a Owner>,
}
impl Installation<'_> {
    async fn check_source(&self, transfer: bool) -> Result<(), String> {
        self.state.check_cancel()?;
        self.net.vps_local(self.token, transfer).await.map(|_| ())
    }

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
        if current.state == "empty" && p.approval.is_none() {
            return Err("outdated".into());
        }
        let routed = match net.vps_peer().await {
            Some(peer) if owner(net.vps_dir(), &peer) => true,
            Some(_) => return Err("wrong_server".into()),
            None => false,
        };
        let next = p.continuation(&current, routed);
        if next != Continuation::Stop {
            p.update(&current)?;
        }
        if current.state == "staging" && next != Continuation::Stop && p.approval.is_some() {
            p.recheck_staging(r, &current).await?;
        }
        if matches!(
            next,
            Continuation::Prepare | Continuation::Refresh | Continuation::ResumeNew
        ) {
            self.check_source(p.transfer).await?;
        }
        match next {
            Continuation::Stop => return Err("wrong_server".into()),
            Continuation::Connect => {
                if current.step == "verify" || !current.ok {
                    current = r.manage(&p.id, "restart").await?;
                }
            }
            Continuation::Activate => current = p.install_step(r, "activate").await?,
            Continuation::ResumeNew => current = p.install_step(r, "install").await?,
            Continuation::Prepare | Continuation::Refresh => {
                if next == Continuation::Refresh {
                    current = p.install_step(r, "reset").await?;
                    if !p.matches_staging(&current)
                        || current.step != "cancelled"
                        || current.operation_id.as_deref() != Some(&p.attempt)
                    {
                        return Err("wrong_server".into());
                    }
                }
                p.renumber(r, current.operation_id.clone()).await?;
                self.stage(p, "preparing")?;
                let (bundle, image) = release::download(|n, total| state.bytes(n, total)).await?;
                state.check_cancel()?;
                let tz = if p.transfer {
                    net.vps_core()?.settings().timezone
                } else {
                    self.owner.ok_or("missing_admin")?.timezone.clone()
                };
                let mut request = json!({"install_id":p.id,"operation_id":p.attempt,
                "mode":if p.transfer{"transfer"}else{"new"},"version":mw_domain::product_version(),
                "postgres":bundle.postgres,"sha256":bundle.sha256,"timezone":tz,
                "login":self.owner.map(|o|o.login.as_str())});
                if let Some(previous) = &p.reset_attempt {
                    request["previous_operation_id"] = json!(previous);
                }
                if let Some(approval) = &p.approval {
                    request["approval"] = json!(approval);
                }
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
                    net.vps_access(self.token, p.transfer, &p.id).await?;
                    current = p.install_step(r, "install").await?;
                } else {
                    let prepared = p.install_step(r, "prepare").await?;
                    if !p.matches_staging(&prepared)
                        || prepared.step != "database"
                        || prepared.operation_id.as_deref() != Some(&p.attempt)
                    {
                        return Err("wrong_server".into());
                    }
                    p.reset_attempt = None;
                    p.update(&prepared)?;
                    p.phase = Phase::Staging;
                    self.stage(p, "transferring")?;
                    self.transfer(p, r).await?;
                    current = p.install_step(r, "activate").await?;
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
        p.route = Some(Route::Ssh);
        p.ssh_checked = true;
        p.problem = None;
        p.issue = None;
        p.save(net.vps_dir())?;
        diagnostics::activated(p.transfer);
        if p.publish
            && let Some(endpoint) = p.endpoint.clone()
        {
            let access = publication::Publication {
                state,
                net,
                remote: r,
                token: self.token,
            };
            let selection = Selection {
                kind: Action::Publish,
                endpoint: Some(endpoint),
                review_id: None,
            };
            let request = new_id()?;
            if let Err(error) = diagnostics::https_attempt(
                &request,
                "Публикация HTTPS",
                Action::Publish,
                async {
                    access.run(p, selection, None).await?;
                    Ok(p.status("ready"))
                },
            )
            .await
            {
                // SSH остаётся выбранным даже при проверенном доступе коллег.
                diagnostics::failure(
                    "Публикация не выполнена · ранее проверен доступ по SSH",
                    &error,
                );
                p.problem = Some(error);
                p.link_attempt(&request);
                p.save(net.vps_dir())?;
            }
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
        self.check_source(true).await?;
        let checked = p.install_step(r, "install").await?;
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
                if let Err(error) = p.begin().and_then(|_| p.save(self.net.vps_dir())) {
                    last = error;
                    break;
                }
                self.state.set(self.token, p, "preparing");
            }
            let Some(request) = p.support_id.clone() else {
                last = "invalid".into();
                break;
            };
            let answer =
                diagnostics::attempt(&request, &format!("Установка №{}", index + 1), async {
                    diagnostics::link(p);
                    let remote = self.state.remote(p).await?;
                    crate::support::transcript::reconnected(&remote, &p.id).await;
                    self.attempt(p, &remote).await
                })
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
        let saved = if last == "cancelled" {
            diagnostics::cancelled(p, self.net.vps_dir()).await
        } else {
            p.problem = Some(last);
            p.save(self.net.vps_dir())
        };
        if let Err(problem) = saved {
            p.problem = Some(problem);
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
        profile.begin()?;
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

#[cfg(test)]
#[tokio::test]
#[allow(clippy::unwrap_used)]
async fn vps_retries_after_refusal_and_restart_have_distinct_linked_support_ids() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    let state = Controller::default();
    let mut profile = Profile::new(
        ssh::HostProof {
            target: ssh::SshTarget {
                ip: "192.0.2.44".parse().unwrap(),
                port: 22,
                login: "tester".into(),
            },
            fingerprint: "SHA256:expected".into(),
        },
        false,
        false,
    )
    .unwrap();
    let recovery_id = profile.attempt.clone();
    profile.support_id = Some("de".repeat(16));
    for _ in 0..2 {
        let previous = profile.support_id.clone().unwrap();
        profile.begin().unwrap();
        profile.save(data).unwrap();
        let installation = Installation {
            state: &state,
            net: &net,
            token: None,
            owner: None,
        };
        let events = diagnostics::capture(installation.run(&mut profile)).await;
        let status = locked(&state.progress).as_ref().unwrap().1.clone();
        assert_eq!(status.stage, "paused");
        assert_eq!(status.problem.as_deref(), Some("needs_connection"));
        let current = status.support_id.unwrap();
        assert_ne!(current, profile.id);
        assert_ne!(current, previous);
        assert_eq!(status.previous_support_id.as_ref(), Some(&previous));
        assert!(valid_id(&current));
        assert!(events.iter().any(|(_, text)| text.contains(&previous)
            && text.contains(&current)
            && text.contains(&profile.id)));
        profile = Profile::read(data).unwrap().unwrap();
        assert_eq!(profile.support_id, Some(current));
        assert_eq!(profile.attempt, recovery_id);
    }
}

#[cfg(test)]
#[tokio::test]
#[allow(clippy::unwrap_used)]
async fn vps_rechecks_a_revoked_setup_session_during_transfer_and_retry() {
    for (_, db) in mw_db::testing::all_backends().await {
        let temp = tempfile::tempdir().unwrap();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        mw_server::create_admin(&core, "admin", "Администратор", "пример-пароля")
            .await
            .unwrap();
        let token = core
            .login("admin", "пример-пароля", "перенос")
            .await
            .unwrap()
            .token;
        let net = Network::start(
            temp.path(),
            temp.path(),
            Some(core.clone()),
            crate::network::Settings::default(),
        )
        .await;
        let state = Controller::default();
        let install = Installation {
            state: &state,
            net: &net,
            token: Some(&token),
            owner: None,
        };
        install.check_source(true).await.unwrap();
        core.logout(&token).await.unwrap();
        assert_eq!(install.check_source(true).await, Err("denied".into()));
        assert!(install.check_source(false).await.is_err());
    }
}

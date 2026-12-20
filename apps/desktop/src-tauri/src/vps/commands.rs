//! Замкнутый набор команд Tauri. Ни одна из них не принимает текст команды или путь на VPS.
use super::*;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

type Manager<'a> = State<'a, Arc<Controller>>;
type Net<'a> = State<'a, Arc<Network>>;
#[derive(Serialize)]
pub(crate) struct Probe {
    operation_id: String,
    fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_fingerprint: Option<String>,
    known: bool,
    remembered: bool,
}
#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Login {
    Password { password: String },
    KeyFile { passphrase: Option<String> },
    Agent { fingerprint: String },
    Saved { passphrase: Option<String> },
}
#[derive(Serialize)]
pub(crate) struct Preflight {
    system: &'static str,
    transfer_bytes: Option<u64>,
    free_bytes: u64,
    remembered: bool,
    return_issue: Option<&'static str>,
    status: Option<Status>,
    inspection: Option<Inspection>,
    issue: Option<Issue>,
    support_id: String,
    problem: Option<String>,
    review_id: Option<String>,
    actions: Vec<&'static str>,
}

fn check_fingerprint(expected: Option<&str>, observed: &str) -> Result<(), String> {
    if let Some(expected) = expected
        && expected != observed
    {
        diagnostics::record(
            true,
            format!("SSH · ожидался ключ {expected}, получен {observed}"),
        );
        return Err("host_changed".into());
    }
    Ok(())
}

impl Controller {
    fn reject_host(&self, token: Option<&str>, id: &str, request: &str, error: &str) {
        if !matches!(error, "host_changed" | "host_unknown") {
            return;
        }
        self.retire_stale_review(token, id, None);
        if let Some((key, view)) = locked(&self.progress).as_mut()
            && *key == session_key(token)
            && view.operation_id == id
            && view.stage == "ready"
        {
            view.invalidate_review();
            view.problem = Some(error.into());
            view.issue = None;
            view.inspection = None;
            view.https = None;
            view.previous_support_id = view.support_id.replace(request.into());
        }
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn vps_probe(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    target: ssh::SshTarget,
    transfer: bool,
    publish: bool,
    profile_id: Option<String>,
    support_id: Option<String>,
) -> Result<Probe, String> {
    let scope = profile_id.clone().filter(|_| net.vps_core().is_err());
    let work = async {
        let _task = state.task.try_lock().map_err(|_| "busy")?;
        let mut old = Profile::read(net.vps_dir())?
            .filter(|p| p.phase != Phase::Active || net.vps_core().is_err());
        let replaced = old
            .as_ref()
            .filter(|p| p.remembered)
            .map(|p| (p.id.clone(), p.proof.clone()));
        let other_setup = old.as_ref().is_some_and(|p| {
            p.phase == Phase::Pending && p.transfer != transfer && net.vps_core().is_ok()
        });
        if let Some(p) = &mut old
            && !other_setup
        {
            *p = state.job(&net, token.as_deref(), &p.id).await?;
            if p.can_cancel()
                && (p.transfer != transfer || p.problem.as_deref() == Some("setup_superseded"))
            {
                return Err("setup_superseded".into());
            }
            if p.verify_staging() && profile_id.as_deref() != Some(&p.id)
                || p.proof.target.ip != target.ip && !p.can_cancel()
            {
                return Err("wrong_server".into());
            }
        } else {
            net.vps_access(token.as_deref(), transfer, "").await?;
        }
        if old
            .as_ref()
            .is_some_and(|p| p.phase == Phase::Active && profile_id.as_deref() != Some(&p.id))
        {
            return Err("denied".into());
        }
        let same = old.as_ref().filter(|p| p.proof.target.ip == target.ip);
        let id = match same.filter(|_| !other_setup) {
            Some(p) => p.id.clone(),
            None => new_id()?,
        };
        let request = diagnostics::request_id(support_id.as_deref(), &id);
        let probe = diagnostics::attempt(request, "Проверка узла", async {
            let proof = ssh::probe_host(target)
                .await
                .map_err(|e| ssh::error_code(&e))?;
            let checked = check_fingerprint(
                same.map(|p| p.proof.fingerprint.as_str()),
                &proof.fingerprint,
            );
            if same.is_none_or(|p| p.phase != Phase::Pending) {
                checked?;
            }
            if request != id {
                diagnostics::record(false, format!("Проверка SSH · профиль {id}"));
                crate::support::vps(
                    &id,
                    false,
                    format!(
                        "Получен ключ SSH · запрос {request} · {}",
                        proof.fingerprint
                    ),
                );
            }
            Ok(proof)
        });
        let proof = if profile_id.is_none() {
            crate::support::setup_attempt(same.map_or(request, |p| p.id.as_str()), probe).await?
        } else {
            probe
                .await
                .inspect_err(|error| state.reject_host(token.as_deref(), &id, request, error))?
        };
        let previous_fingerprint = same
            .filter(|p| p.proof.fingerprint != proof.fingerprint)
            .map(|p| p.proof.fingerprint.clone());
        let same = same.filter(|_| !other_setup && previous_fingerprint.is_none());
        let known = same.is_some();
        let mut profile = match same {
            Some(p) => p.clone(),
            None => Profile::new(proof.clone(), transfer, publish)?,
        };
        if previous_fingerprint.is_none() {
            profile.id = id;
        }
        profile.remembered &= profile.proof == proof;
        profile.proof = proof;
        let existing = profile.editing(profile_id.as_deref());
        if profile_id.is_some() && !existing {
            return Err("wrong_server".into());
        }
        if profile.can_cancel() && !existing && profile.approval.is_none() {
            profile.publish = publish;
        }
        let result = Probe {
            operation_id: profile.id.clone(),
            fingerprint: profile.proof.fingerprint.clone(),
            previous_fingerprint,
            known,
            remembered: profile.remembered,
        };
        *state.draft.lock().await = Some(Draft {
            profile,
            replaced,
            pending_login: None,
            existing,
            key: None,
            session: session_key(token.as_deref()),
            connection: None,
            review_id: None,
        });
        Ok(result)
    };
    if let Some(id) = scope {
        crate::support::maintenance_as(&id, token.as_deref(), work).await
    } else {
        work.await
    }
}

#[tauri::command]
pub(crate) async fn vps_choose_key(
    app: AppHandle,
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<Option<String>, String> {
    let mut draft = state.draft.lock().await;
    let d = draft.as_mut().ok_or("denied")?;
    d.check(&net, token.as_deref(), &operation_id).await?;
    d.key = None;
    let selected = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Выберите закрытый ключ OpenSSH")
            .blocking_pick_file()
    })
    .await
    .map_err(|_| "key_invalid")?;
    let Some(file) = selected else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|_| "key_invalid")?;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pub"))
    {
        return Err("key_public".into());
    }
    let name = path
        .file_name()
        .ok_or("key_invalid")?
        .to_string_lossy()
        .into_owned();
    keys::needs_passphrase(&path)
        .await
        .map_err(|_| "key_invalid")?;
    d.key = Some(path);
    Ok(Some(name))
}

#[tauri::command]
pub(crate) async fn vps_keys(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<Vec<String>, String> {
    let guard = state.draft.lock().await;
    guard
        .as_ref()
        .ok_or("denied")?
        .check(&net, token.as_deref(), &operation_id)
        .await?;
    agent::fingerprints()
        .await
        .map_err(|_| "agent_unavailable".into())
}

impl Draft {
    pub(super) async fn confirm_login(&self, remote: &Remote) -> Result<(), String> {
        let id = &self.profile.id;
        let proof = &self.profile.proof;
        if remote.session.proof != *proof {
            return Err("wrong_server".into());
        }
        let result = match &self.pending_login {
            None => return Ok(()),
            Some(secrets::Pending::Login(value)) => {
                secrets::save_encoded(id, proof, value.clone()).await
            }
            Some(secrets::Pending::Managed(sudo)) => {
                let key = keys::enroll(id, proof, &remote.session)
                    .await
                    .map_err(|_| "key_enrollment")?;
                secrets::save(id, proof, &key, sudo.as_ref().map(|s| s.as_str())).await
            }
        };
        result
            .inspect_err(|e| diagnostics::failure("Сохранение доступа SSH", e))
            .map_err(|_| "store_locked".into())
    }

    pub(super) async fn retire_previous(&self) {
        let Some((id, old)) = &self.replaced else {
            return;
        };
        let result = if *id == self.profile.id {
            secrets::retire_login(&self.profile, old).await
        } else {
            secrets::forget(id, old).await
        };
        if let Err(error) = result {
            diagnostics::failure("Не удалось удалить прежнюю запись SSH и sudo", &error);
        }
    }

    // После ошибки записи профиля повторно читаем указатель. Запись могла
    // состояться до ошибки синхронизации каталога.
    async fn discard_unlinked(&self, data: &std::path::Path) {
        if self.pending_login.is_some()
            && let Ok(saved) = Profile::read(data)
            && saved.is_none_or(|p| p.id != self.profile.id || p.proof != self.profile.proof)
            && let Err(error) = secrets::delete_login(&self.profile.id, &self.profile.proof).await
        {
            diagnostics::failure("Не удалось удалить неподтверждённую запись SSH", &error);
        }
    }

    async fn credential(&self, login: Login) -> Result<secrets::Access, String> {
        use keys::Credential;
        let ssh = match login {
            Login::Password { password } if !password.is_empty() => Credential::Password(password),
            Login::KeyFile { passphrase } => Credential::KeyFile {
                path: self.key.clone().ok_or("key_invalid")?,
                passphrase,
            },
            Login::Agent { fingerprint } => Credential::Agent { fingerprint },
            Login::Saved { passphrase } if self.profile.remembered => {
                let mut saved = secrets::load_access(&self.profile.id, &self.profile.proof)
                    .await
                    .map_err(secrets::login_error)?;
                saved.ssh = saved.ssh.with_passphrase(passphrase);
                return Ok(saved);
            }
            _ => return Err("invalid".into()),
        };
        Ok(secrets::Access { ssh, sudo: None })
    }
}

async fn return_issue(
    auth: &keys::Credential,
    saved: bool,
    needs_sudo: bool,
) -> Option<&'static str> {
    if !saved {
        return Some("needs_connection");
    }
    if let keys::Credential::KeyFile { path, .. } | keys::Credential::SavedKeyFile { path, .. } =
        auth
        && keys::needs_passphrase(path).await.unwrap_or(true)
    {
        return Some("key_locked");
    }
    needs_sudo.then_some("sudo_required")
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn vps_check(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
    credential: Login,
    remember: bool,
    managed_key: bool,
    sudo_password: Option<String>,
    support_id: Option<String>,
    remember_sudo: Option<bool>,
) -> Result<Preflight, String> {
    let scope = Some(operation_id.clone()).filter(|_| net.vps_core().is_err());
    let work = async {
        let _task = state.task.try_lock().map_err(|_| "busy")?;
        let mut guard = state.draft.lock().await;
        let d = guard.as_mut().ok_or("denied")?;
        d.check(&net, token.as_deref(), &operation_id).await?;
        let initial = !d.existing;
        let request = diagnostics::request_id(support_id.as_deref(), &operation_id);
        let check = diagnostics::attempt(request, "Проверка VPS", async {
            let d = guard.as_mut().ok_or("denied")?;
            d.connection = None;
            d.review_id = None;
            d.pending_login = None;
            let access = d.credential(credential).await?;
            // При повторе со старой записью сохраняем прежнее согласие только
            // для того же пароля. Введённый заново пароль требует нового выбора.
            let keep_sudo = remember
                && remember_sudo.unwrap_or(access.sudo.is_some() && sudo_password.is_none());
            let sudo_password = sudo_password.or_else(|| access.sudo_password());
            let auth = access.ssh;
            let proof = &d.profile.proof;
            let session = Arc::new(
                ssh::connect(proof, &auth)
                    .await
                    .map_err(|e| ssh::error_code(&e))
                    .inspect_err(|error| {
                        state.reject_host(token.as_deref(), &operation_id, request, error)
                    })?,
            );
            session
                .check_sftp()
                .await
                .inspect_err(|e| diagnostics::failure("SFTP", e))
                .map_err(|_| "sftp_unavailable")?;
            diagnostics::record(false, "Сеанс SFTP открыт и закрыт");
            let remote = Remote::new(session, sudo_password).await?;
            let reply = remote.inspect(false).await?;
            d.check(&net, token.as_deref(), &operation_id).await?;
            let mut view = Preflight {
                system: "Ubuntu Server 24.04 LTS x86_64",
                transfer_bytes: None,
                free_bytes: reply.free_bytes,
                remembered: false,
                return_issue: None,
                status: None,
                inspection: reply.inspection.clone(),
                issue: reply.issue.clone(),
                support_id: request.into(),
                problem: None,
                review_id: None,
                actions: Vec::new(),
            };
            // До завершения всех проверок не превращаем черновик в установленный профиль.
            let mut profile = d.profile.clone();
            // Повторная проверка ранее пустой цели требует нового согласия.
            let adopted = !d.existing && !profile.can_reinspect() && profile.adopt_server(&reply);
            let existing = d.existing || adopted;
            let existing_active = existing && profile.phase == Phase::Active;
            let staging = if adopted {
                reply.state == "staging"
            } else {
                profile.verify_staging()
            };
            // Первый маршрут переноса записывает только Installation::transfer,
            // пока исходная база закрыта для записи.
            if profile.phase == Phase::Activating
                && net
                    .vps_peer()
                    .await
                    .is_none_or(|peer| !owner(net.vps_dir(), &peer))
            {
                return Err("wrong_server".into());
            }
            if staging || adopted {
                if let Some(issue) = &profile.issue {
                    issue.history("Предыдущий отказ");
                }
                let saved = state.job(&net, token.as_deref(), &operation_id).await?;
                if !adopted && !saved.verify_staging()
                    || saved.phase != d.profile.phase
                    || saved.attempt != profile.attempt
                    || saved.reset_attempt != profile.reset_attempt
                {
                    return Err("wrong_server".into());
                }
            }
            let previous_failure = existing
                && !existing_active
                && reply.prior_failure("inspect")
                && (profile.matches_staging(&reply)
                    || !profile.transfer
                        && reply.state == "active"
                        && reply.install_id == profile.id);
            let problem = if staging {
                if existing {
                    profile.staging_problem(&reply).map(|(code, issue)| {
                        view.issue = issue;
                        code
                    })
                } else {
                    Some("wrong_server")
                }
            } else if reply.busy {
                Some("busy")
            } else if !(reply.ok
                || previous_failure
                || existing_active && reply.state == "active" && reply.install_id == profile.id)
            {
                Some(remote::error_code(
                    reply.error.as_deref().unwrap_or_default(),
                ))
            } else if reply.state != "empty" && reply.install_id != profile.id {
                Some("occupied")
            } else if reply.state == "empty" && !profile.can_cancel() {
                Some("wrong_server")
            } else if !existing && reply.state != "empty" {
                Some("occupied")
            } else if reply.inspection.as_ref().is_none_or(|i| i.version != 1) {
                Some("outdated")
            } else {
                None
            };
            if let Some(code) = problem {
                view.problem = Some(code.into());
                diagnostics::failure("Осмотр VPS", &code);
                return Ok(view);
            }
            let report = reply.inspection.as_ref().ok_or("outdated")?;
            if !existing {
                report.approval()?;
                profile.update(&reply)?;
                profile.reset_attempt = None;
            } else if existing_active {
                // Старый ответ inspect может нести прошлый отказ публикации.
                // Проверяем рабочую мастерскую, не меняя маршрут владельца.
                if reply.api_port != Some(profile.api_port) || reply.state != "active" {
                    return Err("wrong_server".into());
                }
                let private = profile.private_peer(&remote);
                if net.vps_core().is_ok() {
                    private.verify_vps().await.map_err(|_| "ssh_forwarding")?;
                } else {
                    private
                        .vps_rights(token.as_deref().ok_or("denied")?, &operation_id)
                        .await?;
                }
                profile.ssh_checked = true;
            }
            let transfer_bytes = if !existing && profile.transfer {
                let actor = net
                    .vps_local(token.as_deref(), true)
                    .await?
                    .ok_or("denied")?;
                let estimate = net
                    .vps_core()?
                    .workshop_estimate(&actor)
                    .await
                    .map_err(|_| "transfer_failed")?;
                if estimate.saturating_mul(4) > reply.free_bytes {
                    let mut issue = Issue::client("disk", "insufficient", "/var/lib/mywork-vps");
                    issue.expected = Some(estimate.saturating_mul(4).to_string());
                    issue.actual = Some(reply.free_bytes.to_string());
                    issue.record("Перенос");
                    view.issue = Some(issue);
                    view.problem = Some("no_space".into());
                    view.transfer_bytes = Some(estimate);
                    return Ok(view);
                }
                Some(estimate)
            } else {
                None
            };
            d.check(&net, token.as_deref(), &operation_id).await?;
            if managed_key && (!remember || !matches!(auth, keys::Credential::Password(_))) {
                return Err("invalid".into());
            }
            // У создаваемого ключа уже нет пароля SSH для повторного входа.
            let separate_sudo = remote.sudo_password().filter(|password| {
                managed_key || !matches!(&auth, keys::Credential::Password(ssh) if ssh == password)
            });
            let saved_sudo = separate_sudo.filter(|_| keep_sudo);
            d.pending_login = if managed_key {
                Some(secrets::Pending::Managed(
                    saved_sudo.map(|s| Zeroizing::new(s.to_owned())),
                ))
            } else if remember {
                let value = secrets::encode(&auth, saved_sudo)
                    .await
                    .map_err(secrets::login_error)?;
                Some(secrets::Pending::Login(value))
            } else {
                None
            };
            // Смена SSH у действующей мастерской подтверждается здесь, новая
            // установка — только после согласия с результатами осмотра.
            if existing {
                d.confirm_login(&remote).await?;
            }
            view.return_issue =
                return_issue(&auth, remember, separate_sudo.is_some() && !keep_sudo).await;
            let method = if managed_key {
                keys::AuthMethod::ManagedKey
            } else {
                auth.method()
            };
            let storage = match (remember, existing) {
                (false, _) => "только этот сеанс",
                (true, false) => "ожидает подтверждения установки",
                (true, true) => "сохранён",
            };
            diagnostics::record(
                false,
                format!(
                    "Доступ для возврата · вход {method:?} · {storage} · sudo требовал пароль {} · согласие на отдельный пароль {} · ограничение {}",
                    remote.sudo_password().is_some(),
                    saved_sudo.is_some(),
                    view.return_issue.unwrap_or("нет")
                ),
            );
            profile.remembered = remember;
            view.transfer_bytes = transfer_bytes;
            view.remembered = remember;
            if existing {
                let active = profile.phase == Phase::Active;
                if !profile.can_cancel()
                    && profile.route != Some(Route::Https)
                    && let Err(error) = net
                        .route_vps(profile.private_peer(&remote), profile.transfer)
                        .await
                {
                    d.discard_unlinked(net.vps_dir()).await;
                    return Err(error);
                }
                if staging || adopted {
                    if staging
                        && profile.phase == Phase::Preparing
                        && profile.reset_attempt.is_none()
                    {
                        profile.phase = Phase::Staging;
                    }
                    profile.failure_target = None;
                }
                if !active && profile.failure_target.is_none() {
                    profile.issue = None;
                    profile.problem = None;
                }
                profile.inspection = Some(Box::new(report.clone()));
                *locked(&state.review) = None;
                if let Err(error) = profile.save(net.vps_dir()) {
                    d.discard_unlinked(net.vps_dir()).await;
                    return Err(error);
                }
                d.profile = profile;
                d.retire_previous().await;
                *locked(&state.active) = Some(remote);
                let status = state.set(
                    token.as_deref(),
                    &d.profile,
                    if active { "ready" } else { "paused" },
                );
                view.actions = status.actions.clone();
                view.issue = status.issue.as_deref().cloned();
                view.status = Some(status);
                *guard = None;
            } else {
                let review = new_id()?;
                profile.link_attempt(request);
                d.profile = profile;
                d.review_id = Some(review.clone());
                d.connection = Some(remote);
                view.review_id = Some(review);
                view.actions.push("install");
                if report.can_publish() {
                    view.actions.push("publish");
                }
            }
            Ok(view)
        });
        if initial {
            crate::support::setup_attempt(&operation_id, check).await
        } else {
            check.await
        }
    };
    if let Some(id) = scope {
        crate::support::maintenance_as(&id, token.as_deref(), work).await
    } else {
        work.await
    }
}

#[tauri::command]
pub(crate) async fn vps_status(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
) -> Result<Option<Status>, String> {
    let Some(mut p) = Profile::read(net.vps_dir())? else {
        return Ok(None);
    };
    if p.phase == Phase::Pending
        || (p.phase == Phase::Active && net.vps_core().is_ok() && locked(&state.hold).is_none())
    {
        return Ok(None);
    }
    // Эксклюзивный снимок временно закрывает обычные запросы. Для опроса
    // доступ проверяем непосредственно в исходной мастерской.
    if state.task.try_lock().is_err() && net.vps_core().is_ok() {
        net.vps_local(token.as_deref(), p.transfer).await?;
    } else {
        p = state.status_job(&net, token.as_deref(), &p.id).await?;
    }
    if p.problem.as_deref() != Some("setup_superseded")
        && let Some((key, status)) = locked(&state.progress).as_ref()
        && key == &session_key(token.as_deref())
        && p.id == status.operation_id
        && p.ssh_restart_required == status.ssh_restart_required
    {
        return Ok(Some(p.check_expiry(status.clone())));
    }
    let mut status = p.status(if p.phase == Phase::Active {
        "ready"
    } else {
        "paused"
    });
    if net.vps_core().is_ok() {
        status.actions.clear();
    }
    Ok(Some(status))
}

#[tauri::command]
pub(crate) async fn vps_connect(
    app: AppHandle,
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<(), String> {
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let p = state
        .status_job(&net, token.as_deref(), &operation_id)
        .await?;
    if p.phase != Phase::Active {
        return Err("busy".into());
    }
    let peer = net.vps_peer().await.ok_or("needs_connection")?;
    if peer.vps.as_ref().is_none_or(|v| v.id() != p.id) {
        return Err("wrong_server".into());
    }
    diagnostics::attempt(&p.id, "Подключение", peer.verify_vps())
        .await
        .map_err(|error| connection_error(&error))?;
    crate::system::restart_app(app);
    Ok(())
}

#[tauri::command]
pub(crate) async fn vps_cancel(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<Option<Status>, String> {
    let mut guard = state.draft.lock().await;
    if let Some(d) = guard.as_ref()
        && d.profile.id == operation_id
    {
        if d.session != session_key(token.as_deref()) {
            return Err("denied".into());
        }
        *guard = None;
        return Ok(None);
    }
    let p = state.job(&net, token.as_deref(), &operation_id).await?;
    if !p.can_cancel() {
        return Err("archived".into());
    }
    state.cancelled.store(true, Ordering::Release);
    if let Ok(task) = state.task.try_lock() {
        state
            .finish_cancel(&net, token.as_deref(), &operation_id, task)
            .await?;
        return Ok(None);
    }
    Ok(Some(p.status("checking")))
}

impl Controller {
    pub(super) async fn finish_cancel(
        &self,
        net: &Network,
        token: Option<&str>,
        id: &str,
        _task: tokio::sync::MutexGuard<'_, ()>,
    ) -> Result<(), String> {
        // Пока ждали блокировку, установка могла уже записать маршрут.
        let mut p = self.job(net, token, id).await?;
        if !p.can_cancel() {
            return Err("archived".into());
        }
        *locked(&self.progress) = None;
        p.phase = Phase::Pending;
        diagnostics::cancelled(&mut p, net.vps_dir()).await
    }
}

#[tauri::command]
pub(crate) async fn vps_forget(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
    support_id: Option<String>,
) -> Result<Option<Status>, String> {
    let request = support_id.filter(|s| valid_id(s)).unwrap_or(new_id()?);
    let work = diagnostics::attempt(&request, "Удаление реквизитов SSH", async {
        let _task = state.task.try_lock().map_err(|_| "busy")?;
        let mut p = state.job(&net, token.as_deref(), &operation_id).await?;
        if !p.published || p.expired() || p.phase != Phase::Active {
            return Err("needs_connection".into());
        }
        secrets::forget(&p.id, &p.proof)
            .await
            .map_err(|_| "store_locked")?;
        *locked(&state.active) = None;
        *state.draft.lock().await = None;
        p.remembered = false;
        p.save(net.vps_dir())?;
        Ok(Some(state.set(token.as_deref(), &p, "ready")))
    });
    crate::support::maintenance(work).await
}

#[tauri::command]
pub(crate) async fn vps_install(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
    owner: Option<install::Owner>,
    approval: inspection::InstallChoice,
) -> Result<Status, String> {
    let guard = state.task.clone().try_lock_owned().map_err(|_| "busy")?;
    let mut slot = state.draft.lock().await;
    let d = slot.as_mut().ok_or("denied")?;
    d.check(&net, token.as_deref(), &operation_id).await?;
    if d.existing || !d.profile.can_cancel() || d.profile.transfer == owner.is_some() {
        return Err("invalid".into());
    }
    if let Some(person) = &owner {
        person.validate()?;
    }
    if d.review_id.as_deref() != Some(&approval.review_id) {
        return Err("denied".into());
    }
    d.profile.approve(approval.install_docker, approval.https)?;
    let remote = d.connection.as_ref().ok_or("check_failed")?;
    let commit = crate::support::scope(&operation_id, async {
        d.confirm_login(remote).await?;
        if d.profile.remembered {
            diagnostics::success("Доступ SSH сохранён после подтверждения установки".to_owned());
        }
        *locked(&state.active) = Some(remote.clone());
        let status =
            state
                .inner()
                .begin(net.inner().clone(), d.profile.clone(), token, owner, guard);
        match status {
            Ok(view) => {
                d.retire_previous().await;
                Ok(view)
            }
            Err(error) => {
                *locked(&state.active) = None;
                d.discard_unlinked(net.vps_dir()).await;
                Err(error)
            }
        }
    });
    let status = crate::support::setup_attempt(&operation_id, commit).await?;
    *slot = None;
    Ok(status)
}

#[tauri::command]
pub(crate) async fn vps_resume(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<Status, String> {
    let guard = state.task.clone().try_lock_owned().map_err(|_| "busy")?;
    let p = state.job(&net, token.as_deref(), &operation_id).await?;
    if p.problem.as_deref() == Some("setup_superseded") {
        return Err("setup_superseded".into());
    }
    if p.phase == Phase::Active {
        return Ok(p.status("ready"));
    }
    if p.can_reinspect() || p.verify_staging() {
        // Прежнее согласие больше не соответствует проверенным условиям.
        return Err("outdated".into());
    }
    state
        .inner()
        .begin(net.inner().clone(), p, token, None, guard)
}

fn saved_workshop(net: &Network) -> Option<Profile> {
    net.vps_core().ok()?;
    Profile::read(net.vps_dir())
        .ok()?
        .filter(|p| p.phase == Phase::Active && !p.transfer)
}

pub(crate) fn saved_address(net: &Network) -> Option<String> {
    saved_workshop(net).map(|p| p.proof.target.ip.to_string())
}

impl Controller {
    pub(super) async fn reopen(&self, net: &Network) -> Result<(), String> {
        use crate::network::UpdateMode;
        match net.update_mode().await {
            UpdateMode::Host => return Err("busy".into()),
            UpdateMode::Client => return Err("denied".into()),
            UpdateMode::Local => {}
        }
        let profile = saved_workshop(net).ok_or("denied")?;
        // Меняется только адрес рабочего места. Вход в MyWork выполняется заново.
        net.route_vps(profile.saved_route(), false).await
    }
}

#[tauri::command]
pub(crate) async fn vps_reopen(
    app: AppHandle,
    net: Net<'_>,
    state: Manager<'_>,
) -> Result<(), String> {
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let _mode = net.change_mode().map_err(|_| "busy")?;
    state.reopen(&net).await?;
    crate::system::restart_app(app);
    Ok(())
}

#[tauri::command]
pub(crate) async fn vps_unlock(
    app: AppHandle,
    password: Option<String>,
    passphrase: Option<String>,
    file: bool,
    start: bool,
    sudo_password: Option<String>,
    support_id: Option<String>,
) -> Result<(), String> {
    use tauri::Manager as _;
    let net = app.state::<Arc<Network>>();
    let state = app.state::<Arc<Controller>>();
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let _mode = net.change_mode().map_err(|_| "busy")?;
    let peer = net.vps_peer().await.ok_or("denied")?;
    if !owner(net.vps_dir(), &peer) || net.vps_core().is_ok() {
        return Err("denied".into());
    }
    let profile = Profile::read(net.vps_dir())?.ok_or("denied")?;
    let id = profile.id.clone();
    let recovery = format!("unlock-{id}");
    crate::support::setup_attempt(
        &recovery,
        diagnostics::attempt(
            diagnostics::request_id(support_id.as_deref(), &id),
            "Восстановление соединения",
            async {
                if matches!(peer.vps, Some(Transport::Public { .. }))
                    && !profile.expired()
                    && reconnect::available(&peer).await?
                {
                    return Ok(());
                }
                let fresh = file || password.is_some();
                if password
                    .as_ref()
                    .is_some_and(|s| s.is_empty() || file || passphrase.is_some())
                    || (!fresh && (start || sudo_password.is_some()))
                {
                    return Err("invalid".into());
                }
                let auth = if file {
                    let picker = app.clone();
                    let path = tokio::task::spawn_blocking(move || {
                        picker
                            .dialog()
                            .file()
                            .set_title("Выберите закрытый ключ OpenSSH")
                            .blocking_pick_file()
                    })
                    .await
                    .map_err(|_| "key_invalid")?
                    .ok_or("cancelled")?
                    .into_path()
                    .map_err(|_| "key_invalid")?;
                    keys::Credential::KeyFile { path, passphrase }
                } else if let Some(pass) = password {
                    keys::Credential::Password(pass)
                } else {
                    if !profile.remembered {
                        return Err("needs_connection".into());
                    }
                    secrets::load(&profile.id, &profile.proof)
                        .await
                        .map_err(secrets::login_error)?
                        .with_passphrase(passphrase)
                };
                let session = Arc::new(
                    ssh::connect(&profile.proof, &auth)
                        .await
                        .map_err(|e| ssh::error_code(&e))?,
                );
                let sudo = sudo_password.or_else(|| match &auth {
                    keys::Credential::Password(password) if fresh => Some(password.clone()),
                    _ => None,
                });
                let request = reconnect::Request {
                    fresh,
                    start,
                    sudo: Zeroizing::new(sudo),
                };
                let changed = request.restore(&net, &peer, &profile, session).await?;
                if changed || profile.expired() {
                    *locked(&state.review) = None;
                    *locked(&state.progress) = None;
                }
                if changed {
                    crate::system::restart_app(app.clone());
                }
                Ok(())
            },
        ),
    )
    .await
}

#[cfg(test)]
#[tokio::test]
async fn probe_keeps_both_public_fingerprints_and_the_request_id() {
    let id = "11".repeat(16);
    let request = "22".repeat(16);
    assert_eq!(diagnostics::request_id(Some("invalid"), &id), id);
    let events = diagnostics::capture(async {
        let result =
            diagnostics::attempt(diagnostics::request_id(Some(&request), &id), "SSH", async {
                assert_eq!(
                    crate::support::operation().as_deref(),
                    Some(request.as_str())
                );
                check_fingerprint(Some("SHA256:expected"), "SHA256:observed")
            })
            .await;
        assert_eq!(result, Err("host_changed".into()));
    })
    .await;
    assert!(events.iter().any(|(failed, text)| *failed
        && text.contains("SHA256:expected")
        && text.contains("SHA256:observed")));
}

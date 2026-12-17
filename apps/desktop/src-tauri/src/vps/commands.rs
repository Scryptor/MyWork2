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
    status: Option<Status>,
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
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let old = Profile::read(net.vps_dir())?
        .filter(|p| p.phase != Phase::Active || net.vps_core().is_err());
    if let Some(p) = &old {
        state.job(&net, token.as_deref(), &p.id).await?;
        if p.proof.target.ip != target.ip && !p.can_cancel() {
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
    let id = match same {
        Some(p) => p.id.clone(),
        None => new_id()?,
    };
    let request = diagnostics::request_id(support_id.as_deref(), &id);
    let probe = diagnostics::attempt(request, "Проверка узла", async {
        let proof = ssh::probe_host(target)
            .await
            .map_err(|e| ssh::error_code(&e))?;
        check_fingerprint(
            same.map(|p| p.proof.fingerprint.as_str()),
            &proof.fingerprint,
        )?;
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
        probe.await?
    };
    let known = same.is_some();
    let mut profile = match same {
        Some(p) => p.clone(),
        None => Profile::new(proof.clone(), transfer, publish)?,
    };
    profile.id = id;
    profile.remembered &= profile.proof == proof;
    profile.proof = proof;
    let existing = profile.editing(profile_id.as_deref());
    if profile_id.is_some() && !existing {
        return Err("wrong_server".into());
    }
    if profile.can_cancel() && !existing {
        profile.publish = publish;
    }
    let result = Probe {
        operation_id: profile.id.clone(),
        fingerprint: profile.proof.fingerprint.clone(),
        known,
        remembered: profile.remembered,
    };
    *state.draft.lock().await = Some(Draft {
        profile,
        existing,
        key: None,
        session: session_key(token.as_deref()),
        connection: None,
    });
    Ok(result)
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
    async fn credential(&self, login: Login) -> Result<keys::Credential, String> {
        use keys::Credential;
        Ok(match login {
            Login::Password { password } if !password.is_empty() => Credential::Password(password),
            Login::KeyFile { passphrase } => Credential::KeyFile {
                path: self.key.clone().ok_or("key_invalid")?,
                passphrase,
            },
            Login::Agent { fingerprint } => Credential::Agent { fingerprint },
            Login::Saved { passphrase } if self.profile.remembered => {
                let saved = secrets::load(&self.profile.id, &self.profile.proof)
                    .await
                    .map_err(|_| "store_locked")?;
                saved.with_passphrase(passphrase)
            }
            _ => return Err("invalid".into()),
        })
    }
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
) -> Result<Preflight, String> {
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let mut guard = state.draft.lock().await;
    let d = guard.as_mut().ok_or("denied")?;
    d.check(&net, token.as_deref(), &operation_id).await?;
    let initial = !d.existing;
    let check = diagnostics::attempt(&operation_id, "Проверка VPS", async {
        let d = guard.as_mut().ok_or("denied")?;
        d.connection = None;
        let mut auth = d.credential(credential).await?;
        let proof = &d.profile.proof;
        let session = Arc::new(
            ssh::connect(proof, &auth)
                .await
                .map_err(|e| ssh::error_code(&e))?,
        );
        session
            .check_sftp()
            .await
            .inspect_err(|e| diagnostics::failure("SFTP", e))
            .map_err(|_| "check_failed")?;
        diagnostics::record(false, "Сеанс SFTP открыт и закрыт");
        let sudo_password = sudo_password.or_else(|| match &auth {
            keys::Credential::Password(password) => Some(password.clone()),
            _ => None,
        });
        let remote = Remote::new(session, sudo_password).await?;
        let reply = remote.inspect(false).await?;
        if reply.state != "empty" && reply.install_id != d.profile.id {
            return Err("occupied".into());
        }
        if reply.state == "empty" && !d.profile.can_cancel() {
            return Err("wrong_server".into());
        }
        if reply.state == "empty" {
            d.profile.update(&reply)?;
        }
        let reply = reply.success()?;
        d.check(&net, token.as_deref(), &operation_id).await?;
        let transfer_bytes = if !d.existing && d.profile.transfer {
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
                return Err("no_space".into());
            }
            Some(estimate)
        } else {
            None
        };
        if managed_key {
            if !remember || !matches!(auth, keys::Credential::Password(_)) {
                return Err("invalid".into());
            }
            auth = keys::enroll(&operation_id, &d.profile.proof, &remote.session)
                .await
                .map_err(|_| "key_enrollment")?;
        }
        let saved = remember
            && secrets::save(&operation_id, &d.profile.proof, &auth)
                .await
                .is_ok();
        if managed_key && !saved {
            return Err("store_locked".into());
        }
        d.profile.remembered = saved;
        let status = if d.existing {
            let active = d.profile.phase == Phase::Active;
            if !d.profile.can_cancel() && !d.profile.published {
                net.route_vps(d.profile.private_peer(&remote), d.profile.transfer)
                    .await?;
            }
            d.profile.problem = None;
            d.profile.save(net.vps_dir())?;
            *locked(&state.active) = Some(remote);
            let status = state.set(
                token.as_deref(),
                &d.profile,
                if active { "ready" } else { "paused" },
            );
            *guard = None;
            Some(status)
        } else {
            d.connection = Some(remote);
            None
        };
        Ok(Preflight {
            transfer_bytes,
            system: "Ubuntu Server 24.04 LTS x86_64",
            free_bytes: reply.free_bytes,
            remembered: saved,
            status,
        })
    });
    if initial {
        crate::support::setup_attempt(&operation_id, check).await
    } else {
        check.await
    }
}

#[tauri::command]
pub(crate) async fn vps_status(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
) -> Result<Option<Status>, String> {
    let Some(p) = Profile::read(net.vps_dir())? else {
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
        state.job(&net, token.as_deref(), &p.id).await?;
    }
    if let Some((key, status)) = locked(&state.progress).as_ref()
        && key == &session_key(token.as_deref())
        && p.id == status.operation_id
    {
        return Ok(Some(status.clone()));
    }
    Ok(Some(p.status(if p.phase == Phase::Active {
        "ready"
    } else {
        "paused"
    })))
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
    let p = state.job(&net, token.as_deref(), &operation_id).await?;
    if p.phase != Phase::Active {
        return Err("busy".into());
    }
    let peer = net.vps_peer().await.ok_or("needs_connection")?;
    if peer.vps.as_ref().is_none_or(|v| v.id() != p.id) {
        return Err("wrong_server".into());
    }
    diagnostics::attempt(&p.id, "Подключение", peer.verify_vps())
        .await
        .map_err(|_| "needs_connection")?;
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
        d.check(&net, token.as_deref(), &operation_id).await?;
        *guard = None;
        return Ok(None);
    }
    let p = state.job(&net, token.as_deref(), &operation_id).await?;
    if !p.can_cancel() {
        return Err("archived".into());
    }
    state.cancelled.store(true, Ordering::Release);
    if let Ok(_task) = state.task.try_lock() {
        *locked(&state.progress) = None;
        let mut p = p;
        p.phase = Phase::Pending;
        p.save(net.vps_dir())?;
        // Реквизиты и история цели нужны для безопасного продолжения на том же сервере.
        return Ok(None);
    }
    Ok(Some(p.status("checking")))
}

#[tauri::command]
pub(crate) async fn vps_forget(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<Option<Status>, String> {
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let mut p = state.job(&net, token.as_deref(), &operation_id).await?;
    if !p.published || p.phase != Phase::Active {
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
}

#[tauri::command]
pub(crate) async fn vps_install(
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
    owner: Option<install::Owner>,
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
    let remote = d.connection.take().ok_or("check_failed")?;
    *locked(&state.active) = Some(remote);
    let status =
        state
            .inner()
            .begin(net.inner().clone(), d.profile.clone(), token, owner, guard)?;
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
    if p.phase == Phase::Active {
        return Ok(p.status("ready"));
    }
    state
        .inner()
        .begin(net.inner().clone(), p, token, None, guard)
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
                        .map_err(|_| "store_locked")?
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
                if request.restore(&net, &peer, &profile, session).await? {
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

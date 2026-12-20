//! Доступ к управлению проверяется в текущей мастерской перед каждой операцией.
use super::*;
use std::io::{Read, Write};
use std::path::Path;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

type Manager<'a> = State<'a, Arc<Controller>>;
type Net<'a> = State<'a, Arc<Network>>;
pub(super) fn check_certificate(pem: &str, root: &[u8]) -> Result<(), String> {
    if identity::pem(root).trim() != pem.replace("\r\n", "\n").trim() {
        return Err("wrong_server".into());
    }
    Ok(())
}

pub(super) fn verify_archive(file: &Path, size: u64, digest: &str) -> Result<(), String> {
    let mut file = std::fs::File::open(file).map_err(|_| "backup_failed")?;
    if size == 0 || file.metadata().map_err(|_| "backup_failed")?.len() != size {
        return Err("backup_failed".into());
    }
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = file.read(&mut buf).map_err(|_| "backup_failed")?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    if hex::encode(sha.finalize()) != digest {
        return Err("backup_failed".into());
    }
    Ok(())
}

pub(super) async fn save_archive(
    source: &Path,
    dest: &Path,
    size: u64,
    digest: &str,
    link: impl FnOnce(&Path, &Path) -> std::io::Result<()> + Send + 'static,
) -> Result<(), String> {
    use std::{fs, io};
    let source = source.to_owned();
    let dest = dest.to_owned();
    let (source, dest, result) = tokio::task::spawn_blocking(move || {
        let result = link(&source, &dest);
        (source, dest, result)
    })
    .await
    .map_err(|_| "backup_failed")?;
    // В потоке файловых операций недоступен журнал текущего скачивания.
    match result {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err("backup_failed".into()),
        Err(e) => diagnostics::failure(
            "Не удалось создать жёсткую ссылку, сохраняем архив копированием",
            &e,
        ),
    }
    let digest = digest.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut input = fs::File::open(source).map_err(|_| "backup_failed")?;
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut output = options.open(&dest).map_err(|_| "backup_failed")?;
        let copied = io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
        drop(output);
        let result = copied
            .map_err(|_| "backup_failed".to_owned())
            .and_then(|_| verify_archive(&dest, size, &digest));
        if result.is_err() {
            let _ = fs::remove_file(dest);
        }
        result
    })
    .await
    .map_err(|_| "backup_failed")?
}

pub(super) fn update(current: &str, candidate: &str) -> Option<String> {
    let old = semver::Version::parse(current).ok()?;
    let new = semver::Version::parse(candidate).ok()?;
    (new > old).then(|| candidate.to_string())
}

async fn destination(app: AppHandle, name: &'static str) -> Result<Option<PathBuf>, String> {
    let choice = tokio::task::spawn_blocking(move || {
        app.dialog().file().set_file_name(name).blocking_save_file()
    })
    .await
    .map_err(|_| "invalid")?;
    let Some(file) = choice else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|_| "invalid")?;
    if !path.is_absolute() || path.exists() {
        return Err("occupied".into());
    }
    Ok(Some(path))
}

impl Controller {
    pub(super) async fn attach_session(net: &Network, remote: &Remote) {
        if let Some(Transport::Private { tunnel, .. }) =
            net.vps_peer().await.and_then(|peer| peer.vps)
        {
            tunnel.attach(remote.session.clone()).await;
        }
    }

    async fn maintenance(
        &self,
        net: &Network,
        token: Option<&str>,
        id: &str,
        step: &'static str,
    ) -> Result<Status, String> {
        let _task = self.task.try_lock().map_err(|_| "busy")?;
        let mut p = self.job(net, token, id).await?;
        if p.phase != Phase::Active {
            return Err("busy".into());
        }
        let r = self.remote(&p).await?;
        *locked(&self.review) = None;
        let reply = if step == "upgrade" {
            let current = p.version.as_deref().ok_or("outdated")?;
            update(current, mw_domain::product_version()).ok_or("outdated")?;
            self.apply_upgrade(net, token, &p, &r, release::download(|_, _| {}).await?)
                .await?
        } else {
            let attempt = new_id()?;
            r.stage(
                &attempt,
                &serde_json::json!({"install_id":id,"operation_id":attempt}),
            )
            .await?;
            self.job(net, token, id).await?;
            r.temporary(&attempt, step).await?.success()?
        };
        if reply.state != "active" {
            return Err("wrong_server".into());
        }
        p.update(&reply)?;
        Self::attach_session(net, &r).await;
        p.save(net.vps_dir())?;
        Ok(self.set(token, &p, "ready"))
    }
    pub(super) async fn apply_upgrade(
        &self,
        net: &Network,
        token: Option<&str>,
        p: &Profile,
        r: &Remote,
        (bundle, image): (release::Bundle, tempfile::NamedTempFile),
    ) -> Result<remote::Reply, String> {
        let attempt = new_id()?;
        r.stage(
            &attempt,
            &serde_json::json!({"install_id":p.id,"operation_id":attempt,
                "previous_version":p.version,"version":mw_domain::product_version(),
                "sha256":bundle.sha256,"postgres":bundle.postgres}),
        )
        .await?;
        r.session
            .upload_file(
                &format!("{}/image.tar.gz", remote::directory(&attempt)?),
                image.path(),
            )
            .await
            .map_err(|_| "retry")?;
        self.job(net, token, &p.id).await?;
        r.temporary(&attempt, "upgrade").await?.success()
    }
}
macro_rules! maintenance {
    ($name:ident,$step:literal) => {
        #[tauri::command]
        pub(crate) async fn $name(
            net: Net<'_>,
            state: Manager<'_>,
            token: Option<String>,
            operation_id: String,
            support_id: Option<String>,
        ) -> Result<Status, String> {
            let work = diagnostics::attempt(
                diagnostics::request_id(support_id.as_deref(), &operation_id),
                $step,
                state.maintenance(&net, token.as_deref(), &operation_id, $step),
            );
            if net.vps_core().is_ok() {
                work.await
            } else {
                crate::support::maintenance_as(&operation_id, token.as_deref(), work).await
            }
        }
    };
}
maintenance!(vps_backup, "backup");
maintenance!(vps_verify_backup, "verify_backup");
maintenance!(vps_upgrade, "upgrade");
maintenance!(vps_restart, "restart");
maintenance!(vps_recheck, "check");

#[tauri::command]
pub(crate) async fn vps_export_certificate(
    app: AppHandle,
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<bool, String> {
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let p = state.job(&net, token.as_deref(), &operation_id).await?;
    if p.phase != Phase::Active || !p.published {
        return Err("denied".into());
    }
    let root = p.root.as_deref().ok_or("publish_failed")?;
    diagnostics::attempt(&operation_id, "Экспорт сертификата", async {
        let r = state.remote(&p).await?;
        let reply = r.manage(&p.id, "export_ca").await?;
        check_certificate(&reply.ca_data.ok_or("publish_failed")?, root)?;
        let Some(dest) = destination(app, "MyWork-VPS.cer").await? else {
            return Ok(false);
        };
        state.job(&net, token.as_deref(), &operation_id).await?;
        let mut temp = tempfile::NamedTempFile::new_in(dest.parent().ok_or("invalid")?)
            .map_err(|_| "no_space")?;
        temp.write_all(root).map_err(|_| "no_space")?;
        temp.persist_noclobber(dest).map_err(|_| "no_space")?;
        Ok(true)
    })
    .await
}

#[tauri::command]
pub(crate) async fn vps_download_backup(
    app: AppHandle,
    net: Net<'_>,
    state: Manager<'_>,
    token: Option<String>,
    operation_id: String,
) -> Result<bool, String> {
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let p = state.job(&net, token.as_deref(), &operation_id).await?;
    if p.phase != Phase::Active {
        return Err("denied".into());
    }
    let Some(dest) = destination(app, "MyWork-VPS.tar").await? else {
        return Ok(false);
    };
    diagnostics::attempt(
        &operation_id,
        "Скачивание копии",
        state.fetch_backup(&net, token.as_deref(), &p, &dest),
    )
    .await
}

impl Controller {
    pub(super) async fn fetch_backup(
        &self,
        net: &Network,
        token: Option<&str>,
        p: &Profile,
        dest: &Path,
    ) -> Result<bool, String> {
        let r = self.remote(p).await?;
        self.job(net, token, &p.id).await?;
        let attempt = new_id()?;
        r.stage(
            &attempt,
            &serde_json::json!({"install_id":p.id,"operation_id":attempt}),
        )
        .await?;
        let result = async {
            let reply = r.run(&attempt, "export_backup").await?;
            if reply.install_id != p.id {
                return Err("wrong_server".into());
            }
            let dir =
                tempfile::tempdir_in(dest.parent().ok_or("invalid")?).map_err(|_| "no_space")?;
            let tmp = dir.path().join("backup.tar");
            let archive = format!("{}/backup.tar", remote::directory(&attempt)?);
            r.session
                .download_file(&archive, &tmp)
                .await
                .map_err(|_| "backup_failed")?;
            let path = tmp.clone();
            let size = reply.size.ok_or("backup_failed")?;
            let digest = reply.sha256.ok_or("backup_failed")?;
            let expected = digest.clone();
            tokio::task::spawn_blocking(move || verify_archive(&path, size, &expected))
                .await
                .map_err(|_| "backup_failed")??;
            self.job(net, token, &p.id).await?;
            save_archive(&tmp, dest, size, &digest, |source, dest| {
                std::fs::hard_link(source, dest)
            })
            .await?;
            Ok(true)
        }
        .await;
        if !r.session.closed() {
            r.discard(&attempt, true).await;
        }
        if r.session.closed() {
            match self.remote(p).await {
                Ok(fresh) => fresh.discard(&attempt, true).await,
                Err(code) => diagnostics::failure(
                    "Не удалось подключиться для удаления архива на VPS",
                    &code,
                ),
            }
        }
        result
    }
}

impl Profile {
    async fn renewal_remote(&self, state: &Controller) -> Result<Remote, String> {
        let remote = state.remote(self).await?;
        let current = remote.inspect(true).await?.success()?;
        if current.state != "active"
            || !current.public
            || current.install_id != self.id
            || current.tls_port != Some(self.tls_port)
        {
            return Err("wrong_server".into());
        }
        let stored = remote.manage(&self.id, "export_ca").await?;
        check_certificate(
            &stored.ca_data.ok_or("publish_failed")?,
            self.root.as_deref().ok_or("wrong_server")?,
        )?;
        Ok(remote)
    }

    async fn renew(
        &mut self,
        net: &Network,
        state: &Controller,
        token: &str,
    ) -> Result<(), String> {
        let remote = self.renewal_remote(state).await;
        // Недоступный SSH сам по себе ничего не говорит о действующем HTTPS.
        if remote.is_ok()
            || matches!(
                remote.as_ref().err().map(String::as_str),
                Some("wrong_server" | "host_changed")
            )
        {
            state.begin_check(Some(token), self, net, Action::Renew)?;
        }
        let remote = remote?;
        let access = publication::Publication {
            state,
            net,
            remote: &remote,
            token: Some(token),
        };
        let selection = Selection {
            kind: Action::Renew,
            review_id: None,
            endpoint: None,
        };
        access.run(self, selection, None).await?;
        if self.workstation == Workstation::Failed {
            return Err("publish_failed".into());
        }
        Ok(())
    }
}

/// Возвращает признак, что владельцу уже пора проверить доступ к VPS вручную.
#[tauri::command]
pub(crate) async fn vps_maintain(
    net: Net<'_>,
    state: Manager<'_>,
    token: String,
) -> Result<bool, String> {
    use mw_core::Clock;
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let Some(mut p) = Profile::read(net.vps_dir())? else {
        return Ok(false);
    };
    let now = mw_core::SystemClock.now_utc().timestamp();
    if !p.renewal_due(now) || net.vps_core().is_ok() {
        return Ok(false);
    }
    let _mode = net.change_mode().map_err(|_| "busy")?;
    let request = new_id()?;
    let result = crate::support::maintenance(async {
        p = state.job(&net, Some(&token), &p.id).await?;
        Ok::<_, String>(
            diagnostics::attempt(
                &request,
                "Обновление сертификата",
                p.renew(&net, &state, &token),
            )
            .await,
        )
    })
    .await?;
    if let Err(problem) = result {
        // После потери ответа исходная ошибка остаётся даже при успешной
        // перепроверке. Не лишаем владельца проверенного входа без пароля.
        locked(&state.active).take_if(|remote| {
            problem != "retry"
                || !p.ssh_checked
                || remote.session.proof != p.proof
                || remote.session.closed()
        });
        p.problem = Some(problem);
        p.link_attempt(&request);
        p.save(net.vps_dir())?;
        state.set(Some(&token), &p, "ready");
        return Ok(p.expires.is_some_and(|expiry| expiry <= now + 7 * 86400));
    }
    state.set(Some(&token), &p, "ready");
    Ok(false)
}

/// До входа завершаем уже подтверждённое переключение. Если HTTPS истёк,
/// проверяем только частный маршрут владельца и оставляем продление до входа.
pub(crate) async fn resume_owner(net: &Network) -> Result<(), String> {
    resume_with(net, None).await
}

pub(super) async fn resume_with(net: &Network, supplied: Option<Remote>) -> Result<(), String> {
    let Some(mut p) = Profile::read(net.vps_dir())? else {
        return Ok(());
    };
    let Some(peer) = net.vps_peer().await else {
        return Ok(());
    };
    let Some(transport) = peer.vps.as_ref().filter(|v| v.id() == p.id) else {
        return Ok(());
    };
    let setup = p.phase == Phase::Activating
        && p.transfer
        && matches!(transport, Transport::Private { .. });
    let recover =
        p.phase == Phase::Active && matches!(transport, Transport::Public { .. }) && p.expired();
    if !setup && !recover {
        return Ok(());
    }
    if !owner(net.vps_dir(), &peer)
        || supplied
            .as_ref()
            .is_some_and(|r| r.session.proof != p.proof)
    {
        return Err("wrong_server".into());
    }
    let id = p.id.clone();
    let request = new_id()?;
    let resume = diagnostics::attempt(&request, "Возобновление VPS", async {
        let state = Controller::default();
        match transport {
            Transport::Private { tunnel, .. }
                if p.phase == Phase::Activating
                    && p.transfer
                    && tunnel.proof == p.proof
                    && tunnel.port == p.api_port =>
            {
                p.link_attempt(&request);
                diagnostics::link(&p);
                p.save(net.vps_dir())?;
                let r = match supplied {
                    Some(r) => r,
                    None => state.remote(&p).await?,
                };
                let current = r.inspect(true).await?;
                if current.busy {
                    return Err("busy".into());
                }
                use install::Continuation;
                let active = match p.continuation(&current, true) {
                    Continuation::Activate => {
                        if p.approval.is_some() {
                            p.recheck_staging(&r, &current).await?;
                        }
                        p.install_step(&r, "activate").await?
                    }
                    Continuation::Connect if current.step == "verify" || !current.ok => {
                        r.manage(&p.id, "restart").await?
                    }
                    Continuation::Connect => current,
                    _ => return Err("wrong_server".into()),
                };
                if p.continuation(&active, true) != Continuation::Connect {
                    return Err("wrong_server".into());
                }
                p.update(&active)?;
                p.private_peer(&r)
                    .verify_vps()
                    .await
                    .map_err(|error| connection_error(&error))?;
                diagnostics::activated(p.transfer);
                p.phase = Phase::Active;
                p.failure_target = None;
                p.problem = None;
                p.issue = None;
                p.route = Some(Route::Ssh);
                p.save(net.vps_dir())
            }
            Transport::Public { .. } if recover => {
                p.invalidate_review();
                p.save(net.vps_dir())?;
                let session = match supplied {
                    Some(r) => r.session,
                    None => Controller::saved_session(&p).await?.0,
                };
                let candidate = p.private_route(session);
                candidate
                    .verify_vps()
                    .await
                    .map_err(|error| connection_error(&error))?;
                net.route_vps(candidate, p.transfer).await?;
                p.route = Some(Route::Ssh);
                p.save(net.vps_dir())
            }
            _ => Err("wrong_server".into()),
        }
    });
    if setup {
        let result = crate::support::setup_attempt(&id, resume).await;
        if let Err(problem) = &result {
            p.problem = Some(problem.clone());
            p.save(net.vps_dir())?;
        }
        result
    } else {
        crate::support::setup_attempt(&format!("unlock-{id}"), resume).await
    }
}

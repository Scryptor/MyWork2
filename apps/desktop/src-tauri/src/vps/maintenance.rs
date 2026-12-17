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
        if step == "publish" {
            p.publish_to(net, &r).await?;
        } else {
            let reply = if step == "upgrade" {
                let current = p.version.as_deref().ok_or("outdated")?;
                let version = update(current, mw_domain::product_version()).ok_or("outdated")?;
                let (bundle, image) = release::download(|_, _| {}).await?;
                let attempt = new_id()?;
                r.stage(&attempt,&serde_json::json!({"install_id":id,"operation_id":attempt,
                    "previous_version":current,"version":version,"sha256":bundle.sha256,"postgres":bundle.postgres})).await?;
                r.session
                    .upload_file(
                        &format!("{}/image.tar.gz", remote::directory(&attempt)?),
                        image.path(),
                    )
                    .await
                    .map_err(|_| "retry")?;
                self.job(net, token, id).await?;
                r.run(&attempt, "upgrade").await?
            } else {
                r.manage(id, step).await?
            };
            p.update(&reply)?;
            p.problem = None;
            p.save(net.vps_dir())?;
        }
        Ok(self.set(token, &p, "ready"))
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
            diagnostics::attempt(
                diagnostics::request_id(support_id.as_deref(), &operation_id),
                $step,
                state.maintenance(&net, token.as_deref(), &operation_id, $step),
            )
            .await
        }
    };
}
maintenance!(vps_publish, "publish");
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
    diagnostics::attempt(&operation_id, "Скачивание копии", async {
        let r = state.remote(&p).await?;
        state.job(&net, token.as_deref(), &operation_id).await?;
        let attempt = new_id()?;
        r.stage(
            &attempt,
            &serde_json::json!({"install_id":p.id,"operation_id":attempt}),
        )
        .await?;
        let reply = r.run(&attempt, "export_backup").await?;
        let result = async {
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
            tokio::task::spawn_blocking(move || verify_archive(&path, size, &digest))
                .await
                .map_err(|_| "backup_failed")??;
            state.job(&net, token.as_deref(), &operation_id).await?;
            std::fs::hard_link(&tmp, dest).map_err(|_| "backup_failed")?;
            Ok(true)
        }
        .await;
        let _ = r.run(&attempt, "cleanup").await;
        result
    })
    .await
}

impl Profile {
    async fn renew(&mut self, net: &Network, state: &Controller) -> Result<(), String> {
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
        self.publish_to(net, &remote).await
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
    let Some(mut p) = Profile::read(net.vps_dir())? else {
        return Ok(false);
    };
    let now = mw_core::SystemClock.now_utc().timestamp();
    if !p.renewal_due(now) || net.vps_core().is_ok() {
        return Ok(false);
    }
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    net.vps_access(Some(&token), p.transfer, &p.id).await?;
    if let Err(problem) = diagnostics::attempt(
        &p.id.clone(),
        "Обновление сертификата",
        p.renew(&net, &state),
    )
    .await
    {
        *locked(&state.active) = None;
        p.problem = Some(problem);
        p.save(net.vps_dir())?;
        state.set(Some(&token), &p, "ready");
        return Ok(p.expires.is_some_and(|expiry| expiry <= now + 7 * 86400));
    }
    state.set(Some(&token), &p, "ready");
    Ok(false)
}

/// До входа разрешено только завершение уже подтверждённого переключения
/// и перевыпуск просроченного сертификата той же установки тем же центром.
pub(crate) async fn resume_owner(net: &Network) -> Result<(), String> {
    resume_with(net, None).await
}

pub(super) async fn resume_with(net: &Network, supplied: Option<Remote>) -> Result<(), String> {
    use mw_core::Clock;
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
    let id = p.id.clone();
    let resume = diagnostics::attempt(&id, "Возобновление VPS", async {
        let state = Controller::default();
        match transport {
            Transport::Private { tunnel, .. }
                if p.phase == Phase::Activating
                    && p.transfer
                    && tunnel.proof == p.proof
                    && tunnel.port == p.api_port =>
            {
                let r = match supplied {
                    Some(r) => r,
                    None => state.remote(&p).await?,
                };
                let current = r.inspect(true).await?;
                if current.busy {
                    return Err("busy".into());
                }
                use install::Continuation;
                match p.continuation(&current, true) {
                    Continuation::Activate => {
                        r.run(&p.attempt, "activate").await?;
                    }
                    Continuation::Connect if current.step == "verify" || !current.ok => {
                        r.manage(&p.id, "restart").await?;
                    }
                    Continuation::Connect => {}
                    _ => return Err("wrong_server".into()),
                }
                p.private_peer(&r)
                    .verify_vps()
                    .await
                    .map_err(|_| "needs_connection")?;
                diagnostics::activated(p.transfer);
                p.phase = Phase::Active;
                p.problem = None;
                p.save(net.vps_dir())
            }
            Transport::Public { root, .. }
                if p.root.as_ref() == Some(root)
                    && p.remembered
                    && p.phase == Phase::Active
                    && p.published
                    && p.expires
                        .is_some_and(|end| end <= mw_core::SystemClock.now_utc().timestamp()) =>
            {
                p.renew(net, &state).await
            }
            _ => Ok(()),
        }
    });
    if setup {
        crate::support::setup_attempt(&id, resume).await
    } else {
        resume.await
    }
}

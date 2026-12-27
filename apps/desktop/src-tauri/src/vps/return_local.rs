//! Возврат с VPS в отдельную папку. До подтверждения на сервере локальная запись закрыта.

use super::{Controller, Network, Phase, Profile, Remote, new_id, remote, valid_id};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, State};

const LOCAL: &str = "vps-local.json";
const PENDING: &str = "vps-return.json";
const WARNING: &str = "vps-archive-warning.json";
const FAILED: &str = "transfer_failed";
const UNKNOWN: &str = "check_failed";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Return {
    installation: String,
    attempt: String,
    confirming: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support_profile: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Recovery {
    Cancel,
    Confirm,
    Commit,
}

fn remote_session(local: bool, token: Option<&str>) -> bool {
    !local && token.is_some_and(|s| !s.is_empty())
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

fn archive_warning(data: &Path) -> bool {
    matches!(read::<bool>(&data.join(WARNING)), Ok(Some(true)))
}

pub(crate) fn show_archive_warning(app: &AppHandle, data: &Path) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    if archive_warning(data) {
        let marker = data.join(WARNING);
        app.dialog()
            .message("Мастерская возвращена на компьютер. Не удалось подтвердить удаление правила HTTPS на сервере. Попросите администратора проверить правила UFW.")
            .title("Возврат мастерской")
            .kind(MessageDialogKind::Warning)
            .show(move |_|{let _=fs::remove_file(marker);});
    }
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Ok(info) if info.is_file() && info.len() <= 4096 => {
            let raw = fs::read(path).map_err(|_| UNKNOWN)?;
            serde_json::from_slice(&raw)
                .map(Some)
                .map_err(|_| UNKNOWN.into())
        }
        _ => Err(UNKNOWN.into()),
    }
}

fn save(data: &Path, name: &str, value: &impl Serialize) -> Result<(), String> {
    let raw = serde_json::to_vec(value).map_err(|_| UNKNOWN)?;
    if name != LOCAL {
        return crate::files::replace_synced(&data.join(name), &raw).map_err(|_| "no_space".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(data).map_err(|_| "no_space")?;
    tmp.write_all(&raw)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| "no_space")?;
    tmp.persist_noclobber(data.join(name))
        .map_err(|_| UNKNOWN)?;
    #[cfg(unix)]
    fs::File::open(data)
        .and_then(|f| f.sync_all())
        .map_err(|_| "no_space")?;
    Ok(())
}

fn copy_folder(data: &Path, attempt: &str) -> Result<Option<PathBuf>, String> {
    if !valid_id(attempt) {
        return Err(UNKNOWN.into());
    }
    let folder = data.join(format!("vps-return-{attempt}"));
    match fs::symlink_metadata(&folder) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(info) if info.is_dir() => {}
        _ => return Err(UNKNOWN.into()),
    }
    let canonical = data.canonicalize().map_err(|_| UNKNOWN)?;
    if folder.canonicalize().map_err(|_| UNKNOWN)?
        != canonical.join(format!("vps-return-{attempt}"))
    {
        return Err(UNKNOWN.into());
    }
    Ok(Some(folder))
}

fn checked_folder(data: &Path, attempt: &str) -> Result<PathBuf, String> {
    let folder = copy_folder(data, attempt)?.ok_or(UNKNOWN)?;
    if !regular(&folder.join("mywork.db")) {
        return Err(UNKNOWN.into());
    }
    Ok(folder)
}

async fn discard_copy(data: &Path, attempt: &str) -> Result<(), String> {
    let data = data.to_owned();
    let attempt = attempt.to_owned();
    tokio::task::spawn_blocking(move || {
        // При обрыве могла сохраниться лишь часть вложений, ещё без mywork.db.
        if let Some(folder) = copy_folder(&data, &attempt)? {
            if read::<String>(&data.join(LOCAL))?.as_ref() == Some(&attempt) {
                return Err(UNKNOWN.into());
            }
            fs::remove_dir_all(folder).map_err(|_| UNKNOWN)?;
        }
        Ok(())
    })
    .await
    .map_err(|_| UNKNOWN)?
}

/// Каждый следующий переход ведёт строго в созданную для него подпапку.
/// При повреждении указателя или пропаже базы старую SQLite не открываем.
pub(crate) fn resolve(data: &Path) -> Result<PathBuf, String> {
    let mut dir = data.to_owned();
    while let Some(attempt) = read::<String>(&dir.join(LOCAL))? {
        dir = checked_folder(&dir, &attempt)?;
    }
    Ok(dir)
}

/// Путь должен совпасть с подтверждённым указателем, а номер сервера берём
/// только из активного профиля владельца прежней папки.
pub(crate) fn journal_parent(data: &Path) -> Result<Option<(&Path, String, bool)>, String> {
    let Some(attempt) = data
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("vps-return-"))
        .filter(|s| valid_id(s))
    else {
        return Ok(None);
    };
    let Some(parent) = data.parent() else {
        return Ok(None);
    };
    if read::<String>(&parent.join(LOCAL))?.as_deref() != Some(attempt)
        || checked_folder(parent, attempt)? != data
    {
        return Ok(None);
    }
    let profile = Profile::read(parent)?
        .filter(|p| p.phase == Phase::Active)
        .ok_or(UNKNOWN)?;
    Ok(Some((parent, profile.id, profile.transfer)))
}

impl Return {
    fn new(installation: String) -> Result<Self, String> {
        Ok(Self {
            installation,
            attempt: new_id()?,
            confirming: false,
            support_id: crate::support::operation(),
            support_profile: crate::support::maintenance_profile().filter(|s| !s.is_empty()),
        })
    }

    fn journal_id(&self) -> &str {
        self.support_id
            .as_deref()
            .filter(|id| valid_id(id))
            .unwrap_or(&self.attempt)
    }

    fn journal_profile(&self) -> String {
        let prefix = format!("vps-{}-", self.installation);
        self.support_profile
            .as_ref()
            .filter(|id| id.strip_prefix(&prefix).is_some_and(valid_id))
            .cloned()
            .unwrap_or_else(|| format!("vps-legacy-{}", self.installation))
    }

    fn destination(&self, data: &Path) -> PathBuf {
        data.join(format!("vps-return-{}", self.attempt))
    }

    fn save(&self, data: &Path) -> Result<(), String> {
        save(data, PENDING, self)
    }

    fn commit(&self, data: &Path) -> Result<(), String> {
        if !self.confirming {
            return Err(UNKNOWN.into());
        }
        checked_folder(data, &self.attempt)?;
        save(data, LOCAL, &self.attempt)?;
        let _ = fs::remove_file(data.join(PENDING));
        Ok(())
    }

    fn matches(&self, reply: &remote::Reply, state: &str) -> bool {
        reply.install_id == self.installation
            && reply.operation_id.as_deref() == Some(&self.attempt)
            && reply.state == state
            && !reply.busy
    }

    fn recovery(&self, reply: &remote::Reply) -> Result<Recovery, String> {
        if reply.busy || reply.install_id != self.installation {
            return Err(UNKNOWN.into());
        }
        // Если отмена завершилась на VPS, но ответ потерян, нужно подтвердить
        // запрет запоздалой выгрузки и снять только местную отметку.
        if reply.state == "active" {
            return Ok(Recovery::Cancel);
        }
        if self.confirming && self.matches(reply, "archived") {
            return Ok(Recovery::Commit);
        }
        if self.matches(reply, "exporting") {
            match (self.confirming, reply.step.as_str()) {
                (true, "export_ready" | "archiving") => return Ok(Recovery::Confirm),
                (false, "exporting" | "export_ready") | (_, "cancelling") => {
                    return Ok(Recovery::Cancel);
                }
                _ => {}
            }
        }
        Err(UNKNOWN.into())
    }

    async fn verify(&self, data: &Path) -> Result<(), String> {
        let folder = checked_folder(data, &self.attempt)?;
        let db = folder.join("mywork.db");
        mw_core::Core::verify_transfer_package(&folder)
            .await
            .map_err(|_| FAILED)?;
        let copy = mw_db::backup::inspect_copy(&db).await.map_err(|_| FAILED)?;
        if !copy.intact || !copy.unknown_migrations.is_empty() {
            return Err(FAILED.into());
        }
        mw_db::health::check_sqlite(&db)
            .await
            .map_err(|_| FAILED.into())
    }

    async fn download(&self, data: &Path, remote: &Remote) -> Result<(), String> {
        let reply = remote.run(&self.attempt, "export_local").await?;
        if !self.matches(&reply, "exporting") || reply.step != "export_ready" {
            return Err(UNKNOWN.into());
        }
        let source = format!("{}/workshop", remote::directory(&self.attempt)?);
        remote
            .session
            .download_workshop(
                &source,
                &self.destination(data),
                reply.report.as_ref().ok_or(FAILED)?,
            )
            .await
            .map_err(|_| FAILED)?;
        self.verify(data).await
    }

    async fn cleanup(&self, remote: &Remote) {
        match remote.run(&self.attempt, "cleanup").await {
            Ok(_) => remote.discard(&self.attempt, false).await,
            Err(code) => {
                super::diagnostics::failure("Не удалось убрать временную копию на VPS", &code)
            }
        }
    }

    async fn cancel(&self, data: &Path, remote: &Remote) -> Result<(), String> {
        let reply = remote.run(&self.attempt, "cancel_export").await?;
        if reply.install_id != self.installation || reply.state != "active" {
            return Err(UNKNOWN.into());
        }
        if let Err(code) = discard_copy(data, &self.attempt).await {
            super::diagnostics::failure(
                "Не удалось удалить локальную копию после отмены возврата",
                &code,
            );
        }
        fs::remove_file(data.join(PENDING)).map_err(|_| UNKNOWN)?;
        self.cleanup(remote).await;
        Ok(())
    }

    fn accept_archive(&self, data: &Path, reply: &remote::Reply) -> Result<(), String> {
        if !self.matches(reply, "archived") || !self.confirming {
            return Err(UNKNOWN.into());
        }
        if reply
            .https
            .as_ref()
            .is_some_and(|h| h.archive_issue.is_some())
        {
            // Сохраняем только факт предупреждения. После перезапуска, в том числе
            // после потери ответа, покажем его из уже проверенной новой папки.
            let folder = checked_folder(data, &self.attempt)?;
            if save(&folder, WARNING, &true).is_err() {
                super::diagnostics::record(
                    true,
                    "Не удалось сохранить предупреждение о правиле UFW",
                );
            }
        }
        self.commit(data)
    }

    async fn finish(&self, data: &Path, remote: &Remote) -> Result<(), String> {
        let reply = match remote.run(&self.attempt, "confirm_export").await {
            Ok(reply) => reply,
            Err(_) => remote.inspect(true).await?,
        };
        self.accept_archive(data, &reply)?;
        self.cleanup(remote).await;
        Ok(())
    }
}

/// Вызывается до открытия базы под замком прежней папки. При неизвестном
/// результате запроса не активируем ни одну из копий по догадке.
pub(crate) async fn recover(data: &Path) -> Result<(), String> {
    // Указатель записан только после архивирования на VPS. В новой папке с тех
    // пор могли появиться правки, и сервер уже может быть недоступен.
    if resolve(data)? != data {
        return Ok(());
    }
    let Some(pending) = read::<Return>(&data.join(PENDING))? else {
        return Ok(());
    };
    let profile = Profile::read(data)?
        .filter(|p| {
            p.phase == Phase::Active && p.id == pending.installation && valid_id(&pending.attempt)
        })
        .ok_or(UNKNOWN)?;
    let scope = pending.journal_profile();
    crate::support::during_return(
        data,
        &scope,
        super::diagnostics::attempt(
            pending.journal_id(),
            "Продолжение возврата",
            async {
                let remote = Controller::default().remote(&profile).await?;
                let reply = remote.inspect(true).await?;
                let recovery = pending.recovery(&reply)?;
                crate::support::transcript::reconnected(&remote, &profile.id).await;
                let result = match recovery {
                    Recovery::Cancel => pending.cancel(data, &remote).await,
                    Recovery::Confirm => {
                        if let Err(error) = pending.verify(data).await {
                            if reply.step == "export_ready" {
                                return pending.cancel(data, &remote).await;
                            }
                            return Err(error);
                        }
                        pending.finish(data, &remote).await
                    }
                    Recovery::Commit => {
                        pending.verify(data).await?;
                        pending.accept_archive(data, &reply)?;
                        pending.cleanup(&remote).await;
                        Ok(())
                    }
                };
                crate::support::transcript::reconnected(&remote, &profile.id).await;
                result
            },
        ),
    )
    .await
}

// При потере связи восстановление создаёт новый сеанс из хранилища.
// Проверяем именно этот вход до записи намерения и остановки службы.
pub(super) async fn check_access(profile: &Profile) -> Result<Remote, String> {
    use super::diagnostics;
    diagnostics::record(false, "До остановки сервера · проверяем сохранённый доступ");
    let checked = async {
        let remote = Controller::saved_remote(profile).await?;
        remote
            .session
            .check_sftp()
            .await
            .inspect_err(|e| diagnostics::failure("SFTP перед возвратом", e))
            .map_err(|_| "sftp_unavailable")?;
        Ok::<_, String>(remote)
    }
    .await;
    match checked {
        Ok(remote) => {
            diagnostics::record(false, "До остановки сервера · проверены SSH, sudo и SFTP");
            Ok(remote)
        }
        Err(code) => {
            diagnostics::failure("Возврат не начат · команда остановки не отправлена", &code);
            Err(format!("return_access:{code}"))
        }
    }
}

#[tauri::command]
pub(crate) async fn vps_return_local(
    app: AppHandle,
    net: State<'_, Arc<Network>>,
    state: State<'_, Arc<Controller>>,
    token: Option<String>,
    operation_id: String,
    support_id: Option<String>,
) -> Result<(), String> {
    let _task = state.task.try_lock().map_err(|_| "busy")?;
    let _mode = net.change_mode().map_err(|_| "busy")?;
    if !remote_session(net.vps_core().is_ok(), token.as_deref()) {
        return Err("denied".into());
    }
    let id = support_id.filter(|id| valid_id(id)).unwrap_or(new_id()?);
    let work = super::diagnostics::attempt(&id, "Возврат с VPS", async {
        let data = net.vps_dir();
        let profile = state.job(&net, token.as_deref(), &operation_id).await?;
        if profile.phase != Phase::Active || net.vps_peer().await.is_none() {
            return Err("denied".into());
        }
        if read::<Return>(&data.join(PENDING))?.is_some() || resolve(data)? != data {
            return Err("busy".into());
        }
        // До остановки сервера убеждаемся, что и при аварии сможем завершить
        // передачу через SSH с закреплённым ключом и прежними реквизитами.
        let remote = check_access(&profile).await?;
        let mut pending = Return::new(profile.id)?;
        remote
            .stage(
                &pending.attempt,
                &serde_json::json!({
                    "install_id": pending.installation, "operation_id": pending.attempt,
                }),
            )
            .await?;
        state.job(&net, token.as_deref(), &operation_id).await?;
        pending.save(data)?;
        let copied = pending.download(data, &remote).await.and_then(|()| {
            pending.confirming = true;
            pending.save(data)
        });
        if let Err(error) = copied {
            pending.cancel(data, &remote).await?;
            return Err(error);
        }
        pending.finish(data, &remote).await?;
        crate::support::transcript::reconnected(&remote, &operation_id).await;
        Ok(())
    });
    crate::support::maintenance_as(&operation_id, token.as_deref(), work).await?;
    crate::system::restart_app(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn cancelled_return_never_removes_the_active_copy() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let attempt = "cd".repeat(16);
        let folder = data.join(format!("vps-return-{attempt}"));
        discard_copy(data, &attempt).await.unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("mywork.db"), b"database").unwrap();
        save(data, LOCAL, &attempt).unwrap();
        assert!(discard_copy(data, &attempt).await.is_err());
        assert_eq!(fs::read(folder.join("mywork.db")).unwrap(), b"database");
    }

    #[test]
    fn return_journal_remembers_attempt_and_scope_across_restart() {
        let install = "ab".repeat(16);
        let op = "cd".repeat(16);
        let profile = format!("vps-{install}-{}", "11".repeat(16));
        let dir = tempfile::tempdir().unwrap();
        let pending = Return::new(install.clone()).unwrap();
        pending.save(dir.path()).unwrap();
        let legacy = read::<Return>(&dir.path().join(PENDING)).unwrap().unwrap();
        assert_eq!(legacy.journal_id(), legacy.attempt);
        assert_eq!(legacy.journal_profile(), format!("vps-legacy-{install}"));
        let mut json = serde_json::to_value(&pending).unwrap();
        json["support_id"] = serde_json::json!(op);
        json["support_profile"] = serde_json::json!(profile);
        let restored: Return = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(restored.journal_id(), op);
        assert_eq!(restored.journal_profile(), profile);
        json["support_profile"] =
            serde_json::json!(format!("vps-{}-{}", "90".repeat(16), "11".repeat(16)));
        json["support_id"] = serde_json::json!("invalid");
        let mixed: Return = serde_json::from_value(json).unwrap();
        assert_eq!(mixed.journal_id(), pending.attempt);
        assert_eq!(mixed.journal_profile(), format!("vps-legacy-{install}"));
    }

    #[test]
    fn archive_warning_survives_restart_without_blocking_a_verified_return() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let mut pending = Return::new("e".repeat(32)).unwrap();
        pending.confirming = true;
        let next = pending.destination(data);
        fs::create_dir(&next).unwrap();
        fs::write(next.join("mywork.db"), b"copy").unwrap();
        let reply:remote::Reply=serde_json::from_value(serde_json::json!({
            "ok":true,"install_id":pending.installation,"operation_id":pending.attempt,
            "state":"archived","step":"archived","busy":false,"free_bytes":3000,"public":false,
            "https":{"proxy":"container","status":"off","rule":"changed","local":"unchecked",
                "backup_ready":false,"rollback":"none","archive_issue":{"stage":"ufw","code":"changed",
                "resource":"https","source":"server","checked_at":100}}
        })).unwrap();
        pending.accept_archive(data, &reply).unwrap();
        assert_eq!(resolve(data).unwrap(), next);
        assert!(archive_warning(&next));
        assert!(!archive_warning(data));
    }

    #[test]
    fn old_workshop_remains_in_place_and_only_the_committed_copy_opens() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        fs::write(data.join("mywork.db"), b"original").unwrap();
        let mut pending = Return::new("a".repeat(32)).unwrap();
        pending.save(data).unwrap();
        let next = pending.destination(data);
        fs::create_dir(&next).unwrap();
        fs::write(next.join("mywork.db"), b"copy").unwrap();
        assert_eq!(resolve(data).unwrap(), data);
        assert!(pending.commit(data).is_err());
        pending.confirming = true;
        pending.save(data).unwrap();
        assert_eq!(resolve(data).unwrap(), data);
        pending.commit(data).unwrap();
        assert_eq!(resolve(data).unwrap(), next);
        assert_eq!(fs::read(data.join("mywork.db")).unwrap(), b"original");
        fs::remove_file(next.join("mywork.db")).unwrap();
        assert!(resolve(data).is_err());
    }

    #[test]
    fn foreign_and_traversing_targets_are_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        // Отсутствие папки с допустимым именем отличается от отказа из-за имени.
        assert_eq!(copy_folder(data, &"b".repeat(32)), Ok(None));
        let foreign = "g".repeat(32);
        let folder = data.join(format!("vps-return-{foreign}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("mywork.db"), b"foreign").unwrap();
        for bad in ["../other", "", "/tmp", "a\\b", &foreign] {
            fs::write(data.join(LOCAL), serde_json::to_vec(bad).unwrap()).unwrap();
            assert!(resolve(data).is_err(), "{bad:?}");
            assert!(copy_folder(data, bad).is_err(), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn committed_pointer_skips_old_pending_and_ssh() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let mut pending = Return::new("a".repeat(32)).unwrap();
        pending.confirming = true;
        pending.save(data).unwrap();
        let next = pending.destination(data);
        fs::create_dir(&next).unwrap();
        fs::write(next.join("mywork.db"), b"copy").unwrap();
        pending.commit(data).unwrap();
        // Сбой между публикацией указателя и удалением старого журнала.
        pending.save(data).unwrap();
        fs::write(next.join("mywork.db"), b"changed locally").unwrap();
        recover(data).await.unwrap();
        assert_eq!(resolve(data).unwrap(), next);
    }

    #[test]
    fn only_a_remote_signed_in_owner_can_request_a_return() {
        assert!(remote_session(false, Some("session")));
        assert!(!remote_session(false, None));
        assert!(!remote_session(false, Some("")));
        assert!(!remote_session(true, Some("local")));
    }

    #[test]
    fn interrupted_return_never_cancels_an_accepted_confirmation() {
        let mut pending = Return::new("e".repeat(32)).unwrap();
        pending.confirming = true;
        let mut reply: remote::Reply = serde_json::from_value(serde_json::json!({
            "ok":true, "install_id":pending.installation, "operation_id":pending.attempt,
            "state":"exporting", "step":"export_ready", "busy":false,
            "free_bytes":3000, "public":false
        }))
        .unwrap();
        assert_eq!(pending.recovery(&reply), Ok(Recovery::Confirm));
        reply.step = "archiving".into();
        assert_eq!(pending.recovery(&reply), Ok(Recovery::Confirm));
        pending.confirming = false;
        assert!(pending.recovery(&reply).is_err());
        pending.confirming = true;
        reply.state = "archived".into();
        assert_eq!(pending.recovery(&reply), Ok(Recovery::Commit));
        reply.operation_id = Some("d".repeat(32));
        assert!(pending.recovery(&reply).is_err());
        reply.state = "active".into();
        assert_eq!(pending.recovery(&reply), Ok(Recovery::Cancel));
        reply.busy = true;
        assert!(pending.recovery(&reply).is_err());
        reply.busy = false;
        reply.install_id = "d".repeat(32);
        assert!(pending.recovery(&reply).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn pointer_never_accepts_a_symbolic_link() {
        let temp = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let id = "b".repeat(32);
        fs::write(other.path().join("mywork.db"), b"other").unwrap();
        std::os::unix::fs::symlink(other.path(), temp.path().join(format!("vps-return-{id}")))
            .unwrap();
        fs::write(temp.path().join(LOCAL), serde_json::to_vec(&id).unwrap()).unwrap();
        assert!(resolve(temp.path()).is_err());
    }

    #[test]
    fn unsafe_remote_names_never_become_local_paths() {
        for name in ["", ".", "..", "a/b", "a\\b", "C:foo", "a\0b"] {
            assert!(!super::super::ssh::safe_component(name));
        }
        assert!(super::super::ssh::safe_component("Заказ 001.jpg"));
    }
}

//! Один закрытый каталог на попытку. В команды попадают только имя этапа из списка
//! и случайный идентификатор. Параметры владельца идут через SFTP либо stdin.
use super::{
    new_id,
    ssh::{Output, SshSession},
    valid_id,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use mw_core::TransferReport;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(super) async fn content_name(path: &Path) -> Result<String, String> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| "transfer_failed")?;
    let mut sha = Sha256::new();
    let mut block = vec![0u8; 65536];
    loop {
        let n = file.read(&mut block).await.map_err(|_| "transfer_failed")?;
        if n == 0 {
            break;
        }
        sha.update(&block[..n]);
    }
    Ok(hex::encode(sha.finalize()))
}

const LARGE_FILE: u64 = 1024 * 1024;

use serde::Deserialize;
use std::{path::Path, sync::Arc};
use zeroize::Zeroizing;

const SCRIPT: &str = include_str!("../../../../../deploy/vps/vps.py");
const FILES: [(&str, &str); 4] = [
    ("vps.py", SCRIPT),
    (
        "compose.yaml",
        include_str!("../../../../../deploy/vps/compose.yaml"),
    ),
    (
        "proxy.conf",
        include_str!("../../../../../deploy/vps/proxy.conf"),
    ),
    (
        "create-db.sh",
        include_str!("../../../../../deploy/create-db.sh"),
    ),
];

pub(super) fn directory(id: &str) -> Result<String, String> {
    if !valid_id(id) {
        return Err("invalid".into());
    }
    Ok(format!(".mw-{id}"))
}

pub(super) fn error_code(reason: &str) -> &'static str {
    match reason {
        "unsupported" => "unsupported_system",
        "permission" => "sudo_denied",
        "disk" => "no_space",
        "conflict" => "occupied",
        "identity" => "wrong_server",
        "busy" => "busy",
        "package" => "bundle_invalid",
        "database" | "uncertain" | "verify" => "check_failed",
        "initialize" => "missing_admin",
        "transfer" => "transfer_failed",
        "port" | "certificate" | "proxy" => "publish_failed",
        "backup" => "backup_failed",
        _ => "install_failed",
    }
}

#[derive(Deserialize)]
pub(super) struct Backup {
    pub local_time: Option<String>,
}
#[derive(Deserialize)]
pub(super) struct Reply {
    pub ok: bool,
    pub install_id: String,
    pub operation_id: Option<String>,
    pub state: String,
    pub busy: bool,
    pub error: Option<String>,
    pub free_bytes: u64,
    pub report: Option<TransferReport>,
    pub last_backup: Option<Backup>,
    #[serde(default)]
    pub step: String,
    pub api_port: Option<u16>,
    pub tls_port: Option<u16>,
    pub version: Option<String>,
    pub public: bool,
    pub ca_data: Option<String>,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

impl Reply {
    pub fn success(self) -> Result<Self, String> {
        if self.busy {
            return Err("busy".into());
        }
        if !self.ok {
            return Err(error_code(self.error.as_deref().unwrap_or_default()).into());
        }
        Ok(self)
    }
    pub fn check_transfer(
        &self,
        id: &str,
        attempt: &str,
        expected: &TransferReport,
    ) -> Result<(), String> {
        if !self.ok
            || self.state != "staging"
            || self.busy
            || self.install_id != id
            || self.operation_id.as_deref() != Some(attempt)
            || self.report.as_ref() != Some(expected)
        {
            return Err("transfer_failed".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Remote {
    pub session: Arc<SshSession>,
    sudo: Option<Zeroizing<String>>,
    root: bool,
}

impl Remote {
    pub async fn new(session: Arc<SshSession>, password: Option<String>) -> Result<Self, String> {
        let id = session
            .exec("id -u", &[])
            .await
            .map_err(|_| "ssh_unreachable")?;
        if id.status != 0 {
            return Err("denied".into());
        }
        let root = id.stdout.trim_ascii() == b"0";
        let mut this = Self {
            session,
            sudo: None,
            root,
        };
        if !root && this.command("true").await?.status != 0 {
            let password = password
                .filter(|p| !p.is_empty() && !p.contains(['\n', '\r', '\0']))
                .ok_or("sudo_required")?;
            this.sudo = Some(Zeroizing::new(format!("{password}\n")));
            if this.command("true").await?.status != 0 {
                return Err("sudo_denied".into());
            }
        }
        Ok(this)
    }

    async fn command(&self, command: &str) -> Result<Output, String> {
        let prefix = match (self.root, self.sudo.is_some()) {
            (true, _) => "",
            (_, false) => "sudo -n -- ",
            _ => "sudo -k -S -p '' -- ",
        };
        let stdin = self.sudo.as_ref().map(|s| s.as_bytes()).unwrap_or_default();
        self.session
            .exec(&format!("{prefix}{command}"), stdin)
            .await
            .map_err(|_| "retry".into())
    }

    fn result(output: Output) -> Result<Reply, String> {
        let reply: Reply = serde_json::from_slice(&output.stdout).map_err(|_| {
            if output.status != 0 && !output.stderr.is_empty() {
                "install_failed"
            } else {
                "check_failed"
            }
        })?;
        if output.status != 0 && reply.ok {
            return Err("check_failed".into());
        }
        Ok(reply)
    }

    pub async fn inspect(&self, status: bool) -> Result<Reply, String> {
        // До подтверждения установки не создаём даже временную папку.
        let step = if status { "status" } else { "inspect" };
        let program = STANDARD.encode(SCRIPT);
        let output=self.command(&format!("/usr/bin/python3 -I -B -c 'import base64; __file__=\"vps.py\"; exec(base64.b64decode(\"{program}\"))' {step}")).await?;
        Self::result(output)
    }

    pub async fn stage(&self, attempt: &str, request: &serde_json::Value) -> Result<(), String> {
        let folder = directory(attempt)?;
        self.session.mkdir(&folder).await.map_err(|_| "retry")?;
        for (name, data) in FILES {
            self.session
                .upload(&format!("{folder}/{name}"), data.as_bytes())
                .await
                .map_err(|_| "retry")?;
        }
        let bytes = serde_json::to_vec(request).map_err(|_| "invalid")?;
        self.session
            .upload(&format!("{folder}/request.json"), &bytes)
            .await
            .map_err(|_| "retry".into())
    }

    pub async fn run(&self, attempt: &str, step: &'static str) -> Result<Reply, String> {
        if !matches!(
            step,
            "prepare"
                | "install"
                | "reset"
                | "activate"
                | "check"
                | "restart"
                | "start"
                | "backup"
                | "publish"
                | "cleanup"
                | "upgrade"
                | "export_ca"
                | "export_backup"
                | "export_local"
                | "confirm_export"
                | "cancel_export"
                | "verify_backup"
        ) {
            return Err("invalid".into());
        }
        let dir = directory(attempt)?;
        let reply = Self::result(
            self.command(&format!("/usr/bin/python3 -I -B {dir}/vps.py {step}"))
                .await?,
        )?;
        reply.success()
    }

    pub async fn manage(&self, id: &str, action: &'static str) -> Result<Reply, String> {
        let attempt = new_id()?;
        self.stage(
            &attempt,
            &serde_json::json!({"install_id":id,"operation_id":attempt}),
        )
        .await?;
        let result = self.run(&attempt, action).await?;
        if result.install_id != id || result.state != "active" {
            return Err("wrong_server".into());
        }
        Ok(result)
    }

    pub async fn csr(&self, attempt: &str) -> Result<Vec<u8>, String> {
        let dir = directory(attempt)?;
        let out=self.session.exec(&format!("cd {dir} && umask 077 && openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -subj /CN=MyWork -keyout server.key -outform DER"),&[]).await.map_err(|_|"retry")?;
        if out.status != 0 || out.stdout.is_empty() || out.stdout.len() > 8192 {
            return Err("publish_failed".into());
        }
        Ok(out.stdout)
    }

    // До блокировки отправляем крупные вложения из отдельного снимка.
    // Имя файла контролируем сами. Состав итоговой папки определит только
    // последний снимок, где сотрудник мог изменить или удалить любой файл.
    pub async fn warm(
        &self,
        attempt: &str,
        path: &Path,
        progress: impl Fn(u64) -> Result<(), String>,
    ) -> Result<HashSet<String>, String> {
        let target = format!("{}/warm", directory(attempt)?);
        let mut files = HashSet::new();
        let attachments = path.join("attachments");
        if !attachments.is_dir() {
            return Ok(files);
        }
        self.session.mkdir(&target).await.map_err(|_| "retry")?;
        let mut pending = vec![attachments];
        let mut sent = 0;
        while let Some(folder) = pending.pop() {
            for item in folder.read_dir().map_err(|_| "transfer_failed")? {
                let item = item.map_err(|_| "transfer_failed")?;
                let kind = item.file_type().map_err(|_| "transfer_failed")?;
                if kind.is_dir() {
                    pending.push(item.path());
                } else if kind.is_file() {
                    let len = item.metadata().map_err(|_| "transfer_failed")?.len();
                    if len < LARGE_FILE {
                        continue;
                    }
                    let digest = content_name(&item.path()).await?;
                    if files.insert(digest.clone()) {
                        progress(sent)?;
                        self.session
                            .upload_file(&format!("{target}/{digest}"), &item.path())
                            .await
                            .map_err(|_| "retry")?;
                        sent += len;
                        progress(sent)?;
                    }
                } else {
                    return Err("transfer_failed".into());
                }
            }
        }
        Ok(files)
    }
    pub async fn send_tree(
        &self,
        attempt: &str,
        path: &Path,
        mut warm: HashSet<String>,
        progress: impl Fn(u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let root = format!("{}/transfer", directory(attempt)?);
        let mut folders = vec![(path.to_owned(), root)];
        let mut bytes = 0;
        while let Some((source, target)) = folders.pop() {
            self.session.mkdir(&target).await.map_err(|_| "retry")?;
            for entry in source.read_dir().map_err(|_| "transfer_failed")? {
                let item = entry.map_err(|_| "transfer_failed")?;
                let kind = item.file_type().map_err(|_| "transfer_failed")?;
                let name = item
                    .file_name()
                    .into_string()
                    .map_err(|_| "transfer_failed")?;
                if name.contains(['/', '\\']) || name == ".." {
                    return Err("transfer_failed".into());
                }
                let dest = format!("{target}/{name}");
                if kind.is_dir() {
                    folders.push((item.path(), dest));
                } else if kind.is_file() {
                    let len = item.metadata().map_err(|_| "transfer_failed")?.len();
                    let reusable = if len >= LARGE_FILE && !warm.is_empty() {
                        warm.take(&content_name(&item.path()).await?)
                    } else {
                        None
                    };
                    if let Some(digest) = reusable {
                        self.session
                            .move_upload(&format!("{}/warm/{digest}", directory(attempt)?), &dest)
                            .await
                            .map_err(|_| "retry")?;
                    } else {
                        self.session
                            .upload_file(&dest, &item.path())
                            .await
                            .map_err(|_| "retry")?;
                    }
                    bytes += len;
                    progress(bytes)?;
                } else {
                    return Err("transfer_failed".into());
                }
            }
        }
        Ok(())
    }
}

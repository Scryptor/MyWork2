//! Один закрытый каталог на попытку. В команды попадают только имя этапа из списка
//! и случайный идентификатор. Параметры владельца идут через SFTP либо stdin.
use super::{
    diagnostics,
    inspection::{Https, Inspection, Issue},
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
        .inspect_err(|e| diagnostics::failure("Файл переноса", e))
        .map_err(|_| "transfer_failed")?;
    let mut sha = Sha256::new();
    let mut block = vec![0u8; 65536];
    loop {
        let n = file
            .read(&mut block)
            .await
            .inspect_err(|e| diagnostics::failure("Файл переноса", e))
            .map_err(|_| "transfer_failed")?;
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
const FILES: [(&str, &str); 6] = [
    ("vps.py", SCRIPT),
    (
        "https.py",
        include_str!("../../../../../deploy/vps/https.py"),
    ),
    (
        "proxy.compose.yaml",
        include_str!("../../../../../deploy/vps/proxy.compose.yaml"),
    ),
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

// В папке прерванной установки может лежать vps.py 0.2.4. Он принимает
// ровно одно действие. Новый идентификатор передаём самому интерпретатору.
fn script_command(dir: &str, step: &str, trace: Option<&str>) -> String {
    let option = trace
        .map(|id| format!(" -X mywork_journal={id}"))
        .unwrap_or_default();
    format!("/usr/bin/python3 -I -B{option} {dir}/vps.py {step}")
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
        "port" | "certificate" | "proxy" | "firewall" => "publish_failed",
        "backup" => "backup_failed",
        _ => "install_failed",
    }
}

#[derive(Deserialize)]
pub(super) struct Backup {
    pub local_time: Option<String>,
}
#[derive(Deserialize)]
pub(super) struct Step {
    message: String,
    failed: bool,
    ms: Option<u64>,
    at_ms: Option<i64>,
    #[serde(default)]
    success: bool,
    stream: Option<String>,
    journal_failure: Option<String>,
}

impl Step {
    fn record(&self, action: &str) {
        let time = self
            .at_ms
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|at| {
                format!(
                    "VPS {} · ",
                    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                )
            })
            .unwrap_or_default();
        let duration = self.ms.map(|n| format!(" · {n} мс")).unwrap_or_default();
        let stream = self
            .stream
            .as_ref()
            .map(|s| format!("{s} · "))
            .unwrap_or_default();
        let message = format!("{action} · {time}{stream}{}{duration}", self.message);
        if self.success && !self.failed {
            diagnostics::success(message)
        } else {
            diagnostics::record(self.failed, message);
        }
    }
}

pub(super) fn inline_step(line: &[u8]) -> bool {
    let Some(json) = line.strip_prefix(b"\x1eMW ") else {
        return false;
    };
    let Ok(step) = serde_json::from_slice::<Step>(json) else {
        return false;
    };
    if !crate::support::transcript::inline(json) {
        step.record("Поток VPS");
    }
    true
}
#[derive(Deserialize)]
pub(super) struct Reply {
    #[serde(default)]
    pub steps: Vec<Step>,
    journal_trace: Option<String>,
    #[serde(default)]
    saved_error: bool,
    pub inspection: Option<Inspection>,
    pub issue: Option<Issue>,
    pub https: Option<Https>,
    pub ok: bool,
    pub install_id: String,
    pub operation_id: Option<String>,
    pub state: String,
    pub busy: bool,
    pub error: Option<String>,
    pub free_bytes: u64,
    health_state: Option<String>,
    port_free: Option<bool>,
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
    pub(super) fn prior_failure(&self, action: &str) -> bool {
        self.saved_error && !self.busy && !self.ok && matches!(action, "inspect" | "status")
    }

    pub(super) fn record(&self, action: &str) {
        for step in &self.steps {
            step.record(action);
        }
        self.record_facts(action);
        let prior = self.prior_failure(action);
        if let Some(issue) = &self.issue {
            if prior {
                issue.history(action);
            } else {
                issue.record(action);
            }
        }
        if let Some(view) = &self.https {
            // Снимок HTTPS включает старый отказ даже у успешной команды
            // создания копии. Новую локальную ошибку даёт свежая проверка TLS.
            let history = !matches!(
                action,
                "publish" | "allow_https" | "confirm_https" | "cancel_https" | "rollback"
            ) || self.ok && !self.busy;
            if let Some(issue) = &view.issue
                && Some(issue) != self.issue.as_ref()
            {
                if history && view.local != "failed" {
                    issue.history("HTTPS на сервере");
                } else {
                    issue.record("HTTPS на сервере");
                }
            }
            if let Some(issue) = &view.rollback_issue {
                if history {
                    issue.history("Откат HTTPS");
                } else {
                    issue.record("Откат HTTPS");
                }
            }
            if let Some(issue) = &view.archive_issue {
                if action == "confirm_export" {
                    issue.record("Возврат мастерской");
                } else {
                    issue.history("Возврат мастерской");
                }
            }
        }
        let status = if self.busy {
            "busy"
        } else if self.ok {
            "ok"
        } else {
            self.error.as_deref().unwrap_or("причина не передана")
        };
        let prefix = if prior {
            "сохранённый отказ · "
        } else {
            ""
        };
        diagnostics::record(
            (!self.ok && !prior) || self.busy,
            format!(
                "vps.py {action} · {prefix}{status} · состояние {} · этап {}",
                self.state, self.step
            ),
        );
    }

    fn record_facts(&self, action: &str) {
        let port = |value: Option<u16>| value.map_or_else(|| "—".to_owned(), |p| p.to_string());
        let mut facts = format!(
            "{action} · VPS · установка {} · операция {} · версия {} · свободно {} байт · HTTP {} · порт TLS {} · публикация {}",
            self.install_id,
            self.operation_id.as_deref().unwrap_or("—"),
            self.version.as_deref().unwrap_or("—"),
            self.free_bytes,
            port(self.api_port),
            port(self.tls_port),
            self.public
        );
        if let Some(free) = self.port_free {
            facts.push_str(&format!(" · порт TLS свободен {free}"));
        }
        if let Some(health) = &self.health_state {
            facts.push_str(&format!(" · состояние файлов {health}"));
        }
        if let Some(inspection) = &self.inspection {
            let services = inspection
                .services
                .iter()
                .map(|s| {
                    format!(
                        "{} ({})",
                        s.port,
                        s.name.as_deref().unwrap_or("служба неизвестна")
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let addresses = inspection
                .addresses
                .iter()
                .map(|a| format!("{} ({})", a.address, a.network))
                .collect::<Vec<_>>()
                .join(", ");
            facts.push_str(&format!(
                "\nОсмотр {} · Docker {} · Engine {} · Compose {} · запущено {} · остановлено {} · UFW {} · прокси {}\nАдреса (получены {}) · {}\nЗанятые порты ({}) · {}\nВыбор портов · HTTP {} · HTTPS {}",
                inspection.checked_at, inspection.docker, inspection.engine_version.as_deref().unwrap_or("—"),
                inspection.compose_version.as_deref().unwrap_or("—"), inspection.running, inspection.stopped, inspection.ufw,
                inspection.proxy, inspection.addresses_known, if addresses.is_empty() {"—"} else {&addresses},
                inspection.services_status, if services.is_empty() {"—"} else {&services},
                port(inspection.http_port), port(inspection.https_port)
            ));
        }
        if let Some(h) = &self.https {
            facts.push_str(&format!(
                "\nHTTPS · {} · проверка на сервере {} · правило UFW {} · откат {} · {}",
                h.status,
                h.local,
                h.rule,
                h.rollback,
                serde_json::to_string(h).unwrap_or_default()
            ));
        }
        if let Some(report) = &self.report {
            facts.push_str(&format!("\nПеренос · заказов {} · клиентов {} · строк {} · вложений {} · файлов {} · {} байт", report.orders, report.clients, report.rows, report.attachments, report.files, report.bytes));
        }
        if let Some(time) = self
            .last_backup
            .as_ref()
            .and_then(|backup| backup.local_time.as_deref())
        {
            facts.push_str(&format!("\nПоследняя копия · {time}"));
        }
        if let Some(size) = self.size {
            facts.push_str(&format!(" · размер {} байт", size));
        }
        if let Some(digest) = &self.sha256 {
            facts.push_str(&format!(" · SHA-256 {digest}"));
        }
        diagnostics::record(false, facts);
    }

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

// Вызов установщика возвращает структурированный ответ отдельными шагами.
// Стандартный ввод и содержимое запроса сюда не передаются.
fn log_exit(label: &str, output: &Output) {
    let mut message = format!("{label} · код выхода {}", output.status);
    if label == "id -u" && !output.stdout.is_empty() {
        message.push_str(&format!(
            "\nstdout · {}",
            String::from_utf8_lossy(&output.stdout)
        ));
    }
    if !output.stderr.is_empty() {
        message.push_str(&format!(
            "\nstderr · {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    // Сначала проверяем возможность работы без пароля. Если он требуется,
    // окончательный результат даст повтор с паролем или ошибка sudo_required.
    let prior = output.status == 1
        && label.split_whitespace().last().is_some_and(|action| {
            matches!(action, "inspect" | "status")
                && serde_json::from_slice::<Reply>(&output.stdout)
                    .is_ok_and(|reply| reply.prior_failure(action))
        });
    diagnostics::record(
        output.status != 0 && !prior && label != "sudo -k -n -- true",
        message,
    );
}

#[derive(Clone)]
pub(crate) struct Remote {
    pub session: Arc<SshSession>,
    sudo: Option<Zeroizing<String>>,
    root: bool,
}

impl Remote {
    pub(super) async fn new(
        session: Arc<SshSession>,
        password: Option<String>,
    ) -> Result<Self, String> {
        let id = session
            .exec("id -u", &[])
            .await
            .map_err(|_| "ssh_unreachable")?;
        log_exit("id -u", &id);
        if id.status != 0 {
            return Err("denied".into());
        }
        let root = id.stdout.trim_ascii() == b"0";
        let mut this = Self {
            session,
            sudo: None,
            root,
        };
        if !root && this.command("true", "true").await?.status != 0 {
            let password = password
                .filter(|p| !p.is_empty() && !p.contains(['\n', '\r', '\0']))
                .ok_or("sudo_required")?;
            this.sudo = Some(Zeroizing::new(format!("{password}\n")));
            if this.command("true", "true").await?.status != 0 {
                return Err("sudo_denied".into());
            }
        }
        Ok(this)
    }

    /// Только пароль, который сервер действительно потребовал и принял.
    pub(super) fn sudo_password(&self) -> Option<&str> {
        self.sudo.as_ref()?.strip_suffix('\n')
    }

    pub(crate) fn journal_host(&self) -> String {
        Self::host_key(&self.session.proof)
    }

    pub(super) fn host_key(proof: &super::ssh::HostProof) -> String {
        format!(
            "{}@{}:{} · {}",
            proof.target.login, proof.target.ip, proof.target.port, proof.fingerprint
        )
    }

    async fn journal_command(
        &self,
        mode: &str,
        id: &str,
        offset: u64,
        file: Option<&mut std::fs::File>,
    ) -> Result<Output, String> {
        if !valid_id(id) || !matches!(mode, "list" | "copy") {
            return Err("invalid".into());
        }
        let reader = STANDARD.encode(include_bytes!("../../../../../deploy/vps/read_journal.py"));
        let prefix = self.prefix();
        let command = format!(
            "{prefix}/usr/bin/python3 -I -B -c 'import base64;exec(base64.b64decode(\"{reader}\"))' {mode} {id} {offset}"
        );
        let stdin = self.sudo.as_ref().map(|s| s.as_bytes()).unwrap_or_default();
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            self.session.exec_to(&command, stdin, file),
        )
        .await
        .map_err(|_| "Истекло время чтения журнала VPS. Полученная часть сохранена.")??;
        if out.status != 0 && !(mode == "copy" && out.status == 44) {
            return Err(format!(
                "Чтение журнала VPS · код выхода {} · {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(out)
    }

    pub(crate) async fn read_journal(
        &self,
        id: &str,
        offset: u64,
        file: &mut std::fs::File,
    ) -> Result<bool, String> {
        self.journal_command("copy", id, offset, Some(file))
            .await
            .map(|out| out.status == 0)
    }

    pub(crate) async fn background_journals(
        &self,
        installation: &str,
    ) -> Result<std::collections::BTreeMap<String, (String, i64)>, String> {
        let data = self.journal_command("list", installation, 0, None).await?;
        serde_json::from_slice(&data.stdout).map_err(|e| format!("Список журналов VPS · {e}"))
    }

    fn prefix(&self) -> &'static str {
        match (self.root, self.sudo.is_some()) {
            (true, _) => "",
            // Временный допуск от другой команды не поможет после перезапуска.
            (_, false) => "sudo -k -n -- ",
            _ => "sudo -k -S -p '' -- ",
        }
    }

    async fn command(&self, action: &str, command: &str) -> Result<Output, String> {
        let prefix = self.prefix();
        diagnostics::record(false, format!("SSH · запуск {prefix}{action}"));
        let stdin = self.sudo.as_ref().map(|s| s.as_bytes()).unwrap_or_default();
        let output = self
            .session
            .exec(&format!("{prefix}{command}"), stdin)
            .await
            .inspect_err(|e| {
                diagnostics::failure(
                    &format!("{action} · ответ SSH не получен, этапы команды на VPS недоступны"),
                    e,
                )
            })
            .map_err(|_| "retry")?;
        log_exit(&format!("{prefix}{action}"), &output);
        Ok(output)
    }

    fn result(step: &str, output: Output) -> Result<Reply, String> {
        let mut reply: Reply = serde_json::from_slice(&output.stdout).map_err(|e| {
            let mut message = format!(
                "Ответ vps.py {step} · получено {} байт, этапы команды на VPS недоступны · {e}",
                output.stdout.len()
            );
            if !output.stdout.is_empty() {
                message.push_str(&format!(
                    "\nstdout · {}",
                    String::from_utf8_lossy(&output.stdout)
                ));
            }
            diagnostics::record(true, message);
            if output.status != 0 && !output.stderr.is_empty() {
                "install_failed"
            } else {
                "check_failed"
            }
        })?;
        reply.record(step);
        if let Some(https) = reply.https.as_mut()
            && let Some(server) = https.now.take()
            && let Some(deadline) = https.deadline.as_mut()
        {
            use mw_core::Clock;
            let remaining = deadline.saturating_sub(server);
            *deadline = mw_core::SystemClock
                .now_utc()
                .timestamp()
                .saturating_add(remaining);
        }
        if output.status != 0 && reply.ok {
            return Err("check_failed".into());
        }
        Ok(reply)
    }

    pub(super) async fn inspect(&self, status: bool) -> Result<Reply, String> {
        // До подтверждения установки не создаём даже временную папку.
        let step = if status { "status" } else { "inspect" };
        // Запрос exec должен помещаться в пакет SSH. Весь stdin остаётся за sudo.
        use std::io::Read;
        // Для осмотра передаём код без строк комментариев, сохраняя номера
        // строк traceback. При установке через SFTP передаём исходник целиком.
        let source = SCRIPT
            .split('\n')
            .map(|line| {
                if line.trim_start().starts_with('#') {
                    ""
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut bytes = vec![];
        flate2::read::ZlibEncoder::new(source.as_bytes(), flate2::Compression::best())
            .read_to_end(&mut bytes)
            .map_err(|_| "check_failed")?;
        let program = STANDARD.encode(bytes);
        let command = format!(
            "/usr/bin/python3 -I -B -c 'import base64,zlib; __file__=\"vps.py\"; exec(zlib.decompress(base64.b64decode(\"{program}\")))' {step}"
        );
        let output =
            crate::support::transcript::inspect(step, self.command(step, &command)).await?;
        Self::result(step, output)
    }

    pub(super) async fn stage(
        &self,
        attempt: &str,
        request: &serde_json::Value,
    ) -> Result<(), String> {
        let folder = directory(attempt)?;
        diagnostics::record(false, format!("SFTP · подготовка {folder}"));
        let upload = self.session.begin_upload().await.map_err(|_| "retry")?;
        upload.mkdir(&folder).await.map_err(|_| "retry")?;
        for (name, data) in FILES {
            upload
                .write(&format!("{folder}/{name}"), data.as_bytes())
                .await
                .map_err(|_| "retry")?;
        }
        let bytes = serde_json::to_vec(request).map_err(|_| "invalid")?;
        upload
            .write(&format!("{folder}/request.json"), &bytes)
            .await
            .map_err(|_| "retry".into())
    }

    pub(super) async fn run(&self, attempt: &str, step: &'static str) -> Result<Reply, String> {
        self.call(attempt, step).await?.success()
    }

    /// При потере ответа установщик может ещё работать с файлами этой попытки.
    pub(super) async fn temporary(
        &self,
        attempt: &str,
        step: &'static str,
    ) -> Result<Reply, String> {
        let reply = self.call(attempt, step).await?;
        self.discard(attempt, step == "upgrade" && (!reply.ok || reply.busy))
            .await;
        if !reply.ok
            && !reply.busy
            && matches!(step, "start" | "start_private")
            && reply.error.as_deref() == Some("port")
        {
            return Err("occupied".into());
        }
        Ok(reply)
    }

    pub(super) async fn call(&self, attempt: &str, step: &'static str) -> Result<Reply, String> {
        if !matches!(
            step,
            "prepare"
                | "install"
                | "reset"
                | "activate"
                | "check"
                | "restart"
                | "start"
                | "start_private"
                | "backup"
                | "publish"
                | "diagnose"
                | "allow_https"
                | "confirm_https"
                | "cancel_https"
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
        diagnostics::record(false, format!("vps.py {step} · попытка {attempt}"));
        let capture = crate::support::transcript::begin(self, step);
        let command = script_command(&dir, step, capture.as_ref().map(|c| c.id()));
        let output = crate::support::transcript::relay(step, self.command(step, &command)).await;
        let result = output.and_then(|output| Self::result(step, output));
        if let Some(mut capture) = capture {
            let issue = result.as_ref().ok().and_then(|reply| {
                if reply.journal_trace.as_deref() != Some(capture.id()) {
                    Some("legacy")
                } else {
                    reply
                        .steps
                        .iter()
                        .find_map(|s| s.journal_failure.as_deref())
                }
            });
            let received = async {
                match issue {
                    Some("legacy") => capture.finish("Установщик не подтвердил отдельный журнал. Доступны только шаги ответа.").await,
                    Some("stream") => capture.finish("Не удалось создать файл на VPS. Вывод передавался по SSH.").await,
                    _ if self.session.closed() => Ok(()),
                    _ => {
                        capture.download(self).await?;
                        if issue == Some("partial") {
                            capture.finish("Запись файла на VPS прервалась. Продолжение передавалось по SSH.").await?;
                        }
                        Ok(())
                    }
                }
            };
            if let Err(error) = Box::pin(received).await {
                diagnostics::failure("Не удалось получить журнал VPS", &error);
            }
        }
        result
    }

    pub(super) async fn discard(&self, attempt: &str, cleanup: bool) {
        let result = async {
            let folder = directory(attempt)?;
            self.session
                .discard_inbox(&folder, async {
                    if cleanup {
                        self.run(attempt, "cleanup").await?;
                    }
                    Ok(())
                })
                .await
        }
        .await;
        if let Err(code) = result {
            diagnostics::failure(
                &format!("Не удалось убрать папку попытки {attempt} на VPS"),
                &code,
            );
        }
    }

    pub(super) async fn manage(&self, id: &str, action: &'static str) -> Result<Reply, String> {
        let attempt = new_id()?;
        self.stage(
            &attempt,
            &serde_json::json!({"install_id":id,"operation_id":attempt}),
        )
        .await?;
        let result = self.temporary(&attempt, action).await?.success()?;
        if result.install_id != id || result.state != "active" {
            return Err("wrong_server".into());
        }
        Ok(result)
    }

    pub(super) async fn csr(&self, attempt: &str) -> Result<Vec<u8>, String> {
        let dir = directory(attempt)?;
        let out=self.session.exec(&format!("cd {dir} && umask 077 && openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -subj /CN=MyWork -keyout server.key -outform DER"),&[]).await.map_err(|_|"retry")?;
        log_exit("openssl req -new -newkey ec", &out);
        if out.status != 0 || out.stdout.is_empty() || out.stdout.len() > 8192 {
            return Err("publish_failed".into());
        }
        Ok(out.stdout)
    }

    // До блокировки отправляем крупные вложения из отдельного снимка.
    // Имя файла контролируем сами. Состав итоговой папки определит только
    // последний снимок, где сотрудник мог изменить или удалить любой файл.
    pub(super) async fn warm(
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
        let upload = self.session.begin_upload().await.map_err(|_| "retry")?;
        upload.mkdir(&target).await.map_err(|_| "retry")?;
        let mut pending = vec![attachments];
        let mut sent = 0;
        while let Some(folder) = pending.pop() {
            for item in folder
                .read_dir()
                .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                .map_err(|_| "transfer_failed")?
            {
                let item = item
                    .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                    .map_err(|_| "transfer_failed")?;
                let kind = item
                    .file_type()
                    .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                    .map_err(|_| "transfer_failed")?;
                if kind.is_dir() {
                    pending.push(item.path());
                } else if kind.is_file() {
                    let len = item
                        .metadata()
                        .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                        .map_err(|_| "transfer_failed")?
                        .len();
                    if len < LARGE_FILE {
                        continue;
                    }
                    let digest = content_name(&item.path()).await?;
                    if files.insert(digest.clone()) {
                        progress(sent)?;
                        upload
                            .write_file(&format!("{target}/{digest}"), &item.path())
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
    pub(super) async fn send_tree(
        &self,
        attempt: &str,
        path: &Path,
        mut warm: HashSet<String>,
        progress: impl Fn(u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let root = format!("{}/transfer", directory(attempt)?);
        let upload = self.session.begin_upload().await.map_err(|_| "retry")?;
        let mut folders = vec![(path.to_owned(), root)];
        let mut bytes = 0;
        while let Some((source, target)) = folders.pop() {
            upload.mkdir(&target).await.map_err(|_| "retry")?;
            for entry in source
                .read_dir()
                .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                .map_err(|_| "transfer_failed")?
            {
                let item = entry
                    .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                    .map_err(|_| "transfer_failed")?;
                let kind = item
                    .file_type()
                    .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                    .map_err(|_| "transfer_failed")?;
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
                    let len = item
                        .metadata()
                        .inspect_err(|e| diagnostics::failure("Файл переноса", e))
                        .map_err(|_| "transfer_failed")?
                        .len();
                    let reusable = if len >= LARGE_FILE && !warm.is_empty() {
                        warm.take(&content_name(&item.path()).await?)
                    } else {
                        None
                    };
                    if let Some(digest) = reusable {
                        upload
                            .rename(&format!("{}/warm/{digest}", directory(attempt)?), &dest)
                            .await
                            .map_err(|_| "retry")?;
                    } else {
                        upload
                            .write_file(&dest, &item.path())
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

#[cfg(test)]
#[tokio::test]
async fn successful_inspection_with_stored_error_does_not_report_a_new_failure() {
    use serde_json::json;
    for saved in [true, false] {
        let output = Output { status:1, stderr:vec![], stdout:json!({
            "ok":false,"error":"backup","state":"active","install_id":"synthetic","step":"ready",
            "issue":{"source":"server","resource":"active","stage":"ready","code":"backup","checked_at":1},
            "busy":false,"public":false,"free_bytes":100,"saved_error":saved,
        }).to_string().into_bytes() };
        let events = diagnostics::capture(async {
            log_exit("sudo -k -n -- inspect", &output);
            let reply = Remote::result("inspect", output).unwrap();
            assert!(!reply.ok);
        })
        .await;
        assert_eq!(events.iter().any(|(failed, _)| *failed), !saved);
        assert!(
            events
                .iter()
                .any(|(_, message)| message.contains("ready/backup"))
        );
    }
}

#[cfg(test)]
#[test]
#[allow(clippy::unwrap_used)]
fn server_deadline_is_converted_to_the_local_clock() {
    use mw_core::Clock;
    use serde_json::json;
    let local = mw_core::SystemClock.now_utc().timestamp();
    for now in [None, Some(local - 360), Some(local + 360)] {
        let deadline = now.unwrap_or(local - 360) + 300;
        let mut reply = json!({"ok":true,"install_id":"example","busy":false,"state":"active","public":true,"free_bytes":3000,
            "https":{"proxy":"container","status":"pending","local":"ok","rule":"available","deadline":deadline,
            "rollback":"none","backup_ready":false}});
        if let Some(now) = now {
            reply["https"]["now"] = json!(now);
        }
        let output = Output {
            status: 0,
            stderr: vec![],
            stdout: serde_json::to_vec(&reply).unwrap(),
        };
        let https = Remote::result("diagnose", output).unwrap().https.unwrap();
        let expected = if now.is_some() { local + 300 } else { deadline };
        assert!(https.deadline.unwrap().abs_diff(expected) <= 2);
        assert!(serde_json::to_value(&https).unwrap().get("now").is_none());
    }
}

#[cfg(test)]
#[tokio::test]
async fn old_https_issue_is_not_a_new_ssh_or_backup_failure() {
    use serde_json::json;
    let issue = json!({"stage":"proxy","code":"start","source":"server","resource":"proxy","checked_at":12});
    let mut reply: Reply = serde_json::from_value(json!({
        "ok":true,"install_id":"example","busy":false,"state":"active","public":false,"free_bytes":1000,
        "https":{"proxy":"none","status":"off","rule":"available","local":"unchecked",
        "rollback":"failed","rollback_issue":issue,"issue":issue,"backup_ready":false}
    })).unwrap();
    for action in ["inspect", "backup", "status", "diagnose"] {
        let events = diagnostics::capture(async { reply.record(action) }).await;
        assert!(events.iter().all(|(failed, _)| !failed), "{action}");
        assert!(
            events
                .iter()
                .any(|(_, m)| m.contains("Сохранённая причина") && m.contains("proxy/start"))
        );
    }
    reply.ok = false;
    reply.error = Some("proxy".into());
    reply.issue = Some(serde_json::from_value(issue).unwrap());
    let events = diagnostics::capture(async { reply.record("publish") }).await;
    assert!(
        events
            .iter()
            .any(|(failed, m)| *failed && m.contains("proxy/start"))
    );
}

#[cfg(test)]
#[test]
fn interrupted_legacy_install_still_receives_a_single_action() {
    let id = "ab".repeat(16);
    let dir = directory(&id).unwrap();
    for step in ["install", "activate", "reset"] {
        let command = script_command(&dir, step, Some(&id));
        assert_eq!(
            command,
            format!("/usr/bin/python3 -I -B -X mywork_journal={id} {dir}/vps.py {step}")
        );
        assert_eq!(
            script_command(&dir, step, None),
            format!("/usr/bin/python3 -I -B {dir}/vps.py {step}")
        );
    }
}

#[cfg(test)]
#[tokio::test]
async fn passwordless_sudo_probe_does_not_report_a_failed_login() {
    let events = diagnostics::capture(async {
        let mut output = Output {
            status: 1,
            stdout: vec![],
            stderr: b"a password is required".to_vec(),
        };
        log_exit("sudo -k -n -- true", &output);
        log_exit("sudo -k -S -p '' -- true", &output);
        output.status = 0;
        log_exit("sudo -k -S -p '' -- true", &output);
    })
    .await;
    assert!(!events[0].0 && events[0].1.contains("код выхода 1"));
    assert!(events[1].0 && !events[2].0);
}

#[tokio::test]
async fn command_diagnostics_preserve_remote_reason_and_distinguish_lost_replies() {
    let events = diagnostics::capture(async {
        let output = Output {
            status: 1,
            stdout: b"{\"steps\":[{\"message\":\"ufw status\\nStatus: active\"}".to_vec(),
            stderr: b"nginx: token=unexpected on line 17\nfile /etc/nginx/proxy.conf".to_vec(),
        };
        log_exit("nginx -t", &output);
        assert!(Remote::result("diagnose", output).is_err());
    })
    .await;
    assert!(
        events[0]
            .1
            .contains("token=unexpected on line 17\nfile /etc/nginx/proxy.conf")
    );
    assert!(events[1].0 && events[1].1.contains("diagnose") && events[1].1.contains("этапы"));
    assert!(
        events[1].1.contains(r"ufw status\nStatus: active"),
        "{}",
        events[1].1
    );
}

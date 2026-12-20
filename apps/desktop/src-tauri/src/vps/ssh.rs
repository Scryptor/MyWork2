//! Отдельное знакомство с VPS и повторная проверка перед каждым входом.
use super::{
    agent, diagnostics,
    keys::{self, AuthMethod, Credential},
};
use russh::{
    ChannelMsg, MethodKind, client,
    keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
};
use russh_sftp::{
    client::{RawSftpSession, SftpSession},
    protocol::{FileAttributes, OpenFlags},
};
use serde::{Deserialize, Serialize};
use std::{
    net::Ipv4Addr,
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{io::AsyncRead, time::timeout};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const CHANGED: &str =
    "Ключ сервера изменился. Пароль не отправлен. Сверьте новый отпечаток в панели хостинга.";
const KEY_ONLY: &str =
    "Этот сервер не принимает пароль. Выберите SSH-ключ, указанный при аренде сервера.";
const PASSWORD_REJECTED: &str =
    "Сервер не принял пароль. Проверьте логин и пароль SSH в панели хостинга.";
const KEY_REJECTED: &str =
    "Сервер не принял выбранный ключ. Проверьте логин и открытый ключ в панели хостинга.";
const NO_KEY: &str =
    "Сервер не разрешает вход с SSH-ключом. Проверьте настройки в панели хостинга.";
const AGENT_FAILED: &str =
    "SSH-агент не подтвердил вход. Разблокируйте выбранный ключ или выберите файл.";
const DISCONNECTED: &str = "Связь с VPS прервалась. Проверьте подключение и повторите попытку.";
const COMMAND_FAILED: &str = "VPS не подтвердил завершение команды. Проверьте состояние сервера.";
const FILE_FAILED: &str =
    "Не удалось передать файл по SFTP. Проверьте права на папку, свободное место и подключение.";
const SFTP_UNAVAILABLE: &str =
    "На VPS недоступен SFTP. Уточните у хостинга, как разрешить передачу файлов по SSH.";
pub(super) const TUNNEL_UNAVAILABLE: &str = "Сервер не разрешил открыть канал SSH к MyWork. Уточните у хостинга, разрешена ли переадресация на локальный порт MyWork.";

#[derive(Debug)]
pub(super) enum ChannelFailure {
    Refused,
    Broken,
}

pub fn error_code(message: &str) -> &'static str {
    match message {
        CHANGED => "host_changed",
        KEY_ONLY => "key_only",
        PASSWORD_REJECTED => "password_rejected",
        NO_KEY | KEY_REJECTED | keys::CHANGED => "key_rejected",
        keys::PUBLIC => "key_public",
        keys::KEY_ERROR => "key_invalid",
        keys::LOCKED => "key_locked",
        AGENT_FAILED | agent::UNAVAILABLE | agent::EMPTY | agent::MISSING => "agent_unavailable",
        _ => "ssh_unreachable",
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SshTarget {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub login: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostProof {
    pub target: SshTarget,
    pub fingerprint: String,
}

struct HostCheck {
    expected: Option<String>,
    observed: Arc<OnceLock<String>>,
}

impl client::Handler for HostCheck {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        host: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fingerprint = host.public_key().fingerprint(HashAlg::Sha256).to_string();
        let matches = self
            .expected
            .as_ref()
            .is_none_or(|value| *value == fingerprint);
        Ok(self.observed.set(fingerprint).is_ok() && matches)
    }
}

pub struct SshSession {
    client: client::Handle<HostCheck>,
    pub(super) proof: HostProof,
    pub(super) method: AuthMethod,
}

async fn handshake(
    target: &SshTarget,
    expected: Option<&str>,
) -> Result<(client::Handle<HostCheck>, String), String> {
    if target.port == 0
        || target.ip.is_unspecified()
        || target.ip.is_multicast()
        || target.ip.is_broadcast()
        || target.login.is_empty()
        || target.login.len() > 128
        || target
            .login
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Проверьте IP, порт и логин SSH.".into());
    }
    let config = client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    };
    let observed = Arc::new(OnceLock::new());
    let check = HostCheck {
        expected: expected.map(str::to_owned),
        observed: observed.clone(),
    };
    let label = format!("SSH {}:{}", target.ip, target.port);
    let started = std::time::Instant::now();
    let result = timeout(
        CONNECT_TIMEOUT,
        client::connect(Arc::new(config), (target.ip, target.port), check),
    )
    .await;
    let label = format!("{label} · {} мс", started.elapsed().as_millis());
    match &result {
        Err(e) => diagnostics::failure(&label, e),
        Ok(Err(e)) => diagnostics::failure(&label, e),
        Ok(Ok(_)) => diagnostics::record(
            false,
            format!(
                "{label} · ключ {}",
                observed.get().map_or("не получен", String::as_str)
            ),
        ),
    }
    if let (Some(expected), Some(actual)) = (expected, observed.get())
        && expected != actual
    {
        diagnostics::record(
            true,
            format!("{label} · ожидался {expected}, получен {actual}"),
        );
        return Err(CHANGED.into());
    }
    let connection = result.ok().and_then(Result::ok).ok_or_else(|| {
        format!("Не удалось подключиться к {} через порт {}. Проверьте адрес и порт SSH в панели хостинга.",target.ip,target.port)
    })?;
    Ok((connection, observed.get().cloned().ok_or(DISCONNECTED)?))
}

pub async fn probe_host(target: SshTarget) -> Result<HostProof, String> {
    let (_, fingerprint) = handshake(&target, None).await?;
    Ok(HostProof {
        target,
        fingerprint,
    })
}

pub async fn connect(proof: &HostProof, credential: &Credential) -> Result<SshSession, String> {
    let (mut client, _) = handshake(&proof.target, Some(&proof.fingerprint)).await?;
    let login = proof.target.login.as_str();
    let method = credential.method();
    let accepted = timeout(
        Duration::from_secs(90),
        authenticate(&mut client, login, credential),
    )
    .await
    .inspect_err(|e| diagnostics::failure("Вход SSH", e))
    .map_err(
        |_| "Истекло время ожидания входа по SSH. Проверьте подключение и доступ к ключу.",
    )??;
    diagnostics::record(
        !accepted.success(),
        format!(
            "SSH · вход {method:?} · {}",
            if accepted.success() {
                "подтверждён"
            } else {
                "отклонён"
            }
        ),
    );
    if !accepted.success() {
        return Err(if method == AuthMethod::Password {
            PASSWORD_REJECTED
        } else {
            KEY_REJECTED
        }
        .into());
    }
    Ok(SshSession {
        client,
        proof: proof.clone(),
        method,
    })
}

async fn authenticate(
    client: &mut client::Handle<HostCheck>,
    login: &str,
    credential: &Credential,
) -> Result<client::AuthResult, String> {
    // Запрашиваем методы без секрета. Вход без проверки реквизитов не принимаем.
    let client::AuthResult::Failure {
        remaining_methods, ..
    } = client
        .authenticate_none(login)
        .await
        .inspect_err(|e| diagnostics::failure("SSH", e))
        .map_err(|_| DISCONNECTED)?
    else {
        return Err(
            "Сервер не потребовал проверку реквизитов SSH. Проверьте настройки входа.".to_owned(),
        );
    };
    if let Credential::Password(password) = credential {
        if !remaining_methods.contains(&MethodKind::Password) {
            return Err(KEY_ONLY.into());
        }
        return client
            .authenticate_password(login, password.as_str())
            .await
            .inspect_err(|e| diagnostics::failure("SSH", e))
            .map_err(|_| DISCONNECTED.to_owned());
    }
    if !remaining_methods.contains(&MethodKind::PublicKey) {
        return Err(NO_KEY.into());
    }
    let hash = client
        .best_supported_rsa_hash()
        .await
        .inspect_err(|e| diagnostics::failure("SSH", e))
        .map_err(|_| DISCONNECTED)?
        .flatten();
    if let Credential::Agent { fingerprint } = credential {
        let (mut signer, key) =
            agent::selected(fingerprint, client.agent_session_binding()).await?;
        client
            .authenticate_publickey_with(login, key, hash, &mut signer)
            .await
            .inspect_err(|e| diagnostics::failure("SSH-агент", e))
            .map_err(|_| AGENT_FAILED.to_owned())
    } else {
        let key = keys::unlocked(credential).await?;
        client
            .authenticate_publickey(login, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
            .await
            .inspect_err(|e| diagnostics::failure("SSH", e))
            .map_err(|_| DISCONNECTED.to_owned())
    }
}

/// Вывод не сериализуется в IPC и не попадает в сообщения об ошибках.
pub struct Output {
    pub status: u32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Оба канала живут на протяжении одной передачи. Низкоуровневый
/// интерфейс нужен для установки прав 0700 при создании папок.
pub(super) struct Upload {
    files: SftpSession,
    folders: RawSftpSession,
}

impl Upload {
    pub(super) async fn mkdir(&self, remote: &str) -> Result<(), String> {
        self.folders
            .mkdir(
                remote,
                FileAttributes {
                    permissions: Some(0o700),
                    ..Default::default()
                },
            )
            .await
            .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
            .map_err(|_| FILE_FAILED)?;
        Ok(())
    }

    pub(super) async fn write(&self, remote: &str, data: &[u8]) -> Result<(), String> {
        SshSession::write(&self.files, remote, data).await
    }

    pub(super) async fn write_file(&self, remote: &str, local: &Path) -> Result<(), String> {
        SshSession::write_file(&self.files, remote, local).await
    }

    pub(super) async fn rename(&self, source: &str, target: &str) -> Result<(), String> {
        self.files
            .rename(source, target)
            .await
            .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
            .map_err(|_| FILE_FAILED.into())
    }
}

impl SshSession {
    pub(super) fn closed(&self) -> bool {
        self.client.is_closed()
    }

    /// Данные для входа передаём только в stdin. Для архива VPS stdout идёт
    /// прямо в локальный файл и не зависит от размера управляющего пакета.
    pub async fn exec(&self, command: &str, stdin: &[u8]) -> Result<Output, String> {
        self.exec_to(command, stdin, None).await
    }

    pub(super) async fn exec_to(
        &self,
        command: &str,
        stdin: &[u8],
        mut file: Option<&mut std::fs::File>,
    ) -> Result<Output, String> {
        use std::io::Write;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut tail = Vec::new();
        let mut received = 0_u64;
        let mut status = None;
        let started = std::time::Instant::now();
        let result = timeout(Duration::from_secs(60 * 45), async {
            let channel = self
                .client
                .channel_open_session()
                .await
                .inspect_err(|e| diagnostics::failure("SSH", e))
                .map_err(|_| DISCONNECTED)?;
            channel
                .exec(true, command)
                .await
                .inspect_err(|e| diagnostics::failure("Команда SSH", e))
                .map_err(|_| COMMAND_FAILED)?;
            let (mut reader, writer) = channel.split();
            let send = async {
                writer
                    .data(stdin)
                    .await
                    .inspect_err(|e| diagnostics::failure("SSH", e))
                    .map_err(|_| DISCONNECTED)?;
                writer
                    .eof()
                    .await
                    .inspect_err(|e| diagnostics::failure("SSH", e))
                    .map_err(|_| DISCONNECTED)
            };
            let receive = async {
                while let Some(message) = reader.wait().await {
                    match message {
                        ChannelMsg::Data { data } => {
                            received += data.len() as u64;
                            if let Some(out) = file.as_mut() {
                                out.write_all(&data)
                                    .inspect_err(|e| diagnostics::failure("Файл журнала VPS", e))
                                    .map_err(|_| "Не удалось сохранить журнал VPS")?;
                            } else {
                                stdout.extend_from_slice(&data);
                            }
                        }
                        ChannelMsg::ExtendedData { data, ext: 1 } => {
                            for piece in data.split_inclusive(|b| *b == b'\n') {
                                tail.extend_from_slice(piece);
                                if piece.ends_with(b"\n") {
                                    if !super::remote::inline_step(&tail) {
                                        stderr.extend_from_slice(&tail);
                                    }
                                    tail.clear();
                                }
                            }
                        }
                        ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                        ChannelMsg::ExitSignal {
                            signal_name,
                            error_message,
                            ..
                        } => {
                            diagnostics::failure(
                                "Сигнал SSH",
                                &format!("{signal_name:?} · {error_message}"),
                            );
                            return Err(COMMAND_FAILED);
                        }
                        ChannelMsg::Failure => return Err(COMMAND_FAILED),
                        ChannelMsg::Close => break,
                        _ => {}
                    }
                    // Архив передаётся в файл, живые сообщения осмотра уже разобраны.
                    // Эта граница защищает только память при нарушении протокола.
                    if stdout.len() + stderr.len() + tail.len() > 2 * 1024 * 1024 {
                        return Err("Слишком большой управляющий ответ SSH");
                    }
                }
                status.ok_or(COMMAND_FAILED)
            };
            let (_, code) = tokio::try_join!(send, receive)?;
            Ok::<_, &'static str>(code)
        })
        .await;
        stderr.extend_from_slice(&tail);
        match result {
            Ok(Ok(status)) => Ok(Output {
                status,
                stdout,
                stderr,
            }),
            failed => {
                let why = match failed {
                    Ok(Err(error)) => error,
                    _ => "Тайм-аут SSH · 45 минут",
                };
                let exit = status
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "не получен".into());
                let mut details = format!(
                    "Команда SSH · {why} · код выхода {exit} · получено {received} байт stdout и {} байт stderr · {} мс",
                    stderr.len(),
                    started.elapsed().as_millis()
                );
                if !stdout.is_empty() {
                    details.push_str(&format!("\nstdout · {}", String::from_utf8_lossy(&stdout)));
                }
                if !stderr.is_empty() {
                    details.push_str(&format!("\nstderr · {}", String::from_utf8_lossy(&stderr)));
                }
                diagnostics::record(true, details);
                Err(why.into())
            }
        }
    }
    pub(super) async fn direct_tcpip(
        &self,
        port: u16,
    ) -> Result<russh::ChannelStream<client::Msg>, ChannelFailure> {
        if !matches!(port, 8080 | 18080..=18089) {
            diagnostics::record(true, "Неизвестный порт MyWork. Проверьте настройки VPS.");
            return Err(ChannelFailure::Broken);
        }
        timeout(
            CONNECT_TIMEOUT,
            self.client
                .channel_open_direct_tcpip("127.0.0.1", u32::from(port), "127.0.0.1", 0),
        )
        .await
        .inspect_err(|e| diagnostics::failure("Канал SSH", e))
        .map_err(|_| ChannelFailure::Broken)?
        .map(|channel| channel.into_stream())
        .inspect_err(|e| diagnostics::failure("Канал SSH", e))
        .map_err(|error| match error {
            russh::Error::ChannelOpenFailure(_) => ChannelFailure::Refused,
            _ => ChannelFailure::Broken,
        })
    }

    async fn sftp_channel(&self) -> Result<russh::ChannelStream<client::Msg>, String> {
        timeout(CONNECT_TIMEOUT, async {
            let channel = self
                .client
                .channel_open_session()
                .await
                .inspect_err(|e| diagnostics::failure("SSH", e))
                .map_err(|_| DISCONNECTED)?;
            channel
                .request_subsystem(true, "sftp")
                .await
                .inspect_err(|e| diagnostics::failure("Подключение SFTP", e))
                .map_err(|_| SFTP_UNAVAILABLE)?;
            Ok(channel.into_stream())
        })
        .await
        .inspect_err(|e| diagnostics::failure("Подключение SFTP", e))
        .map_err(|_| SFTP_UNAVAILABLE)?
    }

    async fn sftp(&self) -> Result<SftpSession, String> {
        SftpSession::new(self.sftp_channel().await?)
            .await
            .inspect_err(|e| diagnostics::failure("Подключение SFTP", e))
            .map_err(|_| SFTP_UNAVAILABLE.into())
    }

    pub async fn check_sftp(&self) -> Result<(), String> {
        self.sftp()
            .await?
            .close()
            .await
            .inspect_err(|e| diagnostics::failure("Подключение SFTP", e))
            .map_err(|_| SFTP_UNAVAILABLE.into())
    }

    /// Убираем только одноразовую папку и обычные файлы в ней. Вложенные
    /// данные удаляет установщик после проверки принадлежности этой попытке.
    pub(super) async fn discard_inbox(
        &self,
        folder: &str,
        cleanup: impl Future<Output = Result<(), String>>,
    ) -> Result<(), String> {
        use russh_sftp::{client::error::Error, protocol::StatusCode};
        let sftp = self.sftp().await?;
        match sftp.symlink_metadata(folder).await {
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
                return Ok(());
            }
            Ok(info) if info.file_type().is_dir() => {}
            _ => return Err(FILE_FAILED.into()),
        }
        cleanup.await?;
        let entries = sftp.read_dir(folder).await.map_err(|_| FILE_FAILED)?;
        let mut files = Vec::new();
        for item in entries {
            let name = item.file_name();
            if !safe_component(&name) || !item.file_type().is_file() {
                return Err("В папке на VPS остались вложенные данные".into());
            }
            files.push(format!("{folder}/{name}"));
        }
        for path in files {
            sftp.remove_file(path).await.map_err(|_| FILE_FAILED)?;
        }
        sftp.remove_dir(folder)
            .await
            .map_err(|_| FILE_FAILED.into())
    }

    pub(super) async fn begin_upload(&self) -> Result<Upload, String> {
        let folders = RawSftpSession::new(self.sftp_channel().await?);
        folders
            .init()
            .await
            .inspect_err(|e| diagnostics::failure("Подключение SFTP", e))
            .map_err(|_| SFTP_UNAVAILABLE)?;
        Ok(Upload {
            files: self.sftp().await?,
            folders,
        })
    }

    async fn write(
        sftp: &SftpSession,
        remote: &str,
        mut data: impl AsyncRead + Unpin,
    ) -> Result<(), String> {
        let mut file = sftp
            .open_with_flags_and_attributes(
                remote,
                OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE,
                FileAttributes {
                    permissions: Some(0o600),
                    ..Default::default()
                },
            )
            .await
            .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
            .map_err(|_| FILE_FAILED)?;
        if tokio::io::copy(&mut data, &mut file)
            .await
            .inspect_err(|e| diagnostics::failure("Запись SFTP", e))
            .is_err()
            || file
                .close()
                .await
                .inspect_err(|e| diagnostics::failure("Закрытие SFTP", e))
                .is_err()
        {
            let _ = sftp.remove_file(remote).await;
            return Err(FILE_FAILED.into());
        }
        Ok(())
    }

    pub async fn upload(&self, remote: &str, data: &[u8]) -> Result<(), String> {
        Self::write(&self.sftp().await?, remote, data).await
    }

    async fn write_file(sftp: &SftpSession, remote: &str, local: &Path) -> Result<(), String> {
        let file = tokio::fs::File::open(local)
            .await
            .inspect_err(|e| diagnostics::failure("Локальный файл SFTP", e))
            .map_err(|_| "Не удалось открыть выбранный файл на компьютере.")?;
        Self::write(sftp, remote, file).await
    }

    pub async fn upload_file(&self, remote: &str, local: &Path) -> Result<(), String> {
        Self::write_file(&self.sftp().await?, remote, local).await
    }

    /// Корень выгрузки формирует только удалённая служба. Не доверяем именам,
    /// типам и размерам даже у ранее проверенного узла.
    pub(super) async fn download_workshop(
        &self,
        remote: &str,
        local: &Path,
        expected: &mw_core::TransferReport,
    ) -> Result<(), String> {
        let sftp = self.sftp().await?;
        let mut files = expected.files;
        let mut bytes = expected.bytes;
        let mut pending = vec![(remote.to_owned(), local.to_owned())];
        while let Some((source, dest)) = pending.pop() {
            let attrs = sftp
                .symlink_metadata(source.as_str())
                .await
                .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
                .map_err(|_| FILE_FAILED)?;
            if !attrs.file_type().is_dir() {
                return Err(FILE_FAILED.into());
            }
            let mkdir = &mut std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                mkdir.mode(0o700);
            }
            mkdir
                .create(&dest)
                .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
                .map_err(|_| FILE_FAILED)?;
            for item in sftp
                .read_dir(source.as_str())
                .await
                .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
                .map_err(|_| FILE_FAILED)?
            {
                let name = item.file_name();
                if !safe_component(&name) {
                    return Err(FILE_FAILED.into());
                }
                let path = format!("{source}/{name}");
                let to = dest.join(&name);
                let attrs = sftp
                    .symlink_metadata(path.as_str())
                    .await
                    .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
                    .map_err(|_| FILE_FAILED)?;
                let kind = attrs.file_type();
                if dest == local {
                    match name.as_str() {
                        "attachments" if kind.is_dir() => {}
                        "mywork-transfer.json" if kind.is_file() && attrs.len() <= 4096 => {}
                        "mywork.db" if kind.is_file() && !attrs.is_empty() => {}
                        _ => return Err(FILE_FAILED.into()),
                    }
                } else if kind.is_file() {
                    files = files.checked_sub(1).ok_or(FILE_FAILED)?;
                    bytes = bytes.checked_sub(attrs.len()).ok_or(FILE_FAILED)?;
                }
                if kind.is_dir() {
                    pending.push((path, to));
                } else if kind.is_file() {
                    Self::copy_file(&sftp, &path, &to, attrs.len()).await?;
                } else {
                    return Err(FILE_FAILED.into());
                }
            }
        }
        if files != 0 || bytes != 0 {
            return Err(FILE_FAILED.into());
        }
        Ok(())
    }

    pub async fn download_file(&self, remote: &str, local: &Path) -> Result<(), String> {
        let sftp = self.sftp().await?;
        let attrs = sftp
            .symlink_metadata(remote)
            .await
            .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
            .map_err(|_| FILE_FAILED)?;
        if !attrs.file_type().is_file() {
            return Err(FILE_FAILED.into());
        }
        Self::copy_file(&sftp, remote, local, attrs.len()).await
    }

    async fn copy_file(
        sftp: &SftpSession,
        remote: &str,
        local: &Path,
        size: u64,
    ) -> Result<(), String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut source = sftp
            .open(remote)
            .await
            .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
            .map_err(|_| FILE_FAILED)?;
        let attrs = source
            .metadata()
            .await
            .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
            .map_err(|_| FILE_FAILED)?;
        if !attrs.file_type().is_file() || attrs.len() != size {
            return Err(FILE_FAILED.into());
        }
        let mut options = tokio::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut destination = options
            .open(local)
            .await
            .inspect_err(|e| diagnostics::failure("Файл SFTP", e))
            .map_err(|_| FILE_FAILED)?;
        if tokio::io::copy(
            &mut (&mut source).take(size.saturating_add(1)),
            &mut destination,
        )
        .await
        .inspect_err(|e| diagnostics::failure("Чтение SFTP", e))
        .ok()
            != Some(size)
            || source.close().await.is_err()
            || destination.flush().await.is_err()
            || destination.sync_all().await.is_err()
        {
            drop(destination);
            let _ = tokio::fs::remove_file(local).await;
            return Err(FILE_FAILED.into());
        }
        Ok(())
    }
}

pub(super) fn safe_component(name: &str) -> bool {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', ':', '\0']) {
        return false;
    }
    #[cfg(windows)]
    {
        let stem = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if name.ends_with([' ', '.'])
            || name.contains(['<', '>', '"', '|', '?', '*'])
            || name.chars().any(|c| c.is_control())
            || matches!(
                stem.as_str(),
                "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
            )
            || ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(*prefix).is_some_and(|s| {
                    matches!(
                        s,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            })
        {
            return false;
        }
    }
    true
}
